//! Legato: a short gap between two notes is sung through, as if the keys had overlapped.
use chimera::phonetics::planner::EXHALE_LABEL;
use chimera::phonetics::syllables::lyrics_to_syllables;
use chimera_plugin::core::{Core, Event, LEGATO_BRIDGE, Prepared, SING_LATENCY, Settings, Shared, Transport, VoiceParams};
use chimera_plugin::g2p;

const FS: f64 = 44100.0;
const BLOCK: usize = 64;

fn params(legato: f32, live: bool) -> VoiceParams {
    VoiceParams { vibrato: 35.0, vibrato_rate: 6.0, breath: 8.0, pressed: 0.5, bright: 0.25, breathy: 0.15, rough: 0.1, fry: 0.0, whisper: 0.0, falsetto: 0.0, belt: 0.0, scream: 0.0, chaos: 0.0, growl: 0.0, glide: 0.06, ring: 0.0, restart: false, mpe: true, live, legato, vibrato_delay: 0.0, vibrato_rise: 0.3, env_delay: 0.0, env_rise: 0.0, env_styles: [false; 6], throat: 0.0, ..VoiceParams::default() }
}

fn s(t: f64) -> usize {
    (t * FS) as usize
}

/// What a run sang: the output, and when (s, on the output's time) a breath-out was first planned.
struct Sung {
    out: Vec<f32>,
    exhale_at: Option<f64>,
}

/// Sing `lyrics` to `events` (sample, event) in blocks, the host playing (`playing`) or not.
fn sing(lyrics: &str, p: &VoiceParams, playing: bool, events: &[(usize, Event)], len: f64) -> Sung {
    let shared = Shared::default();
    let settings = Settings::default();
    let prepared = Prepared::of(&settings, &shared);
    shared.restart(FS);
    let mut c = Core::new(FS, &settings, &prepared, *p, &shared);
    shared.adopt(prepared);
    shared.send_lyrics(lyrics_to_syllables(lyrics, g2p()));
    let mut out = vec![0.0f32; s(len) / BLOCK * BLOCK];
    let (mut next, mut exhale_at) = (0, None);
    for pos in (0..out.len()).step_by(BLOCK) {
        let t = if playing { Transport { playing: true, position: Some(pos as f64), samples_at: Some(pos as i64), samples: BLOCK, ..Default::default() } } else { Transport { samples: BLOCK, ..Default::default() } };
        c.begin_block(p, t, &shared);
        let mut done = pos;
        while next < events.len() && events[next].0 < pos + BLOCK {
            c.render(&mut out[done..events[next].0]);
            done = events[next].0;
            c.event(events[next].1);
            next += 1;
        }
        c.render(&mut out[done..pos + BLOCK]);
        c.end_block(BLOCK, &shared);
        if exhale_at.is_none() && c.engine().score().gestures().iter().any(|g| g.label_str() == EXHALE_LABEL) {
            exhale_at = Some((pos + BLOCK) as f64 / FS);
        }
    }
    Sung { out, exhale_at }
}

fn on(midi: u8) -> Event {
    Event::NoteOn { midi, velocity: 96.0, channel: 0 }
}

fn off(midi: u8) -> Event {
    Event::NoteOff { midi }
}

/// The quietest 20 ms between `a` and `b` (s), against the loudest.
fn dip(x: &[f32], a: f64, b: f64) -> f64 {
    let w = s(0.02);
    let rms = |i: usize| (x[i..i + w].iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / w as f64).sqrt();
    let (mut lo, mut hi) = (f64::MAX, 0.0f64);
    let mut i = s(a);
    while i + w <= s(b) {
        lo = lo.min(rms(i));
        hi = hi.max(rms(i));
        i += w / 2;
    }
    lo / hi.max(1e-12)
}

/// Two notes with a 120 ms gap between them, as a sequencer's notes played short: longer than the
/// next note's onset takes, so even while the host plays nothing else joins them.
fn two_notes(second: u8) -> Vec<(usize, Event)> {
    vec![(s(0.1), on(57)), (s(0.6), off(57)), (s(0.72), on(second)), (s(1.3), off(second))]
}

