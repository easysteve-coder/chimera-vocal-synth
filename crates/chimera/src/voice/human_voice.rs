//! Real-time human voice: lungs → parametric glottis → articulated airway, rendered at an
//! oversampled internal rate and decimated. The same code renders in real time (the browser's
//! AudioWorklet, a DAW's audio thread) and offline, sample for sample.

use super::human_airway::HumanAirway;
use crate::airway::decimator::Decimator;
use crate::anatomy::geom::Vec2;
use crate::anatomy::human::{ArticKey, ArticPatch, BODY_MALE, HumanArtic, HumanBody, N_ARTIC};
use crate::control::articulators::ArticulatorBank;
use crate::control::score::{Blended, ControlKey, Gesture, GestureScore, Label, N_CONTROL};
use crate::math::{PI, clamp, exp, js_max, js_min, js_sign, js_trunc_i32, pow, smoothstep, sqrt, tanh, log2};
use crate::physics::CM_H2O;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceSource {
    /// target fundamental frequency (Hz)
    pub f0: f64,
    /// pitch glide time constant (s)
    pub glide: f64,
    /// lung pressure while breathing out (cmH2O); negative = ingressive
    pub pressure: f64,
    /// 0..1 breathy (abducted, chink)
    pub breathiness: f64,
    /// 0 lax … 1 pressed
    pub tension: f64,
    /// vocal fry 0..1
    pub fry: f64,
    /// jitter / shimmer / period doubling 0..1
    pub roughness: f64,
    pub vibrato_depth: f64,
    pub vibrato_rate: f64,
    /// random pitch drift (cents)
    pub drift: f64,
    /// false → whisper (no fold vibration)
    pub voiced: bool,
    /// 0 dark … 1 bright: how abruptly the folds close, at any tension. The default (0.25) leaves
    /// it to tension; it sits low because a spoken or sung voice already closes nearly as softly as
    /// the model can, so there is little room to darken and a lot to brighten.
    #[serde(default = "default_brightness")]
    pub brightness: f64,
    /// The four ways of singing, each 0..1 and mixed on top of the voice above (see `Style`):
    /// whisper (the folds apart, no vibration, the breath's noise only)
    #[serde(default)]
    pub whisper: f64,
    /// falsetto (thin folds: a long open phase, a soft, incomplete closure, few overtones)
    #[serde(default)]
    pub falsetto: f64,
    /// belting (chest voice driven hard: more breath, a long closed phase, a raised larynx, twang)
    #[serde(default)]
    pub belt: f64,
    /// scream (belting overdriven: the false folds join in, beating at half the rate)
    #[serde(default)]
    pub scream: f64,
    /// chaos 0..1: the true folds' vibration broken up (period doubling, then chaos: the
    /// glottis's bifurcation map), a rasp mixed in by hand. A pulse model can't turn aperiodic by
    /// itself as real folds do in a maximal shout (Lagier et al. 2017); this does it in the model's
    /// vibration, not in the sound.
    #[serde(default)]
    pub chaos: f64,
    /// growl 0..1: the aryepiglottic folds at the epilarynx's rim vibrate with the true folds,
    /// over a lowered larynx, a narrowed laryngeal inlet and a dropped jaw (see `Style`)
    #[serde(default)]
    pub growl: f64,
}

fn default_brightness() -> f64 {
    DEFAULT_SOURCE.brightness
}

/// `pressure` 7.2 holds what the folds read in vowels, 7.1-7.2 cmH₂O, once the lungs' port stopped taking
/// its 0.8 (hill-climb log, experiment 30).
pub const DEFAULT_SOURCE: VoiceSource = VoiceSource { f0: 110.0, glide: 0.06, pressure: 7.2, breathiness: 0.15, tension: 0.5, fry: 0.0, roughness: 0.1, vibrato_depth: 0.0, vibrato_rate: 6.0, drift: 5.0, voiced: true, brightness: 0.25, whisper: 0.0, falsetto: 0.0, belt: 0.0, scream: 0.0, chaos: 0.0, growl: 0.0 };

/// Default (and minimum) pitch glide time constant while a score controls pitch (s).
pub const SCORE_GLIDE: f64 = 0.03;

/// Vocal effort from the lung pressure (cmH₂O). The folds read 0.8 less than the lungs while the
/// lungs' port took its share, so `(lungs − 3)/10` was this law on the same folds' pressure. The port's fix
/// moves neither the folds' pressure nor their effort (hill-climb log, experiment 32).
///
/// Past 12.2 cmH₂O (effort 1) it grows on with every doubling of the pressure, by 0.45 up to 2 (about
/// 55 cmH₂O): a shouted or screamed voice's folds close faster and stay shut longer the harder they
/// are blown (speed quotient up, open quotient down; Sundberg, Titze), so its overtones keep rising
/// over the fundamental instead of the voice only getting louder.
fn effort_at(pressure: f64) -> f64 {
    let p = pressure.abs();
    if p <= 12.2 {
        clamp((p - 2.2) / 10.0, 0.0, 1.0)
    } else {
        js_min(2.0, 1.0 + 0.45 * log2(p / 12.2))
    }
}

/// The false folds in a scream: how far their swing reaches the gap (0 → full, over this span of
/// the dial), and how strongly the glottal pulse pumps them (0.92 locks them at half the rate at
/// any pitch; reached at half the dial). Set by measurement (tests/voice_styles.rs).
/// How long a live throat or other voice-trait change takes to settle (s, the one-pole's time
/// constant): a dial turned while a note sounds slides the formants rather than stepping them (a
/// step clicks).
pub const PHARYNX_GLIDE: f64 = 0.03;
const VF_DEPTH: (f64, f64) = (0.1, 0.6);
const VF_PUMP: f64 = 0.92;
/// A full scream's breath: the lungs' pressure x (1 + this), at most the cap (cmH₂O): 9 cmH₂O
/// become about 32, within rock distortion's 20-43 (Zangger Borch et al. 2004); chosen by ear.
const SCREAM_PRESS: (f64, f64) = (2.6, 45.0);
/// How far (cm) a full belt on a high note opens the jaw beyond the vowel's own opening.
const BELT_JAW: f64 = 1.0;
/// A full growl's breath (lungs x (1 + this)) and how far its jaw drops past the vowel (cm).
const GROWL_PRESS: f64 = 1.0;
const GROWL_JAW: f64 = 0.6;
/// The self-oscillating folds' rate at tension 1 (Hz, about: Ishizaka & Flanagan's values).
const TM_RATE: f64 = 150.0;
/// The aryepiglottic folds' tuning against the glottal rate.
const AE_RATIO: f64 = 0.5;
/// How far a full growl's aryepiglottic sphincter narrows the inlet's rim (a share of its area):
/// the folds drawn toward the epiglottis, so their swing throttles the flow as the false folds'
/// does in a scream.
const AE_NARROW: f64 = 0.8;

/// What the four ways of singing (whisper, falsetto, belt, scream; each 0..1) do to the folds,
/// the breath and the larynx, each on its own and mixed by adding. Every amount moves its targets
/// smoothly from 0, so a dial (or an automation curve) morphs from one way to the next.
///
/// - Whisper: the folds held apart at the cartilages (the "whisper triangle", ~0.15 cm² in men),
///   which stops their vibration; the false folds narrow a little (Tsunoda et al. 1997), and the
///   breath is softer.
/// - Falsetto: only the folds' thin edges vibrate (cricothyroid, little thyroarytenoid): the
///   open phase grows to ~0.8, the pulse turns symmetric, the closure soft and often incomplete
///   (a gap behind the folds, wider as the voice is breathier), the excursion smaller (Titze,
///   Principles of Voice Production). The larynx stays where it is: its height in falsetto varies
///   from singer to singer (Henrich Bernardoni et al. 2014).
/// - Belt: chest voice at high pressure with a closed quotient over 0.5, an abrupt closure, the
///   larynx raised and the epilarynx narrowed (twang), which lifts the 2-4 kHz band, and the mouth
///   opened wider the higher the note (see `styled`; Sundberg, Thalén & Popeil 2012; Bourne &
///   Garnier 2012).
/// - Scream: a rock scream ("distortion"): the breath at 20-43 cmH₂O (Zangger Borch et al. 2004),
///   the larynx raised, and the false folds narrowed and vibrating with the true ones. They are
///   their own oscillator in the epilarynx (`VentricularFolds`), tuned to half the glottal rate and
///   pumped by the pressure pulses under them: swinging from about a third of the dial, nearly
///   shutting on every other pulse from half of it. More rasp, the true folds' own break-up, is
///   the separate Chaos dial (`VoiceSource::chaos`).
///
/// Nothing is added that the model doesn't make: no extra noise, chaos or jitter. A whisper's and a
/// scream's noise is the airway's turbulence from the flow, their irregularity the mechanics.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Style {
    pub whisper: f64,
    pub falsetto: f64,
    pub belt: f64,
    pub scream: f64,
    pub growl: f64,
}

