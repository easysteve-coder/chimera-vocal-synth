//! Analysis by synthesis: CHIMERA sings the recording's vowels at the recording's pitch with candidate
//! settings, [`features`](super::features) measures both the same way, and Nelder–Mead moves the
//! settings until the measures agree. Deterministic: a fixed start, a fixed simplex, the engine's
//! own determinism, and the vowels' renders joined in their order whatever the threads did.

use super::features::{Opts, VowelMeas, measure_vowel, prepare};
use crate::FS;
use chimera::anatomy::human::{BodyMix, VoiceTrait};
use chimera::engine::default_f0;
use chimera::phonetics::planner::vowel_artic;
use chimera::voice::human_voice::{DEFAULT_SOURCE, HumanVoice, SourcePatch, oversample_for};

/// One setting the fit may turn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Knob {
    Female,
    Child,
    Trait(VoiceTrait),
    /// the source's breathiness, pressed (`tension`) and roughness (the plugin's `breathy`,
    /// `pressed`, `rough`): only with `--source`, since they trade with `open` and each other
    Breathy,
    Pressed,
    Rough,
}

impl Knob {
    pub fn id(self) -> &'static str {
        match self {
            Knob::Female => "female",
            Knob::Child => "child",
            Knob::Trait(t) => t.spec().id,
            Knob::Breathy => "breathy",
            Knob::Pressed => "pressed",
            Knob::Rough => "rough",
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            Knob::Trait(t) => t.spec().unit,
            _ => "",
        }
    }

    /// Where the fit may go: a trait's realistic range, or its whole range when experimental.
    pub fn bounds(self, experimental: bool) -> (f64, f64) {
        match self {
            Knob::Trait(t) if experimental => t.spec().range,
            Knob::Trait(t) => t.spec().realistic,
            Knob::Rough => (0.0, 0.5),
            _ => (0.0, 1.0),
        }
    }

    /// The value with nothing to say otherwise (the body's own, the default source's) and how far
    /// the prior lets it go freely (its realistic half-span); the blend has none (the pitch's prior
    /// stands in, [`Fit::prior`]).
    fn prior(self) -> Option<(f64, f64)> {
        match self {
            Knob::Female | Knob::Child => None,
            Knob::Trait(t) => {
                let (lo, hi) = t.spec().realistic;
                Some((0.0, 0.5 * (hi - lo)))
            }
            Knob::Breathy => Some((DEFAULT_SOURCE.breathiness, 0.4)),
            Knob::Pressed => Some((DEFAULT_SOURCE.tension, 0.4)),
            Knob::Rough => Some((DEFAULT_SOURCE.roughness, 0.25)),
        }
    }

    pub fn neutral(self) -> f64 {
        self.prior().map_or(0.0, |p| p.0)
    }
}

/// The knobs the fit turns: the blend, the traits but `folds`, and with `source` the three source
/// settings. The folds' length moves mostly the level, which no level-independent measure sees: with
/// it free, 10 known voices came back 10.7 % off on average (of a ±20 % range) and the measures
/// alone pinned it to ±34 %, so it stays the body's own (`chimera match identify`, docs/matching.md).
pub fn knobs(source: bool) -> Vec<Knob> {
    let mut k = vec![Knob::Female, Knob::Child];
    k.extend(VoiceTrait::ALL.iter().filter(|&&t| t != VoiceTrait::Folds).map(|&t| Knob::Trait(t)));
    if source {
        k.extend([Knob::Breathy, Knob::Pressed, Knob::Rough]);
    }
    k
}

/// A voice: the knobs' values made into a body and a source.
pub fn voice_of(knobs: &[Knob], x: &[f64]) -> (BodyMix, SourcePatch) {
    let mut mix = BodyMix::MALE;
    let mut src = SourcePatch::default();
    for (k, &v) in knobs.iter().zip(x) {
        match k {
            Knob::Female => mix.female = v,
            Knob::Child => mix.child = v,
            Knob::Trait(t) => mix = mix.with(*t, v),
            Knob::Breathy => src.breathiness = Some(v),
            Knob::Pressed => src.tension = Some(v),
            Knob::Rough => src.roughness = Some(v),
        }
    }
    (mix.clamped(), src)
}

/// The rendered vowel's length (s) and where its steady part starts.
pub const RENDER_SECS: f64 = 0.6;
pub const STEADY_FROM: f64 = 0.25;

