//! The throat as a live control: turned while the voice sounds it changes the playing voice's
//! pharynx in place (no new network), its formants move the right way, and every setting the
//! dial reaches, realistic or experimental, keeps its sections within the time step (the levels at
//! every device rate: `the_voice_holds_at_the_throats_extremes_at_any_rate` in tests/engine.rs).
use chimera::airway::frequency::{find_peaks, transfer_function};
use chimera::anatomy::human::{ArticKey, ArticPatch, BodyMix, NEUTRAL};
use chimera::engine::Engine;
use chimera::voice::human_airway::HumanAirway;

/// The first three formants of the voice's airway as it stands (neutral tract, glottis to lips).
fn formants(air: &HumanAirway) -> Vec<f64> {
    let el = air.net.linear_elements();
    let freqs: Vec<f64> = (0..360).map(|i| 60.0 * (8000.0f64 / 60.0).powf(i as f64 / 359.0)).collect();
    let h = transfer_function(&el, air.pharynx.first_node(), &freqs, &[air.glottis_port]);
    find_peaks(&freqs, &h.mag, 150.0).iter().map(|p| p.freq).take(3).collect()
}

fn run(e: &mut Engine, seconds: f64) -> Vec<f32> {
    let mut out = vec![0.0f32; (seconds * e.sample_rate) as usize];
    for chunk in out.chunks_mut(128) {
        e.render(chunk);
    }
    out
}

#[test]
fn a_throat_turned_live_moves_the_formants_without_a_new_voice() {
    let mut e = Engine::new(48000.0);
    e.set_gate(1.0);
    run(&mut e, 0.3);
    let (n_ph, base) = (e.info().n_ph, formants(&e.voice().airway));
    for (throat, lower) in [(3.0, true), (-1.5, false), (6.0, true)] {
        let clock = e.clock();
        e.set_throat(throat);
        assert_eq!(e.info().body.throat, throat);
        let out = run(&mut e, 0.4);
        assert!(out.iter().all(|x| x.is_finite()));
        // the same voice: its clock ran on (a new one starts from zero) and its network is the one it had
        assert!(e.clock() > clock + 0.39, "throat {throat}: the voice was replaced");
        assert_eq!(e.info().n_ph, n_ph);
        assert!(e.voice().pharynx_settled(), "throat {throat}: still gliding after 0.4 s");
        let f = formants(&e.voice().airway);
        eprintln!("throat {throat:+} live: formants {f:?} (at 0: {base:?})");
        for i in 0..3 {
            assert!(if lower { f[i] < base[i] } else { f[i] > base[i] }, "throat {throat}: F{} {} -> {}", i + 1, base[i], f[i]);
        }
    }
    // back to 0: the pharynx returns exactly to the one the voice was built with
    e.set_throat(0.0);
    run(&mut e, 0.4);
    assert_eq!(e.voice().airway.body.pharynx, BodyMix::MALE.body().pharynx);
    assert!(!e.wants_rebuild());
}

#[test]
fn the_glide_takes_tens_of_milliseconds_not_a_step() {
    let mut e = Engine::new(48000.0);
    e.set_gate(1.0);
    run(&mut e, 0.3);
    let from = e.voice().airway.body.pharynx;
    e.set_throat(BodyMix::THROAT_RANGE.1);
    let to = e.voice().pharynx_target();
    run(&mut e, 0.01);
    let part = (e.voice().airway.body.pharynx - from) / (to - from);
    assert!(part > 0.1 && part < 0.5, "after 10 ms the pharynx is {part:.2} of the way");
    run(&mut e, 0.3);
    assert!(e.voice().pharynx_settled());
}

#[test]
fn a_voice_wants_rebuilding_only_when_its_sections_no_longer_fit() {
    let mut e = Engine::new(48000.0);
    let n_ph = e.info().n_ph;
    for t in [0.05, -0.05] {
        e.set_throat(t);
        assert_eq!(e.wants_rebuild(), e.voice().pharynx_nodes(BodyMix::with_throat(0.0, 0.0, t).body()) != n_ph);
    }
    // far shorter: a voice for it has fewer sections (the playing one stretches its pharynx)
    e.set_throat(BodyMix::THROAT_RANGE.0);
    assert!(e.wants_rebuild());
    // the rebuilt voice fits, and keeps the pitch: a new throat is the same person
    e.set_source(&chimera::voice::human_voice::SourcePatch::f0(150.0));
    let body = e.info().body;
    let mut v = Engine::prepare_voice(48000.0, body);
    e.install_voice(&mut v, body);
    assert!(!e.wants_rebuild());
    assert_eq!(e.voice().source.f0, 150.0);
    assert_eq!(e.info().body.throat, BodyMix::THROAT_RANGE.0);
}