impl Style {
    /// the dials' values, each held to 0..1; anything not a number counts as 0
    pub fn of(s: &VoiceSource) -> Self {
        let f = |x: f64| if x.is_finite() { clamp(x, 0.0, 1.0) } else { 0.0 };
        Style { whisper: f(s.whisper), falsetto: f(s.falsetto), belt: f(s.belt), scream: f(s.scream), growl: f(s.growl) }
    }
    /// the lung pressure's factor: belting and screaming push, whispering and falsetto hold back
    pub fn drive(&self) -> f64 {
        (1.0 + 1.0 * self.belt + SCREAM_PRESS.0 * self.scream + GROWL_PRESS * self.growl) * (1.0 - 0.2 * self.whisper) * (1.0 - 0.1 * self.falsetto)
    }
    /// larynx height (cm, + raised), epilarynx (twang) and false-fold narrowing added to the posture
    pub fn larynx(&self) -> f64 {
        0.7 * self.belt + 0.9 * self.scream - 0.6 * self.growl
    }
    pub fn epilarynx(&self) -> f64 {
        0.45 * self.belt + 0.35 * self.scream + 0.7 * self.growl
    }
    pub fn ventricular(&self) -> f64 {
        0.3 * self.whisper + 1.0 * self.scream + 0.5 * self.growl
    }
    /// how much of the vibrato a way of singing keeps: a growl's clamped larynx holds none
    pub fn vibrato_kept(&self) -> f64 {
        1.0 - self.growl
    }
    pub fn is_neutral(&self) -> bool {
        self.whisper == 0.0 && self.falsetto == 0.0 && self.belt == 0.0 && self.scream == 0.0 && self.growl == 0.0
    }
}

/// `Partial<VoiceSource>`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SourcePatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub f0: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glide: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressure: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub breathiness: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tension: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fry: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub roughness: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vibrato_depth: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vibrato_rate: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drift: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voiced: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brightness: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub whisper: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub falsetto: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub belt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scream: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chaos: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub growl: Option<f64>,
}

impl SourcePatch {
    pub fn f0(f0: f64) -> Self {
        SourcePatch { f0: Some(f0), ..Default::default() }
    }
    /// `Object.assign(source, patch)`
    pub fn apply(&self, s: &mut VoiceSource) {
        macro_rules! set {
            ($($f:ident),*) => { $( if let Some(x) = self.$f { s.$f = x; } )* };
        }
        set!(f0, glide, pressure, breathiness, tension, fry, roughness, vibrato_depth, vibrato_rate, drift, voiced, brightness, whisper, falsetto, belt, scream, chaos, growl);
    }
    pub fn merge(&mut self, o: &SourcePatch) {
        macro_rules! set {
            ($($f:ident),*) => { $( if o.$f.is_some() { self.$f = o.$f; } )* };
        }
        set!(f0, glide, pressure, breathiness, tension, fry, roughness, vibrato_depth, vibrato_rate, drift, voiced, brightness, whisper, falsetto, belt, scream, chaos, growl);
    }
    pub fn from_source(s: &VoiceSource) -> Self {
        SourcePatch {
            f0: Some(s.f0),
            glide: Some(s.glide),
            pressure: Some(s.pressure),
            breathiness: Some(s.breathiness),
            tension: Some(s.tension),
            fry: Some(s.fry),
            roughness: Some(s.roughness),
            vibrato_depth: Some(s.vibrato_depth),
            vibrato_rate: Some(s.vibrato_rate),
            drift: Some(s.drift),
            voiced: Some(s.voiced),
            brightness: Some(s.brightness),
            whisper: Some(s.whisper),
            falsetto: Some(s.falsetto),
            belt: Some(s.belt),
            scream: Some(s.scream),
            chaos: Some(s.chaos),
            growl: Some(s.growl),
        }
    }
}

pub const SCOPE_POINTS: usize = 256;
const SCOPE_LEN: usize = 4096;

/// Scalars at the head of the flat telemetry block, in order: phLen, orLen, velumPort, f0, voicing,
/// pLung, outRms, noiseLevel, noiseNode, gate, clock, then the array lengths nArtic, nPh, nOr,
/// nScope, nActive. The arrays follow: artic, phAreas, orAreas, pressureRms (nPh+nOr),
/// flow (nPh+nOr), glottalArea (nScope), glottalFlow (nScope).
pub const TELE_HEADER: usize = 16;
/// Size of the active-label area: up to 4 × (length byte, 24 bytes).
pub const TELE_LABELS: usize = 4 * 25;

/// Fixed-size telemetry snapshot (~60 Hz) for visuals. Buffers are reused between snapshots.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceTelemetry {
    pub artic: Vec<f32>,
    pub ph_areas: Vec<f32>,
    pub or_areas: Vec<f32>,
    pub ph_len: f64,
    pub or_len: f64,
    pub pressure_rms: Vec<f32>,
    pub flow: Vec<f32>,
    pub velum_port: f64,
    pub glottal_area: Vec<f32>,
    pub glottal_flow: Vec<f32>,
    pub f0: f64,
    pub voicing: f64,
    pub p_lung: f64,
    pub out_rms: f64,
    pub noise_level: f64,
    pub noise_node: i32,
    pub gate: f64,
    /// voice clock (s) for score playheads
    pub clock: f64,
    /// labels of gestures active now (at most 4)
    pub active: Vec<Label>,
}

impl VoiceTelemetry {
    /// The snapshot as one flat block (see [`TELE_HEADER`]) and its active labels. Allocates only
    /// if `block` lacks the capacity.
    pub fn write_flat(&self, block: &mut Vec<f64>, labels: &mut [u8]) {
        let t = self;
        block.clear();
        block.extend_from_slice(&[t.ph_len, t.or_len, t.velum_port, t.f0, t.voicing, t.p_lung, t.out_rms, t.noise_level, t.noise_node as f64, t.gate, t.clock]);
        block.extend_from_slice(&[t.artic.len() as f64, t.ph_areas.len() as f64, t.or_areas.len() as f64, t.glottal_area.len() as f64, t.active.len() as f64]);
        debug_assert_eq!(block.len(), TELE_HEADER);
        for arr in [&t.artic, &t.ph_areas, &t.or_areas, &t.pressure_rms, &t.flow, &t.glottal_area, &t.glottal_flow] {
            block.extend(arr.iter().map(|x| *x as f64));
        }
        for (i, l) in t.active.iter().enumerate() {
            let bytes = l.as_bytes();
            labels[i * 25] = bytes.len() as u8;
            labels[i * 25 + 1..i * 25 + 1 + bytes.len()].copy_from_slice(bytes);
        }
    }

    /// Room for every array at `n_tract` tube sections, so later snapshots of up to that size don't
    /// allocate. `block` is the flat block for [`VoiceTelemetry::write_flat`].
    pub fn reserve(&mut self, n_tract: usize, block: &mut Vec<f64>) {
        fn room<T>(v: &mut Vec<T>, n: usize) {
            v.reserve(n.saturating_sub(v.len()));
        }
        room(&mut self.artic, N_ARTIC);
        room(&mut self.ph_areas, n_tract);
        room(&mut self.or_areas, n_tract);
        room(&mut self.pressure_rms, n_tract);
        room(&mut self.flow, n_tract);
        room(&mut self.glottal_area, SCOPE_POINTS);
        room(&mut self.glottal_flow, SCOPE_POINTS);
        room(&mut self.active, 4);
        room(block, TELE_HEADER + N_ARTIC + 4 * n_tract + 2 * SCOPE_POINTS);
    }
}