/// CHIMERA holding `ipa` at `f0` for `secs` (48 kHz) with this body and source, and its tract's
/// length then (cm, glottis to lips).
pub fn sing_vowel(mix: BodyMix, src: &SourcePatch, ipa: &str, f0: f64, secs: f64) -> Result<(Vec<f32>, f64), String> {
    let art = vowel_artic(ipa, mix).ok_or_else(|| format!("no calibrated vowel {ipa:?}"))?;
    let mut v = HumanVoice::new(FS, mix.body(), oversample_for(FS));
    let mut s = *src;
    s.f0 = Some(f0);
    v.set_source(&s);
    v.set_articulation(&art, Some(true));
    v.set_gate(1.0);
    let mut out = vec![0f32; (FS * secs) as usize];
    for b in out.chunks_mut(128) {
        v.render(b);
    }
    Ok((out, v.airway.ph_len + v.airway.or_len))
}

/// One vowel of the recording to match: its label, CHIMERA's symbol for it, and its measures.
#[derive(Clone, Debug)]
pub struct Target {
    pub label: String,
    pub ipa: String,
    pub meas: VowelMeas,
}

/// The fit's measures of one candidate.
#[derive(Clone, Debug)]
pub struct Eval {
    pub x: Vec<f64>,
    pub cost: f64,
    pub meas: Vec<VowelMeas>,
    /// the tract's mean length over the vowels (cm)
    pub tract_cm: f64,
}

/// How far each measure may be off before it counts one unit, and its weight.
const FORMANT_UNIT: f64 = 0.04;
const FORMANT_W: [f64; 4] = [1.0, 1.0, 0.7, 0.4];
/// A formant one side has and the other hasn't (units).
const MISSING: f64 = 2.0;
/// (unit dB, weight): H1*−H2*, alpha, CPP, HNR, A1−P0
const QUALITY: [(f64, f64); 5] = [(2.0, 1.0), (1.5, 1.0), (1.5, 0.7), (2.0, 0.5), (2.5, 0.7)];
/// jitter and shimmer as ratios (ln units) when roughness is fitted
const PERTURB: (f64, f64) = (0.3, 0.5);
/// Residuals past this many units count linearly (Huber), so one misread measure can't rule the fit.
const HUBER: f64 = 2.5;
/// The traits' prior weight, and the pitch's (its own spread: a factor of 1.35).
const PRIOR_W: f64 = 0.5;
const PITCH_W: f64 = 1.0;
const PITCH_SPREAD: f64 = 0.3;

pub const QUALITY_NAMES: [&str; 5] = ["H1*-H2*", "alpha", "CPP", "HNR", "A1-P0"];

/// The scaled residuals of one vowel (recording − CHIMERA, in units) with their weights; a measure
/// neither side has counts 0.
pub fn residuals(rec: &VowelMeas, syn: &VowelMeas, perturb: bool) -> Vec<(f64, f64)> {
    let mut r = Vec::with_capacity(11);
    for k in 0..4 {
        let (a, b) = (rec.formants[k], syn.formants[k]);
        let v = match (a.is_finite(), b.is_finite()) {
            (true, true) => (a / b).ln() / FORMANT_UNIT,
            (false, false) => 0.0,
            _ => MISSING,
        };
        r.push((FORMANT_W[k], v));
    }
    let q = |m: &VowelMeas| [m.h1h2, m.alpha, m.cpp, m.hnr, m.a1p0];
    for ((a, b), (unit, w)) in q(rec).into_iter().zip(q(syn)).zip(QUALITY) {
        r.push((w, if a.is_finite() && b.is_finite() { (a - b) / unit } else { 0.0 }));
    }
    if perturb {
        for (a, b) in [(rec.jitter, syn.jitter), (rec.shimmer, syn.shimmer)] {
            r.push((PERTURB.1, if a > 0.0 && b > 0.0 { (a / b).ln() / PERTURB.0 } else { 0.0 }));
        }
    }
    r
}

fn huber(r: f64) -> f64 {
    if r.abs() <= HUBER { 0.5 * r * r } else { HUBER * (r.abs() - 0.5 * HUBER) }
}

/// The fit: the recording's vowels and pitch, the knobs, the budget.
pub struct Fit {
    pub knobs: Vec<Knob>,
    pub targets: Vec<Target>,
    pub opts: Opts,
    pub experimental: bool,
    pub jobs: usize,
    /// the speaker's own typical pitch (Hz), for the blend's prior
    pub f0_ref: f64,
    pub evals: Vec<Eval>,
}

