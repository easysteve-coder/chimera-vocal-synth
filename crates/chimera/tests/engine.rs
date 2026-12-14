//! The instrument as a whole: the beatbox bar of the TypeScript worklet's scheduling reproduced
//! through `Engine`, and output independent of the host's block size with the sequencer playing,
//! a body switch, a throat turned, schedules and releases at fixed absolute sample positions.
mod common;
use chimera::anatomy::human::{ArticKey, ArticPatch, BodyMix, BodyName};
use chimera::control::score::{Gesture, Targets};
use chimera::engine::Engine;
use chimera::phonetics::beatbox::{BeatStep, beat_ready, parse_beat};
use chimera::voice::human_voice::{DEFAULT_SOURCE, SourcePatch};
use common::*;

#[test]
fn engine_plays_the_beatbox_bar_like_the_typescript_worklet() {
    let g = load("planning");
    let a = &g["audio"];
    let reference = load_f32("beatbox-bar");
    let mut e = Engine::new(num(&a["fs"]));
    e.set_source(&SourcePatch::f0(num(&a["f0"])));
    e.set_artic(&beat_ready("male".into()), None);
    e.set_beat_steps(&parse_beat(a["text"].as_str().unwrap()));
    e.set_beat_tempo(Some(num(&a["bpm"])), Some(num(&a["swing"])));
    e.set_beat_playing(true);
    let n = a["samples"].as_u64().unwrap() as usize;
    let tempo_at = a["tempoAt"].as_u64().unwrap() as usize * 128;
    let tempo = nums(&a["tempo"]);
    let mut out = vec![0.0f32; n];
    e.render(&mut out[..tempo_at]);
    e.set_beat_tempo(Some(tempo[0]), Some(tempo[1]));
    e.render(&mut out[tempo_at..]);
    let d = compare_audio(&reference, &out, 1e-6, 480);
    println!("beatbox bar through Engine: max err {:.2e} of peak, first >1e-6 at {:?}", d.max_err, d.first_diverge);
    assert!(d.first_diverge.is_none(), "{d:?}");
}

/// Commands at absolute sample positions, then the samples, rendered in blocks of `block`.
fn session(block: usize) -> Vec<f32> {
    let fs = 48000.0;
    let mut e = Engine::new(fs);
    let n = 2 * 48000;
    let mut out = vec![0.0f32; n];
    let mut note = Targets::default();
    note.set(ArticKey::TbX, 3.6).set(chimera::control::score::ControlKey::F0, 180.0).set(chimera::control::score::ControlKey::BREATH, 1.0);
    let held = [Gesture::new(0.0, 1e9, 0.03, 0.08, 4.0, note).tag(3.0).label("ɑ")];
    // (sample, command)
    let events: Vec<(usize, Box<dyn Fn(&mut Engine)>)> = vec![
        (0, Box::new(|e: &mut Engine| e.set_beat_steps(&parse_beat("B t Pf t | B B Pf ^K")))),
        (0, Box::new(|e: &mut Engine| e.set_beat_tempo(Some(120.0), Some(0.15)))),
        (0, Box::new(|e: &mut Engine| e.set_beat_playing(true))),
        (20000, Box::new(|e: &mut Engine| e.beat_hit(&BeatStep::new("K")))),
        (30000, Box::new(|e: &mut Engine| e.set_beat_tempo(Some(90.0), None))),
        (41000, Box::new(|e: &mut Engine| {
            e.set_body(BodyName::Female);
        })),
        (55000, Box::new(|e: &mut Engine| e.set_beat_playing(false))),
        (56000, Box::new(move |e: &mut Engine| {
            e.schedule(&held, 0.01, false);
        })),
        (60000, Box::new(|e: &mut Engine| e.set_artic(&ArticPatch::default().with(ArticKey::Jaw, 1.2), None))),
        // the throat turned live, while the held note sounds: its glide runs on the control clock
        (62000, Box::new(|e: &mut Engine| e.set_throat(5.0))),
        (70000, Box::new(|e: &mut Engine| e.set_throat(-2.0))),
        (75000, Box::new(|e: &mut Engine| e.release(3.0))),
        (80000, Box::new(|e: &mut Engine| e.set_gate(1.0))),
    ];
    let mut i = 0;
    let mut ei = 0;
    while i < n {
        while ei < events.len() && events[ei].0 <= i {
            (events[ei].1)(&mut e);
            ei += 1;
        }
        let next = if ei < events.len() { events[ei].0 } else { n };
        let end = n.min(i + block).min(next.max(i + 1));
        e.render(&mut out[i..end]);
        i = end;
    }
    out
}