#[derive(Clone, Debug)]
pub struct HumanVoice {
    pub fs_out: f64,
    pub m: usize,
    pub fs: f64,
    pub airway: HumanAirway,
    pub glottis: crate::sources::glottis::ParametricGlottis,
    /// the ventricular folds, vibrating in a scream
    pub vf: crate::sources::valves::VentricularFolds,
    /// how much they take part, 0..1 (from `Style`)
    vf_drive: f64,
    vf_pump: f64,
    /// the aryepiglottic folds (a growl): the same kind of valve at the epilarynx's rim
    pub ae: crate::sources::valves::VentricularFolds,
    ae_drive: f64,
    ae_pump: f64,
    /// the inlet's rim narrowed by the growl's sphincter (a factor on its area, 1 open)
    ae_rim: f64,
    /// self-oscillating true folds, which a growl hands the voice to (weight `tm_w`, 0..1); their
    /// tension follows the sung pitch like a singer's ear (`tm_params.q`, in `control`)
    pub tm: crate::sources::two_mass::TwoMassFolds,
    pub tm_params: crate::sources::two_mass::TwoMassParams,
    tm_w: f64,
    /// how far the voice is voiced for the folds (smoothed, 0..1)
    tm_on: f64,
    /// the last cycle counted, and the mean period so far
    tm_seen: u64,
    tm_avg: f64,
    /// the rim's narrowing as it has glided so far (per sample, toward `ae_rim`)
    ae_rim_now: f64,
    ae_rim_coef: f64,
    /// how far a belt's jaw may open past the vowel, carrying the tongue (0..1): not while the
    /// tongue makes a closure or a narrow channel at the roof (see `update_carry_gate`)
    carry_gate: f64,
    /// the way of singing as the body follows it (two 50 ms lags), so a dial turned or an
    /// automation step doesn't jump the folds, the larynx or the breath
    style_now: Style,
    /// the first of `style_now`'s two lags
    style_mid: Style,
    /// the breath's factor from the way of singing, following `style_now.drive()`
    drive_now: f64,
    /// the glottal noise gain before the way of singing scaled it, while it does
    pub artic: ArticulatorBank,
    pub source: VoiceSource,
    dec: Decimator,
    /// internal samples per control step
    ctrl_every: usize,
    ctrl_counter: i64,
    /// breath gate 0..1 (note on/off)
    pub gate: f64,
    gate_target: f64,
    /// time left (s) during which a release of the gate follows the score's own breath ramp
    score_breath_hold: f64,
    p_lung: f64,
    /// lung pressure applied this sample, ramped toward `p_lung` across the control block
    p_lung_now: f64,
    p_lung_step: f64,
    /// the lung port's flow below its corner (cm³/s)
    lung_flow: f64,
    f0: f64,
    /// radiated flow to output. Leaves the limiter (a 0.75 peak) headroom for dynamics: a sung
    /// "ah" at A3 on the default 7.2 cmH2O peaks near -9 dBFS, and at 10.8 (velocity 127) still
    /// under the limiter. At 5.5e-7 it was in the limiter from 6 cmH2O on, which flattened every
    /// louder breath (velocity, aftertouch, the Breath dial) to one level.
    pub output_gain: f64,
    dc_x: f64,
    dc_y: f64,
    dc_coef: f64,
    // telemetry accumulators
    rms_acc: Vec<f64>,
    rms_count: u32,
    flow_sm: Vec<f64>,
    scope_area: Vec<f32>,
    scope_flow: Vec<f32>,
    scope_pos: usize,
    cycle_starts: [usize; 8],
    cycle_idx: usize,
    last_phase: f64,
    out_acc: f64,
    out_count: u32,
    sub: u32,
    /// gestural score and voice clock (s)
    pub score: GestureScore,
    pub clock: f64,
    blend: [Blended; N_CONTROL],
    base_abduction: f64,
    base_closure: f64,
    score_f0: Option<f64>,
    lim_env: f64,
    lim_hold: i64,
    lim_hold_n: i64,
    lim_release: f64,
    /// tissue may compress this far (cm) before the palate stops the articulator
    pub max_penetration: f64,
    /// pitch bend (ratio), on top of whatever sets the pitch
    pub bend: f64,
    /// the body a live trait change glides to (`set_body_live`, `set_pharynx`), and the glide's
    /// one-pole coefficient per control step
    live_target: HumanBody,
    live_coef: f64,
    /// smoothed pitch bend ratio
    pub(crate) bend_sm: f64,
    /// pitch glide time constant while a score controls pitch (s), floored at [`SCORE_GLIDE`]
    pub score_glide: f64,
    /// optional pitch-bend glide time constant override (s); `None` uses [`SCORE_GLIDE`] while a
    /// score controls pitch and `source.glide` otherwise
    pub bend_glide: Option<f64>,
}

/// How many times the airway is oversampled at this output rate: the smallest factor that puts
/// the simulation above 60 kHz (2× at 44.1 and 48 kHz, 1× at 88.2 and 96 kHz). The tubes keep a
/// minimum section count, so a lower simulation rate makes the sections shorter than one step of
/// sound and the airway blows up: at 2× a 16 kHz output (a Bluetooth headset's) went NaN within a
/// second, and 24 kHz ran at the limiter ceiling (issue #33).
pub fn oversample_for(fs_out: f64) -> usize {
    js_max(1.0, (60000.0 / fs_out).floor() + 1.0) as usize
}

impl HumanVoice {
    /// A voice rendering at `fs_out`, simulating at `fs_out · oversample`.
    pub fn new(fs_out: f64, body: HumanBody, oversample: usize) -> Self {
        let m = oversample;
        let fs = fs_out * m as f64;
        let airway = HumanAirway::new(fs, body);
        let n_tract = airway.n_ph + airway.n_or;
        let mut v = HumanVoice {
            fs_out,
            m,
            fs,
            airway,
            glottis: crate::sources::glottis::ParametricGlottis::new(fs),
            vf: crate::sources::valves::VentricularFolds::new(fs),
            vf_drive: 0.0,
            vf_pump: 0.0,
            ae: crate::sources::valves::VentricularFolds::new(fs),
            ae_drive: 0.0,
            ae_pump: 0.0,
            ae_rim: 1.0,
            tm: crate::sources::two_mass::TwoMassFolds::new(fs),
            tm_params: crate::sources::two_mass::TwoMassParams { q: 1.0, asym: 1.0, length: 1.4 * body.fold_length * body.scale, rest: 0.0 },
            tm_w: 0.0,
            tm_on: 0.0,
            tm_seen: 0,
            tm_avg: 0.0,
            ae_rim_now: 1.0,
            ae_rim_coef: 1.0 - exp(-1.0 / (0.005 * fs)),
            carry_gate: 0.0,
            style_now: Style::default(),
            style_mid: Style::default(),
            drive_now: 1.0,
            artic: ArticulatorBank::new(),
            source: DEFAULT_SOURCE,
            dec: Decimator::new(m),
            ctrl_every: 64 * m,
            ctrl_counter: 0,
            gate: 0.0,
            gate_target: 0.0,
            score_breath_hold: 0.0,
            p_lung: 0.0,
            p_lung_now: 0.0,
            p_lung_step: 0.0,
            lung_flow: 0.0,
            f0: DEFAULT_SOURCE.f0,
            output_gain: 2.0e-7,
            dc_x: 0.0,
            dc_y: 0.0,
            dc_coef: exp((-2.0 * PI * 25.0) / fs_out),
            rms_acc: vec![0.0; n_tract],
            rms_count: 0,
            flow_sm: vec![0.0; n_tract],
            scope_area: vec![0.0; SCOPE_LEN],
            scope_flow: vec![0.0; SCOPE_LEN],
            scope_pos: 0,
            cycle_starts: [0; 8],
            cycle_idx: 0,
            last_phase: 0.0,
            out_acc: 0.0,
            out_count: 0,
            sub: 0,
            score: GestureScore::new(),
            clock: 0.0,
            blend: [Blended::default(); N_CONTROL],
            base_abduction: 0.0,
            base_closure: 0.0,
            score_f0: None,
            lim_env: 0.0,
            lim_hold: 0,
            lim_hold_n: crate::math::js_round(0.025 * fs_out) as i64,
            lim_release: exp(-1.0 / (0.2 * fs_out)),
            max_penetration: 0.1,
            bend: 1.0,
            live_target: body,
            live_coef: 1.0 - exp(-(64.0 / fs_out) / PHARYNX_GLIDE),
            bend_sm: 1.0,
            score_glide: SCORE_GLIDE,
            bend_glide: None,
        };
        let x = v.artic.x;
        v.airway.apply(&x, 0.0);
        v.airway.net.snap_to_targets();
        // a level match: at their higher f0 smaller bodies radiate more for the same flow, since the
        // output is the flow's derivative (a ramp from the adult female's scale up to the adult
        // male's, so blended bodies have no step)
        let sc = v.airway.body.scale;
        v.output_gain *= if sc >= 1.0 {
            1.0
        } else if sc <= 0.9 {
            0.875
        } else {
            0.875 + 0.125 * (sc - 0.9) / 0.1
        };
        v.apply_source();
        v
    }

