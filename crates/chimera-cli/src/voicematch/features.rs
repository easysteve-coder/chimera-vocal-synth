//! What `chimera match` measures in a voice. The same code reads the recording and CHIMERA's renders,
//! so the measures' own biases (LPC formants pulled toward harmonics at a high pitch, a window's
//! smearing, H1's correction) cancel in the comparison: the fit matches measures, not true values.
//!
//! Everything is level-independent (ratios of one recording's own levels), at one analysis rate
//! ([`AFS`]) whatever the file's, and the formants at the speaker's ceiling ([`Opts::ceiling`]).

use chimera::analysis::fft::{Fft, hann};
use chimera::analysis::lpc::{FormantOpts, estimate_formants};
use chimera::analysis::pitch::{YinOpts, yin_pitch};
use serde::Serialize;
use std::f64::consts::PI;

/// The analysis rate (Hz): every signal is resampled to it (a 16 kHz recording works as it is).
pub const AFS: f64 = 16000.0;
/// Frame hop and the pitch frame's length (s).
const HOP: f64 = 0.01;
const PITCH_WIN: f64 = 0.04;
/// The spectral frame (samples at `AFS`: 64 ms, four periods at 62 Hz) and its hop.
const SPEC_N: usize = 1024;
const SPEC_HOP: usize = 320;
/// The lowest and highest pitch searched (Hz).
const F0_MIN: f64 = 55.0;
const F0_MAX: f64 = 800.0;

/// How the formants are read: LPC of order 10 (five formants) on the signal resampled to twice the
/// ceiling, as Praat's Burg does. A ceiling is chosen once from the recording's pitch and kept for
/// every render, so both are read the same way.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Opts {
    pub ceiling: f64,
}

impl Opts {
    /// Praat's advice: 5000 Hz for a man, 5500 for a woman, more for a child (by the pitch).
    pub fn for_f0(f0: f64) -> Opts {
        Opts { ceiling: if f0 < 150.0 { 5000.0 } else if f0 < 235.0 { 5500.0 } else { 6500.0 } }
    }
}

/// One sustained vowel's measures. NaN where a measure doesn't apply (A1−P0 on a close vowel) or
/// nothing was found.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct VowelMeas {
    /// median pitch (Hz)
    pub f0: f64,
    /// F1–F4 (Hz), medians over the frames
    pub formants: [f64; 4],
    /// their bandwidths (Hz)
    pub bw: [f64; 4],
    /// H1*−H2* (dB): the first two harmonics, corrected for F1 and F2 (Iseli & Alwan 2004)
    pub h1h2: f64,
    /// alpha ratio (dB): energy 1–5 kHz against 50 Hz–1 kHz, the spectrum's tilt
    pub alpha: f64,
    /// cepstral peak prominence (dB, Hillenbrand et al. 1994): periodicity against breath noise
    pub cpp: f64,
    /// harmonics-to-noise ratio (dB) from the autocorrelation at one period
    pub hnr: f64,
    /// A1−P0 (dB, Chen 1997): the harmonic at F1 against the nasal pole's near 250 Hz; it falls
    /// as a vowel gets nasal. NaN when F1 is too low to tell them apart.
    pub a1p0: f64,
    /// jitter (local, %) and shimmer (local, dB), cycle to cycle
    pub jitter: f64,
    pub shimmer: f64,
    /// seconds measured
    pub secs: f64,
}

impl VowelMeas {
    pub const NONE: VowelMeas = VowelMeas { f0: f64::NAN, formants: [f64::NAN; 4], bw: [f64::NAN; 4], h1h2: f64::NAN, alpha: f64::NAN, cpp: f64::NAN, hnr: f64::NAN, a1p0: f64::NAN, jitter: f64::NAN, shimmer: f64::NAN, secs: 0.0 };
}

/// `x` (at `from` Hz) at `to` Hz: windowed sinc, low-passed below both Nyquists.
pub fn resample(x: &[f64], from: f64, to: f64) -> Vec<f64> {
    if from == to {
        return x.to_vec();
    }
    // the kernel's cutoff as a fraction of the input rate, and its half-width in input samples
    let rho = 0.92 * (to / from).min(1.0);
    let half = 16.0 / rho;
    let n_out = ((x.len() as f64) * to / from).floor() as usize;
    let step = from / to;
    let mut y = Vec::with_capacity(n_out);
    for n in 0..n_out {
        let t = n as f64 * step;
        let lo = ((t - half).ceil().max(0.0)) as usize;
        let hi = ((t + half).floor() as usize).min(x.len().saturating_sub(1));
        let mut s = 0.0;
        for (k, &xk) in x.iter().enumerate().take(hi + 1).skip(lo) {
            let d = t - k as f64;
            let z = d / half;
            let w = 0.5 * (1.0 + (PI * z).cos());
            let a = PI * rho * d;
            let sinc = if a.abs() < 1e-9 { 1.0 } else { a.sin() / a };
            s += xk * rho * sinc * w;
        }
        y.push(s);
    }
    y
}

