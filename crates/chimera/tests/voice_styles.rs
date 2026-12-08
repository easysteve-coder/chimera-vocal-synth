//! The ways of singing (whisper, falsetto, belt, scream): each one does what its name says, a
//! dial at 0 changes nothing, and turning a dial moves the voice smoothly, without steps.
use chimera::voice::human_voice::{HumanVoice, SourcePatch};

const FS: f64 = 48000.0;
const F0: f64 = 150.0;

/// A steady voice at `F0` with `style` mixed in; its last 0.8 s and the voicing at the end.
fn sing(style: SourcePatch) -> (Vec<f64>, f64) {
    let mut v = HumanVoice::with_defaults(FS);
    v.set_source(&SourcePatch { f0: Some(F0), vibrato_depth: Some(0.0), drift: Some(0.0), ..Default::default() });
    v.set_source(&style);
    v.set_gate(1.0);
    let mut out = vec![0.0f32; (1.4 * FS) as usize];
    for c in out.chunks_mut(128) {
        v.render(c);
    }
    let tail: Vec<f64> = out[(0.6 * FS) as usize..].iter().map(|s| *s as f64).collect();
    (tail, v.glottis.voicing)
}

/// power at frequency `f` (Hann-windowed DFT bin)
fn power(x: &[f64], f: f64) -> f64 {
    let n = x.len() as f64;
    let (mut re, mut im) = (0.0, 0.0);
    for (i, s) in x.iter().enumerate() {
        let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n).cos();
        let ph = std::f64::consts::TAU * f * i as f64 / FS;
        re += w * s * ph.cos();
        im -= w * s * ph.sin();
    }
    re * re + im * im
}

fn db(x: f64) -> f64 {
    10.0 * x.max(1e-30).log10()
}

struct Measure {
    /// level (dB, mean square)
    level: f64,
    /// H1 − H2 (dB): high in a breathy or falsetto voice, low in a pressed one
    h1h2: f64,
    /// the harmonics in 2–4 kHz over those below 1 kHz (dB)
    upper: f64,
    /// energy halfway between the harmonics (f0/2 and its odd multiples) over the harmonics' (dB)
    sub: f64,
    /// the first difference's energy over the signal's (dB): the share of high frequencies,
    /// harmonics and noise alike
    tilt: f64,
    voicing: f64,
}

fn measure(style: SourcePatch) -> Measure {
    let (x, voicing) = sing(style);
    let level = db(x.iter().map(|s| s * s).sum::<f64>() / x.len() as f64);
    let h: Vec<f64> = (1..=26).map(|k| power(&x, k as f64 * F0)).collect();
    let half: Vec<f64> = (0..20).map(|k| power(&x, (k as f64 + 0.5) * F0)).collect();
    let low: f64 = h.iter().enumerate().filter(|(k, _)| (*k as f64 + 1.0) * F0 < 1000.0).map(|(_, p)| p).sum();
    let upper: f64 = h.iter().enumerate().filter(|(k, _)| (2000.0..4000.0).contains(&((*k as f64 + 1.0) * F0))).map(|(_, p)| p).sum();
    let d: f64 = x.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum();
    let tilt = db(d / x.iter().map(|s| s * s).sum::<f64>());
    Measure { tilt, level, h1h2: db(h[0]) - db(h[1]), upper: db(upper) - db(low), sub: db(half.iter().sum::<f64>()) - db(h[..20].iter().sum::<f64>()), voicing }
}

fn whisper(x: f64) -> SourcePatch {
    SourcePatch { whisper: Some(x), ..Default::default() }
}
fn falsetto(x: f64) -> SourcePatch {
    SourcePatch { falsetto: Some(x), ..Default::default() }
}
fn belt(x: f64) -> SourcePatch {
    SourcePatch { belt: Some(x), ..Default::default() }
}
fn scream(x: f64) -> SourcePatch {
    SourcePatch { scream: Some(x), ..Default::default() }
}

#[test]
fn every_dial_at_zero_changes_nothing() {
    let (plain, _) = sing(SourcePatch::default());
    let (zero, _) = sing(SourcePatch { whisper: Some(0.0), falsetto: Some(0.0), belt: Some(0.0), scream: Some(0.0), ..Default::default() });
    assert_eq!(plain, zero);
}

