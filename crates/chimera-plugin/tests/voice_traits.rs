//! The voice traits after the throat (tract size, fold length, open phase, nasal leak) as host
//! parameters: turned while a note sounds they change the playing voice in place (the note goes
//! on); only a new size asks for a rebuild, which waits for the parameters to rest and the voice to
//! fall quiet; their text marks experimental values; a project saved before them sounds as it did.
use chimera::anatomy::human::{BodyMix, VoiceTrait};
use chimera::engine::Engine;
use chimera_plugin::core::{Core, Event, Mode, Prepared, Settings, Shared, THROAT_REST, Transport, VoiceParams};
use chimera_plugin::{Chimera, trait_param};
use nih_plug::prelude::*;
use nih_plug::wrapper::state::ParamValue;
use std::collections::BTreeMap;

const FS: f64 = 44100.0;

fn run(c: &mut Core, shared: &Shared, p: &VoiceParams, events: &[Event], seconds: f64) -> Vec<f64> {
    let mut buf = [0.0f32; 256];
    let mut rms = Vec::new();
    for k in 0..(seconds * FS / 256.0) as usize {
        c.begin_block(p, Transport::default(), shared);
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
fn the_traits_turn_while_a_note_sounds_and_a_size_rebuilds_only_in_silence() {
    let shared = Shared::default();
    let settings = Settings { mode: Mode::Play, body: BodyMix::FEMALE, ..Default::default() };
    let prepared = Prepared::of(&settings, &shared);
    shared.restart(FS);
    let plain = VoiceParams::default();
    let mut c = Core::new(FS, &settings, &prepared, plain, &shared);
    shared.adopt(prepared);
    let held = run(&mut c, &shared, &plain, &[Event::NoteOn { midi: 60, velocity: 96.0, channel: 0 }], 0.4);
    let level = held[held.len() - 20..].iter().sum::<f64>() / 20.0;
    assert!(level > 0.01, "the note sounds ({level})");
    let clock = c.engine().clock();

    // folds, open phase and leak: live, no rebuild wanted
    let p = VoiceParams { folds: 25.0, open: -6.0, nasal: 0.12, ..plain };
    let turned = run(&mut c, &shared, &p, &[], 0.3);
    let b = c.engine().info().body;
    assert_eq!((b.folds, b.open, b.nasal, b.female), (25.0, -6.0, 0.12, 1.0));
    assert!(c.engine().clock() > clock + 0.29, "the voice was replaced");
    assert!(turned.iter().all(|&r| r > 0.3 * level), "the note dropped out while the traits turned");
    assert!(!c.engine().wants_rebuild());
    run(&mut c, &shared, &p, &[], THROAT_REST);
    assert_eq!(c.wants_voice(), None, "nothing to rebuild for");

    // a new size: live too, and once rested a voice is asked for, which waits for silence
    let p = VoiceParams { size: 8.0, ..p };
    run(&mut c, &shared, &p, &[], 0.1);
    assert_eq!(c.engine().info().body.size, 8.0);
    assert!(c.engine().wants_rebuild());
    run(&mut c, &shared, &p, &[], THROAT_REST);
    let body = c.wants_voice().expect("a voice for the rested size");
    assert_eq!(body, BodyMix::FEMALE.with(VoiceTrait::Size, 8.0).with(VoiceTrait::Folds, 25.0).with(VoiceTrait::Open, -6.0).with(VoiceTrait::Nasal, 0.12));
    shared.send_throat_voice(Engine::prepare_voice(FS, body), body);
    let still = run(&mut c, &shared, &p, &[], 0.3);
    assert!(still.iter().all(|&r| r > 0.3 * level), "the rebuild cut the note");
    assert!(c.engine().wants_rebuild());
    run(&mut c, &shared, &p, &[Event::NoteOff { midi: 60 }], 2.0);
    assert!(!c.engine().wants_rebuild(), "the rebuilt voice wasn't installed");
    assert_eq!(c.engine().info().body, body);
}

#[test]
fn a_new_core_builds_its_voice_for_the_trait_parameters() {
    let shared = Shared::default();
    let settings = Settings::default();
    let prepared = Prepared::of(&settings, &shared);
    shared.restart(FS);
    let c = Core::new(FS, &settings, &prepared, VoiceParams { size: -12.0, nasal: 0.3, ..VoiceParams::default() }, &shared);
    let b = c.engine().info().body;
    assert_eq!((b.size, b.nasal), (-12.0, 0.3));
    assert!(!c.engine().wants_rebuild());
}

#[test]
fn the_trait_parameters_say_when_they_are_experimental() {
    let text = |t: VoiceTrait, v: f32| {
        let p = trait_param(t);
        p.normalized_value_to_string(p.preview_normalized(v), true)
    };
    assert_eq!(text(VoiceTrait::Size, 0.0), "0 %");
    assert_eq!(text(VoiceTrait::Size, -10.0), "-10 %");
    assert_eq!(text(VoiceTrait::Size, 20.0), "+20 % (experimental)");
    assert_eq!(text(VoiceTrait::Folds, 15.0), "+15 %");
    assert_eq!(text(VoiceTrait::Open, -12.0), "-12 pt (experimental)");
    assert_eq!(text(VoiceTrait::Nasal, 0.12), "0.12 cm2");
    assert_eq!(text(VoiceTrait::Nasal, 0.45), "0.45 cm2 (experimental)");
    assert_eq!(text(VoiceTrait::Throat, 1.2), "+1.2 cm");
    for t in VoiceTrait::ALL {
        let p = trait_param(t);
        let (lo, hi) = t.spec().range;
        assert!((p.preview_plain(0.0) - lo as f32).abs() < 1e-5 && (p.preview_plain(1.0) - hi as f32).abs() < 1e-5);
        assert_eq!(p.default_plain_value(), 0.0);
        let s = text(t, hi as f32);
        let back = p.preview_plain(p.string_to_normalized_value(&s).unwrap_or_else(|| panic!("{s}")));
        assert!((back - hi as f32).abs() < 1e-4, "{s} -> {back}");
        assert!(p.string_to_normalized_value("nan").is_none());
    }
}

#[test]
fn a_project_from_before_the_traits_sounds_as_it_did() {
    // whatever this instance was set to, a project that doesn't name the traits gets the body's own
    let settings = r#"{"version":3,"body":{"female":0.5,"child":0,"throat":0},"mode":"sing"}"#;
    let mut old = PluginState { version: "0.2.3".into(), params: BTreeMap::from([("throat".to_string(), ParamValue::F32(1.0))]), fields: BTreeMap::from([("settings".to_string(), settings.to_string())]) };
    Chimera::filter_state(&mut old);
    for id in ["size", "folds", "open", "nasal"] {
        assert!(matches!(old.params.get(id), Some(ParamValue::F32(v)) if *v == 0.0), "{id}: {:?}", old.params.get(id));
    }
    assert!(matches!(old.params.get("throat"), Some(ParamValue::F32(v)) if *v == 1.0));
    // one saved with them keeps them
    let mut new = PluginState { version: "0.2.3".into(), params: BTreeMap::from([("size".to_string(), ParamValue::F32(-7.0))]), fields: BTreeMap::new() };
    Chimera::filter_state(&mut new);
    assert!(matches!(new.params.get("size"), Some(ParamValue::F32(v)) if *v == -7.0));
}
