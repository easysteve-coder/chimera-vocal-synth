//! A person's voice traits (`VoiceTrait`, on `BodyMix`): each is the body's own at 0, moves the
//! model the way its physiology says, turns live in the sounding voice (a glide, no new network),
//! asks for a rebuild only where the network itself would differ, and keeps every section within
//! the time step at its extremes (the levels at every device rate:
//! `the_voice_holds_at_the_traits_extremes_at_any_rate` in tests/engine.rs).
use chimera::airway::frequency::{find_peaks, transfer_function};
use chimera::anatomy::human::{ArticKey, ArticPatch, BodyMix, NEUTRAL, VoiceTrait};
use chimera::engine::Engine;
use chimera::phonetics::planner::vowel_table;
use chimera::voice::human_airway::HumanAirway;

fn formants(air: &HumanAirway) -> Vec<f64> {
    let el = air.net.linear_elements();
    let freqs: Vec<f64> = (0..360).map(|i| 60.0 * (8000.0f64 / 60.0).powf(i as f64 / 359.0)).collect();
    let h = transfer_function(&el, air.pharynx.first_node(), &freqs, &[air.glottis_port]);
    find_peaks(&freqs, &h.mag, 150.0).iter().map(|p| p.freq).take(3).collect()
}

fn vowel_formants(b: BodyMix, body_name: &str, v: &str) -> Vec<f64> {
    let mut air = HumanAirway::new(96000.0, b.body());
    air.apply(&vowel_table()[body_name][v].artic.apply_to(&NEUTRAL), 0.0);
    air.net.snap_to_targets();
    formants(&air)
}

fn run(e: &mut Engine, seconds: f64) -> Vec<f32> {
    let mut out = vec![0.0f32; (seconds * e.sample_rate) as usize];
    for chunk in out.chunks_mut(128) {
        e.render(chunk);
    }
    out
}

fn rms_db(x: &[f32]) -> f64 {
    10.0 * (x.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / x.len() as f64).log10()
}

