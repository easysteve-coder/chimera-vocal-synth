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