#[test]
fn output_does_not_depend_on_the_host_block_size() {
    let reference = session(128);
    let peak = reference.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(peak > 0.05, "the session should make sound (peak {peak})");
    for block in [1usize, 77, 4096, 48000] {
        let got = session(block);
        let first = reference.iter().zip(&got).position(|(a, b)| a.to_bits() != b.to_bits());
        assert_eq!(first, None, "block size {block}: differs from 128-sample blocks at sample {first:?}");
    }
}

/// A held "ah" from the start button: two seconds at this output rate, its RMS over the second.
fn held_voice_rms(fs: f64, body: BodyName) -> f64 {
    let mut e = Engine::new(fs);
    e.set_body(body);
    e.set_gate(1.0);
    let mut out = vec![0.0f32; 2 * fs as usize];
    for chunk in out.chunks_mut(128) {
        e.render(chunk);
    }
    let tail = &out[fs as usize..];
    assert!(tail.iter().all(|x| x.is_finite()), "{fs} Hz: the voice went NaN");
    (tail.iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>() / tail.len() as f64).sqrt()
}

#[test]
fn the_voice_holds_at_a_bluetooth_headsets_sample_rate() {
    // Issue #33: the browser's context runs at the output device's rate. 2x oversampling put a
    // 16 kHz device's airway at 32 kHz, below its stable rate: NaN within a second, then silence.
    // 24 kHz ran at the limiter ceiling. Each rate now sounds like 48 kHz does.
    let reference = held_voice_rms(48000.0, BodyName::Male);
    for fs in [8000.0, 16000.0, 22050.0, 24000.0, 32000.0] {
        let rms = held_voice_rms(fs, BodyName::Male);
        assert!(rms > 0.5 * reference && rms < 2.0 * reference, "{fs} Hz: RMS {rms:.3}, 48 kHz {reference:.3}");
    }
    // the usual rates simulate as before (the golden fixtures stand)
    use chimera::voice::human_voice::oversample_for;
    assert_eq!([44100.0, 48000.0, 60000.0, 88200.0, 96000.0].map(oversample_for), [2, 2, 2, 1, 1]);
}

fn creature_call_rms(fs: f64, id: &str) -> f64 {
    let def = chimera::creatures::creature_by_id(id).expect("a creature");
    let mut e = Engine::new(fs);
    e.set_creature(Some(def), &[]);
    e.set_gate(1.0);
    e.play_call(0, None, None);
    let mut out = vec![0.0f32; fs as usize];
    for chunk in out.chunks_mut(128) {
        e.render(chunk);
    }
    assert!(out.iter().all(|x| x.is_finite()), "{id} at {fs} Hz went NaN");
    (out.iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>() / out.len() as f64).sqrt()
}

#[test]
fn the_creatures_hold_at_the_lighter_rate() {
    // A device that can't keep up at 48 kHz falls back to a 32 kHz context (src/audio): each
    // creature's first call must still sound there, about as loud.
    for id in ["songbird", "seal", "alligator", "elephant"] {
        let (reference, light) = (creature_call_rms(48000.0, id), creature_call_rms(32000.0, id));
        assert!(light > 0.5 * reference && light < 2.0 * reference, "{id}: RMS {light:.4} at 32 kHz, {reference:.4} at 48 kHz");
    }
}

#[test]
fn the_voice_holds_for_a_child_at_low_device_rates() {
    // A 16 or 32 kHz device runs the airway at 64 kHz, where the child's 1.5 cm piriform fossa,
    // three sections, had 0.49 cm sections: Courant number 1.09. The voice rang 2.8-3.5x loud.
    let reference = held_voice_rms(48000.0, BodyName::Child);
    for fs in [8000.0, 16000.0, 22050.0, 32000.0] {
        let rms = held_voice_rms(fs, BodyName::Child);
        assert!(rms > 0.67 * reference && rms < 1.5 * reference, "child at {fs} Hz: RMS {rms:.3}, 48 kHz {reference:.3}");
    }
}