/// A signal ready for the measures: at `AFS`, its rumble and DC below 50 Hz taken out (a one-pole
/// high-pass, the same for a recording and a render).
pub fn prepare(x: &[f64], fs: f64) -> Vec<f64> {
    let mut y = resample(x, fs, AFS);
    let a = 1.0 / (1.0 + 2.0 * PI * 50.0 / AFS);
    let (mut px, mut py) = (y.first().copied().unwrap_or(0.0), 0.0);
    for v in y.iter_mut() {
        let out = a * (py + *v - px);
        px = *v;
        py = out;
        *v = out;
    }
    y
}

pub fn median(v: &mut [f64]) -> f64 {
    let mut w: Vec<f64> = v.iter().copied().filter(|x| x.is_finite()).collect();
    if w.is_empty() {
        return f64::NAN;
    }
    w.sort_by(|a, b| a.total_cmp(b));
    let n = w.len();
    if n % 2 == 1 { w[n / 2] } else { 0.5 * (w[n / 2 - 1] + w[n / 2]) }
}

pub fn percentile(v: &[f64], p: f64) -> f64 {
    let mut w: Vec<f64> = v.iter().copied().filter(|x| x.is_finite()).collect();
    if w.is_empty() {
        return f64::NAN;
    }
    w.sort_by(|a, b| a.total_cmp(b));
    let i = (p * (w.len() - 1) as f64).round() as usize;
    w[i.min(w.len() - 1)]
}

fn mean(v: &[f64]) -> f64 {
    let w: Vec<f64> = v.iter().copied().filter(|x| x.is_finite()).collect();
    if w.is_empty() { f64::NAN } else { w.iter().sum::<f64>() / w.len() as f64 }
}

/// The frame track of a signal at `AFS`: pitch (0 = unvoiced) and level (dB) every 10 ms.
pub struct Track {
    pub f0: Vec<f64>,
    pub db: Vec<f64>,
}

pub fn track(x: &[f64]) -> Track {
    let hop = (HOP * AFS) as usize;
    let win = (PITCH_WIN * AFS) as usize;
    let (mut f0, mut db) = (Vec::new(), Vec::new());
    let mut i = 0;
    while i + win <= x.len() {
        let fr = &x[i..i + win];
        let e = fr.iter().map(|v| v * v).sum::<f64>() / win as f64;
        db.push(10.0 * (e + 1e-20).log10());
        let p = yin_pitch(fr, AFS, YinOpts { min_f0: Some(F0_MIN), max_f0: Some(F0_MAX), threshold: Some(0.2) });
        f0.push(if p.f0.is_finite() && p.f0 > 0.0 { p.f0 } else { 0.0 });
        i += hop;
    }
    Track { f0, db }
}

impl Track {
    /// Frames voiced and within 40 dB of the loud end (its 98th percentile).
    pub fn voiced(&self) -> Vec<bool> {
        let top = percentile(&self.db, 0.98);
        self.f0.iter().zip(&self.db).map(|(&f, &d)| f > 0.0 && d > top - 40.0).collect()
    }

    /// The voiced runs (frame ranges `[start, end)`), gaps of up to 30 ms bridged, at least
    /// `min_frames` long.
    pub fn runs(&self, min_frames: usize) -> Vec<(usize, usize)> {
        let v = self.voiced();
        let mut out = Vec::new();
        let mut i = 0;
        while i < v.len() {
            if !v[i] {
                i += 1;
                continue;
            }
            let start = i;
            let mut end = i + 1;
            let mut j = i + 1;
            while j < v.len() {
                if v[j] {
                    end = j + 1;
                } else if j - end >= 3 {
                    break;
                }
                j += 1;
            }
            if end - start >= min_frames {
                out.push((start, end));
            }
            i = end.max(i + 1);
        }
        out
    }

    pub fn t(&self, frame: usize) -> f64 {
        frame as f64 * HOP
    }
}

/// Sample index at `AFS` of a frame.
pub fn frame_sample(frame: usize) -> usize {
    (frame as f64 * HOP * AFS) as usize
}

