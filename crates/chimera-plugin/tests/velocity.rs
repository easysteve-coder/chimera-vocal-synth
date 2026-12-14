//! Velocity is the note's lung pressure: pp to ff is louder and brighter, in Sing and Play.
//! It was only 2.4 dB from velocity 20 to 127, and nothing above 96: velocity scaled a share of
//! the breath over a narrow range, and the voice's limiter already held a sung "ah" at the default
//! breath, so every louder breath came out at one level.
use chimera::analysis::fft::{Fft, hann};
use chimera_plugin::core::{Core, Event, Mode, Prepared, Settings, Shared, Transport, VoiceParams};

const FS: f64 = 48000.0;

fn params() -> VoiceParams {
    VoiceParams { vibrato: 35.0, vibrato_rate: 6.0, breath: 7.2, pressed: 0.5, bright: 0.25, breathy: 0.15, rough: 0.1, fry: 0.0, whisper: 0.0, falsetto: 0.0, belt: 0.0, scream: 0.0, chaos: 0.0, growl: 0.0, glide: 0.06, ring: 0.0, restart: true, mpe: false, live: true, legato: 0.0, vibrato_delay: 0.0, vibrato_rise: 0.3, env_delay: 0.0, env_rise: 0.0, env_styles: [false; 6], throat: 0.0, ..VoiceParams::default() }
}

/// A note at `velocity` (with channel pressure `touch`, 0..1), held 2 s: its held vowel's level
/// (dBFS RMS over 1-2 s) and its energy above 2 kHz relative to all of it (dB).
fn held(mode: Mode, velocity: f64, touch: f32) -> (f64, f64) {
    let settings = Settings { mode, lyrics: "ah".into(), ..Default::default() };
    let shared = Shared::default();
    let prepared = Prepared::of(&settings, &shared);
    shared.restart(FS);
    let mut c = Core::new(FS, &settings, &prepared, params(), &shared);
    shared.adopt(prepared);
    let p = params();
    let mut out = vec![0.0f32; (2.0 * FS) as usize];
    let mut first = true;
    for block in out.chunks_mut(256) {
        c.begin_block(&p, Transport::default(), &shared);
        if first {
            c.event(Event::Pressure { channel: 0, value: touch });
            c.event(Event::NoteOn { midi: 57, velocity, channel: 0 });
            first = false;
        }
        c.render(block);
        c.end_block(block.len(), &shared);
    }
    let held = &out[FS as usize..];
    let rms = (held.iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>() / held.len() as f64).sqrt();
    let n = 4096;
    let (fft, w) = (Fft::new(n), hann(n));
    let (mut hi, mut all) = (0.0, 0.0);
    for frame in held.chunks_exact(n) {
        let mut re: Vec<f64> = frame.iter().zip(&w).map(|(&x, &w)| x as f64 * w).collect();
        let mut im = vec![0.0; n];
        fft.transform(&mut re, &mut im);
        for k in 1..n / 2 {
            let e = re[k] * re[k] + im[k] * im[k];
            all += e;
            if k as f64 * FS / n as f64 > 2000.0 {
                hi += e;
            }
        }
    }
    (20.0 * rms.log10(), 10.0 * (hi / all).log10())
}

const VELOCITIES: [f64; 6] = [20.0, 48.0, 64.0, 96.0, 110.0, 127.0];

fn louder_and_brighter(mode: Mode) {
    let levels: Vec<(f64, f64)> = VELOCITIES.iter().map(|&v| held(mode, v, 0.0)).collect();
    for (v, (db, hf)) in VELOCITIES.iter().zip(&levels) {
        println!("{mode:?} velocity {v:3}: {db:6.1} dBFS, above 2 kHz {hf:6.1} dB");
    }
    for (i, w) in levels.windows(2).enumerate() {
        assert!(w[1].0 > w[0].0 + 0.5, "{mode:?}: velocity {} isn't louder than {}: {levels:?}", VELOCITIES[i + 1], VELOCITIES[i]);
    }
    let range = levels[5].0 - levels[0].0;
    assert!(range >= 14.0, "{mode:?}: pp to ff is only {range:.1} dB: {levels:?}");
    assert!(levels[5].1 > levels[0].1 + 2.0, "{mode:?}: ff isn't brighter than pp: {levels:?}");
    // the default velocity's breath is the dial's, under the limiter's 0.75 (-2.5 dBFS) peak by far
    assert!(levels[3].0 < -12.0, "{mode:?}: velocity 96 is at {:.1} dBFS, no headroom left", levels[3].0);
}

#[test]
fn a_sung_notes_velocity_is_its_loudness() {
    louder_and_brighter(Mode::Sing);
}

#[test]
fn a_played_notes_velocity_is_its_loudness() {
    louder_and_brighter(Mode::Play);
}

#[test]
fn aftertouch_adds_to_the_velocity() {
    let (soft, _) = held(Mode::Sing, 64.0, 0.0);
    let (pressed, _) = held(Mode::Sing, 64.0, 1.0);
    assert!(pressed > soft + 3.0, "full pressure on velocity 64: {soft:.1} -> {pressed:.1} dBFS");
}

/// The browser has a copy (`notePressure` in `src/ui/singing.ts`, tested on the same values).
#[test]
fn velocity_to_pressure() {
    use chimera::control::singer::note_pressure;
    let cases = [(7.2, 96.0, 7.2), (7.2, 127.0, 10.8), (7.2, 48.0, 4.752), (7.2, 0.0, 2.8), (2.0, 20.0, 2.0), (20.0, 127.0, 22.0), (22.0, 64.0, 17.013333333333333)];
    for (breath, velocity, expect) in cases {
        let p = note_pressure(breath, velocity, 22.0);
        assert!((p - expect).abs() < 1e-9, "breath {breath}, velocity {velocity}: {p}, not {expect}");
    }
}