fn render_for(e: &mut Engine, seconds: f64) -> Vec<f32> {
    let mut out = vec![0.0f32; (seconds * e.sample_rate) as usize];
    for chunk in out.chunks_mut(128) {
        e.render(chunk);
    }
    out
}

/// A held "ah": its RMS and peak over the second second, from a voice built for `body`, or built
/// for the body's own throat and turned to `live` 0.3 s in.
fn held_throat(fs: f64, body: BodyMix, live: Option<f64>) -> (f64, f64) {
    let mut e = Engine::new(fs);
    e.set_body(if live.is_some() { BodyMix::new(body.female, body.child) } else { body });
    e.set_gate(1.0);
    render_for(&mut e, 0.3);
    if let Some(t) = live {
        e.set_throat(t);
    }
    let out = render_for(&mut e, 1.7);
    let tail = &out[(0.7 * fs) as usize..];
    assert!(tail.iter().all(|x| x.is_finite()), "{body:?} at {fs} Hz (live {live:?}): NaN");
    let rms = (tail.iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>() / tail.len() as f64).sqrt();
    (rms, tail.iter().fold(0.0f32, |m, x| m.max(x.abs())) as f64)
}

#[test]
fn the_voice_holds_at_the_throats_extremes_at_any_rate() {
    // Measured (2026-12): every body, rate and extreme stays within 0.59-1.33x the RMS of its own
    // throat-0 voice, peaks under 0.35, never NaN; built or turned live.
    for (f, c) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)] {
        for fs in [8000.0, 16000.0, 22050.0, 32000.0, 48000.0] {
            let (reference, _) = held_throat(fs, BodyMix::new(f, c), None);
            for t in [BodyMix::THROAT_RANGE.0, BodyMix::THROAT_RANGE.1] {
                for live in [None, Some(t)] {
                    let (rms, peak) = held_throat(fs, BodyMix::with_throat(f, c, t), live);
                    assert!(rms > 0.45 * reference && rms < 1.8 * reference && peak < 0.6, "female {f} child {c}, throat {t} at {fs} Hz (live {}): RMS {rms:.3} of {reference:.3}, peak {peak:.2}", live.is_some());
                }
            }
        }
    }
}

/// A held "ah" as `held_throat`, for a body with voice traits: built for them, or built for the
/// plain body and turned to them 0.3 s in.
fn held_traits(fs: f64, body: BodyMix, live: bool) -> (f64, f64) {
    let mut e = Engine::new(fs);
    e.set_body(if live { body.plain() } else { body });
    e.set_gate(1.0);
    render_for(&mut e, 0.3);
    if live {
        e.set_traits(body);
    }
    let out = render_for(&mut e, 1.7);
    let tail = &out[(0.7 * fs) as usize..];
    assert!(tail.iter().all(|x| x.is_finite()), "{body:?} at {fs} Hz (live {live}): NaN");
    let rms = (tail.iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>() / tail.len() as f64).sqrt();
    (rms, tail.iter().fold(0.0f32, |m, x| m.max(x.abs())) as f64)
}

#[test]
fn the_voice_holds_at_the_traits_extremes_at_any_rate() {
    // Every voice trait at either end of its whole range (experimental included), alone, and all
    // of them at once at the ends that load the airway most (smallest or largest tract, longest
    // folds, closed longest, widest leak); built or turned live. Measured (2026-12, 270 renders):
    // RMS within 0.45-2.11x of the body's own voice, peaks under 0.32, never NaN.
    use chimera::anatomy::human::VoiceTrait;
    let all = |b: BodyMix, size: f64| b.with(VoiceTrait::Size, size).with(VoiceTrait::Folds, 60.0).with(VoiceTrait::Open, -20.0).with(VoiceTrait::Nasal, 0.6).with(VoiceTrait::Throat, if size < 0.0 { -3.0 } else { 8.0 });
    for (f, c) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)] {
        let plain = BodyMix::new(f, c);
        for fs in [8000.0, 16000.0, 22050.0, 32000.0, 48000.0] {
            let (reference, _) = held_traits(fs, plain, false);
            let mut bodies: Vec<BodyMix> = VoiceTrait::ALL.iter().filter(|&&t| t != VoiceTrait::Throat).flat_map(|&t| [plain.with(t, t.spec().range.0), plain.with(t, t.spec().range.1)]).collect();
            bodies.extend([all(plain, -25.0), all(plain, 30.0)]);
            for body in bodies {
                if body == plain {
                    continue;
                }
                for live in [false, true] {
                    let (rms, peak) = held_traits(fs, body, live);
                    assert!(rms > 0.3 * reference && rms < 3.0 * reference && peak < 0.6, "{body:?} at {fs} Hz (live {live}): RMS {rms:.3} of {reference:.3}, peak {peak:.2}");
                }
            }
        }
    }
}