#[test]
fn every_trait_at_zero_is_the_body_itself() {
    for b in [BodyMix::MALE, BodyMix::FEMALE, BodyMix::CHILD, BodyMix::new(0.4, 0.3)] {
        let all_zero = VoiceTrait::ALL.iter().fold(b, |b, &t| b.with(t, 0.0));
        assert_eq!(all_zero.body(), b.body());
        assert_eq!(b.with(VoiceTrait::Size, 7.0).plain(), b);
    }
    // a body without traits serializes as it did before them, and one with them round-trips
    assert_eq!(serde_json::to_string(&BodyMix::FEMALE).unwrap(), r#"{"female":1.0,"child":0.0,"throat":0.0}"#);
    let b = BodyMix::new(0.2, 0.1).with(VoiceTrait::Size, -5.0).with(VoiceTrait::Nasal, 0.08);
    assert_eq!(serde_json::from_str::<BodyMix>(&serde_json::to_string(&b).unwrap()).unwrap(), b);
    // what a JSON leaves out is 0; what it overdoes is clamped
    let read: BodyMix = serde_json::from_str(r#"{"female":1,"size":99,"open":-3}"#).unwrap();
    assert_eq!((read.size, read.open, read.folds, read.throat), (VoiceTrait::Size.spec().range.1, -3.0, 0.0, 0.0));
}

#[test]
fn ranges_hold_the_realistic_part_and_mark_the_rest() {
    for t in VoiceTrait::ALL {
        let s = t.spec();
        assert_eq!(VoiceTrait::from_id(s.id), Some(t));
        assert!(s.range.0 <= s.realistic.0 && s.realistic.0 <= 0.0 && 0.0 <= s.realistic.1 && s.realistic.1 < s.range.1, "{}", s.id);
        assert!(!t.experimental(0.0) && !t.experimental(s.realistic.0) && !t.experimental(s.realistic.1));
        assert!(t.experimental(s.range.1));
        assert_eq!(t.clamp(1e9), s.range.1);
        assert_eq!(t.clamp(-1e9), s.range.0);
        assert_eq!(t.clamp(f64::NAN), 0.0);
    }
}

#[test]
fn each_trait_moves_what_its_physiology_says() {
    for (name, b) in [("male", BodyMix::MALE), ("female", BodyMix::FEMALE), ("child", BodyMix::CHILD)] {
        // size: every formant of every vowel shifts by about the inverse of the size (the vowel's
        // shape, and so its identity, is kept); measured within 4 % of 1/1.1
        for v in ["ɑ", "i", "u"] {
            let (f, g) = (vowel_formants(b, name, v), vowel_formants(b.with(VoiceTrait::Size, 10.0), name, v));
            for i in 0..3 {
                let r = g[i] / f[i];
                assert!((r - 1.0 / 1.1).abs() < 0.04, "{name} /{v}/ size +10 %: F{} {:.0} -> {:.0} ({r:.3})", i + 1, f[i], g[i]);
            }
        }
        // the folds, the open phase and a sealed velum leave the tract alone
        for t in [VoiceTrait::Folds, VoiceTrait::Open] {
            assert_eq!(vowel_formants(b.with(t, t.spec().range.1), name, "ɑ"), vowel_formants(b, name, "ɑ"));
        }
    }
    // folds: a longer fold opens further, so more air flows: louder (measured +1.6..1.8 dB at +20 %)
    let level = |b: BodyMix| {
        let mut e = Engine::new(48000.0);
        e.set_body(b);
        e.set_artic(&vowel_table()["male"]["ɑ"].artic, Some(true));
        e.set_gate(1.0);
        rms_db(&run(&mut e, 1.2)[24000..])
    };
    let base = level(BodyMix::MALE);
    let longer = level(BodyMix::MALE.with(VoiceTrait::Folds, 20.0));
    let shorter = level(BodyMix::MALE.with(VoiceTrait::Folds, -20.0));
    assert!(longer > base + 1.0 && shorter < base - 1.0, "folds ±20 %: {shorter:.1} / {base:.1} / {longer:.1} dB");
    // open phase: folds apart for longer lift the first harmonic over the second (H1-H2, a
    // breathier, softer voice), and lose level; closed longer, the reverse
    let softer = level(BodyMix::MALE.with(VoiceTrait::Open, 10.0));
    let firmer = level(BodyMix::MALE.with(VoiceTrait::Open, -8.0));
    assert!(softer < base - 1.0 && firmer > base + 1.0, "open +10 / -8: {softer:.1} / {base:.1} / {firmer:.1} dB");
    // nasal: the velum's port stays open by the leak in a vowel (sealed at 0), and the nose
    // couples in: the vowel's transfer function gains the nasal tract's poles below F2
    let port = |leak: f64| {
        let mut e = Engine::new(48000.0);
        e.set_body(BodyMix::MALE.with(VoiceTrait::Nasal, leak));
        e.set_artic(&vowel_table()["male"]["ɑ"].artic, Some(true));
        e.set_gate(1.0);
        run(&mut e, 0.6);
        e.voice().airway.net.port_area[e.voice().airway.velum_port]
    };
    assert_eq!(port(0.0), 0.0);
    assert!((port(0.15) - 0.15).abs() < 1e-9, "velum port {} with a 0.15 cm² leak", port(0.15));
    let (oral, nasal) = (vowel_formants(BodyMix::MALE, "male", "ɑ"), vowel_formants(BodyMix::MALE.with(VoiceTrait::Nasal, 0.2), "male", "ɑ"));
    assert!(nasal[1] < 0.8 * oral[1], "/ɑ/ with a 0.2 cm² leak: peaks {nasal:?}, sealed {oral:?}");
}

#[test]
fn a_trait_turned_live_glides_in_the_same_voice() {
    let mut e = Engine::new(48000.0);
    e.set_gate(1.0);
    run(&mut e, 0.3);
    let (n_ph, n_or) = (e.info().n_ph, e.info().n_or);
    let base = formants(&e.voice().airway);
    let clock = e.clock();
    e.set_trait(VoiceTrait::Size, 12.0);
    assert_eq!(e.info().body.size, 12.0);
    let to = e.voice().body_target().scale;
    run(&mut e, 0.01);
    let part = (e.voice().airway.body.scale - 1.0) / (to - 1.0);
    assert!(part > 0.1 && part < 0.5, "after 10 ms the size is {part:.2} of the way");
    let out = run(&mut e, 0.4);
    assert!(out.iter().all(|x| x.is_finite()));
    assert!(e.clock() > clock + 0.4, "the voice was replaced");
    assert_eq!((e.info().n_ph, e.info().n_or), (n_ph, n_or));
    assert!(e.voice().body_settled());
    let f = formants(&e.voice().airway);
    for i in 0..3 {
        assert!(f[i] < 0.95 * base[i], "size +12 % live: F{} {} -> {}", i + 1, base[i], f[i]);
    }
    // the folds, open phase and leak turn the same way; the pitch is the person's and stays
    let f0 = e.voice().source.f0;
    for (t, x) in [(VoiceTrait::Folds, 30.0), (VoiceTrait::Open, -10.0), (VoiceTrait::Nasal, 0.3)] {
        e.set_trait(t, x);
        run(&mut e, 0.4);
        assert!(e.voice().body_settled(), "{t:?} still gliding");
        assert_eq!(e.info().body.get(t), x);
    }
    let b = e.voice().airway.body;
    let want = BodyMix::MALE.with(VoiceTrait::Size, 12.0).with(VoiceTrait::Folds, 30.0).with(VoiceTrait::Open, -10.0).with(VoiceTrait::Nasal, 0.3).body();
    assert_eq!((b.scale, b.fold_length, b.open_phase, b.velum_leak), (want.scale, want.fold_length, want.open_phase, want.velum_leak));
    assert_eq!(e.voice().source.f0, f0);
    // all back to the body's own: exactly the voice it was built as
    e.set_traits(BodyMix::MALE);
    run(&mut e, 0.5);
    let b = e.voice().airway.body;
    assert_eq!(b, BodyMix::MALE.body());
    assert!(!e.wants_rebuild());
}

#[test]
fn only_a_new_size_or_pharynx_sections_ask_for_a_rebuild() {
    let mut e = Engine::new(48000.0);
    for (t, x) in [(VoiceTrait::Folds, -40.0), (VoiceTrait::Open, 15.0), (VoiceTrait::Nasal, 0.5)] {
        e.set_trait(t, x);
        assert!(!e.wants_rebuild(), "{t:?} {x}: the network is the same");
    }
    e.set_trait(VoiceTrait::Size, -8.0);
    assert!(e.wants_rebuild());
    // the rebuilt voice is built for every trait, and keeps the pitch: the same person
    e.set_source(&chimera::voice::human_voice::SourcePatch::f0(140.0));
    let body = e.info().body;
    let mut v = Engine::prepare_voice(48000.0, body);
    e.install_voice(&mut v, body);
    assert!(!e.wants_rebuild());
    assert_eq!(e.voice().source.f0, 140.0);
    assert_eq!(e.voice().airway.built, body.body());
    assert_eq!(e.info().body, body);
}

#[test]
fn a_live_size_comes_close_to_a_voice_built_for_it() {
    // the tract's own tubes carry the size live; a rebuild adds the trachea, the nose and the
    // ports at the new size, and sections that fit a smaller tract (the live one is stretched
    // where its sections are too many for it, as a shortened throat is: at -25 % its F1 read 709
    // Hz for the built voice's 770). Over the realistic range and up, the formants (glottis to
    // lips) agree within 3 %.
    for x in [-10.0, 10.0, 30.0] {
        let b = BodyMix::FEMALE.with(VoiceTrait::Size, x).body();
        let mut built = HumanAirway::new(96000.0, b);
        let mut live = HumanAirway::new(96000.0, BodyMix::FEMALE.body());
        live.set_live(b);
        for air in [&mut built, &mut live] {
            air.apply(&NEUTRAL, 0.0);
            air.net.snap_to_targets();
        }
        let (fb, fl) = (formants(&built), formants(&live));
        for i in 0..3 {
            assert!((fl[i] / fb[i] - 1.0).abs() < 0.03, "size {x}: F{} built {:.0}, live {:.0}", i + 1, fb[i], fl[i]);
        }
    }
}

#[test]
fn no_trait_puts_a_section_under_the_time_step() {
    // as the throat's guard (tests/throat.rs): every body, the device rates' airway rates, the
    // size and throat extremes together (the shortest and longest tubes), built and turned live
    let extremes = [(-25.0, -3.0), (-25.0, 8.0), (30.0, -3.0), (30.0, 8.0)];
    for (f, c) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)] {
        for fs in [64000.0, 66150.0, 88200.0, 96000.0] {
            for (size, throat) in extremes {
                let body = BodyMix::new(f, c).with(VoiceTrait::Size, size).with(VoiceTrait::Throat, throat).with(VoiceTrait::Nasal, 0.6).body();
                let mut built = HumanAirway::new(fs, body);
                let mut live = HumanAirway::new(fs, BodyMix::new(f, c).body());
                live.set_live(body);
                for air in [&mut built, &mut live] {
                    for tb_y in [0.0, 2.0, 5.67, 8.0] {
                        for larynx in [-1.6, 1.6] {
                            let mut a = NEUTRAL;
                            a.tb_y = tb_y;
                            a.lip_prot = -0.2;
                            a.larynx = larynx;
                            air.apply(&a, 0.0);
                            let cfl = air.net.check_cfl();
                            assert!(cfl <= 0.971, "female {f} child {c} size {size} throat {throat} at {fs} Hz, tbY {tb_y} larynx {larynx}: Courant number {cfl:.3}");
                        }
                    }
                }
            }
        }
    }
    // and the voice off in the issue #50 pose at the smallest size stays silent
    let pose = ArticPatch::default().with(ArticKey::LipAp, 2.4).with(ArticKey::LipProt, -0.2).with(ArticKey::TbX, 3.75).with(ArticKey::TbY, 2.0).with(ArticKey::Larynx, 1.6).with(ArticKey::Velum, 1.4);
    let mut e = Engine::new(48000.0);
    e.set_artic(&pose, None);
    e.set_trait(VoiceTrait::Size, -25.0);
    e.set_trait(VoiceTrait::Throat, -3.0);
    let out = run(&mut e, 1.5);
    let peak = out[48000..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(peak < 1e-3, "voice off, smallest tract, issue #50 pose: peak {peak}");
}