impl Fit {
    pub fn new(knobs: Vec<Knob>, targets: Vec<Target>, opts: Opts, experimental: bool, jobs: usize, f0_ref: f64) -> Fit {
        Fit { knobs, targets, opts, experimental, jobs, f0_ref, evals: Vec::new() }
    }

    fn bounds(&self) -> Vec<(f64, f64)> {
        self.knobs.iter().map(|k| k.bounds(self.experimental)).collect()
    }

    pub fn to_x(&self, u: &[f64]) -> Vec<f64> {
        self.bounds().iter().zip(u).map(|(&(lo, hi), &v)| lo + v.clamp(0.0, 1.0) * (hi - lo)).collect()
    }

    pub fn to_u(&self, x: &[f64]) -> Vec<f64> {
        self.bounds().iter().zip(x).map(|(&(lo, hi), &v)| ((v - lo) / (hi - lo)).clamp(0.0, 1.0)).collect()
    }

    fn perturb(&self) -> bool {
        self.knobs.contains(&Knob::Rough)
    }

    /// CHIMERA's measures of every target vowel with the knobs at `x`, rendered on up to `jobs`
    /// threads; the result doesn't depend on how many.
    pub fn measure(&self, x: &[f64]) -> Result<(Vec<VowelMeas>, f64), String> {
        let (mix, src) = voice_of(&self.knobs, x);
        let one = |t: &Target| -> Result<(VowelMeas, f64), String> {
            let (y, len) = sing_vowel(mix, &src, &t.ipa, t.meas.f0, RENDER_SECS)?;
            let steady: Vec<f64> = y[(STEADY_FROM * FS) as usize..].iter().map(|&v| v as f64).collect();
            Ok((measure_vowel(&prepare(&steady, FS), &self.opts), len))
        };
        let mut out: Vec<Option<Result<(VowelMeas, f64), String>>> = vec![None; self.targets.len()];
        let jobs = self.jobs.max(1);
        std::thread::scope(|s| {
            for (chunk_t, chunk_o) in self.targets.chunks(self.targets.len().div_ceil(jobs)).zip(out.chunks_mut(self.targets.len().div_ceil(jobs))) {
                s.spawn(move || {
                    for (t, o) in chunk_t.iter().zip(chunk_o.iter_mut()) {
                        *o = Some(one(t));
                    }
                });
            }
        });
        let mut meas = Vec::new();
        let mut len = 0.0;
        for o in out {
            let (m, l) = o.expect("every vowel measured")?;
            meas.push(m);
            len += l;
        }
        Ok((meas, len / self.targets.len() as f64))
    }

    /// The prior's residuals (in units): each trait and source setting toward its neutral value,
    /// and the blend toward the pitch the speaker has (a body's default pitch near theirs).
    pub fn prior(&self, x: &[f64]) -> Vec<f64> {
        let mut r = Vec::new();
        for (k, &v) in self.knobs.iter().zip(x) {
            if let Some((mid, sd)) = k.prior() {
                r.push(PRIOR_W.sqrt() * (v - mid) / sd);
            }
        }
        if self.f0_ref.is_finite() {
            let (mix, _) = voice_of(&self.knobs, x);
            r.push(PITCH_W.sqrt() * (self.f0_ref / default_f0(mix)).ln() / PITCH_SPREAD);
        }
        r
    }

    /// The data's residuals of all vowels, each scaled by the square root of its weight and of
    /// 1 / the number of vowels (so a fit to three vowels weighs like one to five).
    pub fn data_residuals(&self, meas: &[VowelMeas]) -> Vec<f64> {
        let n = self.targets.len() as f64;
        let mut r = Vec::new();
        for (t, m) in self.targets.iter().zip(meas) {
            for (w, v) in residuals(&t.meas, m, self.perturb()) {
                r.push((w / n).sqrt() * v);
            }
        }
        r
    }

    fn cost_of(&self, x: &[f64], meas: &[VowelMeas]) -> f64 {
        let n = self.targets.len() as f64;
        let mut c = 0.0;
        for (t, m) in self.targets.iter().zip(meas) {
            for (w, v) in residuals(&t.meas, m, self.perturb()) {
                c += w * huber(v) / n;
            }
        }
        c + self.prior(x).iter().map(|r| 0.5 * r * r).sum::<f64>()
    }

