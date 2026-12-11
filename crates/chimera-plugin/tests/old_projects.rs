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