    /// The defaults the browser uses: male body, oversampled by [`oversample_for`].
    pub fn with_defaults(fs_out: f64) -> Self {
        Self::new(fs_out, BODY_MALE, oversample_for(fs_out))
    }

    pub fn set_articulation(&mut self, values: &ArticPatch, tip_free: Option<bool>) {
        if let Some(t) = tip_free {
            self.artic.tip_free = t;
        }
        self.artic.set_target(values);
    }

    pub fn set_source(&mut self, values: &SourcePatch) {
        values.apply(&mut self.source);
        self.apply_source();
    }

    /// Add gestures (times on the voice clock).
    pub fn schedule(&mut self, gestures: &[Gesture]) {
        self.score.add_all(gestures);
    }

    /// End the open-ended gestures with this tag now (a sung note's key was released).
    pub fn release(&mut self, tag: f64) {
        self.score.release(tag, self.clock);
    }

    /// Cancel scheduled gestures (speech stops; the voice returns to the performer's posture).
    pub fn cancel_score(&mut self) {
        self.score.clear();
    }

    /// breath/voice on (1) or off (0); intermediate values scale the pressure
    pub fn set_gate(&mut self, level: f64) {
        self.gate_target = clamp(level, 0.0, 1.5);
    }

    fn apply_source(&mut self) {
        let s = self.source;
        let g = &mut self.glottis.params;
        let k2 = self.airway.body.scale * self.airway.body.scale;
        // the pulse's peak area is the vibrating fold's length by how far its edge swings
        let body = self.airway.body;
        // the way of singing as the body has reached it so far (`style_now`, moved in `control`)
        let st = self.style_now;
        // falsetto's thin edges swing less far; a whisper's folds don't swing at all
        g.amplitude = 0.17 * body.fold_length * body.scale * (if s.voiced { 1.0 } else { 0.0 }) * (1.0 - 0.3 * st.falsetto) * ((1.0 - st.whisper).sqrt());
        // A source change in the middle of a scored note keeps what the score has put on the
        // abduction, the vibrato and the effort (the control step sets them again): dropping them
        // until that step made a stream of changes (aftertouch) crackle.
        let scored = g.abduction - self.base_abduction;
        let voiced_ab = if s.voiced { 0.1 * s.breathiness * s.breathiness } else { 0.2 + 0.1 * s.breathiness };
        // a whisper opens toward the unvoiced posture; the adduction gate stops the vibration on the way
        let whisper_ab = 0.26 + 0.1 * s.breathiness;
        self.base_abduction = (voiced_ab + st.whisper * js_max(0.0, whisper_ab - voiced_ab)) * k2;
        g.abduction = self.base_abduction + scored;
        self.base_closure = 0.0;
        // Most voices, women's and trained singers' included, leave a small posterior gap between
        // the arytenoids through the closed phase (Södersten & Lindestad 1990). It leaks a little
        // air and damps the tract, which lifts H1 and the band below 500 Hz.
        // falsetto often leaves a gap along the folds' whole length (incomplete closure)
        // falsetto's thin folds leave the gap behind them open wider, as far as the voice is breathy
        // (a clean head voice closes; Henrich 2005)
        g.chink = (0.008 + 0.03 * s.breathiness * (1.0 + 1.5 * st.falsetto)) * k2;
        // falsetto's long open phase; belting's and screaming's long closed one
        let oq = 0.78 - 0.36 * s.tension + body.open_phase;
        let shift = 0.22 * st.falsetto - 0.22 * st.belt - 0.15 * st.scream;
        // kept in 0.3..0.95 only where a way of singing moves it (a plain voice is as it was)
        g.open_quotient = if shift == 0.0 { oq } else { clamp(oq + shift, 0.3, 0.95) };
        // Zhang 2016 (JASA 139, 1493, table II): closed quotient −0.0247 per degree of resting angle, in a 3D
        // model whose 0-4° open 0-10.1 mm². It's secondary there to the folds' thickness (hill-climb log, experiment 32)
        g.open_with_abduction = 0.98;
        // The folds close along their length and depth over a return phase, not all at once, so
        // a sung or spoken voice closes softly (0.22 at tension 0.55): an abrupt closure put
        // 3-8 dB too much energy above 2 kHz. Pressing harder than that brings the abrupt closure
        // back, up to 0.95 at full tension, so a pressed voice still has its edge. Brightness moves
        // the closure from there, and shortens or lengthens the closing phase: 0 closes as softly as
        // the model allows, 1 about as abruptly as a pressed voice.
        let bright = s.brightness - DEFAULT_SOURCE.brightness;
        let by_tension = 0.4 * s.tension + 1.375 * js_max(0.0, s.tension - 0.6);
        let sharp = clamp(by_tension + 0.8 * bright, 0.0, 1.0);
        // belting and screaming close abruptly; falsetto closes softly whatever else is asked
        let sharp = sharp + (1.0 - sharp) * clamp(0.55 * st.belt + 0.7 * st.scream, 0.0, 1.0);
        g.closure_sharpness = sharp * (1.0 - 0.85 * st.falsetto);
        let skew = 0.56 + 0.16 * s.tension + 0.2 * bright + 0.08 * st.belt + 0.1 * st.scream;
        g.skew = skew + (0.52 - skew) * st.falsetto;
        g.fry = s.fry;
        // Jitter of a healthy, trained voice at the default roughness (0.1): about 0.45 %, well
        // under the clinical threshold (MDVP: 1.04 %).
        g.jitter = 0.0021 + 0.0245 * s.roughness;
        g.shimmer = 0.02 + 0.22 * s.roughness;
        g.diplophonia = if s.roughness > 0.5 { (s.roughness - 0.5) * 1.4 } else { 0.0 };
        // the false folds take part from a tenth of a scream on (their swing's reach), pumped from a
        // tenth to half (their drive), so they swing from about a third (`VentricularFolds`)
        self.vf_drive = smoothstep(VF_DEPTH.0, VF_DEPTH.1, st.scream);
        g.chaos = if s.chaos.is_finite() { clamp(s.chaos, 0.0, 1.0) } else { 0.0 };
        // In a growl the true folds swing by themselves (`TwoMassFolds`): driven by the air between
        // them, and so loaded by everything above, the epilarynx narrowed and the folds at its rim
        // slapping shut (Moisik, Esling & Crevier-Buchman 2010: aryepiglottic vibration drives
        // an alternating vocal-fold pattern). They take over from the drawn pulse over the first
        // third of the dial.
        self.tm_w = smoothstep(0.0, 0.3, st.growl);
        self.vf_pump = VF_PUMP * smoothstep(0.1, 0.5, st.scream);
        // a growl: the aryepiglottic folds, the same kind of valve at the rim of the laryngeal
        // inlet, take part and swing at half the rate the same way (Sakakibara et al. 2004)
        self.ae_drive = smoothstep(VF_DEPTH.0, VF_DEPTH.1, st.growl);
        self.ae_pump = VF_PUMP * smoothstep(0.1, 0.5, st.growl);
        self.ae_rim = 1.0 - AE_NARROW * smoothstep(0.0, 0.5, st.growl);
        // No noise, chaos or jitter is added for a way of singing: the breath's noise comes from
        // the flow through the open glottis and the narrowed false folds (the airway's turbulence
        // model), the rasp from the false folds and the true ones pulling against each other.
        // a whisper's folds don't vibrate, whatever the adduction gate reads (a child's smaller
        // whisper gap is under its threshold)
        g.hush = st.whisper;
        g.vibrato_rate = s.vibrato_rate;
        g.drift = s.drift;
        // while a score runs, the control step sets these: the score's vibrato, and the effort from
        // the breath the gate lets through
        if self.score.size() == 0 {
            g.vibrato_depth = s.vibrato_depth * st.vibrato_kept();
            // a way of singing's breath (still active or dying away) is the control step's alone:
            // it sets the effort from the capped, gated, smoothed pressure
            if self.drive_now == 1.0 && st.drive() == 1.0 {
                g.effort = effort_at(s.pressure);
            }
        }
    }