#[test]
fn an_extreme_pose_does_not_squeal_with_the_voice_off() {
    // Issue #50: lips back, tongue low, larynx up, soft palate down. The low tongue moved the
    // pharynx/oral split forward and shortened the oral tube to 5.3 cm, below its 18 sections'
    // stable length: the airway self-oscillated (Courant number 1.24), a 4-6 kHz squeal at the
    // limiter (RMS 0.5) with no voice at all.
    let pose = ArticPatch::default()
        .with(ArticKey::LipAp, 2.4)
        .with(ArticKey::LipProt, -0.2)
        .with(ArticKey::TbX, 3.75)
        .with(ArticKey::TbY, 2.0)
        .with(ArticKey::Larynx, 1.6)
        .with(ArticKey::Velum, 1.4);
    let mut e = Engine::new(48000.0);
    e.set_artic(&pose, None);
    let mut out = vec![0.0f32; 72000];
    for chunk in out.chunks_mut(128) {
        e.render(chunk);
    }
    // (the first second is the mouth moving there, whose walls push a little air)
    let peak = out[48000..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(peak < 1e-3, "voice off at the issue #50 pose: peak {peak}");
    // the guard: no pose the Play screen reaches, no body and no airway rate the oversampling
    // picks (64 kHz for a 16 or 32 kHz device, 96 kHz in the browser) puts a section under the
    // time step's limit (a child's piriform fossa at 64 kHz was 1.09: its voice rang 3x loud)
    use chimera::anatomy::human::NEUTRAL;
    use chimera::voice::human_airway::HumanAirway;
    for body in [BodyName::Male, BodyName::Female, BodyName::Child] {
        for fs in [64000.0, 66150.0, 88200.0, 96000.0] {
            let mut air = HumanAirway::new(fs, body.body());
            for tb_y in [0.0, 2.0, 5.67, 8.0] {
                for lip_prot in [-0.2, 1.5] {
                    for larynx in [-1.6, 1.6] {
                        let mut a = NEUTRAL;
                        a.tb_y = tb_y;
                        a.lip_prot = lip_prot;
                        a.larynx = larynx;
                        air.apply(&a, 0.0);
                        let cfl = air.net.check_cfl();
                        assert!(cfl <= 0.971, "{body:?} at {fs} Hz, tbY {tb_y} lipProt {lip_prot} larynx {larynx}: Courant number {cfl:.3}");
                    }
                }
            }
        }
    }
}

/// A source change in the middle of a scored note dropped the score's vibrato, abduction and
/// breath-scaled effort until the next control step, so a stream of them (aftertouch) crackled.
#[test]
fn restating_the_source_during_a_scored_note_changes_nothing() {
    use chimera::control::score::ControlKey;
    let sing = |restate: bool| {
        let mut e = Engine::new(48000.0);
        let mut note = Targets::default();
        note.set(ArticKey::TbX, 3.6).set(ControlKey::F0, 180.0).set(ControlKey::BREATH, 0.8).set(ControlKey::VIBRATO, 30.0).set(ControlKey::ABDUCTION, 0.02);
        e.schedule(&[Gesture::new(0.0, 1e9, 0.03, 0.08, 4.0, note).tag(3.0)], 0.01, false);
        let mut out = vec![0.0f32; 24000];
        for block in out.chunks_mut(37) {
            if restate {
                e.set_source(&SourcePatch { pressure: Some(DEFAULT_SOURCE.pressure), ..Default::default() });
            }
            e.render(block);
        }
        out
    };
    let (plain, restated) = (sing(false), sing(true));
    assert!(plain.iter().any(|x| x.abs() > 0.01), "the note is silent");
    let first = plain.iter().zip(&restated).position(|(a, b)| a.to_bits() != b.to_bits());
    assert_eq!(first, None, "the same source, set again, changed the sound");
}