    /// The cost at `u` (the unit cube; outside it the edge's, plus a wall).
    pub fn eval(&mut self, u: &[f64]) -> Result<f64, String> {
        let x = self.to_x(u);
        let wall: f64 = u.iter().map(|&v| if v < 0.0 { -v } else if v > 1.0 { v - 1.0 } else { 0.0 }).map(|d| 100.0 * d * d).sum();
        if let Some(e) = self.evals.iter().find(|e| e.x == x) {
            return Ok(e.cost + wall);
        }
        let (meas, tract_cm) = self.measure(&x)?;
        let cost = self.cost_of(&x, &meas);
        self.evals.push(Eval { x, cost, meas, tract_cm });
        Ok(cost + wall)
    }

    pub fn best(&self) -> Eval {
        self.evals.iter().min_by(|a, b| a.cost.total_cmp(&b.cost)).expect("evaluated").clone()
    }

    /// Search: the three bodies and two blends with every trait their own, then Nelder–Mead over
    /// every knob from the best, restarted once from where it stopped with a smaller simplex, until
    /// `budget` renders. (Fitting the body on the formants first and the source after was tried:
    /// on 10 known voices it stopped at twice the cost of the truth where this reaches it, and it
    /// didn't change the blend of the real speakers that suggested it.)
    pub fn run(&mut self, budget: usize) -> Result<(), String> {
        let d = self.knobs.len();
        let mut starts = Vec::new();
        for (f, c) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (0.5, 0.0), (0.5, 0.5)] {
            let x: Vec<f64> = self.knobs.iter().map(|k| match k {
                Knob::Female => f,
                Knob::Child => c,
                k => k.neutral(),
            }).collect();
            let u = self.to_u(&x);
            starts.push((self.eval(&u)?, u));
        }
        starts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut u0 = starts[0].1.clone();
        for step in [0.2, 0.08] {
            if self.evals.len() + d + 1 < budget {
                u0 = nelder_mead(self, &u0, step, budget)?;
            }
        }
        Ok(())
    }

    /// Search on from `x0` (this fit's knobs' values) with smaller simplices, until this fit has
    /// made `budget` renders.
    pub fn refine(&mut self, x0: &[f64], budget: usize) -> Result<(), String> {
        let d = self.knobs.len();
        let mut u0 = self.to_u(x0);
        for step in [0.1, 0.05] {
            if self.evals.len() + d + 1 < budget {
                u0 = nelder_mead(self, &u0, step, budget)?;
            }
        }
        Ok(())
    }
}

/// Nelder–Mead (standard coefficients) from `u0` with a simplex of `step` along each axis (toward the
/// cube's inside), until `budget` evaluations in all or the simplex has collapsed. Returns the best
/// vertex.
fn nelder_mead(fit: &mut Fit, u0: &[f64], step: f64, budget: usize) -> Result<Vec<f64>, String> {
    let d = u0.len();
    let mut s: Vec<(f64, Vec<f64>)> = Vec::with_capacity(d + 1);
    s.push((fit.eval(u0)?, u0.to_vec()));
    for i in 0..d {
        let mut v = u0.to_vec();
        v[i] += if v[i] + step <= 1.0 { step } else { -step };
        s.push((fit.eval(&v)?, v));
    }
    while fit.evals.len() < budget {
        s.sort_by(|a, b| a.0.total_cmp(&b.0));
        let spread = s[d].0 - s[0].0;
        let size = s.iter().skip(1).map(|(_, v)| v.iter().zip(&s[0].1).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max)).fold(0.0, f64::max);
        if spread < 1e-3 && size < 0.01 {
            break;
        }
        let c: Vec<f64> = (0..d).map(|i| s[..d].iter().map(|(_, v)| v[i]).sum::<f64>() / d as f64).collect();
        let along = |t: f64| -> Vec<f64> { c.iter().zip(&s[d].1).map(|(ci, wi)| ci + t * (ci - wi)).collect() };
        let xr = along(1.0);
        let fr = fit.eval(&xr)?;
        if fr < s[0].0 {
            let xe = along(2.0);
            let fe = fit.eval(&xe)?;
            s[d] = if fe < fr { (fe, xe) } else { (fr, xr) };
        } else if fr < s[d - 1].0 {
            s[d] = (fr, xr);
        } else {
            let (xc, fc) = if fr < s[d].0 {
                let xc = along(0.5);
                (xc.clone(), fit.eval(&xc)?)
            } else {
                let xc = along(-0.5);
                (xc.clone(), fit.eval(&xc)?)
            };
            if fc < s[d].0.min(fr) {
                s[d] = (fc, xc);
            } else {
                let best = s[0].1.clone();
                for v in s.iter_mut().skip(1) {
                    let nv: Vec<f64> = best.iter().zip(&v.1).map(|(b, x)| b + 0.5 * (x - b)).collect();
                    *v = (fit.eval(&nv)?, nv);
                    if fit.evals.len() >= budget {
                        break;
                    }
                }
            }
        }
    }
    s.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(s[0].1.clone())
}