    /// Render `out.len()` output samples.
    /// The pitch has glided to the performer's (`source.f0 × bend`), within 5 cents: a long glide
    /// (the plugin's goes to 600 ms) is still on its way long after the target was set.
    /// Glide the pharynx to this factor of the template (`HumanBody::pharynx`: a throat turned
    /// while the voice sounds), over about [`PHARYNX_GLIDE`] on the control clock, so it doesn't
    /// click and doesn't depend on the host's blocks. The voice keeps its network: a pharynx
    /// shorter than its nodes allow is stretched (`HumanAirway::commit`), so it stays stable, and
    /// [`HumanVoice::pharynx_nodes`] tells whether a voice built for it would differ.
    pub fn set_pharynx(&mut self, pharynx: f64) {
        self.live_target.pharynx = pharynx;
    }

    /// The pharynx factor the voice is gliding to.
    pub fn pharynx_target(&self) -> f64 {
        self.live_target.pharynx
    }

    /// Whether the pharynx has reached its target.
    pub fn pharynx_settled(&self) -> bool {
        self.airway.body.pharynx == self.live_target.pharynx
    }

    /// Glide to a body's voice traits (`BodyMix::body`: its size and pharynx, its folds' length
    /// and open phase, its velum's leak) without a new network, as [`HumanVoice::set_pharynx`]
    /// does the pharynx. Its tongue and lips are the built voice's. What the network was built
    /// with (the trachea, the nasal tube, the output level's match to the body's size) follows
    /// only in a rebuilt voice: [`HumanVoice::built_for`]. Allocates nothing.
    pub fn set_body_live(&mut self, body: HumanBody) {
        self.live_target = body;
    }

    /// The body the voice is gliding to.
    pub fn body_target(&self) -> HumanBody {
        self.live_target
    }

    /// Whether every live trait has reached its target.
    pub fn body_settled(&self) -> bool {
        let (a, b) = (self.airway.body, self.live_target);
        a.pharynx == b.pharynx && a.scale == b.scale && a.fold_length == b.fold_length && a.open_phase == b.open_phase && a.velum_leak == b.velum_leak
    }

    /// Whether a voice built for this body would differ from this one beyond what the live traits
    /// move: other pharynx sections, or another size (the trachea, the nasal tube and the ports
    /// were built for this one's).
    pub fn built_for(&self, body: HumanBody) -> bool {
        self.pharynx_nodes(body) == self.airway.n_ph && body.scale == self.airway.built.scale
    }

    /// The pharynx's node count a voice built for this body would have at this voice's rate.
    pub fn pharynx_nodes(&self, body: HumanBody) -> usize {
        HumanAirway::pharynx_nodes(self.fs, body)
    }

    pub fn pitch_settled(&self) -> bool {
        let target = self.source.f0 * self.bend;
        let now = self.f0 * self.bend_sm;
        !(target > 0.0 && now > 0.0) || crate::math::ln(now / target).abs() < 5.0 / 1200.0 * core::f64::consts::LN_2
    }

    /// Let `n` output samples pass without simulating them (the engine asleep): the control step's
    /// phase and the clock move on exactly as `render` would move them (a display following the
    /// clock keeps scrolling), so a voice woken mid-way takes its next control step when it would
    /// have running on.
    pub fn skip(&mut self, n: usize) {
        let every = self.ctrl_every as i64;
        let dt = self.ctrl_every as f64 / self.fs;
        let mut left = (n * self.m) as i64;
        let mut c = self.ctrl_counter;
        while left > 0 {
            if c <= 0 {
                self.clock += dt;
                c = every;
            }
            let take = left.min(c);
            c -= take;
            left -= take;
        }
        self.ctrl_counter = c;
    }

    pub fn render(&mut self, out: &mut [f32]) {
        let m = self.m;
        let lungs = self.airway.lungs;
        let (lung_port, lung_excess, lung_coef) = (self.airway.lung_port, self.airway.lung_port_excess, self.airway.lung_port_coef);
        let sub_node = self.airway.trachea.last_node();
        let supra = self.airway.pharynx.first_node();
        let gp = self.airway.glottis_port;
        let vf_node = self.airway.vf_node;
        let ae_node = self.airway.ae_node;
        let n_ph = self.airway.n_ph;
        let n_or = self.airway.n_or;
        let ph_first = self.airway.pharynx.first_node();
        let or_first = self.airway.oral.first_node();
        for o in out.iter_mut() {
            for _ in 0..m {
                if self.ctrl_counter <= 0 {
                    self.control();
                }
                self.ctrl_counter -= 1;
                let net = &mut self.airway.net;
                self.p_lung_now += self.p_lung_step;
                // the port's resistance is for sound: below its corner the lungs give back what it
                // takes beyond the lower airways' own, a passive R_dc + R·s/(s + ωc)
                self.lung_flow += lung_coef * (net.u[lung_port] - self.lung_flow);
                net.set_fixed_pressure(lungs, self.p_lung_now + lung_excess * self.lung_flow);
                let mut a = self.glottis.next(net.p[sub_node] - net.p[supra]);
                if self.tm_w > 0.0 && self.tm_on > 0.0 {
                    // The folds take over as far as the voice is voiced (`tm_on`: the voicing gate
                    // and the voiced/whisper switches); their rest is the posture's opening, and
                    // the gap behind them leaks beside them. Between the drawn pulse and the
                    // folds (a dial under a third) the two openings are mixed: a sound's morph,
                    // not a mechanism.
                    let gp_ = &self.glottis.params;
                    self.tm_params.rest = gp_.abduction;
                    let at = self.tm.next(net.p[sub_node], net.p[supra], &self.tm_params) + gp_.chink;
                    let w = self.tm_w * self.tm_on;
                    a = a * (1.0 - w) + at * w;
                }
                net.set_port_area(gp, a);
                let rate = if self.tm_w > 0.5 && self.tm.period > 0.0 { 1.0 / self.tm.period } else { self.glottis.f0_now };
                if self.vf_drive > 0.0 || !self.vf.at_rest() {
                    let f = self.vf.next(0.5 * rate, self.vf_pump, self.vf_drive, net.p[vf_node - 1], self.glottis.params.amplitude > 0.0 && self.glottis.voicing > 0.05);
                    net.set_area_factor(0, f);
                }
                let ae_on = self.ae_drive > 0.0 || !self.ae.at_rest();
                if ae_on || self.ae_rim_now != self.ae_rim {
                    let f = if ae_on { self.ae.next(AE_RATIO * rate, self.ae_pump, self.ae_drive, net.p[ae_node - 1], self.glottis.params.amplitude > 0.0 && self.glottis.voicing > 0.05) } else { 1.0 };
                    // the sphincter's narrowing glides (5 ms), with or without the folds swinging
                    self.ae_rim_now += self.ae_rim_coef * (self.ae_rim - self.ae_rim_now);
                    if (self.ae_rim_now - self.ae_rim).abs() < 1e-9 {
                        self.ae_rim_now = self.ae_rim;
                    }
                    net.set_area_factor(1, self.ae_rim_now * f);
                }
                let y = net.step();
                if self.dec.push(y) {
                    // output sample
                    let mut v = self.dec.value * self.output_gain;
                    // DC blocker
                    let hp = v - self.dc_x + self.dc_coef * self.dc_y;
                    self.dc_x = v;
                    self.dc_y = hp;
                    v = hp;
                    // output limiter: a peak envelope held for longer than a glottal period, so a loud
                    // sung vowel is turned down by a steady gain instead of being squared off; only a
                    // rising level touches the soft clip
                    let av = v.abs();
                    if av >= self.lim_env {
                        self.lim_env = av;
                        self.lim_hold = self.lim_hold_n;
                    } else if self.lim_hold > 0 {
                        self.lim_hold -= 1;
                    } else {
                        self.lim_env *= self.lim_release;
                    }
                    if self.lim_env > 0.75 {
                        v *= 0.75 / self.lim_env;
                    }
                    let al = v.abs();
                    if al > 0.85 {
                        v = js_sign(v) * (0.85 + 0.15 * tanh((al - 0.85) / 0.15));
                    }
                    *o = v as f32;
                    self.out_acc += v * v;
                    self.out_count += 1;
                    // glottal scope at output rate
                    self.scope_area[self.scope_pos] = a as f32;
                    self.scope_flow[self.scope_pos] = net.u[gp] as f32;
                    let ph = self.glottis.cycle_phase();
                    if ph < self.last_phase {
                        self.cycle_starts[self.cycle_idx & 7] = self.scope_pos;
                        self.cycle_idx += 1;
                    }
                    self.last_phase = ph;
                    self.scope_pos = (self.scope_pos + 1) % SCOPE_LEN;
                }
                // decimated RMS accumulation for the pressure visualisation
                self.sub = self.sub.wrapping_add(1);
                if self.sub & 3 == 0 {
                    let p = &self.airway.net.p;
                    for k in 0..n_ph {
                        let v = p[ph_first + k];
                        self.rms_acc[k] += v * v;
                    }
                    for k in 0..n_or {
                        let v = p[or_first + k];
                        self.rms_acc[n_ph + k] += v * v;
                    }
                    self.rms_count += 1;
                }
            }
        }
    }