/// F1–F4 and their bandwidths from LPC frames: a first pass takes each frame's lowest four, a
/// second gives each frame's candidates to the nearest of those medians (within 25 %), so a frame
/// that lost one formant doesn't shift the rest into its place.
pub fn formants(x: &[f64], o: &Opts) -> ([f64; 4], [f64; 4]) {
    let fs = 2.0 * o.ceiling;
    let y = resample(x, AFS, fs);
    let win = (0.025 * fs) as usize;
    let hop = (0.01 * fs) as usize;
    let opts = FormantOpts { order: Some(10), pre_emph: Some((-2.0 * PI * 50.0 / fs).exp()), max_bw: Some(700.0), min_freq: Some(150.0) };
    let mut frames = Vec::new();
    let mut i = 0;
    while i + win <= y.len() {
        frames.push(estimate_formants(&y[i..i + win], fs, opts));
        i += hop;
    }
    let mut refs = [f64::NAN; 4];
    for (k, r) in refs.iter_mut().enumerate() {
        let mut v: Vec<f64> = frames.iter().filter_map(|f| f.get(k).map(|x| x.freq)).collect();
        *r = median(&mut v);
    }
    let (mut fr, mut bw) = ([f64::NAN; 4], [f64::NAN; 4]);
    for k in 0..4 {
        if !refs[k].is_finite() {
            continue;
        }
        let (mut fv, mut bv) = (Vec::new(), Vec::new());
        for f in &frames {
            let best = f.iter().min_by(|a, b| (a.freq / refs[k]).ln().abs().total_cmp(&(b.freq / refs[k]).ln().abs()));
            if let Some(c) = best
                && (c.freq / refs[k]).ln().abs() < 0.25
            {
                fv.push(c.freq);
                bv.push(c.bw);
            }
        }
        fr[k] = median(&mut fv);
        bw[k] = median(&mut bv);
    }
    (fr, bw)
}

/// Iseli & Alwan (2004): how much a formant (Hz, bandwidth Hz) lifts a harmonic at `f` (dB, at `fs`).
fn formant_lift(f: f64, fi: f64, bi: f64, fs: f64) -> f64 {
    if !fi.is_finite() {
        return 0.0;
    }
    let bi = if bi.is_finite() { bi.clamp(40.0, 500.0) } else { 80.0 };
    let r = (-PI * bi / fs).exp();
    let c = |w: f64| 1.0 - 2.0 * r * (2.0 * PI * w / fs).cos() + r * r;
    10.0 * ((c(fi) * c(fi)) / (c(f + fi) * c(f - fi))).log10()
}

/// The largest dB in `spec` (bins of `fs / n`) within `lo..=hi` Hz.
fn peak_db(spec: &[f64], n: usize, lo: f64, hi: f64) -> f64 {
    let bin = AFS / n as f64;
    let (a, b) = ((lo / bin).ceil() as usize, ((hi / bin).floor() as usize).min(spec.len() - 1));
    (a..=b).map(|k| spec[k]).fold(f64::NAN, |m, v| if m.is_nan() || v > m { v } else { m })
}

/// One spectral frame's voice measures at pitch `f0`.
struct FrameQ {
    h1h2: f64,
    cpp: f64,
    hnr: f64,
    a1p0: f64,
}

struct Spectral {
    fft_pad: Fft,
    fft: Fft,
    win: Vec<f64>,
}

impl Spectral {
    fn new() -> Spectral {
        Spectral { fft_pad: Fft::new(4 * SPEC_N), fft: Fft::new(SPEC_N), win: hann(SPEC_N) }
    }

    /// The frame's dB spectrum (zero-padded ×4 for the harmonics' peaks) and its power spectrum.
    fn spectrum(&self, fr: &[f64]) -> (Vec<f64>, Vec<f64>) {
        let n = 4 * SPEC_N;
        let (mut re, mut im) = (vec![0.0; n], vec![0.0; n]);
        for i in 0..SPEC_N {
            re[i] = fr[i] * self.win[i];
        }
        self.fft_pad.transform(&mut re, &mut im);
        let pw: Vec<f64> = (0..=n / 2).map(|k| re[k] * re[k] + im[k] * im[k]).collect();
        (pw.iter().map(|p| 10.0 * (p + 1e-30).log10()).collect(), pw)
    }

