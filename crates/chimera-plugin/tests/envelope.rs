//! Envelopes: the ways of singing rise from each new note, the vibrato comes in when it is told to,
//! and a legato line sings a consonant shared by two syllables once.
use chimera::anatomy::human::BodyMix;
use chimera::phonetics::sing::{LiveNoteOn, LiveSyllable, VIBRATO_ENVELOPE, VibratoEnvelope, plan_note_on_into};
use chimera::phonetics::syllables::lyrics_to_syllables;
use chimera_plugin::core::{Core, Event, Prepared, Settings, Shared, Transport, VoiceParams};
use chimera_plugin::g2p;

const FS: f64 = 44100.0;
const BLOCK: usize = 64;

fn params() -> VoiceParams {
    VoiceParams { vibrato: 35.0, vibrato_rate: 6.0, breath: 8.0, pressed: 0.5, bright: 0.25, breathy: 0.15, rough: 0.1, fry: 0.0, whisper: 0.0, falsetto: 0.0, belt: 0.0, scream: 0.0, chaos: 0.0, growl: 0.0, glide: 0.06, ring: 0.0, restart: false, mpe: true, live: false, legato: 0.0, vibrato_delay: 0.0, vibrato_rise: 0.3, env_delay: 0.0, env_rise: 0.0, env_styles: [false; 6], throat: 0.0, ..VoiceParams::default() }
}

fn s(t: f64) -> usize {
    (t * FS) as usize
}

fn on(midi: u8) -> Event {
    Event::NoteOn { midi, velocity: 96.0, channel: 0 }
}

fn off(midi: u8) -> Event {
    Event::NoteOff { midi }
}

/// The scream dial as the voice has it at each block's end (s, value), the notes played in.
fn scream_over(p: &VoiceParams, events: &[(usize, Event)], len: f64) -> Vec<(f64, f64)> {
    let shared = Shared::default();
    let settings = Settings::default();
    let prepared = Prepared::of(&settings, &shared);
    shared.restart(FS);
    let mut c = Core::new(FS, &settings, &prepared, *p, &shared);
    shared.adopt(prepared);
    shared.send_lyrics(lyrics_to_syllables("la la la", g2p()));
    let mut out = vec![0.0f32; s(len) / BLOCK * BLOCK];
    let (mut next, mut trace) = (0, Vec::new());
    for pos in (0..out.len()).step_by(BLOCK) {
        c.begin_block(p, Transport { samples: BLOCK, ..Default::default() }, &shared);
        let mut done = pos;
        while next < events.len() && events[next].0 < pos + BLOCK {
            c.render(&mut out[done..events[next].0]);
            done = events[next].0;
            c.event(events[next].1);
            next += 1;
        }
        c.render(&mut out[done..pos + BLOCK]);
        c.end_block(BLOCK, &shared);
        trace.push(((pos + BLOCK) as f64 / FS, c.engine().voice().source.scream));
    }
    trace
}

fn at(trace: &[(f64, f64)], t: f64) -> f64 {
    trace.iter().find(|(x, _)| *x >= t).map_or(f64::NAN, |(_, v)| *v)
}

#[test]
fn without_an_envelope_the_dial_stays_where_it_is() {
    let p = VoiceParams { scream: 0.8, env_styles: [true; 6], ..params() };
    let trace = scream_over(&p, &[(s(0.1), on(57)), (s(0.5), off(57))], 0.6);
    assert!(trace.iter().all(|(_, v)| (*v - 0.8).abs() < 1e-6), "with no delay or rise the scream should stay at its dial");
}

#[test]
fn a_scream_waits_its_delay_then_rises_from_each_new_note() {
    let p = VoiceParams { scream: 0.8, env_delay: 0.2, env_rise: 0.3, env_styles: [false, false, false, true, false, false], ..params() };
    // two notes apart, then a third that overlaps the second (legato: no new envelope)
    let events = [(s(0.1), on(57)), (s(0.8), off(57)), (s(1.0), on(60)), (s(1.5), on(62)), (s(1.55), off(60)), (s(2.0), off(62))];
    let tr = scream_over(&p, &events, 2.2);
    assert!(at(&tr, 0.25) < 1e-6, "inside the delay the scream should be off: {}", at(&tr, 0.25));
    let mid = at(&tr, 0.45);
    assert!(mid > 0.1 && mid < 0.7, "half way up the rise the scream should be on its way: {mid}");
    assert!((at(&tr, 0.75) - 0.8).abs() < 1e-6, "after the rise the scream should be at its dial: {}", at(&tr, 0.75));
    assert!(at(&tr, 1.1) < 1e-6, "a new note should start the envelope again: {}", at(&tr, 1.1));
    assert!((at(&tr, 1.65) - 0.8).abs() < 1e-6, "a legato note should not start it again: {}", at(&tr, 1.65));
}