    /// One control step of the live traits' glide (`set_body_live`).
    fn glide_body(&mut self) {
        let (now, to, c) = (self.airway.body, self.live_target, self.live_coef);
        // the last bit (a thousandth of the pharynx factor, under 0.1 mm; a ten-thousandth of the
        // others) in one step, so the glide ends
        let glide = |a: f64, b: f64, last: f64| {
            let n = a + (b - a) * c;
            if (b - n).abs() < last { b } else { n }
        };
        let next = HumanBody {
            pharynx: glide(now.pharynx, to.pharynx, 1e-3),
            scale: glide(now.scale, to.scale, 1e-4),
            fold_length: glide(now.fold_length, to.fold_length, 1e-4),
            open_phase: glide(now.open_phase, to.open_phase, 1e-4),
            velum_leak: glide(now.velum_leak, to.velum_leak, 1e-4),
            ..now
        };
        self.airway.set_live(next);
        if (next.scale, next.fold_length, next.open_phase) != (now.scale, now.fold_length, now.open_phase) {
            // the folds' pulse: its peak opening and the time it stays open (`apply_source`)
            self.tm_params.length = 1.4 * next.fold_length * next.scale;
            self.apply_source();
        }
    }

    /// Control-rate update: articulator dynamics, geometry → areas, breath, pitch.
    fn control(&mut self) {
        let dt = self.ctrl_every as f64 / self.fs;
        let t = self.clock;
        let mut breath_act = 0.0;
        let mut breath_val = 0.0;
        let mut f0_target = self.source.f0;
        if self.score.size() > 0 {
            self.score.blend_all(t, &mut self.blend);
            let b = &self.blend;
            // performer's base posture keeps a small say on keys the score controls
            self.artic.step(dt, Some(&b[..]), 0.05);
            let gp = &mut self.glottis.params;
            let k2 = self.airway.body.scale * self.airway.body.scale;
            let ab = b[ControlKey::ABDUCTION.index()];
            let ab_act = if ab.weight > 0.0 { js_min(1.0, ab.weight / 2.0) } else { 0.0 };
            gp.abduction = self.base_abduction + ab.value * ab_act * k2;
            let cl = b[ControlKey::CLOSURE.index()];
            gp.closure = js_max(self.base_closure, if cl.weight > 0.0 { cl.value * js_min(1.0, cl.weight / 2.0) } else { 0.0 });
            let br = b[ControlKey::BREATH.index()];
            if br.weight > 0.0 {
                breath_act = js_min(1.0, br.weight);
                breath_val = br.value;
            }
            let vb = b[ControlKey::VIBRATO.index()];
            gp.vibrato_depth = self.style_now.vibrato_kept() * if vb.weight > 0.0 { (self.source.vibrato_depth * 0.05 + vb.value * vb.weight) / (0.05 + vb.weight) } else { self.source.vibrato_depth };
            let pf = b[ControlKey::F0.index()];
            if pf.weight > 0.0 {
                f0_target = (self.source.f0 * 0.02 + pf.value * pf.weight) / (0.02 + pf.weight);
                self.score_f0 = Some(f0_target);
            } else {
                self.score_f0 = None;
            }
            if js_trunc_i32(self.clock * 10.0) != js_trunc_i32((self.clock - dt) * 10.0) {
                self.score.prune(t - 0.2);
            }
        } else {
            self.artic.step(dt, None, 1.0);
            self.glottis.params.abduction = self.base_abduction;
            self.glottis.params.closure = self.base_closure;
            self.score_f0 = None;
        }
        self.clock += dt;
        self.update_carry_gate(dt);
        // the noise sources read the narrowing the tube has reached
        self.airway.ae_rim = self.ae_rim_now;
        self.tune_folds(dt);
        // contact constraint on the frame computed anyway; re-apply only if a correction was made
        if !self.body_settled() {
            self.glide_body();
        }
        let x = self.styled(self.artic.x);
        self.airway.apply(&x, dt);
        if self.enforce_contacts() {
            let x = self.styled(self.artic.x);
            self.airway.reapply(&x);
        }
        self.airway.net.begin_block(self.ctrl_every);
        self.ctrl_counter = self.ctrl_every as i64;
        // breath: fast attack, slower release; a speaking score breathes on its own
        // a negative breath gesture (ingressive: inward K snares, gasps) overrides the performer's breath
        let score_breath = breath_val * breath_act;
        let gate_goal = if score_breath < 0.0 { score_breath } else { js_max(self.gate_target, score_breath) };
        // a score shapes its own breath ramps (beatbox hits end their breath abruptly, phrases end
        // into silence), including the moments just after its breath gesture has ended; the slow
        // release is for the performer's note-offs
        self.score_breath_hold = if breath_act > 0.0 { 0.15 } else { js_max(0.0, self.score_breath_hold - dt) };
        let tau = if gate_goal > self.gate {
            0.025
        } else if self.score_breath_hold > 0.0 {
            0.02
        } else {
            0.07
        };
        self.gate += (gate_goal - self.gate) * (1.0 - exp(-dt / tau));
        // a breath let go decays toward zero for ever, and a denormal lung pressure makes denormals
        // of the whole airway (see `AirwayNetwork::flush_tiny`): nothing is nothing
        crate::airway::network::tiny(&mut self.gate);
        self.glottis.flush_tiny();
        crate::airway::network::tiny(&mut self.dc_x);
        crate::airway::network::tiny(&mut self.dc_y);
        crate::airway::network::tiny(&mut self.lim_env);
        crate::airway::network::tiny(&mut self.lung_flow);
        crate::airway::network::tiny(&mut self.carry_gate);
        // the way of singing, followed over some 100 ms, and everything it sets on the folds with
        // it. Faster (25-70 ms), a jump from falsetto to chest or out of a scream overshot: the
        // folds' pulse shape changing within a few cycles brightened the voice for 20-40 ms beyond
        // either end (tests/voice_styles.rs, `a_dial_that_jumps_doesnt_click`).
        // Two lags of 50 ms in a row, so the move starts and ends gently, as the articulators'
        // second-order tracking does: with one lag the larynx set off at full speed on a jump and
        // the air it pushed made a crack in the first 10-20 ms.
        let goal = Style::of(&self.source);
        if goal != self.style_now || goal != self.style_mid {
            let c = 1.0 - exp(-dt / 0.05);
            let (mid, now) = (&mut self.style_mid, &mut self.style_now);
            let pairs = [(&mut mid.whisper, &mut now.whisper, goal.whisper), (&mut mid.falsetto, &mut now.falsetto, goal.falsetto), (&mut mid.belt, &mut now.belt, goal.belt), (&mut mid.scream, &mut now.scream, goal.scream), (&mut mid.growl, &mut now.growl, goal.growl)];
            for (m, x, g) in pairs {
                *m += c * (g - *m);
                *x += c * (*m - *x);
                if (*m - g).abs() < 1e-6 && (*x - g).abs() < 1e-6 {
                    *m = g;
                    *x = g;
                }
            }
            self.apply_source();
        }
        // the breath the way of singing asks, up to 45 cmH₂O (a full scream: 20-43, Zangger Borch et al. 2004)
        // The breath builds up and lets go more slowly than the folds and larynx follow the dial
        // (another 80 ms): doubled within 80 ms, a belt's onset sharpened its pulses faster than
        // the voice settled, one sample past the steady voice's largest step.
        let goal_drive = self.style_now.drive();
        if goal_drive != self.drive_now {
            self.drive_now += (1.0 - exp(-dt / 0.08)) * (goal_drive - self.drive_now);
            if (self.drive_now - goal_drive).abs() < 1e-9 {
                self.drive_now = goal_drive;
            }
        }
        // a way of singing's harder breath is capped at 45 cmH₂O of lung pressure (or the plain
        // breath, if that is already more), after the gate, which can itself exceed 1; a plain
        // voice is computed as it always was
        let (drive, gate) = if self.drive_now == 1.0 {
            (self.source.pressure, self.gate)
        } else {
            let plain = self.source.pressure * self.gate;
            (js_min(plain * self.drive_now, js_max(plain, SCREAM_PRESS.1)), 1.0)
        };
        self.p_lung = drive * CM_H2O * gate;
        if self.p_lung == 0.0 {
            crate::airway::network::tiny(&mut self.p_lung_now);
        }
        self.p_lung_step = (self.p_lung - self.p_lung_now) / self.ctrl_every as f64;
        // vocal effort follows the pressure actually applied: a harder breath (a louder sung note)
        // gives wider, sharper-closing pulses, as in real phonation, not just more flow
        self.glottis.params.effort = effort_at(drive * gate);
        // pitch glide: scored note pitch uses score_glide (floored at 30 ms) while unscored pitch
        // follows source.glide; pitch bend uses bend_glide if set, else 30 ms when scored and
        // source.glide otherwise
        let g = if self.score_f0.is_some() { js_max(SCORE_GLIDE, self.score_glide) } else { js_max(0.002, self.source.glide) };
        self.f0 *= pow(f0_target / self.f0, 1.0 - exp(-dt / g));
        let gb = match self.bend_glide {
            Some(b) => js_max(0.002, b),
            None if self.score_f0.is_some() => SCORE_GLIDE,
            None => js_max(0.002, self.source.glide),
        };
        if self.bend != 1.0 || self.bend_sm != 1.0 {
            self.bend_sm *= pow(self.bend / self.bend_sm, 1.0 - exp(-dt / gb));
        }
        self.glottis.params.f0 = self.f0 * self.bend_sm;
        // smoothed mean flow per tract node (for particle speeds)
        let a = 1.0 - exp(-dt / 0.03);
        let n_ph = self.airway.n_ph;
        for k in 0..n_ph + self.airway.n_or {
            let br = if k < n_ph { self.airway.branch_of(self.airway.pharynx, k as isize) } else { self.airway.branch_of(self.airway.oral, (k - n_ph) as isize) };
            self.flow_sm[k] += a * (self.airway.net.u[br] - self.flow_sm[k]);
            crate::airway::network::tiny(&mut self.flow_sm[k]);
        }
    }