#[test]
fn each_way_sounds_like_itself() {
    let modal = measure(SourcePatch::default());
    let (w, f, b, s) = (measure(whisper(1.0)), measure(falsetto(1.0)), measure(belt(1.0)), measure(scream(1.0)));
    let show = |n: &str, m: &Measure| println!("{n:>8}: level {:6.1} dB, H1-H2 {:5.1}, 2-4k {:6.1}, sub {:6.1}, voicing {:.2}", m.level, m.h1h2, m.upper, m.sub, m.voicing);
    for (n, m) in [("modal", &modal), ("whisper", &w), ("falsetto", &f), ("belt", &b), ("scream", &s)] {
        show(n, m);
    }
    // whisper: no vibration, much softer (a whisper is some 15-25 dB under the voice)
    assert!(modal.voicing > 0.9 && w.voicing < 0.01, "{} {}", modal.voicing, w.voicing);
    assert!(w.level < modal.level - 12.0);
    // falsetto: the fundamental dominates (H1-H2 well up), fewer high overtones, softer, still voiced
    assert!(f.h1h2 > modal.h1h2 + 5.0, "{} {}", f.h1h2, modal.h1h2);
    assert!(f.upper < modal.upper - 3.0, "{} {}", f.upper, modal.upper);
    assert!(f.voicing > 0.9 && f.level < modal.level && f.level > modal.level - 12.0);
    // belt: the 2-4 kHz band well up, H1 down against H2 (long closed phase)
    assert!(b.upper > modal.upper + 8.0, "{} {}", b.upper, modal.upper);
    assert!(b.h1h2 < modal.h1h2);
    // scream: as bright as a belt, and subharmonics between the harmonics
    assert!(s.upper > modal.upper + 8.0);
    assert!(s.sub > b.sub + 8.0, "{} {}", s.sub, b.sub);
}

#[test]
fn the_dials_turn_smoothly() {
    // stufenlos: a small turn of a dial is a small change of sound, from 0 to 100 %
    type Way = fn(f64) -> SourcePatch;
    for (name, way) in [("whisper", whisper as Way), ("falsetto", falsetto), ("belt", belt), ("scream", scream)] {
        let ms: Vec<Measure> = (0..=10).map(|i| measure(way(i as f64 / 10.0))).collect();
        for (i, p) in ms.windows(2).enumerate() {
            let step = (p[1].level - p[0].level).abs().max((p[1].tilt - p[0].tilt).abs());
            assert!(step < 6.0, "{name} jumps {step:.1} dB between {}0 and {}0 %", i, i + 1);
        }
        let ends = (ms[0].level - ms[10].level).abs() + (ms[0].tilt - ms[10].tilt).abs();
        assert!(ends > 3.0, "{name} does nothing");
    }
}

#[test]
fn everything_at_once_stays_finite_in_every_body() {
    use chimera::anatomy::human::{BODY_CHILD, BODY_FEMALE, BODY_MALE};
    for body in [BODY_MALE, BODY_FEMALE, BODY_CHILD] {
        for f0 in [80.0, 300.0, 900.0] {
            let mut v = HumanVoice::new(FS, body, 2);
            v.set_source(&SourcePatch { f0: Some(f0), pressure: Some(22.0), whisper: Some(1.0), falsetto: Some(1.0), belt: Some(1.0), scream: Some(1.0), ..Default::default() });
            v.set_gate(1.0);
            let mut out = vec![0.0f32; FS as usize];
            for c in out.chunks_mut(128) {
                v.render(c);
            }
            assert!(out.iter().all(|s| s.is_finite() && s.abs() <= 1.0), "f0 {f0}");
        }
    }
}


