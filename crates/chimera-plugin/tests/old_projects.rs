//! A project saved before the ways of singing loads them at 0 %, whatever the instance held.
use chimera_plugin::Chimera;
use nih_plug::prelude::*;
use nih_plug::wrapper::state::ParamValue;
use std::collections::BTreeMap;

#[test]
fn an_old_project_sings_plainly() {
    let mut old = PluginState { version: "0.2.0".into(), params: BTreeMap::from([("breathy".to_string(), ParamValue::F32(0.3))]), fields: BTreeMap::new() };
    Chimera::filter_state(&mut old);
    for id in ["whisper", "falsetto", "belt", "scream", "chaos", "growl"] {
        assert!(matches!(old.params.get(id), Some(ParamValue::F32(v)) if *v == 0.0), "{id}");
    }
    assert!(matches!(old.params.get("breathy"), Some(ParamValue::F32(v)) if *v == 0.3));
    // a project that has them keeps them
    let mut new = PluginState { version: "0.2.1".into(), params: BTreeMap::from([("scream".to_string(), ParamValue::F32(0.7))]), fields: BTreeMap::new() };
    Chimera::filter_state(&mut new);
    assert!(matches!(new.params.get("scream"), Some(ParamValue::F32(v)) if *v == 0.7));
}

/// A project saved before Legato and the envelopes loads them as it sang: no legato, the vibrato
/// blooming as by default, the styles standing still.
#[test]
fn an_old_project_loads_without_legato_or_envelopes() {
    let mut old = PluginState { version: "0.2.0".into(), params: BTreeMap::new(), fields: BTreeMap::new() };
    Chimera::filter_state(&mut old);
    let f = |id: &str| match old.params.get(id) {
        Some(ParamValue::F32(v)) => *v,
        _ => panic!("{id} missing"),
    };
    let b = |id: &str| match old.params.get(id) {
        Some(ParamValue::Bool(v)) => *v,
        _ => panic!("{id} missing"),
    };
    assert_eq!((f("legato"), f("vibrato_delay"), f("vibrato_rise"), f("env_delay"), f("env_rise")), (0.0, -0.08, 0.3, 0.0, 0.0));
    assert_eq!(["env_whisper", "env_falsetto", "env_belt", "env_scream", "env_chaos", "env_growl"].map(b), [false, false, false, true, true, true]);
    // a project that has them keeps them
    let mut new = PluginState { version: "0.2.1".into(), params: BTreeMap::from([("env_delay".to_string(), ParamValue::F32(0.4)), ("env_scream".to_string(), ParamValue::Bool(false))]), fields: BTreeMap::new() };
    Chimera::filter_state(&mut new);
    assert!(matches!(new.params.get("env_delay"), Some(ParamValue::F32(v)) if *v == 0.4));
    assert!(matches!(new.params.get("env_scream"), Some(ParamValue::Bool(false))));
}

/// The two "version 2"s meet: upstream's (posture already in host parameters, `Settings.artic`
/// empty) and this fork's own before the upstream merge (the throat a parameter, the posture still
/// in `Settings.artic`). Both, and this fork's 0.2.1-de1 (version 1, throat in `body.throat`),
/// load with their posture and throat, and say version 3 afterwards.
#[test]
fn every_kind_of_old_project_keeps_its_posture_and_throat() {
    let f = |s: &PluginState, id: &str| match s.params.get(id) {
        Some(ParamValue::F32(v)) => *v,
        other => panic!("{id}: {other:?}"),
    };
    let version = |s: &PluginState| serde_json::from_str::<serde_json::Value>(&s.fields["settings"]).unwrap()["version"].as_u64();
    // fork 0.2.1-de1: version 1, the jaw in `artic`, the throat in the body
    let de1 = r#"{"version":1,"lyrics":"Sonne","lang":"de","body":{"female":0.0,"child":0.0,"throat":1.5},"mode":"play","artic":{"jaw":1.4,"lipWidth":0.2}}"#;
    let mut s = PluginState { version: "0.2.1".into(), params: BTreeMap::new(), fields: BTreeMap::from([("settings".to_string(), de1.to_string())]) };
    Chimera::filter_state(&mut s);
    assert!((f(&s, "jaw") - 1.4).abs() < 1e-6 && (f(&s, "rounding") - 0.8).abs() < 1e-6 && (f(&s, "throat") - 1.5).abs() < 1e-6);
    assert_eq!(f(&s, "bend_range"), 2.0);
    assert_eq!(version(&s), Some(3));
    assert!(s.fields["settings"].contains(r#""lang":"de""#));
    // this fork's own version 2: the throat a parameter, the jaw still in `artic`
    let fork2 = r#"{"version":2,"body":{"female":0.0,"child":0.0,"throat":0.0},"mode":"play","artic":{"jaw":1.1}}"#;
    let mut s = PluginState { version: "0.2.1".into(), params: BTreeMap::from([("throat".to_string(), ParamValue::F32(-1.0))]), fields: BTreeMap::from([("settings".to_string(), fork2.to_string())]) };
    Chimera::filter_state(&mut s);
    assert!((f(&s, "jaw") - 1.1).abs() < 1e-6, "jaw {}", f(&s, "jaw"));
    assert_eq!(f(&s, "throat"), -1.0);
    assert_eq!(version(&s), Some(3));
    // upstream 0.2.3: version 2, the jaw a parameter, a bend range, no throat anywhere
    let up = r#"{"version":2,"body":{"female":0.0,"child":0.0},"mode":"play","artic":{}}"#;
    let mut s = PluginState { version: "0.2.3".into(), params: BTreeMap::from([("jaw".to_string(), ParamValue::F32(2.0)), ("bend_range".to_string(), ParamValue::F32(12.0))]), fields: BTreeMap::from([("settings".to_string(), up.to_string())]) };
    Chimera::filter_state(&mut s);
    assert_eq!(f(&s, "jaw"), 2.0);
    assert_eq!(f(&s, "bend_range"), 12.0);
    assert_eq!(f(&s, "throat"), 0.0);
    assert_eq!(f(&s, "scream"), 0.0);
    assert_eq!(version(&s), Some(3));
}
