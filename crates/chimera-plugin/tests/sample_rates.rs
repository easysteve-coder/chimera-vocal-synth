//! The plugin at every sample rate a host may run it at: a held note has the same pitch, the same
//! formants and about the same level at 44.1, 48, 88.2, 96, 176.4 and 192 kHz, from a fresh instance
//! and after the host re-initialises the same instance at another rate (an AU's device-rate change).
//! Above 100 kHz the voice runs at half the host's rate (`rate::HostRate`): its output doesn't
//! depend on the host's block size either.
use chimera::analysis::lpc::{FormantOpts, estimate_formants};
use chimera::analysis::pitch::{YinOpts, yin_pitch};
use chimera_plugin::core::{Core, Event, Mode, Settings, Shared, Transport, VoiceParams};
use chimera_plugin::rate::HostRate;
use chimera_plugin::{ChimeraParams, rebuild};

const RATES: [f64; 6] = [44100.0, 48000.0, 88200.0, 96000.0, 176400.0, 192000.0];
/// the rate the analysis runs at, whatever the voice ran at
const ANALYSIS_FS: f64 = 16000.0;

fn params() -> VoiceParams {
    VoiceParams { vibrato: 0.0, ..VoiceParams::default() }
}

/// What the plugin's `process` does with one host block: the voice at its rate, the events at
/// their host samples.
fn block(rate: &mut HostRate, c: &mut Core, shared: &Shared, out: &mut [f32], events: &[(usize, Event)]) {
    let n = out.len();
    c.begin_block(&params(), rate.transport(Transport::default(), n), shared);
    let mut events = events.iter().map(|&(t, e)| (t, Some(e)));
    let k = rate.render(c, out, || events.next()).len();
    c.end_block(k, shared);
}

/// An instance initialised at `fs`, as `Chimera::initialize` makes one.
fn init(params: &ChimeraParams, shared: &Shared, fs: f64, max_block: usize) -> (HostRate, Core) {
    let rate = HostRate::new(fs, max_block);
    let core = rebuild(params, shared, params.voice(), rate.voice_rate()).expect("a core");
    (rate, core)
}

/// A held C3 in Play mode: `seconds` of output, in blocks of 512, the note pressed at the start.
fn held(rate: &mut HostRate, c: &mut Core, shared: &Shared, fs: f64, seconds: f64) -> Vec<f32> {
    let n = (seconds * fs) as usize;
    let mut out = vec![0.0f32; n];
    let mut first = true;
    for chunk in out.chunks_mut(512) {
        let on = [(0, Event::NoteOn { midi: 48, velocity: 100.0, channel: 0 })];
        block(rate, c, shared, chunk, if first { &on } else { &[] });
        first = false;
    }
    assert!(out.iter().all(|x| x.is_finite()), "{fs} Hz: NaN");
    out
}

/// `x` at `fs` resampled to [`ANALYSIS_FS`] through a windowed-sinc low-pass at 7 kHz.
fn resample(x: &[f32], fs: f64) -> Vec<f64> {
    let ratio = fs / ANALYSIS_FS;
    let cutoff = 7000.0 / fs;
    let half = (16.0 * ratio).ceil() as isize;
    let n = (x.len() as f64 / ratio) as usize;
    (0..n)
        .map(|m| {
            let t = m as f64 * ratio;
            let c = t.round() as isize;
            let mut s = 0.0;
            for k in (c - half)..=(c + half) {
                if k < 0 || k as usize >= x.len() {
                    continue;
                }
                let d = k as f64 - t;
                let sinc = if d == 0.0 { 2.0 * cutoff } else { (2.0 * std::f64::consts::PI * cutoff * d).sin() / (std::f64::consts::PI * d) };
                let w = 0.5 + 0.5 * (std::f64::consts::PI * d / (half as f64 + 1.0)).cos();
                s += x[k as usize] as f64 * sinc * w;
            }
            s
        })
        .collect()
}

#[derive(Debug, Clone, Copy)]
struct Measure {
    f0: f64,
    f1: f64,
    f2: f64,
    rms: f64,
}

/// F0, F1, F2 (medians over 40 ms frames) and RMS of the second half of `out`.
fn measure(out: &[f32], fs: f64) -> Measure {
    let tail = &out[out.len() / 2..];
    let rms = (tail.iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>() / tail.len() as f64).sqrt();
    let y = resample(tail, fs);
    let frame = (0.04 * ANALYSIS_FS) as usize;
    let (mut f0s, mut f1s, mut f2s) = (Vec::new(), Vec::new(), Vec::new());
    for start in (0..y.len().saturating_sub(frame)).step_by(frame / 2) {
        let w = &y[start..start + frame];
        let p = yin_pitch(w, ANALYSIS_FS, YinOpts { min_f0: Some(60.0), max_f0: Some(500.0), ..Default::default() });
        if p.f0 > 0.0 {
            f0s.push(p.f0);
        }
        let f = estimate_formants(w, ANALYSIS_FS, FormantOpts { order: Some(14), ..Default::default() });
        let f = f.iter().filter(|f| f.freq > 200.0).collect::<Vec<_>>();
        if f.len() >= 2 {
            f1s.push(f[0].freq);
            f2s.push(f[1].freq);
        }
    }
    let median = |mut v: Vec<f64>| {
        assert!(!v.is_empty(), "{fs} Hz: nothing to measure");
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[v.len() / 2]
    };
    Measure { f0: median(f0s), f1: median(f1s), f2: median(f2s), rms }
}