    fn frame(&self, fr: &[f64], f0: f64, fm: &[f64; 4], bw: &[f64; 4]) -> (FrameQ, Vec<f64>) {
        let (db, pw) = self.spectrum(fr);
        let n = 4 * SPEC_N;
        let harm = |h: f64| peak_db(&db, n, h * f0 * 0.9, h * f0 * 1.1);
        let corr = |f: f64| formant_lift(f, fm[0], bw[0], AFS) + formant_lift(f, fm[1], bw[1], AFS);
        let h1h2 = (harm(1.0) - corr(f0)) - (harm(2.0) - corr(2.0 * f0));
        // A1: the harmonic nearest F1; P0: the one nearest 250 Hz, if well below it
        let a1p0 = if fm[0].is_finite() {
            let h_a1 = (fm[0] / f0).round().max(1.0);
            let h_p0 = (250.0 / f0).round().max(1.0);
            if h_a1 > h_p0 && fm[0] > 1.6 * h_p0 * f0 { harm(h_a1) - harm(h_p0) } else { f64::NAN }
        } else {
            f64::NAN
        };
        (FrameQ { h1h2, cpp: self.cpp(fr, f0), hnr: hnr(fr, f0), a1p0 }, pw)
    }

    /// Cepstral peak prominence: the cepstrum's peak near one period above the line regressed
    /// through it from 1 ms on.
    fn cpp(&self, fr: &[f64], f0: f64) -> f64 {
        let n = SPEC_N;
        let (mut re, mut im) = (vec![0.0; n], vec![0.0; n]);
        for i in 0..n {
            re[i] = fr[i] * self.win[i];
        }
        self.fft.transform(&mut re, &mut im);
        let mut l: Vec<f64> = (0..n).map(|k| 10.0 * (re[k] * re[k] + im[k] * im[k] + 1e-30).log10()).collect();
        let mut li = vec![0.0; n];
        self.fft.transform(&mut l, &mut li);
        let c: Vec<f64> = (0..n / 2).map(|q| 10.0 * ((l[q] * l[q] + li[q] * li[q]) / (n * n) as f64 + 1e-30).log10()).collect();
        let q0 = (AFS / 1000.0) as usize;
        let (lo, hi) = (((AFS / (f0 * 1.2)).floor() as usize).max(q0), ((AFS / (f0 * 0.83)).ceil() as usize).min(n / 2 - 1));
        if lo >= hi {
            return f64::NAN;
        }
        let qs: Vec<f64> = (q0..n / 2).map(|q| q as f64).collect();
        let ys = &c[q0..n / 2];
        let (mx, my) = (mean(&qs), mean(ys));
        let sxy: f64 = qs.iter().zip(ys).map(|(q, y)| (q - mx) * (y - my)).sum();
        let sxx: f64 = qs.iter().map(|q| (q - mx) * (q - mx)).sum();
        let slope = sxy / sxx;
        let (qp, cp) = (lo..=hi).map(|q| (q, c[q])).fold((lo, f64::NEG_INFINITY), |b, x| if x.1 > b.1 { x } else { b });
        cp - (my + slope * (qp as f64 - mx))
    }
}

/// Harmonics-to-noise ratio (dB) from the normalised autocorrelation's peak near one period.
fn hnr(fr: &[f64], f0: f64) -> f64 {
    let t0 = AFS / f0;
    let r_at = |lag: usize| -> f64 {
        if lag == 0 || lag >= fr.len() / 2 {
            return f64::NAN;
        }
        let (mut xy, mut xx, mut yy) = (0.0, 0.0, 0.0);
        for i in 0..fr.len() - lag {
            xy += fr[i] * fr[i + lag];
            xx += fr[i] * fr[i];
            yy += fr[i + lag] * fr[i + lag];
        }
        xy / (xx * yy).sqrt().max(1e-30)
    };
    let (lo, hi) = ((t0 * 0.95).floor() as usize, (t0 * 1.05).ceil() as usize);
    let rs: Vec<(usize, f64)> = (lo.max(2)..=hi).map(|l| (l, r_at(l))).filter(|x| x.1.is_finite()).collect();
    let Some(&(lb, rb)) = rs.iter().max_by(|a, b| a.1.total_cmp(&b.1)) else { return f64::NAN };
    // parabolic peak between the integer lags
    let (ra, rc) = (r_at(lb - 1), r_at(lb + 1));
    let den = ra - 2.0 * rb + rc;
    let r = if den.is_finite() && den < -1e-12 { rb - 0.125 * (ra - rc) * (ra - rc) / den } else { rb };
    let r = r.clamp(1e-4, 0.9999);
    10.0 * (r / (1.0 - r)).log10()
}