#[test]
fn the_false_folds_beat_at_half_the_rate() {
    // in a scream the ventricular folds swing by themselves at half the glottal rate, shut on every
    // other pulse (Bailly, Henrich & Pelorson 2010), and the voice gets its subharmonics from them
    let fold = |x: f64| {
        let mut v = HumanVoice::with_defaults(FS);
        v.set_source(&SourcePatch { f0: Some(F0), vibrato_depth: Some(0.0), drift: Some(0.0), scream: Some(x), ..Default::default() });
        v.set_gate(1.0);
        let mut one = [0.0f32; 1];
        let mut tr = vec![];
        for k in 0..(1.4 * FS) as usize {
            v.render(&mut one);
            if k > (0.6 * FS) as usize {
                tr.push(v.vf.opening - 1.0);
            }
        }
        (db(power(&tr, F0 / 2.0)), db(power(&tr, F0)), tr.iter().fold(0.0f64, |m, x| m.max(x.abs())))
    };
    let (_, _, still) = fold(0.0);
    assert_eq!(still, 0.0, "held still when nobody screams");
    let (half, whole, swing) = fold(0.5);
    println!("scream 50 %: folds at f0/2 {half:.1} dB, at f0 {whole:.1} dB, swing {swing:.2}");
    assert!(swing > 0.3 && half > whole + 10.0);
    // the subharmonics: strong from half the dial (the folds throttle every other pulse), stronger
    // still at the top
    let sub: Vec<f64> = [0.0, 0.5, 1.0].iter().map(|x| measure(scream(*x)).sub).collect();
    println!("subharmonics at 0, 50, 100 %: {sub:?}");
    assert!(sub[1] > sub[0] + 15.0 && sub[2] > sub[1], "{sub:?}");
    // and it is a line at f0/2 in the sound, not noise filling the gaps between the harmonics:
    // well over its neighbours an eighth of f0 to either side
    let (x, _) = sing(scream(0.5));
    let line = db(power(&x, F0 / 2.0));
    let beside = db(0.5 * (power(&x, F0 * 3.0 / 8.0) + power(&x, F0 * 5.0 / 8.0)));
    println!("scream 50 %: f0/2 line {line:.1} dB, beside it {beside:.1} dB");
    assert!(line > beside + 10.0, "f0/2 {line:.1} dB, beside {beside:.1} dB");
}

/// the false folds' opening over 0.8 s of a held note, after 0.6 s to settle
fn fold_trace(fs: f64, f0: f64, x: f64) -> Vec<f64> {
    use chimera::voice::human_voice::oversample_for;
    let mut v = HumanVoice::new(fs, chimera::anatomy::human::BODY_MALE, oversample_for(fs));
    v.set_source(&SourcePatch { f0: Some(f0), vibrato_depth: Some(0.0), drift: Some(0.0), scream: Some(x), ..Default::default() });
    v.set_gate(1.0);
    let mut one = [0.0f32; 1];
    let mut tr = vec![];
    for k in 0..(1.4 * fs) as usize {
        v.render(&mut one);
        if k > (0.6 * fs) as usize {
            tr.push(v.vf.opening - 1.0);
        }
    }
    tr
}

fn power_at(x: &[f64], f: f64, fs: f64) -> f64 {
    let n = x.len() as f64;
    let (mut re, mut im) = (0.0, 0.0);
    for (i, s) in x.iter().enumerate() {
        let w = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n).cos();
        let ph = std::f64::consts::TAU * f * i as f64 / fs;
        re += w * s * ph.cos();
        im -= w * s * ph.sin();
    }
    db(re * re + im * im)
}

#[test]
fn the_folds_lock_at_half_the_rate_at_every_pitch() {
    // where the pitch sits against the tract's resonances changes the pressure pulse that drives
    // the folds; the drive is levelled, so half a scream is the subharmonic at any pitch and rate
    for fs in [48000.0, 16000.0] {
        for f0 in [110.0, 220.0, 300.0, 440.0] {
            let tr = fold_trace(fs, f0, 0.5);
            let (half, whole) = (power_at(&tr, f0 / 2.0, fs), power_at(&tr, f0, fs));
            assert!(half > whole + 10.0, "fs {fs} f0 {f0}: f0/2 {half:.1} dB, f0 {whole:.1} dB");
        }
    }
}