fn play() -> (ChimeraParams, Shared) {
    let params = ChimeraParams::default();
    *params.settings.write().unwrap() = Settings { mode: Mode::Play, ..Default::default() };
    (params, Shared::default())
}

fn assert_same(label: &str, got: Measure, reference: Measure) {
    let cents = 1200.0 * (got.f0 / reference.f0).log2();
    let f1 = got.f1 / reference.f1;
    let f2 = got.f2 / reference.f2;
    let level = got.rms / reference.rms;
    println!("{label}: F0 {:.1} Hz ({cents:+.1} c), F1 {:.0} Hz (x{f1:.3}), F2 {:.0} Hz (x{f2:.3}), RMS {:.4} (x{level:.2})", got.f0, got.f1, got.f2, got.rms);
    assert!(cents.abs() < 10.0, "{label}: F0 {:.1} Hz, {cents:+.1} cents off {:.1} Hz", got.f0, reference.f0);
    assert!((0.97..1.03).contains(&f1), "{label}: F1 {:.0} Hz against {:.0} Hz", got.f1, reference.f1);
    assert!((0.97..1.03).contains(&f2), "{label}: F2 {:.0} Hz against {:.0} Hz", got.f2, reference.f2);
    assert!((0.9..1.1).contains(&level), "{label}: RMS {:.4} against {:.4}", got.rms, reference.rms);
}

#[test]
fn a_held_note_sounds_the_same_at_every_host_rate() {
    let reference = {
        let (params, shared) = play();
        let (mut rate, mut c) = init(&params, &shared, 48000.0, 512);
        measure(&held(&mut rate, &mut c, &shared, 48000.0, 1.5), 48000.0)
    };
    for fs in RATES {
        let (params, shared) = play();
        let (mut rate, mut c) = init(&params, &shared, fs, 512);
        assert_same(&format!("fresh at {fs} Hz"), measure(&held(&mut rate, &mut c, &shared, fs, 1.5), fs), reference);
    }
}

#[test]
fn a_reinitialised_instance_sounds_the_same_at_its_new_rate() {
    // one instance, as an AU host keeps it across a device-rate change: initialised at one rate,
    // played, then initialised again at the next, and played
    let (params, shared) = play();
    let (mut rate, mut c) = init(&params, &shared, 48000.0, 512);
    let reference = measure(&held(&mut rate, &mut c, &shared, 48000.0, 1.5), 48000.0);
    let mut order = RATES.to_vec();
    order.extend(RATES.iter().rev());
    for fs in order {
        let (mut rate, mut c) = init(&params, &shared, fs, 512);
        assert_eq!(shared.sample_rate(), rate.voice_rate());
        assert_same(&format!("re-initialised at {fs} Hz"), measure(&held(&mut rate, &mut c, &shared, fs, 1.5), fs), reference);
    }
}

#[test]
fn the_voice_runs_at_the_hosts_rate_up_to_100_khz_and_at_half_above() {
    for (fs, voice) in [(44100.0, 44100.0), (96000.0, 96000.0), (176400.0, 88200.0), (192000.0, 96000.0)] {
        let rate = HostRate::new(fs, 512);
        assert_eq!(rate.voice_rate(), voice);
        // the host is told the interpolator's delay too: 200 ms of Sing is 200 ms at any rate
        let latency = rate.latency((0.2 * voice) as u32) as f64 / fs;
        assert!((0.2..0.2003).contains(&latency), "{fs} Hz: latency {latency} s");
    }
}

/// Notes at odd host samples, in blocks of `size` at 192 kHz.
fn at_192k_in_blocks_of(size: usize) -> Vec<f32> {
    let fs = 192000.0;
    let (params, shared) = play();
    let (mut rate, mut c) = init(&params, &shared, fs, size);
    let events = [(1001usize, Event::NoteOn { midi: 50, velocity: 90.0, channel: 0 }), (40_001, Event::NoteOff { midi: 50 }), (40_003, Event::NoteOn { midi: 55, velocity: 90.0, channel: 0 }), (90_000, Event::NoteOff { midi: 55 })];
    let mut out = vec![0.0f32; 120_000];
    for (b, chunk) in out.chunks_mut(size).enumerate() {
        let start = b * size;
        let mine: Vec<(usize, Event)> = events.iter().filter(|(t, _)| (start..start + chunk.len()).contains(t)).map(|&(t, e)| (t - start, e)).collect();
        block(&mut rate, &mut c, &shared, chunk, &mine);
    }
    out
}

#[test]
fn above_100_khz_the_output_does_not_depend_on_the_hosts_block_size() {
    let reference = at_192k_in_blocks_of(512);
    let peak = reference.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(peak > 0.05, "the notes sound (peak {peak})");
    for size in [1usize, 77, 128, 4095] {
        let got = at_192k_in_blocks_of(size);
        let first = reference.iter().zip(&got).position(|(a, b)| a.to_bits() != b.to_bits());
        assert_eq!(first, None, "blocks of {size}: differs from blocks of 512 at sample {first:?}");
    }
}