    /// The posture with what the way of singing adds to the larynx (see `Style`).
    fn styled(&self, mut x: HumanArtic) -> HumanArtic {
        let st = self.style_now;
        if !st.is_neutral() {
            x.larynx = clamp(x.larynx + st.larynx(), -1.5, 1.5);
            x.epilarynx = clamp(x.epilarynx + st.epilarynx(), 0.0, 1.0);
            x.ventricular = clamp(x.ventricular + st.ventricular(), 0.0, 1.0);
            if st.growl > 0.0 {
                // A growl sits low and wide: the jaw drops past the vowel (only where the tongue
                // isn't at the roof, as in a belt) and the lips spread a little
                let lips = st.growl * smoothstep(0.0, 0.12, x.lip_ap) * (1.0 - clamp(x.labiodental, 0.0, 1.0));
                self.airway.tract.open_jaw_carrying_tongue(&mut x, GROWL_JAW * lips * self.carry_gate, 1.0);
                x.lip_ap += 0.4 * lips;
            }
            if st.belt > 0.0 {
                // A belter opens the mouth wider the higher the note, so the first resonance
                // climbs toward the second harmonic (R1 ≈ 2f0; Bourne & Garnier 2012): the jaw
                // drops and carries the tongue down, the lips part and round less, the larynx
                // rises. A man's R1 at full opening: /a/ +45 Hz, /ɛ/ +85, /e/ +115, /i/ +165 (toward
                // /e/, as belters modify it), /ɔ/ +100, /o/ +165, /u/ +205; the tongue's part is
                // most of it on the closed vowels (/i/: +15 without it). From a man's C4 to A4 (in pitch
                // scaled by the body); the lips stay put on a lip closure, the jaw and tongue on a
                // tongue closure or narrowing (`carry_gate`).
                let open = st.belt * smoothstep(240.0, 440.0, self.glottis.f0_now * self.airway.body.scale);
                if open > 0.0 {
                    let lips = open * smoothstep(0.0, 0.12, x.lip_ap) * (1.0 - clamp(x.labiodental, 0.0, 1.0));
                    x.larynx = clamp(x.larynx + 0.6 * open, -1.5, 1.5);
                    // the jaw opens with the tongue or not at all: on a stop or a fricative it stays,
                    // so the tongue keeps its closure and the teeth their place behind a sibilant
                    self.airway.tract.open_jaw_carrying_tongue(&mut x, BELT_JAW * lips * self.carry_gate, 1.0);
                    x.lip_ap += 1.0 * lips;
                    x.lip_width = js_min(1.0, x.lip_width + 0.5 * lips);
                    x.lip_prot = js_max(0.0, x.lip_prot - 0.3 * lips);
                }
            }
        }
        x
    }

    /// How far a belt's jaw may open past the vowel and carry the tongue (0..1), from the tongue's
    /// distance to the roof in the pose as planned, measured on that pose's own geometry (read
    /// off the carried tongue instead, a closing /k/ could hold itself open, and the gate could
    /// swing between two balances): fully from 0.145 cm (every vowel keeps 0.15 or more), not at
    /// all under 0.10 (stops; a /s/'s groove, which at 0.06 was still a third carried).
    fn update_carry_gate(&mut self, dt: f64) {
        let st = self.style_now;
        let open = st.belt * smoothstep(240.0, 440.0, self.glottis.f0_now * self.airway.body.scale);
        // a growl's dropped jaw is gated the same way
        if open <= 0.0 && st.growl <= 0.0 {
            self.carry_gate = 0.0;
            return;
        }
        let k = self.airway.tract.scale();
        let gap = self.airway.roof_gap(&self.artic.x);
        let goal = smoothstep(0.10 * k, 0.145 * k, gap);
        // 15 ms: as fast as a tongue closing for a consonant
        self.carry_gate += (1.0 - exp(-dt / 0.015)) * (goal - self.carry_gate);
    }