/// How well the recording pins each knob: the Gauss–Newton covariance of the data's residuals
/// (forward differences, one render per knob) at the best point. `sd` in the knob's unit, with
/// nothing from the prior (so a knob the measures don't see reads as undetermined), and each
/// knob's strongest correlation with another.
pub struct Ident {
    pub sd: Vec<f64>,
    pub partner: Vec<Option<(usize, f64)>>,
}

pub fn identify(fit: &mut Fit) -> Result<Ident, String> {
    let best = fit.best();
    let u = fit.to_u(&best.x);
    let r0 = fit.data_residuals(&best.meas);
    let d = u.len();
    let h = 0.05;
    let mut jac = vec![vec![0.0; r0.len()]; d];
    for i in 0..d {
        let mut v = u.clone();
        let dir = if v[i] + h <= 1.0 { h } else { -h };
        v[i] += dir;
        let x = fit.to_x(&v);
        let (meas, _) = fit.measure(&x)?;
        let r = fit.data_residuals(&meas);
        for (k, (a, b)) in r.iter().zip(&r0).enumerate() {
            jac[i][k] = (a - b) / dir;
        }
    }
    let mut hm = vec![vec![0.0; d]; d];
    for i in 0..d {
        for j in 0..d {
            hm[i][j] = jac[i].iter().zip(&jac[j]).map(|(a, b)| a * b).sum::<f64>();
        }
        hm[i][i] += 1e-6;
    }
    let cov = invert(&hm).unwrap_or_else(|| vec![vec![f64::INFINITY; d]; d]);
    let bounds = fit.bounds();
    let sd: Vec<f64> = (0..d).map(|i| cov[i][i].max(0.0).sqrt() * (bounds[i].1 - bounds[i].0)).collect();
    let partner = (0..d)
        .map(|i| {
            (0..d).filter(|&j| j != i).map(|j| (j, cov[i][j] / (cov[i][i] * cov[j][j]).sqrt())).filter(|(_, c)| c.is_finite()).max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        })
        .collect();
    Ok(Ident { sd, partner })
}

/// Gauss–Jordan inverse with partial pivoting; None if singular.
fn invert(m: &[Vec<f64>]) -> Option<Vec<Vec<f64>>> {
    let n = m.len();
    let mut a: Vec<Vec<f64>> = m.iter().enumerate().map(|(i, r)| { let mut r = r.clone(); r.extend((0..n).map(|j| if i == j { 1.0 } else { 0.0 })); r }).collect();
    for c in 0..n {
        let p = (c..n).max_by(|&i, &j| a[i][c].abs().total_cmp(&a[j][c].abs()))?;
        if a[p][c].abs() < 1e-300 {
            return None;
        }
        a.swap(c, p);
        let piv = a[c][c];
        for v in a[c].iter_mut() {
            *v /= piv;
        }
        for r in 0..n {
            if r != c {
                let f = a[r][c];
                if f != 0.0 {
                    let row = a[c].clone();
                    for (x, y) in a[r].iter_mut().zip(&row) {
                        *x -= f * y;
                    }
                }
            }
        }
    }
    Some(a.into_iter().map(|r| r[n..].to_vec()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inverse_of_a_small_matrix() {
        let m = vec![vec![4.0, 1.0], vec![2.0, 3.0]];
        let i = invert(&m).unwrap();
        assert!((i[0][0] - 0.3).abs() < 1e-12 && (i[0][1] + 0.1).abs() < 1e-12 && (i[1][0] + 0.2).abs() < 1e-12 && (i[1][1] - 0.4).abs() < 1e-12);
    }

    #[test]
    fn the_knobs_make_the_body_and_source_they_name() {
        let k = knobs(true);
        let x: Vec<f64> = k.iter().map(|k| match k { Knob::Female => 0.4, Knob::Child => 0.2, Knob::Trait(VoiceTrait::Size) => -5.0, Knob::Breathy => 0.3, _ => k.neutral() }).collect();
        let (mix, src) = voice_of(&k, &x);
        assert_eq!((mix.female, mix.child, mix.size, mix.throat), (0.4, 0.2, -5.0, 0.0));
        assert_eq!((src.breathiness, src.tension, src.f0), (Some(0.3), Some(DEFAULT_SOURCE.tension), None));
    }
}