#[test]
fn experimental_throats_are_marked_and_clamped() {
    let (lo, hi) = BodyMix::THROAT_REALISTIC;
    assert!(BodyMix::THROAT_RANGE.0 < lo && BodyMix::THROAT_RANGE.1 > hi);
    assert!(!BodyMix::throat_experimental(lo) && !BodyMix::throat_experimental(hi) && !BodyMix::throat_experimental(0.0));
    assert!(BodyMix::throat_experimental(lo - 0.1) && BodyMix::throat_experimental(hi + 0.1));
    assert_eq!(BodyMix::with_throat(0.0, 0.0, 99.0).throat, BodyMix::THROAT_RANGE.1);
    assert_eq!(BodyMix::with_throat(0.0, 0.0, -99.0).throat, BodyMix::THROAT_RANGE.0);
    // the pharynx never folds away: a child's -3 cm stops at PHARYNX_MIN of the template
    use chimera::anatomy::human::PHARYNX_MIN;
    assert_eq!(BodyMix::with_throat(0.0, 1.0, BodyMix::THROAT_RANGE.0).body().pharynx, PHARYNX_MIN);
    // the formants keep falling as the throat grows, all the way out
    let mut last = f64::INFINITY;
    for t in [BodyMix::THROAT_RANGE.0, lo, 0.0, hi, BodyMix::THROAT_RANGE.1] {
        let mut air = HumanAirway::new(96000.0, BodyMix::with_throat(0.0, 0.0, t).body());
        air.apply(&NEUTRAL, 0.0);
        let f1 = formants(&air)[0];
        assert!(f1 < last, "throat {t}: F1 {f1} after {last}");
        last = f1;
    }
}

#[test]
fn no_throat_or_pose_puts_a_section_under_the_time_step() {
    // as the issue #50 guard (tests/engine.rs), for the throat's extremes: built for them, and
    // turned there live in a voice built for the body's own throat
    for (f, c) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)] {
        for fs in [64000.0, 66150.0, 88200.0, 96000.0] {
            for t in [BodyMix::THROAT_RANGE.0, BodyMix::THROAT_REALISTIC.0, BodyMix::THROAT_RANGE.1] {
                let body = BodyMix::with_throat(f, c, t).body();
                let mut built = HumanAirway::new(fs, body);
                let mut live = HumanAirway::new(fs, BodyMix::new(f, c).body());
                live.set_pharynx(body.pharynx);
                for air in [&mut built, &mut live] {
                    for tb_y in [0.0, 2.0, 5.67, 8.0] {
                        for larynx in [-1.6, 1.6] {
                            let mut a = NEUTRAL;
                            a.tb_y = tb_y;
                            a.lip_prot = -0.2;
                            a.larynx = larynx;
                            air.apply(&a, 0.0);
                            let cfl = air.net.check_cfl();
                            assert!(cfl <= 0.971, "female {f} child {c} throat {t} at {fs} Hz, tbY {tb_y} larynx {larynx}: Courant number {cfl:.3}");
                        }
                    }
                }
            }
        }
    }
    // and the voice off in the issue #50 pose with the shortest throat stays silent
    let pose = ArticPatch::default().with(ArticKey::LipAp, 2.4).with(ArticKey::LipProt, -0.2).with(ArticKey::TbX, 3.75).with(ArticKey::TbY, 2.0).with(ArticKey::Larynx, 1.6).with(ArticKey::Velum, 1.4);
    let mut e = Engine::new(48000.0);
    e.set_artic(&pose, None);
    e.set_throat(BodyMix::THROAT_RANGE.0);
    let out = run(&mut e, 1.5);
    let peak = out[48000..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(peak < 1e-3, "voice off, shortest throat, issue #50 pose: peak {peak}");
}