    /// The self-oscillating folds' tension, set as a singer sets it: from the note at first, then
    /// corrected by ear toward it (80 ms), since how fast they swing also depends on the breath
    /// and the load above. Out of a growl they rest, and start afresh on the next.
    fn tune_folds(&mut self, dt: f64) {
        let target = self.glottis.f0_now;
        // voiced as the drawn pulse is: its gate (breath, adduction, closure), and neither switched
        // voiceless nor whispered
        let g = &self.glottis.params;
        let on = if self.source.voiced { self.glottis.voicing * (1.0 - clamp(g.hush, 0.0, 1.0)) } else { 0.0 };
        self.tm_on += (1.0 - exp(-dt / 0.01)) * (on - self.tm_on);
        if self.tm_on < 1e-4 {
            self.tm_on = 0.0;
        }
        self.tm.flush_tiny();
        if self.tm_w <= 0.0 || self.tm_on == 0.0 || !(target > 0.0) {
            // parked: at rest, ready to start afresh
            if self.tm.cycles > 0 || self.tm.area != 0.0 {
                self.tm.reset();
            }
            self.tm_seen = 0;
            self.tm_avg = 0.0;
            self.tm_params.q = clamp(target / TM_RATE, 0.2, 8.0);
            return;
        }
        // within an octave of the tension the note asks: an irregular growl has no clear pitch to
        // correct by, and chasing its stray long cycles wound the folds up to their limit
        let q0 = target / TM_RATE;
        // the rate heard: cycles counted over their time (the mean period, followed over ~80 ms);
        // with periods this irregular, correcting on each one's own rate would settle a
        // semitone flat
        if self.tm.period > 0.0 && self.tm.cycles != self.tm_seen {
            self.tm_seen = self.tm.cycles;
            self.tm_avg = if self.tm_avg > 0.0 { self.tm_avg + 0.15 * (self.tm.period - self.tm_avg) } else { self.tm.period };
        } else if self.tm.period == 0.0 {
            self.tm_avg = 0.0;
        }
        if self.tm_avg > 0.0 {
            let heard = 1.0 / self.tm_avg;
            let q = self.tm_params.q * pow(target / heard, 1.0 - exp(-dt / 0.08));
            self.tm_params.q = if q.is_finite() { clamp(q, 0.5 * q0, 2.0 * q0) } else { q0 };
        } else {
            // nothing measured lately: back toward the note's own tension
            let q = self.tm_params.q * pow(q0 / self.tm_params.q, 1.0 - exp(-dt / 0.08));
            self.tm_params.q = if q.is_finite() { clamp(q, 0.5 * q0, 2.0 * q0) } else { q0 };
        }
    }

    /// How far the jaw carries the tongue in a belt just now (0..1; see `update_carry_gate`).
    pub fn belt_carry(&self) -> f64 {
        self.carry_gate
    }

    /// Contact constraint: articulators cannot travel into the palate. Beyond `max_penetration` of
    /// tissue compression, the tongue tip/body is projected back along the contact normal and its
    /// inward velocity removed (inelastic). Keeps held closures still (no air pumping), makes
    /// releases start at the surface, and keeps the drawn anatomy physical.
    fn enforce_contacts(&mut self) -> bool {
        let tract = &self.airway.tract;
        let k = tract.scale();
        let lim = -self.max_penetration * k;
        let mut changed = false;
        let mut fix = |artic: &mut ArticulatorBank, d: f64, n: Vec2, kx: ArticKey, ky: ArticKey| {
            if !(d < lim) {
                return;
            }
            changed = true;
            let depth = lim - d; // > 0, body cm
            // body → template displacement (oral x is compressed by 0.86 in the template map)
            let sx = (if artic.x.get(kx) > 0.5 { 1.0 / 0.86 } else { 1.0 }) / k;
            let sy = 1.0 / k;
            *artic.x.get_mut(kx) += n.x * depth * sx;
            *artic.x.get_mut(ky) += n.y * depth * sy;
            let (ix, iy) = (kx.index(), ky.index());
            let vn = artic.v[ix] * n.x / sx + artic.v[iy] * n.y / sy; // normal velocity (body units)
            if vn < 0.0 {
                artic.v[ix] -= vn * n.x * sx;
                artic.v[iy] -= vn * n.y * sy;
            }
        };
        let (ct, ctn, cb, cbn) = (tract.contact_tip, tract.contact_tip_n, tract.contact_body, tract.contact_body_n);
        fix(&mut self.artic, ct, ctn, ArticKey::TtX, ArticKey::TtY);
        fix(&mut self.artic, cb, cbn, ArticKey::TbX, ArticKey::TbY);
        changed
    }

    /// How many of the voice's decaying states are denormal numbers (for tests: none should be;
    /// see `AirwayNetwork::flush_tiny`).
    pub fn denormal_states(&self) -> usize {
        use crate::airway::network::is_denormal;
        let own = [self.gate, self.dc_x, self.dc_y, self.lim_env, self.p_lung_now, self.lung_flow, self.carry_gate];
        let artic = ArticKey::ALL.iter().filter(|k| is_denormal(self.artic.x.get(**k))).count() + self.artic.v.iter().filter(|v| is_denormal(**v)).count();
        self.airway.net.denormal_states() + self.glottis.denormal_states() + self.vf.denormal_states() + self.ae.denormal_states() + self.tm.denormal_states() + own.iter().filter(|x| is_denormal(**x)).count() + self.flow_sm.iter().filter(|x| is_denormal(**x)).count() + artic
    }

    /// Fill a telemetry snapshot and reset the accumulators.
    pub fn telemetry(&mut self, out: &mut VoiceTelemetry) {
        let n_t = self.airway.n_ph + self.airway.n_or;
        out.artic.clear();
        // the posture as sung: with the larynx the way of singing raises (see `Style`)
        let x = self.styled(self.artic.x);
        out.artic.extend(ArticKey::ALL.iter().map(|k| x.get(*k) as f32));
        debug_assert_eq!(out.artic.len(), N_ARTIC);
        let c = js_max(1.0, self.rms_count as f64);
        out.pressure_rms.clear();
        out.pressure_rms.extend((0..n_t).map(|k| sqrt(self.rms_acc[k] / c) as f32));
        self.rms_acc.fill(0.0);
        self.rms_count = 0;
        // phase-locked glottal scope: two most recent complete cycles
        let mut start = (self.scope_pos + SCOPE_LEN - 1024) % SCOPE_LEN;
        let mut len = 1024usize;
        if self.cycle_idx >= 3 && self.glottis.voicing > 0.2 {
            let c2 = self.cycle_starts[(self.cycle_idx - 3) & 7];
            let c0 = self.cycle_starts[(self.cycle_idx - 1) & 7];
            let span = (c0 + SCOPE_LEN - c2) % SCOPE_LEN;
            if span > 8 && span < SCOPE_LEN / 2 {
                start = c2;
                len = span;
            }
        }
        out.glottal_area.clear();
        out.glottal_flow.clear();
        for i in 0..SCOPE_POINTS {
            let idx = (start + (i * len) / SCOPE_POINTS) % SCOPE_LEN;
            out.glottal_area.push(self.scope_area[idx]);
            out.glottal_flow.push(self.scope_flow[idx]);
        }
        let mut noise_level = 0.0;
        let mut noise_node = -1i32;
        for s in self.airway.net.noise_sources() {
            if s.level > noise_level {
                noise_level = s.level;
                noise_node = s.src as i32;
            }
        }
        let out_rms = sqrt(self.out_acc / js_max(1.0, self.out_count as f64));
        self.out_acc = 0.0;
        self.out_count = 0;
        out.ph_areas.clear();
        out.ph_areas.extend(self.airway.ph_areas.iter().map(|x| *x as f32));
        out.or_areas.clear();
        out.or_areas.extend(self.airway.or_areas.iter().map(|x| *x as f32));
        out.ph_len = self.airway.ph_len;
        out.or_len = self.airway.or_len;
        out.flow.clear();
        out.flow.extend(self.flow_sm.iter().map(|x| *x as f32));
        out.velum_port = self.airway.frame.as_ref().map_or(0.0, |f| f.velum_port);
        out.f0 = self.glottis.f0_now;
        out.voicing = self.glottis.voicing;
        out.p_lung = self.p_lung_now / CM_H2O; // the pressure applied, not the ramp's target
        out.out_rms = out_rms;
        out.noise_level = noise_level;
        out.noise_node = noise_node;
        out.gate = self.gate;
        out.clock = self.clock;
        out.active.clear();
        // room for every label it can hold, so the first labelled gesture does not allocate
        out.active.reserve(4);
        for g in self.score.active_at(self.clock) {
            if out.active.len() == 4 {
                break;
            }
            if let Some(l) = g.label
                && !l.is_empty()
                && l.as_str() != "breath"
                && l.as_str() != "pitch"
            {
                out.active.push(l);
            }
        }
        let _ = n_t;
    }
}