/// When the breath went out first (s), or never.
fn breath_out(lyrics: &str, p: &VoiceParams, playing: bool, events: &[(usize, Event)]) -> f64 {
    sing(lyrics, p, playing, events, 1.8).exhale_at.unwrap_or(f64::INFINITY)
}

#[test]
fn played_in_legato_sings_through_a_short_gap() {
    for lyrics in ["Him mel", "la la"] {
        let gap = |legato: f32| dip(&sing(lyrics, &params(legato, false), false, &two_notes(60), 1.8).out, 0.35, 0.95);
        let (apart, bound) = (gap(0.0), gap(1.0));
        assert!(apart < 0.05, "{lyrics}: without Legato the voice should stop in the gap: quietest {apart:.3} of the loudest");
        assert!(bound > 0.15, "{lyrics}: with Legato the voice should carry on through the gap: quietest {bound:.3} of the loudest");
    }
}

#[test]
fn on_the_track_legato_sings_on_without_a_breath_between() {
    let ends = |legato: f32| breath_out("Him mel", &params(legato, false), true, &two_notes(60));
    let (apart, bound) = (ends(0.0), ends(1.0));
    assert!(apart < 1.0, "without Legato the first note should end with a breath-out (at {apart:.3} s)");
    assert!(bound > 1.4, "with Legato the breath should go out only after the second note (at {bound:.3} s)");
}

#[test]
fn legato_does_not_bridge_a_gap_longer_than_the_dial_allows() {
    // the dial at a fifth bridges 30 ms: the 120 ms gap stays one
    let legato = (0.03 / LEGATO_BRIDGE) as f32;
    for playing in [false, true] {
        let at = breath_out("Him mel", &params(legato, false), playing, &two_notes(60));
        assert!(at < 1.0, "a gap longer than the dial bridges should still part the notes (playing {playing}): breath-out at {at:.3} s");
    }
}

#[test]
fn the_last_note_of_a_phrase_ends_on_time_while_the_host_plays() {
    // nothing follows: the breath goes out when the note ends (on the track's time), not a bridge later
    let events = [(s(0.1), on(57)), (s(0.6), off(57))];
    let (apart, bound) = (breath_out("lam", &params(0.0, false), true, &events), breath_out("lam", &params(1.0, false), true, &events));
    assert!(apart.is_finite() && (bound - apart).abs() < 0.01, "Legato should not hold the phrase's last note: breath-out at {bound:.3} s against {apart:.3} s");
}

#[test]
fn played_in_the_last_note_lets_go_one_bridge_late_at_most() {
    let events = [(s(0.1), on(57)), (s(0.6), off(57))];
    // with the host stopped, and with Live timing while it plays: nothing says whether a note follows
    for (live, playing) in [(false, false), (true, true)] {
        let (apart, bound) = (breath_out("lam", &params(0.0, live), playing, &events), breath_out("lam", &params(1.0, live), playing, &events));
        assert!(apart.is_finite() && bound >= apart - 0.01 && bound - apart <= LEGATO_BRIDGE + 0.01, "a played-in note should let go at most one bridge late (live {live}): {bound:.3} s against {apart:.3} s");
    }
}

#[test]
fn the_same_note_struck_again_is_sung_legato() {
    // the same key again after a short gap: sung on from the first, and the first one's end does not cut it
    for playing in [false, true] {
        let shift = if playing { SING_LATENCY } else { 0.0 };
        let p = params(1.0, false);
        let sung = sing("Him mel", &p, playing, &two_notes(57), 1.8);
        let d = dip(&sung.out, 0.35 + shift, 0.95 + shift);
        let held = dip(&sung.out, 0.85 + shift, 1.25 + shift);
        assert!(d > 0.15, "the repeated note should be joined to the first (playing {playing}): quietest {d:.3} of the loudest");
        assert!(held > 0.5, "the repeated note should sound to its end (playing {playing}): quietest {held:.3} of the loudest");
        assert!(sung.exhale_at.unwrap_or(f64::INFINITY) > 1.4, "no breath-out between the two (playing {playing}): at {:?}", sung.exhale_at);
    }
}