#[test]
fn a_dial_left_out_of_the_envelope_is_not_touched() {
    let p = VoiceParams { scream: 0.8, env_delay: 0.2, env_rise: 0.3, env_styles: [true, true, true, false, true, true], ..params() };
    let tr = scream_over(&p, &[(s(0.1), on(57)), (s(0.5), off(57))], 0.6);
    assert!((at(&tr, 0.2) - 0.8).abs() < 1e-6, "the scream is not under the envelope: {}", at(&tr, 0.2));
}

fn live(text: &str) -> Vec<LiveSyllable> {
    lyrics_to_syllables(text, g2p()).iter().map(LiveSyllable::from).collect()
}

fn note(syl: &LiveSyllable, from: Option<LiveSyllable>, consonants: f64, vibrato_env: VibratoEnvelope) -> Vec<chimera::control::score::Gesture> {
    let mut out = Vec::new();
    let o = LiveNoteOn { body: BodyMix::MALE, vibrato: 35.0, tag: 2.0, legato_from: from.map(|f| (f, 57.0)), consonants, vibrato_env };
    plan_note_on_into(syl, 59.0, &o, &mut out);
    out
}

#[test]
fn the_vibrato_comes_in_when_told() {
    let syl = live("la")[0];
    // (where it starts growing, where it is full) on the plan's time
    let span = |env| note(&syl, None, 1.0, env).iter().find(|g| g.label_str() == "vibrato").map(|g| (g.t0 - g.ramp_in, g.t0)).unwrap();
    let (start0, full0) = span(VIBRATO_ENVELOPE);
    // as it always bloomed: full 220 ms into the vowel, growing over 300 ms
    let vowel = full0 - 0.22;
    assert!((start0 - (vowel - 0.08)).abs() < 1e-9, "the default should start growing 80 ms before the vowel: {start0} against {vowel}");
    let (start, full) = span(VibratoEnvelope { delay: 0.7, rise: 1.2 });
    assert!((start - (vowel + 0.7)).abs() < 1e-9, "the vibrato should start growing its delay after the vowel: {start} against {vowel}");
    assert!((full - (vowel + 1.9)).abs() < 1e-9, "and be full its rise later: {full}");
}

#[test]
fn a_scream_set_on_its_way_by_automation_still_rises() {
    // the envelope's times are set while a note holds: from that note's start it rises once more
    let p0 = VoiceParams { scream: 0.8, env_styles: [false, false, false, true, false, false], ..params() };
    let p1 = VoiceParams { env_delay: 0.2, env_rise: 0.3, ..p0 };
    let shared = Shared::default();
    let settings = Settings::default();
    let prepared = Prepared::of(&settings, &shared);
    shared.restart(FS);
    let mut c = Core::new(FS, &settings, &prepared, p0, &shared);
    shared.adopt(prepared);
    let mut buf = vec![0.0f32; BLOCK];
    let mut last = 0.0;
    for k in 0..(s(1.2) / BLOCK) {
        let p = if k * BLOCK >= s(0.15) { &p1 } else { &p0 };
        c.begin_block(p, Transport { samples: BLOCK, ..Default::default() }, &shared);
        if k == s(0.1) / BLOCK {
            c.event(on(57));
        }
        c.render(&mut buf);
        c.end_block(BLOCK, &shared);
        last = c.engine().voice().source.scream;
    }
    assert!((last - 0.8).abs() < 1e-6, "the scream should end at its dial after the envelope: {last}");
}

#[test]
fn the_style_envelope_does_not_depend_on_the_hosts_block_size() {
    let p = VoiceParams { scream: 0.8, env_delay: 0.025, env_rise: 0.2, env_styles: [false, false, false, true, false, false], ..params() };
    let render = |block: usize| {
        let shared = Shared::default();
        let settings = Settings::default();
        let prepared = Prepared::of(&settings, &shared);
        shared.restart(FS);
        let mut c = Core::new(FS, &settings, &prepared, p, &shared);
        shared.adopt(prepared);
        let mut out = vec![0.0f32; s(0.5) / 384 * 384];
        let at = s(0.05) / 384 * 384;
        for pos in (0..out.len()).step_by(block) {
            c.begin_block(&p, Transport { samples: block, ..Default::default() }, &shared);
            if pos == at {
                c.event(on(57));
            }
            c.render(&mut out[pos..pos + block]);
            c.end_block(block, &shared);
        }
        out
    };
    assert_eq!(render(64), render(384), "the bounce should not depend on the block size");
}

#[test]
fn a_legato_line_sings_a_shared_consonant_once() {
    // silhouet-to: the coda t and the onset t
    let syls = live("et to");
    assert_eq!((syls[0].coda.iter().last().map(|c| c.ipa.as_str().to_string()), syls[1].onset.iter().next().map(|c| c.ipa.as_str().to_string())), (Some("t".into()), Some("t".into())));
    let ts = |consonants: f64| note(&syls[1], Some(syls[0]), consonants, VIBRATO_ENVELOPE).iter().filter(|g| g.label_str() == "t").count();
    let (apart, joined) = (ts(1.0), ts(0.8));
    assert!(joined < apart, "legato should sing the shared t once: {joined} t gestures against {apart}");
}