/// Cycle-to-cycle jitter (%) and shimmer (dB): each cycle's positive peak, found within ±20 % of
/// one period after the last, its place refined by a parabola.
fn jitter_shimmer(x: &[f64], f0: f64) -> (f64, f64) {
    let t0 = AFS / f0;
    if x.len() < (4.0 * t0) as usize || !t0.is_finite() {
        return (f64::NAN, f64::NAN);
    }
    let sign = if x.iter().cloned().fold(0.0, f64::max) >= -x.iter().cloned().fold(0.0, f64::min) { 1.0 } else { -1.0 };
    let argmax = |a: usize, b: usize| (a..b.min(x.len())).max_by(|&i, &j| (sign * x[i]).total_cmp(&(sign * x[j]))).unwrap_or(a);
    let refine = |i: usize| -> f64 {
        if i == 0 || i + 1 >= x.len() {
            return i as f64;
        }
        let (a, b, c) = (sign * x[i - 1], sign * x[i], sign * x[i + 1]);
        let den = a - 2.0 * b + c;
        if den < -1e-15 { i as f64 + 0.5 * (a - c) / den } else { i as f64 }
    };
    let mut marks = vec![argmax(0, t0.ceil() as usize)];
    let mut period = t0;
    loop {
        let last = *marks.last().unwrap();
        let (a, b) = (last + (0.8 * period) as usize, last + (1.2 * period).ceil() as usize);
        if b >= x.len() {
            break;
        }
        let m = argmax(a, b);
        let p = refine(m) - refine(last);
        if (p / t0 - 1.0).abs() < 0.3 {
            period = p;
        }
        marks.push(m);
    }
    if marks.len() < 5 {
        return (f64::NAN, f64::NAN);
    }
    let pos: Vec<f64> = marks.iter().map(|&m| refine(m)).collect();
    let per: Vec<f64> = pos.windows(2).map(|w| w[1] - w[0]).collect();
    let amp: Vec<f64> = marks.iter().map(|&m| (sign * x[m]).max(1e-9)).collect();
    let jit = per.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f64>() / (per.len() - 1) as f64 / mean(&per) * 100.0;
    let shim = amp.windows(2).map(|w| (20.0 * (w[1] / w[0]).log10()).abs()).sum::<f64>() / (amp.len() - 1) as f64;
    (jit, shim)
}

/// The measures of one steady vowel (`x` at `AFS`, its steady part only).
pub fn measure_vowel(x: &[f64], o: &Opts) -> VowelMeas {
    let tr = track(x);
    let mut f0s: Vec<f64> = tr.f0.iter().copied().filter(|&f| f > 0.0).collect();
    let f0 = median(&mut f0s);
    if !f0.is_finite() || x.len() < SPEC_N {
        return VowelMeas { secs: x.len() as f64 / AFS, ..VowelMeas::NONE };
    }
    let (fm, bw) = formants(x, o);
    let sp = Spectral::new();
    let (mut h1h2, mut cpp, mut hnrs, mut a1p0) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut power = vec![0.0; 2 * SPEC_N + 1];
    let mut i = 0;
    while i + SPEC_N <= x.len() {
        let fr = &x[i..i + SPEC_N];
        let p = yin_pitch(fr, AFS, YinOpts { min_f0: Some(F0_MIN), max_f0: Some(F0_MAX), threshold: Some(0.2) });
        // a frame's own pitch, unless YIN slipped an octave away from the vowel's
        let f = if p.f0 > 0.0 && (p.f0 / f0).ln().abs() < 0.2 { p.f0 } else { f0 };
        let (q, pw) = sp.frame(fr, f, &fm, &bw);
        h1h2.push(q.h1h2);
        cpp.push(q.cpp);
        hnrs.push(q.hnr);
        a1p0.push(q.a1p0);
        for (acc, v) in power.iter_mut().zip(&pw) {
            *acc += v;
        }
        i += SPEC_HOP;
    }
    let bin = AFS / (4 * SPEC_N) as f64;
    let band = |lo: f64, hi: f64| power[(lo / bin) as usize..=((hi / bin) as usize).min(power.len() - 1)].iter().sum::<f64>();
    let alpha = 10.0 * (band(1000.0, 5000.0) / band(50.0, 1000.0).max(1e-30)).log10();
    let (jitter, shimmer) = jitter_shimmer(x, f0);
    VowelMeas { f0, formants: fm, bw, h1h2: median(&mut h1h2), alpha, cpp: mean(&cpp), hnr: median(&mut hnrs), a1p0: median(&mut a1p0), jitter, shimmer, secs: x.len() as f64 / AFS }
}

