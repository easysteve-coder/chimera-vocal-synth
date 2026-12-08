//! Sleeping when idle: an engine with nothing to sound stops simulating, and wakes as it would have
//! sounded.
use chimera::engine::Engine;

const FS: f64 = 48000.0;

fn render(e: &mut Engine, seconds: f64) -> Vec<f32> {
    let mut out = vec![0.0f32; (seconds * FS) as usize];
    for chunk in out.chunks_mut(128) {
        e.render(chunk);
    }
    out
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
}

#[test]
fn sleeps_only_when_asked_and_idle() {
    let mut off = Engine::new(FS);
    render(&mut off, 1.0);
    assert!(!off.asleep(), "off by default: offline renders run every sample");

    let mut e = Engine::new(FS);
    e.set_sleep(true);
    render(&mut e, 0.2);
    assert!(!e.asleep(), "not before half a second of quiet");
    render(&mut e, 1.0);
    assert!(e.asleep());
    let clock = e.clock();
    assert!(render(&mut e, 0.5).iter().all(|x| *x == 0.0));
    // the clock runs on (a display following it keeps scrolling), in control steps of 64 samples
    assert!((e.clock() - clock - 0.5).abs() < 64.0 / FS + 1e-9, "the clock runs on while asleep: {} -> {}", clock, e.clock());

    // breath held keeps it awake
    e.set_gate(1.0);
    render(&mut e, 2.0);
    assert!(!e.asleep());
}

#[test]
fn a_woken_voice_sounds_as_one_that_never_slept() {
    let mut awake = Engine::new(FS);
    let mut slept = Engine::new(FS);
    slept.set_sleep(true);
    render(&mut awake, 1.5);
    render(&mut slept, 1.5);
    assert!(slept.asleep());
    awake.set_gate(1.0);
    slept.set_gate(1.0);
    let a = render(&mut awake, 1.0);
    let b = render(&mut slept, 1.0);
    assert!(!slept.asleep());
    // the same onset and level, within a few percent, window by window
    for (wa, wb) in a.chunks(4800).zip(b.chunks(4800)) {
        let (ra, rb) = (rms(wa), rms(wb));
        assert!((ra - rb).abs() <= 0.05 * ra.max(rb) + 1e-6, "{ra} vs {rb}");
    }
    assert!(rms(&b) > 1e-3, "it sounds");
    // let go: it falls asleep again once quiet
    slept.set_gate(0.0);
    render(&mut slept, 3.0);
    assert!(slept.asleep());
}

/// Where the voice first rises above a whisper, from the start of `x`.
fn onset(x: &[f32]) -> usize {
    x.iter().position(|v| v.abs() > 1e-3).unwrap_or(usize::MAX)
}

#[test]
fn it_wakes_on_the_sample_of_the_event_not_the_next_sub_block() {
    // breath taken anywhere in a sub-block: a voice that runs on starts within its own control grid
    // (its onsets after the event spread over ~110 samples); a woken one starts inside that spread,
    // never a sub-block later (it was 127 samples late, waking only at the next sub-block)
    let onset_after = |sleep: bool, skew: usize| {
        let mut e = Engine::new(FS);
        e.set_sleep(sleep);
        render(&mut e, 1.5);
        assert_eq!(e.asleep(), sleep);
        let mut pre = vec![0.0f32; skew];
        e.render(&mut pre);
        e.set_gate(1.0);
        onset(&render(&mut e, 0.5))
    };
    let skews = [0usize, 1, 37, 64, 65, 100, 127];
    let awake: Vec<usize> = skews.iter().map(|&k| onset_after(false, k)).collect();
    let (lo, hi) = (*awake.iter().min().unwrap(), *awake.iter().max().unwrap());
    for &k in &skews {
        let slept = onset_after(true, k);
        assert!(slept + 16 >= lo && slept <= hi + 16, "skew {k}: woken onset {slept}, running on {lo}..{hi}");
    }
}

#[test]
fn a_target_set_while_asleep_is_reached_before_the_next_note() {
    use chimera::voice::human_voice::SourcePatch;
    let mut awake = Engine::new(FS);
    let mut slept = Engine::new(FS);
    slept.set_sleep(true);
    render(&mut awake, 1.5);
    render(&mut slept, 1.5);
    assert!(slept.asleep());
    // a new pitch in the pause: it wakes the engine, which stays up while the voice glides there
    for e in [&mut awake, &mut slept] {
        e.set_source(&SourcePatch::f0(330.0));
    }
    render(&mut awake, 0.05);
    render(&mut slept, 0.05);
    assert!(!slept.asleep(), "a changed target wakes it");
    render(&mut awake, 0.95);
    render(&mut slept, 0.95);
    // the note starts at the new pitch in both: the same waveform period, window by window
    for e in [&mut awake, &mut slept] {
        e.set_gate(1.0);
    }
    let (a, b) = (render(&mut awake, 0.3), render(&mut slept, 0.3));
    let crossings = |x: &[f32]| x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    let (ca, cb) = (crossings(&a[2400..]), crossings(&b[2400..]));
    assert!(ca.abs_diff(cb) <= 3, "{ca} vs {cb} upward crossings");
    // an unchanged value (a host sending the same parameters every block) doesn't keep it awake
    let mut e = Engine::new(FS);
    e.set_sleep(true);
    for _ in 0..200 {
        e.set_source(&SourcePatch::f0(110.0));
        render(&mut e, 0.01);
    }
    assert!(e.asleep());
}

#[test]
fn turning_sleep_off_resumes_at_once() {
    let mut e = Engine::new(FS);
    e.set_sleep(true);
    render(&mut e, 1.5);
    let mut pre = vec![0.0f32; 37];
    e.render(&mut pre);
    e.set_sleep(false);
    let clock = e.clock();
    // the voice's next control step (every 64 samples) moves its clock: at once, not after the sub-block
    let mut part = vec![0.0f32; 64];
    e.render(&mut part);
    assert!(e.clock() > clock, "the clock runs again mid sub-block");
}

#[test]
fn a_long_glide_keeps_it_awake_until_the_pitch_is_there() {
    use chimera::voice::human_voice::SourcePatch;
    let mut awake = Engine::new(FS);
    let mut slept = Engine::new(FS);
    slept.set_sleep(true);
    for e in [&mut awake, &mut slept] {
        e.set_source(&SourcePatch { glide: Some(0.6), ..Default::default() });
    }
    render(&mut awake, 1.5);
    render(&mut slept, 1.5);
    assert!(slept.asleep());
    for e in [&mut awake, &mut slept] {
        e.set_source(&SourcePatch::f0(330.0));
    }
    render(&mut awake, 3.0);
    render(&mut slept, 3.0);
    for e in [&mut awake, &mut slept] {
        e.set_gate(1.0);
    }
    let (a, b) = (render(&mut awake, 0.3), render(&mut slept, 0.3));
    let crossings = |x: &[f32]| x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
    let (ca, cb) = (crossings(&a[2400..]), crossings(&b[2400..]));
    assert!(ca.abs_diff(cb) <= 3, "{ca} vs {cb} upward crossings");
}