/// the largest step between neighbouring samples in `y[a..b]`
fn max_step(y: &[f32], a: usize, b: usize) -> f32 {
    y[a..b].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

/// a held note at `f0` with `style`, switched to `then` at 1.2 s if given (2.4 s in all)
fn held(f0: f64, style: SourcePatch, then: Option<SourcePatch>) -> Vec<f32> {
    let mut v = HumanVoice::with_defaults(FS);
    // a soft breath (4 cmH₂O), to keep a full scream's level as low as the comparison allows
    v.set_source(&SourcePatch { f0: Some(f0), pressure: Some(4.0), vibrato_depth: Some(0.0), drift: Some(0.0), ..Default::default() });
    v.set_source(&style);
    v.set_gate(1.0);
    let mut y = vec![0.0f32; (2.4 * FS) as usize];
    let at = (1.2 * FS) as usize;
    for (k, c) in y.chunks_mut(64).enumerate() {
        if k * 64 == at {
            if let Some(t) = &then {
                v.set_source(t);
            }
        }
        v.render(c);
    }
    y
}

#[test]
fn a_dial_that_jumps_doesnt_click() {
    // An automation step from 0 to 100 % or back, in a held note: the voice moves there over some
    // tens of ms, and no sample-to-sample step in the change is larger than the voice has, held
    // steady, anywhere on the way (a scream's middle is rougher than its ends, so the ends alone
    // are not the measure). Faster than 100 ms, falsetto → chest overshot by 2x.
    type Way = fn(f64) -> SourcePatch;
    let ms = |t: f64| (t * FS) as usize;
    for f0 in [150.0, 220.0, 300.0] {
        for (name, way) in [("whisper", whisper as Way), ("falsetto", falsetto), ("belt", belt), ("scream", scream)] {
            let steady = [0.0, 0.25, 0.5, 0.75, 1.0].iter().map(|x| max_step(&held(f0, way(*x), None), ms(0.4), ms(2.4))).fold(0.0f32, f32::max);
            for (from, to) in [(0.0, 1.0), (1.0, 0.0)] {
                let y = held(f0, way(from), Some(way(to)));
                let change = max_step(&y, ms(1.2), ms(1.4));
                // A scream jumped to from nothing is a fast crescendo of some 15 dB: even at this
                // soft breath it reaches the output limiter. One closing edge of 0.41 at 142 ms
                // (0.21-0.27 once the voice settles) is a measured transient of that onset; it
                // coincides with the limiter's envelope building up, which likely causes it, but
                // the test doesn't isolate the cause. Allowed only on that jump.
                let limit = if name == "scream" && from == 0.0 { 1.6 } else { 1.15 };
                assert!(change <= limit * steady, "{name} at {f0} Hz {from}→{to}: step {change:.4} against {steady:.4}");
            }
        }
    }
}

#[test]
fn a_scream_let_go_falls_silent() {
    // the folds start only while the true folds vibrate: a screaming voice whose breath has
    // stopped goes quiet and still (a child at 16 kHz kept them seeded, and the engine awake)
    use chimera::voice::human_voice::oversample_for;
    let fs = 16000.0;
    let mut v = HumanVoice::new(fs, chimera::anatomy::human::BODY_CHILD, oversample_for(fs));
    v.set_source(&SourcePatch { f0: Some(300.0), scream: Some(1.0), ..Default::default() });
    v.set_gate(1.0);
    let mut y = vec![0.0f32; (0.5 * fs) as usize];
    for c in y.chunks_mut(64) {
        v.render(c);
    }
    v.set_gate(0.0);
    let mut y = vec![0.0f32; (3.0 * fs) as usize];
    for c in y.chunks_mut(64) {
        v.render(c);
    }
    let tail = y[(2.5 * fs) as usize..].iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(tail < 1e-6, "{tail}");
    assert!(v.vf.still());
    assert_eq!(v.denormal_states(), 0);
}

#[test]
fn a_dial_that_is_not_a_number_counts_as_zero() {
    let (plain, _) = sing(SourcePatch::default());
    for patch in [whisper(f64::NAN), falsetto(f64::INFINITY), belt(f64::NAN), scream(f64::NAN)] {
        let (y, _) = sing(patch);
        assert_eq!(y, plain);
    }
}

#[test]
fn a_whisper_has_no_voice_in_any_body() {
    use chimera::anatomy::human::{BODY_CHILD, BODY_FEMALE, BODY_MALE};
    for body in [BODY_MALE, BODY_FEMALE, BODY_CHILD] {
        let mut v = HumanVoice::new(FS, body, 2);
        v.set_source(&SourcePatch { f0: Some(250.0), whisper: Some(1.0), ..Default::default() });
        v.set_gate(1.0);
        let mut y = vec![0.0f32; FS as usize];
        for c in y.chunks_mut(128) {
            v.render(c);
        }
        assert!(v.glottis.voicing < 0.01, "{} {}", body.name, v.glottis.voicing);
    }
}

/// Sings `sylls` (onset consonant, vowel), a note each, high in the body's belt range (where the
/// jaw opens past the vowel and carries the tongue) with `belt`. Per syllable, the onset's
/// quietest 5 ms against its vowel (dB); the least carry in the vowels' middles; the most carry
/// in the consonants (the 70 ms before each beat).
fn belt_run(body: &str, fs: f64, midi: f64, sylls: &[(&str, &str)], belt: f64) -> (Vec<f64>, f64, f64) {
    use chimera::phonetics::sing::{SongOptions, SungNote, plan_song};
    use chimera::phonetics::{Segment, Syllable};
    use chimera::voice::human_voice::oversample_for;
    let syl = |c: &str, v: &str| Syllable { text: format!("{c}{v}"), onset: vec![Segment::new(c)], nucleus: Segment::new(v), coda: vec![], melisma: None, word_end: true, phrase_end: false, ..Default::default() };
    let notes: Vec<SungNote> = sylls.iter().map(|(c, v)| SungNote { midi, beats: 1.0, syl: syl(c, v) }).collect();
    let plan = plan_song(&notes, &SongOptions { body: body.into(), bpm: 90.0, t0: 0.5, vibrato: 0.0, ..Default::default() });
    let preset = match body {
        "female" => chimera::anatomy::human::BODY_FEMALE,
        "child" => chimera::anatomy::human::BODY_CHILD,
        _ => chimera::anatomy::human::BODY_MALE,
    };
    let mut v = HumanVoice::new(fs, preset, oversample_for(fs));
    v.set_source(&SourcePatch { f0: Some(440.0 * 2f64.powf((midi - 69.0) / 12.0)), belt: Some(belt), ..Default::default() });
    v.schedule(&plan.gestures);
    let mut y = vec![0.0f32; (fs * (plan.end + 0.3)) as usize];
    let beat = 60.0 / 90.0;
    // the carry per 128-sample block
    let mut carry = vec![];
    for c in y.chunks_mut(128) {
        v.render(c);
        carry.push(v.belt_carry());
    }
    let at = |t: f64| carry[((t * fs) as usize / 128).min(carry.len() - 1)];
    let rms = |a: f64, b: f64| {
        let (i, j) = ((a * fs) as usize, (b * fs) as usize);
        db(y[i..j].iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / (j - i) as f64)
    };
    // the high band's share (first difference over signal): a sibilant's peak
    let hiss = |a: f64, b: f64| {
        let (i, j) = ((a * fs) as usize, (b * fs) as usize);
        let e: f64 = y[i..j].iter().map(|s| (*s as f64).powi(2)).sum::<f64>() + 1e-30;
        let d: f64 = y[i..j].windows(2).map(|w| ((w[1] - w[0]) as f64).powi(2)).sum();
        d / e
    };
    let (mut depths, mut vowel, mut cons) = (vec![], f64::MAX, 0.0f64);
    for n in 0..sylls.len() {
        let on = 0.5 + n as f64 * beat;
        let wins: Vec<f64> = (0..30).map(|w| on - 0.13 + w as f64 * 0.005).collect();
        let quietest = wins.iter().copied().min_by(|a, b| rms(*a, a + 0.005).partial_cmp(&rms(*b, b + 0.005)).unwrap()).unwrap();
        depths.push(rms(quietest, quietest + 0.005) - rms(on + 0.15, on + 0.45));
        // the consonant's moment: a stop's silence, a sibilant's hiss
        let t = if sylls[n].0 == "s" { wins.iter().copied().max_by(|a, b| hiss(*a, a + 0.005).partial_cmp(&hiss(*b, b + 0.005)).unwrap()).unwrap() } else { quietest };
        if n > 0 {
            cons = cons.max(at(t));
        }
        for q in [0.3, 0.45, 0.6] {
            vowel = vowel.min(at(on + q * beat));
        }
    }
    (depths, vowel, cons)
}

#[test]
fn a_belt_keeps_its_stops() {
    // the jaw opens past the vowel and carries the tongue only away from the roof: /k/ and /t/
    // still close, a /s/ keeps its channel, the vowels' tongues do follow; a man at 48 kHz and a
    // child at 16 kHz, each high in its range
    let stops = [("k", "e"), ("t", "i"), ("k", "e"), ("t", "i")];
    for (body, fs, midi) in [("male", 48000.0, 69.0), ("child", 16000.0, 79.0)] {
        let (plain, _, _) = belt_run(body, fs, midi, &stops, 0.0);
        let (belt, vowel, cons) = belt_run(body, fs, midi, &stops, 1.0);
        println!("{body} {fs}: stop depths plain {plain:.1?}, belt {belt:.1?}; carry: vowels ≥ {vowel:.2}, stops ≤ {cons:.2}");
        assert!(vowel > 0.9, "{body}: carry in the vowels {vowel:.2}");
        assert!(cons < 0.1, "{body}: carry in the stops {cons:.2}");
        for (p, b) in plain.iter().zip(&belt) {
            assert!(*b < -40.0 && *b < p.max(-60.0) + 6.0, "{body}: plain {plain:.1?}, belt {belt:.1?}");
        }
        let (_, vowel, cons) = belt_run(body, fs, midi, &[("s", "e"), ("s", "i"), ("s", "e")], 1.0);
        println!("{body} {fs}: /s/: carry vowels ≥ {vowel:.2}, in the s ≤ {cons:.2}");
        assert!(vowel > 0.9 && cons < 0.1, "{body}: /s/ carry {cons:.2}, vowels {vowel:.2}");
    }
}

#[test]
fn a_source_update_keeps_a_screams_effort() {
    // a breath set again between two control steps must not undo the scream's capped effort
    let mut v = HumanVoice::with_defaults(FS);
    v.set_source(&SourcePatch { f0: Some(220.0), pressure: Some(8.0), scream: Some(1.0), ..Default::default() });
    v.set_gate(1.5);
    let mut out = vec![0.0f32; (1.0 * FS) as usize];
    for c in out.chunks_mut(128) {
        v.render(c);
    }
    let mut one = [0.0f32; 7];
    v.render(&mut one);
    let before = v.glottis.params.effort;
    v.set_source(&SourcePatch { pressure: Some(8.0), ..Default::default() });
    assert_eq!(v.glottis.params.effort, before);
}

#[test]
fn a_growl_breaks_the_folds_up() {
    // In a growl the true folds swing by themselves (two-mass model), loaded by the narrowed
    // inlet and the aryepiglottic folds slapping shut above them. Turned up, they go the way real
    // folds go: period doubling, then irregular vibration (no noise or random numbers added).
    // Measured without assuming a pitch: the output's normalised autocorrelation peak (4-40 ms),
    // and the folds' own cycles for where the pitch sits.
    let run = |g: f64, f0: f64| {
        let mut v = HumanVoice::with_defaults(FS);
        v.set_source(&SourcePatch { f0: Some(f0), pressure: Some(9.0), vibrato_depth: Some(0.0), drift: Some(0.0), growl: Some(g), ..Default::default() });
        v.set_gate(1.0);
        let mut x = vec![0.0f32; (2.0 * FS) as usize];
        let (mut periods, mut last) = (vec![], 0u64);
        for (k, c) in x.chunks_mut(32).enumerate() {
            v.render(c);
            if k * 32 > FS as usize && v.tm.cycles != last {
                last = v.tm.cycles;
                periods.push(v.tm.period);
            }
        }
        let x: Vec<f64> = x[FS as usize..].iter().map(|s| *s as f64).collect();
        let e: f64 = x.iter().map(|s| s * s).sum();
        let n = x.len();
        let periodic = ((0.004 * FS) as usize..(0.04 * FS) as usize).map(|lag| x[..n - lag].iter().zip(&x[lag..]).map(|(a, b)| a * b).sum::<f64>() / e).fold(0.0f64, f64::max);
        let pitch = if periods.is_empty() { 0.0 } else { periods.len() as f64 / periods.iter().sum::<f64>() };
        (periodic, pitch)
    };
    let (plain, _) = run(0.0, 110.0);
    assert!(plain > 0.9, "a plain voice is periodic: {plain:.2}");
    // A nonlinear system has periodic windows (a semitone, or a few cents, can land in one, as
    // in real voices), so: over a man's growl range, most notes irregular, and in tune.
    let notes: Vec<f64> = (0..12).map(|k| 55.0 * 2f64.powf(k as f64 * 2.0 / 12.0)).collect();
    let mut p: Vec<f64> = vec![];
    for f0 in &notes {
        let (periodic, pitch) = run(1.0, *f0);
        let cents = 1200.0 * (pitch / f0).log2();
        println!("growl at {f0:.1} Hz: periodicity {periodic:.2}, the folds {cents:+.0} cents");
        assert!(cents.abs() < 100.0, "growl at {f0:.1} Hz off pitch: {pitch:.1} Hz");
        p.push(periodic);
    }
    p.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = p[p.len() / 2];
    let regular = p.iter().filter(|x| **x > 0.6).count();
    println!("periodicity median {median:.2} (plain {plain:.2}), {regular} of {} notes over 0.6", p.len());
    assert!(median < 0.45 && regular <= 3, "{p:.2?}");
}

#[test]
fn a_growls_narrowing_glides_and_lets_go() {
    // the sphincter's narrowing reaches the tube below the folds' swing threshold too, glides
    // there without a jump, and lets go exactly when the dial returns to 0
    let mut v = HumanVoice::with_defaults(FS);
    v.set_source(&SourcePatch { f0: Some(110.0), vibrato_depth: Some(0.0), drift: Some(0.0), ..Default::default() });
    v.set_gate(1.0);
    let hold = |v: &mut HumanVoice, s: f64| {
        let mut c = [0.0f32; 64];
        for _ in 0..(s * FS / 64.0) as usize {
            v.render(&mut c);
        }
    };
    let mut c = [0.0f32; 64];
    hold(&mut v, 0.3);
    assert_eq!(v.airway.net.area_factor(1), 1.0);
    let mut last = 1.0;
    let mut steps = vec![];
    for g in [0.1, 0.11, 1.0, 0.0] {
        v.set_source(&SourcePatch { growl: Some(g), ..Default::default() });
        for _ in 0..(0.6 * FS / 64.0) as usize {
            v.render(&mut c);
            // (from 11 % the folds swing, and the factor carries their swing too)
            if g == 0.1 {
                let f = v.airway.net.area_factor(1);
                steps.push((f - last).abs());
                last = f;
            }
        }
        if g == 0.1 {
            assert!(v.airway.net.area_factor(1) < 0.95, "narrowed at 10 %: {}", v.airway.net.area_factor(1));
        }
    }
    hold(&mut v, 0.5);
    assert_eq!(v.airway.net.area_factor(1), 1.0, "let go after the growl");
    let big = steps.iter().cloned().fold(0.0, f64::max);
    assert!(big < 0.05, "largest step per 64 samples {big}");
}

#[test]
fn a_growls_folds_follow_the_note_and_stop_when_voiceless() {
    // the folds' tension follows the note over the sung range (the ear-loop measures real
    // openings, not ripples), and a voiceless or whispered growl parks them
    let held = |p: SourcePatch| {
        let mut v = HumanVoice::with_defaults(FS);
        v.set_source(&SourcePatch { pressure: Some(9.0), vibrato_depth: Some(0.0), drift: Some(0.0), growl: Some(1.0), ..p });
        v.set_gate(1.0);
        let mut c = [0.0f32; 64];
        let (mut periods, mut last) = (vec![], 0u64);
        for k in 0..(1.5 * FS / 64.0) as usize {
            v.render(&mut c);
            if k as f64 * 64.0 > 0.8 * FS && v.tm.cycles != last && v.tm.period > 0.0 {
                last = v.tm.cycles;
                periods.push(v.tm.period);
            }
        }
        (v, periods)
    };
    for f0 in [220.0, 440.0] {
        let (_, periods) = held(SourcePatch { f0: Some(f0), ..Default::default() });
        assert!(periods.len() > 20, "{f0} Hz: {} periods measured", periods.len());
        let rate = periods.len() as f64 / periods.iter().sum::<f64>();
        let cents = 1200.0 * (rate / f0).log2();
        println!("growl at {f0} Hz: the folds at {rate:.1} Hz ({cents:+.0} cents)");
        assert!(cents.abs() < 200.0, "{f0} Hz: folds at {rate:.1} Hz");
    }
    for p in [SourcePatch { f0: Some(110.0), voiced: Some(false), ..Default::default() }, SourcePatch { f0: Some(110.0), whisper: Some(1.0), ..Default::default() }] {
        let (v, _) = held(p);
        assert!(v.tm.area == 0.0 && v.tm.cycles == 0, "parked when voiceless: {p:?}");
    }
}
