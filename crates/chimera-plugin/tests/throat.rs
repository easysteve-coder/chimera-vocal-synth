//! The throat as a host parameter: turned while a note sounds it changes the playing voice in
//! place (the note goes on), a rebuild for it waits until the parameter rests and the voice is
//! quiet, its text marks experimental values, and a project saved with the throat in its settings
//! keeps it.
use chimera::anatomy::human::BodyMix;
use chimera::engine::Engine;
use chimera_plugin::core::{Core, Event, Mode, Prepared, Settings, Shared, THROAT_REST, Transport, VoiceParams};
use chimera_plugin::{Chimera, saved_throat, throat_param};
use nih_plug::prelude::*;
use nih_plug::wrapper::state::ParamValue;
use std::collections::BTreeMap;

const FS: f64 = 44100.0;

fn params(throat: f32) -> VoiceParams {
    VoiceParams { vibrato: 35.0, vibrato_rate: 6.0, breath: 8.0, pressed: 0.5, bright: 0.25, breathy: 0.15, rough: 0.1, fry: 0.0, whisper: 0.0, falsetto: 0.0, belt: 0.0, scream: 0.0, chaos: 0.0, growl: 0.0, glide: 0.06, ring: 0.0, restart: true, mpe: true, live: false, legato: 0.0, vibrato_delay: 0.0, vibrato_rise: 0.3, env_delay: 0.0, env_rise: 0.0, env_styles: [false; 6], throat, ..VoiceParams::default() }
}

/// `seconds` in blocks of 256, the throat parameter at `throat`, events at the start. RMS per block.
fn run(c: &mut Core, shared: &Shared, throat: f32, events: &[Event], seconds: f64) -> Vec<f64> {
    let mut buf = [0.0f32; 256];
    let mut rms = Vec::new();
    for k in 0..(seconds * FS / 256.0) as usize {
        c.begin_block(&params(throat), Transport::default(), shared);
        if k == 0 {
            for e in events {
                c.event(*e);
            }
        }
        c.render(&mut buf);
        c.end_block(buf.len(), shared);
        assert!(buf.iter().all(|x| x.is_finite()));
        rms.push((buf.iter().map(|&x| (x as f64) * (x as f64)).sum::<f64>() / buf.len() as f64).sqrt());
    }
    rms
}

#[test]
fn the_throat_turns_while_a_note_sounds_and_rebuilds_only_in_silence() {
    let shared = Shared::default();
    let settings = Settings { mode: Mode::Play, ..Default::default() };
    let prepared = Prepared::of(&settings, &shared);
    shared.restart(FS);
    let mut c = Core::new(FS, &settings, &prepared, params(0.0), &shared);
    shared.adopt(prepared);
    let held = run(&mut c, &shared, 0.0, &[Event::NoteOn { midi: 48, velocity: 96.0, channel: 0 }], 0.4);
    let level = held[held.len() - 20..].iter().sum::<f64>() / 20.0;
    assert!(level > 0.01, "the note sounds ({level})");
    let (n_ph, clock) = (c.engine().info().n_ph, c.engine().clock());

    // turned up past the voice's sections while the note sounds: the same voice, the note goes on
    let turned = run(&mut c, &shared, 5.0, &[], 0.2);
    assert_eq!(c.engine().info().body.throat, 5.0);
    assert_eq!(c.engine().info().n_ph, n_ph);
    assert!(c.engine().clock() > clock + 0.19, "the voice was replaced");
    assert!(turned.iter().all(|&r| r > 0.3 * level), "the note dropped out while the throat turned");
    assert!(c.engine().wants_rebuild());
    // a voice is asked for once the parameter has rested, once
    assert_eq!(c.wants_voice(), None, "asked before the throat rested");
    run(&mut c, &shared, 5.0, &[], THROAT_REST);
    let body = c.wants_voice().expect("a voice for the rested throat");
    assert_eq!(body, BodyMix::with_throat(0.0, 0.0, 5.0));
    assert_eq!(c.wants_voice(), None);

    // it waits while the note sounds
    shared.send_throat_voice(Engine::prepare_voice(FS, body), body);
    let still = run(&mut c, &shared, 5.0, &[], 0.3);
    assert!(still.iter().all(|&r| r > 0.3 * level), "the rebuild cut the note");
    assert_eq!(c.engine().info().n_ph, n_ph);
    // and goes in once the voice has fallen quiet
    run(&mut c, &shared, 5.0, &[Event::NoteOff { midi: 48 }], 2.0);
    assert!(c.engine().info().n_ph > n_ph, "the rebuilt voice wasn't installed");
    assert!(!c.engine().wants_rebuild());
    assert_eq!(c.engine().info().body.throat, 5.0);
}

#[test]
fn a_new_core_builds_its_voice_for_the_throat_parameter() {
    let shared = Shared::default();
    let settings = Settings::default();
    let prepared = Prepared::of(&settings, &shared);
    shared.restart(FS);
    let c = Core::new(FS, &settings, &prepared, params(-2.0), &shared);
    assert_eq!(c.engine().info().body.throat, -2.0);
    assert!(!c.engine().wants_rebuild());
}

#[test]
fn the_throat_parameter_says_when_it_is_experimental() {
    let p = throat_param();
    let text = |v: f32| p.normalized_value_to_string(p.preview_normalized(v), true);
    assert_eq!(text(0.0), "0.0 cm");
    assert_eq!(text(1.2), "+1.2 cm");
    assert_eq!(text(3.0), "+3.0 cm");
    assert_eq!(text(-1.5), "-1.5 cm");
    assert_eq!(text(5.0), "+5.0 cm (experimental)");
    assert_eq!(text(-2.5), "-2.5 cm (experimental)");
    for t in ["+5.0 cm (experimental)", "5", "-2.5 cm"] {
        assert!(p.string_to_normalized_value(t).is_some(), "{t}");
    }
    let (lo, hi) = BodyMix::THROAT_RANGE;
    assert_eq!((p.preview_plain(0.0), p.preview_plain(1.0)), (lo as f32, hi as f32));
}

#[test]
fn a_project_saved_with_the_throat_in_its_settings_keeps_it() {
    let settings = r#"{"version":1,"body":{"female":0.5,"child":0,"throat":1.2},"mode":"sing"}"#;
    let mut old = PluginState { version: "0.2.1".into(), params: BTreeMap::new(), fields: BTreeMap::from([("settings".to_string(), settings.to_string())]) };
    Chimera::filter_state(&mut old);
    assert!(matches!(old.params.get("throat"), Some(ParamValue::F32(v)) if (*v - 1.2).abs() < 1e-6), "{:?}", old.params.get("throat"));
    // older still, no throat at all: the body's own
    let mut older = PluginState { version: "0.2.0".into(), params: BTreeMap::new(), fields: BTreeMap::new() };
    Chimera::filter_state(&mut older);
    assert!(matches!(older.params.get("throat"), Some(ParamValue::F32(v)) if *v == 0.0));
    // one saved with the parameter keeps the parameter's value
    let mut new = PluginState { version: "0.2.1".into(), params: BTreeMap::from([("throat".to_string(), ParamValue::F32(6.5))]), fields: BTreeMap::from([("settings".to_string(), settings.to_string())]) };
    Chimera::filter_state(&mut new);
    assert!(matches!(new.params.get("throat"), Some(ParamValue::F32(v)) if *v == 6.5));
    assert_eq!(saved_throat(Some(r#"{"body":"female"}"#)), 0.0);
    assert_eq!(saved_throat(Some("not json")), 0.0);
    // and the settings a project saves now say so
    assert_eq!(Settings::default().version, 3);
}