/// Connected speech's measures: what the fit doesn't use but the report and the preset's pitch do.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct SpeechMeas {
    pub voiced_secs: f64,
    pub f0_median: f64,
    pub f0_p5: f64,
    pub f0_p95: f64,
    /// the 5th–95th percentile range (semitones)
    pub range_st: f64,
    pub h1h2: f64,
    pub cpp: f64,
    pub alpha: f64,
}

/// Speech measures over the voiced frames `voiced` (frame flags of `tr`) of `x`.
pub fn measure_speech(x: &[f64], tr: &Track, frames: &[usize]) -> Option<SpeechMeas> {
    if frames.len() < 50 {
        return None;
    }
    let f0s: Vec<f64> = frames.iter().map(|&k| tr.f0[k]).collect();
    let (p5, p95) = (percentile(&f0s, 0.05), percentile(&f0s, 0.95));
    let mut f = f0s.clone();
    let f0_median = median(&mut f);
    let sp = Spectral::new();
    let none = [f64::NAN; 4];
    let (mut h, mut c) = (Vec::new(), Vec::new());
    let mut power = vec![0.0; 2 * SPEC_N + 1];
    for &k in frames.iter().step_by(3) {
        let s = frame_sample(k);
        if s + SPEC_N > x.len() {
            continue;
        }
        let (q, pw) = sp.frame(&x[s..s + SPEC_N], tr.f0[k], &none, &none);
        h.push(q.h1h2);
        c.push(q.cpp);
        for (acc, v) in power.iter_mut().zip(&pw) {
            *acc += v;
        }
    }
    let bin = AFS / (4 * SPEC_N) as f64;
    let band = |lo: f64, hi: f64| power[(lo / bin) as usize..=((hi / bin) as usize).min(power.len() - 1)].iter().sum::<f64>();
    Some(SpeechMeas { voiced_secs: frames.len() as f64 * HOP, f0_median, f0_p5: p5, f0_p95: p95, range_st: 12.0 * (p95 / p5).log2(), h1h2: median(&mut h), cpp: mean(&c), alpha: 10.0 * (band(1000.0, 5000.0) / band(50.0, 1000.0).max(1e-30)).log10() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(fs: f64, f: f64, secs: f64) -> Vec<f64> {
        (0..(fs * secs) as usize).map(|i| (2.0 * PI * f * i as f64 / fs).sin()).collect()
    }

    #[test]
    fn resampling_keeps_a_tone_and_its_level() {
        let y = resample(&tone(44100.0, 440.0, 0.5), 44100.0, AFS);
        assert_eq!(y.len(), 8000);
        let mid = &y[2000..6000];
        let rms = (mid.iter().map(|v| v * v).sum::<f64>() / mid.len() as f64).sqrt();
        assert!((rms - 0.5f64.sqrt()).abs() < 0.01, "rms {rms}");
        let p = yin_pitch(&mid[..1024], AFS, YinOpts::default());
        assert!((p.f0 - 440.0).abs() < 1.0, "{}", p.f0);
    }

    #[test]
    fn resampling_removes_what_lies_above_the_new_nyquist() {
        let y = resample(&tone(48000.0, 9000.0, 0.3), 48000.0, AFS);
        let rms = (y[1000..4000].iter().map(|v| v * v).sum::<f64>() / 3000.0).sqrt();
        assert!(rms < 0.01, "a 9 kHz tone aliased at {rms}");
    }

    #[test]
    fn a_pulse_train_has_no_jitter_and_a_clean_one_a_high_hnr() {
        // a 120 Hz glottal-like pulse train: periodic, so jitter and shimmer near 0, HNR high
        let x: Vec<f64> = (0..16000).map(|i| { let ph = (i as f64 * 120.0 / AFS).fract(); (-ph * 8.0).exp() * (2.0 * PI * 700.0 * ph / 120.0).sin() }).collect();
        let m = measure_vowel(&x, &Opts::for_f0(120.0));
        assert!((m.f0 - 120.0).abs() < 1.0, "f0 {}", m.f0);
        assert!(m.jitter < 0.2, "jitter {}", m.jitter);
        assert!(m.shimmer < 0.1, "shimmer {}", m.shimmer);
        assert!(m.hnr > 20.0, "hnr {}", m.hnr);
        assert!(m.cpp > 10.0, "cpp {}", m.cpp);
    }
}
