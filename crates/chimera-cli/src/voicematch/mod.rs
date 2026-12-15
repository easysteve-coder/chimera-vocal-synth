//! `chimera match`: find the body blend and voice traits (and with `--source` the breathiness,
//! pressed and roughness) with which CHIMERA's sustained vowels measure like a recording's, and
//! write them as a voice preset with a report. Analysis by synthesis over the physical model: it
//! matches size, colour and voice quality, not the person's prosody or accent (it is no voice
//! clone). See docs/matching.md.
//!
//! `chimera match identify` checks the method on CHIMERA voices with known settings.

pub mod features;
pub mod fit;
pub mod tsp;

use crate::js::fixed;
use crate::{Ctx, FS};
use chimera::anatomy::human::{BodyMix, VoiceTrait};
use chimera::engine::default_f0;
use chimera::math::Rng;
use chimera::phonetics::planner::vowel_table;
use chimera::voice::human_voice::SourcePatch;
use features::{AFS, Opts, SpeechMeas, VowelMeas, measure_speech, measure_vowel, median, percentile, prepare, track};
use fit::{Eval, Fit, Ident, Knob, QUALITY_NAMES, Target, identify, knobs, sing_vowel, voice_of};
use std::fmt::Write as _;
use std::time::Instant;

/// The default renders per fit: about a minute and a half with five vowels on five threads.
const BUDGET: usize = 160;
/// With `--source`: half for the body and traits, half for all nine knobs.
const BUDGET_SOURCE: usize = 240;
/// A sustained vowel is voiced this long at least (s), its pitch within this many semitones (its
/// 10th to 90th percentile): speech's intonation moves more.
const MIN_VOWEL_SECS: f64 = 0.6;
const MAX_VOWEL_SPREAD_ST: f64 = 3.0;
/// The steady middle of a vowel: this share cut from each end, and at most this long (s).
const TRIM: f64 = 0.2;
const MAX_STEADY_SECS: f64 = 1.5;

/// The vowels' labels as CHIMERA's symbols: a label is its own symbol when the calibrated table has
/// it (`a e i o u`, or any IPA vowel CHIMERA sings).
fn vowel_symbols(list: &str) -> Result<Vec<(String, String)>, String> {
    let table = &vowel_table()["male"];
    let mut out = Vec::new();
    for l in list.split(',').map(str::trim).filter(|l| !l.is_empty()) {
        if !table.contains_key(l) {
            let have: Vec<&str> = table.keys().map(String::as_str).collect();
            return Err(format!("--vowels: CHIMERA has no calibrated vowel {l:?}; have {}", have.join(" ")));
        }
        out.push((l.to_string(), l.to_string()));
    }
    if out.is_empty() {
        return Err("--vowels: no vowel given".into());
    }
    Ok(out)
}

/// What the recording gave: its sustained vowels' measures (in the order sung), where they were,
/// connected speech's measures (whatever is voiced after the last vowel), and what looked wrong.
pub struct Recording {
    pub targets: Vec<Target>,
    pub spans: Vec<(f64, f64)>,
    pub speech: Option<SpeechMeas>,
    pub opts: Opts,
    pub secs: f64,
    pub rate: f64,
    pub warnings: Vec<String>,
}

/// Find the sustained vowels in a recording (`x` at `fs`): the first long, steady voiced runs, one
/// per label, in order.
pub fn analyse(x: &[f64], fs: f64, labels: &[(String, String)]) -> Result<Recording, String> {
    let y = prepare(x, fs);
    let tr = track(&y);
    let mut warnings = Vec::new();
    let mut vowel_runs = Vec::new();
    for (a, b) in tr.runs((MIN_VOWEL_SECS / 0.01) as usize) {
        let st: Vec<f64> = tr.f0[a..b].iter().filter(|&&f| f > 0.0).map(|f| 12.0 * f.log2()).collect();
        let spread = percentile(&st, 0.9) - percentile(&st, 0.1);
        if spread <= MAX_VOWEL_SPREAD_ST {
            vowel_runs.push((a, b));
        }
        if vowel_runs.len() == labels.len() {
            break;
        }
    }
    if vowel_runs.len() < labels.len() {
        let found: Vec<String> = vowel_runs.iter().map(|&(a, b)| format!("{}–{} s", fixed(tr.t(a), 2), fixed(tr.t(b), 2))).collect();
        return Err(format!(
            "found {} sustained vowel(s) where {} were asked for ({}): each wants at least {MIN_VOWEL_SECS} s held on one pitch, with a pause between them; or name fewer with --vowels",
            vowel_runs.len(),
            labels.len(),
            if found.is_empty() { "none".to_string() } else { found.join(", ") }
        ));
    }
    let mut f0s: Vec<f64> = vowel_runs.iter().flat_map(|&(a, b)| tr.f0[a..b].iter().copied().filter(|&f| f > 0.0)).collect();
    let opts = Opts::for_f0(median(&mut f0s));
    let mut targets = Vec::new();
    let mut spans = Vec::new();
    for (&(a, b), (label, ipa)) in vowel_runs.iter().zip(labels) {
        let (t0, t1) = (tr.t(a), tr.t(b));
        let cut = (TRIM * (t1 - t0)).max(0.15);
        let (mut s0, mut s1) = (t0 + cut, t1 - cut);
        if s1 - s0 > MAX_STEADY_SECS {
            let mid = 0.5 * (s0 + s1);
            (s0, s1) = (mid - 0.5 * MAX_STEADY_SECS, mid + 0.5 * MAX_STEADY_SECS);
        }
        let seg = &y[(s0 * AFS) as usize..((s1 * AFS) as usize).min(y.len())];
        let meas = measure_vowel(seg, &opts);
        if meas.formants.iter().take(2).any(|f| !f.is_finite()) {
            warnings.push(format!("/{label}/ at {}–{} s: F1 or F2 not found", fixed(t0, 2), fixed(t1, 2)));
        }
        targets.push(Target { label: label.clone(), ipa: ipa.clone(), meas });
        spans.push((t0, t1));
    }
    warnings.extend(check_labels(&targets));
    let after = vowel_runs.last().map_or(0, |r| r.1);
    let voiced = tr.voiced();
    let frames: Vec<usize> = (after..tr.f0.len()).filter(|&k| voiced[k]).collect();
    let speech = measure_speech(&y, &tr, &frames);
    Ok(Recording { targets, spans, speech, opts, secs: x.len() as f64 / fs, rate: fs, warnings })
}

/// Whether the vowels found look like the labels they were given (the order sung): /i/ has the
/// highest F2, /u/ a lower F2 than /i/ and /e/, /a/ the highest F1. Only below 200 Hz: above it
/// LPC follows the harmonics (a 238 Hz /i/ read F1 471, F2 967), which doesn't harm the fit (CHIMERA
/// is read the same way) but would make this check cry wolf.
fn check_labels(t: &[Target]) -> Vec<String> {
    if median(&mut t.iter().map(|x| x.meas.f0).collect::<Vec<_>>()) >= 200.0 {
        return Vec::new();
    }
    let get = |l: &str| t.iter().find(|x| x.label == l).map(|x| x.meas.formants);
    let mut w = Vec::new();
    let say = |w: &mut Vec<String>, s: &str| w.push(format!("{s}: were the vowels sung in the order of --vowels?"));
    if let (Some(i), Some(a)) = (get("i"), get("a")) {
        if !(i[1] > a[1]) {
            say(&mut w, "/i/'s F2 is not above /a/'s");
        }
        if !(a[0] > i[0]) {
            say(&mut w, "/a/'s F1 is not above /i/'s");
        }
    }
    if let (Some(u), Some(i)) = (get("u"), get("i"))
        && !(u[1] < i[1])
    {
        say(&mut w, "/u/'s F2 is not below /i/'s");
    }
    w
}

/// The apparent vocal tract length (cm) from the formants' spacing: the least-squares ΔF with
/// Fi = (2i−1)/2 · ΔF over the vowels (Reby & McComb 2003), VTL = c / 2ΔF.
fn apparent_vtl(meas: &[VowelMeas]) -> f64 {
    let (mut num, mut den) = (0.0, 0.0);
    for m in meas {
        for (i, &f) in m.formants.iter().enumerate() {
            if f.is_finite() {
                let k = (2 * i + 1) as f64 / 2.0;
                num += k * f;
                den += k * k;
            }
        }
    }
    35000.0 / (2.0 * num / den)
}

/// A fitted voice: the knobs, the best evaluation, its identifiability, what it cost.
pub struct Matched {
    pub knobs: Vec<Knob>,
    pub best: Eval,
    pub start: Eval,
    pub ident: Ident,
    pub evals: usize,
    pub secs: f64,
    pub experimental: bool,
}

/// The speaker's typical pitch: their speech's median, else their vowels'.
fn speaker_f0(rec: &Recording) -> f64 {
    rec.speech.map(|s| s.f0_median).filter(|f| f.is_finite()).unwrap_or_else(|| median(&mut rec.targets.iter().map(|t| t.meas.f0).collect::<Vec<_>>()))
}

pub fn new_fit(rec: &Recording, knobs: Vec<Knob>, experimental: bool, jobs: usize) -> Fit {
    Fit::new(knobs, rec.targets.clone(), rec.opts, experimental, jobs, speaker_f0(rec))
}

/// Fit CHIMERA to a recording's vowels.
pub fn fit_recording(rec: &Recording, source: bool, experimental: bool, budget: usize, jobs: usize) -> Result<Matched, String> {
    let t = Instant::now();
    let mut fit = new_fit(rec, knobs(false), experimental, jobs);
    let mut evals = 0;
    // with the source's three knobs too, nine at once: Nelder–Mead from the bodies alone stopped at
    // 5–13 times the truth's cost on known voices. So the body and traits first, with half the
    // budget, then all nine from there.
    let first = if source { budget / 2 } else { budget };
    fit.run(first)?;
    let start = fit.evals[..5.min(fit.evals.len())].iter().min_by(|a, b| a.cost.total_cmp(&b.cost)).expect("evaluated").clone();
    if source {
        let ks = knobs(true);
        let body = fit.best();
        let x0: Vec<f64> = ks.iter().map(|k| fit.knobs.iter().position(|j| j == k).map_or(k.neutral(), |i| body.x[i])).collect();
        evals += fit.evals.len();
        fit = new_fit(rec, ks, experimental, jobs);
        fit.refine(&x0, budget - first)?;
    }
    let start = Eval { x: fit.knobs.iter().map(|k| knobs(false).iter().position(|j| j == k).map_or(k.neutral(), |i| start.x[i])).collect(), ..start };
    let best = fit.best();
    let evals = evals + fit.evals.len();
    let ident = identify(&mut fit)?;
    Ok(Matched { knobs: fit.knobs.clone(), best, start, ident, evals: evals + fit.knobs.len(), secs: t.elapsed().as_secs_f64(), experimental })
}

/// The preset: the body as the engine and the app read it (`BodyMix`), the source as a
/// `SourcePatch`, the same as the plugin's host parameters, and what the fit found.
pub fn preset_json(m: &Matched, rec: &Recording, name: &str) -> serde_json::Value {
    let (mix, src) = voice_of(&m.knobs, &m.best.x);
    let f0 = speaker_f0(rec);
    // on the dial's step, and printed as short as that (0.3, not 0.30000000000000004)
    let round = |x: f64, step: f64| {
        let digits = (-step.log10().floor()).max(0.0) as usize;
        format!("{:.digits$}", (x / step).round() * step).parse::<f64>().unwrap_or(0.0) + 0.0
    };
    let mut body = mix;
    body.female = round(body.female, 0.01);
    body.child = round(body.child, 0.01);
    for t in VoiceTrait::ALL {
        body = body.with(t, round(mix.get(t), t.spec().step));
    }
    let src = SourcePatch { f0: Some(round(f0, 0.1)), breathiness: src.breathiness.map(|x| round(x, 0.01)), tension: src.tension.map(|x| round(x, 0.01)), roughness: src.roughness.map(|x| round(x, 0.01)), ..SourcePatch::default() };
    let plugin = plugin_values(&body, &src);
    let mut fitted = serde_json::Map::new();
    for (i, k) in m.knobs.iter().enumerate() {
        fitted.insert(k.id().into(), serde_json::json!({ "value": m.best.x[i], "sd": finite_or_null(m.ident.sd[i]), "determined": determined(*k, m.ident.sd[i]) }));
    }
    serde_json::json!({
        "kind": VOICE_KIND,
        "version": VOICE_VERSION,
        "name": name,
        "body": body,
        "source": src,
        "plugin": plugin,
        "match": {
            "vowels": rec.targets.iter().map(|t| t.label.clone()).collect::<Vec<_>>(),
            "cost": m.best.cost,
            "renders": m.evals,
            "seconds": (m.secs * 10.0).round() / 10.0,
            "experimental": m.experimental,
            "fitted": fitted,
            "tract_cm": m.best.tract_cm,
        },
    })
}

/// What a voice file says it is; the app's LOAD VOICE refuses another kind or a newer version
/// (`src/ui/voiceFile.ts`).
pub const VOICE_KIND: &str = "chimera-voice";
pub const VOICE_VERSION: u32 = 1;

/// The voice under the plugin's host parameter IDs: the traits, and the source dials that are set.
pub fn plugin_values(body: &BodyMix, src: &SourcePatch) -> serde_json::Map<String, serde_json::Value> {
    let mut plugin = serde_json::Map::new();
    for t in VoiceTrait::ALL {
        plugin.insert(t.spec().id.into(), body.get(t).into());
    }
    for (id, v) in [("breathy", src.breathiness), ("pressed", src.tension), ("rough", src.roughness)] {
        if let Some(v) = v {
            plugin.insert(id.into(), v.into());
        }
    }
    plugin
}

fn finite_or_null(x: f64) -> serde_json::Value {
    if x.is_finite() { x.into() } else { serde_json::Value::Null }
}

/// How well the recording pins a knob: its standard deviation against its realistic span.
fn determined(k: Knob, sd: f64) -> &'static str {
    let (lo, hi) = k.bounds(false);
    let r = sd / (hi - lo);
    if !r.is_finite() || r > 0.4 {
        "poorly"
    } else if r > 0.15 {
        "partly"
    } else {
        "well"
    }
}

/// "male", "female 0.80", "male 0.40 · female 0.30 · child 0.30".
fn body_label(mix: BodyMix) -> String {
    if let Some(b) = mix.preset() {
        return b.as_str().into();
    }
    mix.weights().iter().filter(|(_, w)| *w > 0.005).map(|(b, w)| format!("{} {}", b.as_str(), fixed(*w, 2))).collect::<Vec<_>>().join(" · ")
}

fn fmt(x: f64, d: usize) -> String {
    if x.is_finite() { fixed(x, d) } else { "–".into() }
}

/// The human-readable report.
pub fn report(name: &str, rec: &Recording, m: &Matched) -> String {
    let mut s = String::new();
    let (mix, _) = voice_of(&m.knobs, &m.best.x);
    let _ = writeln!(s, "# CHIMERA voice match: {name}\n");
    let _ = writeln!(s, "Analysis by synthesis of the sustained vowels' size, colour and voice quality. Not a voice clone: no prosody, accent or timing is copied.\n");
    let _ = writeln!(s, "## Recording\n");
    let _ = writeln!(s, "- {} s at {} Hz; formant ceiling {} Hz", fixed(rec.secs, 1), rec.rate, rec.opts.ceiling);
    for (t, (a, b)) in rec.targets.iter().zip(&rec.spans) {
        let _ = writeln!(s, "- /{}/ {}–{} s, measured {} s at {} Hz", t.label, fixed(*a, 2), fixed(*b, 2), fixed(t.meas.secs, 2), fmt(t.meas.f0, 1));
    }
    match &rec.speech {
        Some(sp) => {
            let _ = writeln!(s, "- speech after the vowels: {} s voiced, pitch median {} Hz (5–95 %: {}–{} Hz, {} semitones), H1-H2 {} dB, CPP {} dB, alpha {} dB", fixed(sp.voiced_secs, 1), fmt(sp.f0_median, 1), fmt(sp.f0_p5, 0), fmt(sp.f0_p95, 0), fmt(sp.range_st, 1), fmt(sp.h1h2, 1), fmt(sp.cpp, 1), fmt(sp.alpha, 1));
        }
        None => {
            let _ = writeln!(s, "- no speech after the vowels (under half a second voiced): the preset's pitch is the vowels'");
        }
    }
    for w in &rec.warnings {
        let _ = writeln!(s, "- **warning:** {w}");
    }
    let _ = writeln!(s, "\n## Fitted voice\n");
    let _ = writeln!(s, "| setting | value | ± (recording alone) | determined | note |");
    let _ = writeln!(s, "|---|---|---|---|---|");
    for (i, k) in m.knobs.iter().enumerate() {
        let x = m.best.x[i];
        let mut note = String::new();
        if let Knob::Trait(t) = k
            && t.experimental(x)
        {
            note.push_str("experimental ");
        }
        if let Some((j, c)) = m.ident.partner[i]
            && c.abs() > 0.8
        {
            let _ = write!(note, "trades with {} (r = {})", m.knobs[j].id(), fixed(c, 2));
        }
        let _ = writeln!(s, "| {} | {} {} | {} | {} | {} |", k.id(), fixed(x, 2), k.unit(), fmt(m.ident.sd[i], 2), determined(*k, m.ident.sd[i]), note);
    }
    let body = mix.body();
    let _ = writeln!(s, "\nBody: {}; tract {} cm (glottis to lips, mean over the vowels), scale {}, folds {} of a man's, open phase +{}, velum leak {} cm². Default pitch of the blend {} Hz.", body_label(mix), fixed(m.best.tract_cm, 1), fixed(body.scale, 3), fixed(body.fold_length * body.scale, 2), fixed(body.open_phase, 2), fixed(body.velum_leak, 2), fixed(default_f0(mix), 0));
    let rec_meas: Vec<VowelMeas> = rec.targets.iter().map(|t| t.meas).collect();
    let _ = writeln!(s, "Apparent vocal tract length from the formant spacing: recording {} cm, CHIMERA {} cm.", fmt(apparent_vtl(&rec_meas), 1), fmt(apparent_vtl(&m.best.meas), 1));
    let _ = writeln!(s, "\n## Measures: recording / CHIMERA\n");
    let _ = write!(s, "| vowel | f0 | F1 | F2 | F3 | F4 |");
    for q in QUALITY_NAMES {
        let _ = write!(s, " {q} |");
    }
    let _ = writeln!(s, " jitter % | shimmer dB |");
    let _ = writeln!(s, "|---|---|---|---|---|---|---|---|---|---|---|---|---|");
    for (t, c) in rec.targets.iter().zip(&m.best.meas) {
        let r = &t.meas;
        let pair = |a: f64, b: f64, d: usize| format!("{} / {}", fmt(a, d), fmt(b, d));
        let _ = write!(s, "| /{}/ | {} |", t.label, pair(r.f0, c.f0, 0));
        for k in 0..4 {
            let _ = write!(s, " {} |", pair(r.formants[k], c.formants[k], 0));
        }
        for (a, b) in [(r.h1h2, c.h1h2), (r.alpha, c.alpha), (r.cpp, c.cpp), (r.hnr, c.hnr), (r.a1p0, c.a1p0)] {
            let _ = write!(s, " {} |", pair(a, b, 1));
        }
        let _ = writeln!(s, " {} | {} |", pair(r.jitter, c.jitter, 2), pair(r.shimmer, c.shimmer, 2));
    }
    let _ = writeln!(s, "\n## Fit\n");
    let _ = writeln!(s, "- cost {} at the best body preset or blend with no traits, {} fitted (each measure in units of its tolerance: formants 4 %, H1*-H2* 2 dB, alpha and CPP 1.5 dB, HNR 2 dB, A1-P0 2.5 dB)", fixed(m.start.cost, 2), fixed(m.best.cost, 2));
    let _ = writeln!(s, "- {} renders in {} s{}", m.evals, fixed(m.secs, 0), if m.experimental { "; experimental ranges allowed" } else { "; realistic ranges" });
    let _ = writeln!(s, "- ± is one standard deviation from the measures alone (no prior); \"poorly\" means the recording hardly moves it and the prior (the body's own) holds it");
    s
}

struct Args {
    rest: Vec<String>,
    vowels: String,
    out: Option<String>,
    report: Option<String>,
    experimental: bool,
    source: bool,
    budget: usize,
    jobs: usize,
    n: usize,
    seed: u32,
    speakers: Option<String>,
}

fn parse(a: &[String]) -> Result<Args, String> {
    let mut o = Args { rest: Vec::new(), vowels: "a,e,i,o,u".into(), out: None, report: None, experimental: false, source: false, budget: BUDGET, jobs: 5, n: 6, seed: 1, speakers: None };
    let mut it = a.iter();
    while let Some(x) = it.next() {
        let mut val = |name: &str| it.next().cloned().ok_or_else(|| format!("{name} wants a value"));
        match x.as_str() {
            "--vowels" => o.vowels = val("--vowels")?,
            "--out" => o.out = Some(val("--out")?),
            "--report" => o.report = Some(val("--report")?),
            "--experimental" => o.experimental = true,
            "--source" => o.source = true,
            "--budget" => o.budget = val("--budget")?.parse().map_err(|_| "--budget wants a number of renders")?,
            "--jobs" => o.jobs = val("--jobs")?.parse().map_err(|_| "--jobs wants a number")?,
            "--n" => o.n = val("--n")?.parse().map_err(|_| "--n wants a number")?,
            "--speakers" => o.speakers = Some(val("--speakers")?),
            "--seed" => o.seed = val("--seed")?.parse().map_err(|_| "--seed wants a number")?,
            s if s.starts_with("--") => return Err(format!("match: unknown flag {s}")),
            _ => o.rest.push(x.clone()),
        }
    }
    if o.source && !a.iter().any(|x| x == "--budget") {
        o.budget = BUDGET_SOURCE;
    }
    if o.budget < 20 {
        return Err("--budget: at least 20 renders".into());
    }
    Ok(o)
}

/// `chimera match <recording.wav> …` and `chimera match identify …`.
pub fn run(ctx: &Ctx, a: &[String]) -> Result<(), String> {
    let o = parse(a)?;
    if o.rest.first().is_some_and(|r| r == "identify") {
        return identify_cmd(ctx, &o);
    }
    if o.rest.first().is_some_and(|r| r == "tsp") {
        return tsp::run(&o.rest, o.speakers.as_deref(), o.source, o.experimental, o.budget, o.jobs);
    }
    let path = o.rest.first().ok_or("usage: chimera match <recording.wav> [--vowels a,e,i,o,u] [--out preset.json] [--experimental] [--source]")?;
    let labels = vowel_symbols(&o.vowels)?;
    let (x, fs) = crate::wav::read(path)?;
    let stem = path.strip_suffix(".wav").or_else(|| path.strip_suffix(".WAV")).unwrap_or(path);
    let name = std::path::Path::new(stem).file_name().map_or("voice".into(), |n| n.to_string_lossy().into_owned());
    let rec = analyse(&x, fs, &labels)?;
    for w in &rec.warnings {
        eprintln!("warning: {w}");
    }
    println!("{}: {} vowel(s) found; fitting with up to {} renders on {} thread(s)…", name, rec.targets.len(), o.budget, o.jobs);
    let m = fit_recording(&rec, o.source, o.experimental, o.budget, o.jobs)?;
    let out = o.out.clone().unwrap_or_else(|| format!("{stem}.voice.json"));
    let rep_path = o.report.clone().unwrap_or_else(|| format!("{}.md", out.strip_suffix(".json").unwrap_or(&out)));
    let preset = preset_json(&m, &rec, &name);
    write_file(&out, &(serde_json::to_string_pretty(&preset).map_err(|e| e.to_string())? + "\n"))?;
    let rep = report(&name, &rec, &m);
    write_file(&rep_path, &rep)?;
    print!("{rep}");
    println!("\nwrote {out} and {rep_path}");
    let _ = ctx;
    Ok(())
}

fn write_file(path: &str, text: &str) -> Result<(), String> {
    if let Some(d) = std::path::Path::new(path).parent()
        && !d.as_os_str().is_empty()
    {
        std::fs::create_dir_all(d).map_err(|e| format!("{path}: {e}"))?;
    }
    std::fs::write(path, text).map_err(|e| format!("{path}: {e}"))
}

/// A CHIMERA voice with known settings speaking the role of a recording: each vowel held 1.3 s
/// (from rest, as a person starts one), 0.4 s of silence between, at `f0` with a small per-vowel
/// wander (±3 %).
pub fn synthetic_recording(mix: BodyMix, src: &SourcePatch, vowels: &[(String, String)], f0: f64) -> Result<Vec<f32>, String> {
    let mut out = vec![0f32; (0.3 * FS) as usize];
    for (i, (_, ipa)) in vowels.iter().enumerate() {
        let wander = 1.0 + 0.03 * (((i * 7) % 5) as f64 - 2.0) / 2.0;
        let (y, _) = sing_vowel(mix, src, ipa, f0 * wander, 1.3)?;
        // fade the end, as a breath stops
        let n = y.len();
        out.extend(y.iter().enumerate().map(|(k, &v)| if k + 2400 > n { v * (n - k) as f32 / 2400.0 } else { v }));
        out.extend(std::iter::repeat_n(0f32, (0.4 * FS) as usize));
    }
    Ok(out)
}

/// One known voice: random blend and traits within the realistic ranges (to 80 % of each side), a
/// pitch near its blend's default (×0.85..1.15), and with `source` random source settings. Its knobs
/// are the fit's, then `folds`, which the fit doesn't turn: it is set too, so its effect shows as error.
pub fn random_truth(rng: &mut Rng, source: bool) -> (Vec<Knob>, Vec<f64>, f64) {
    let mut ks = knobs(source);
    ks.push(Knob::Trait(VoiceTrait::Folds));
    let mut x = Vec::new();
    // a third men, a third women, a third anywhere (children included)
    let kind = rng.next();
    for k in &ks {
        let v = match k {
            Knob::Female if kind < 1.0 / 3.0 => 0.15 * rng.next(),
            Knob::Female if kind < 2.0 / 3.0 => 0.85 + 0.15 * rng.next(),
            Knob::Child if kind < 2.0 / 3.0 => 0.0,
            Knob::Female | Knob::Child => rng.next(),
            Knob::Trait(VoiceTrait::Nasal) => 0.16 * rng.next(),
            Knob::Trait(t) => {
                let (lo, hi) = t.spec().realistic;
                0.8 * if rng.next() < 0.5 { lo * rng.next() } else { hi * rng.next() }
            }
            Knob::Breathy => 0.05 + 0.5 * rng.next(),
            Knob::Pressed => 0.2 + 0.6 * rng.next(),
            Knob::Rough => 0.3 * rng.next(),
        };
        x.push(v);
    }
    let (mix, _) = voice_of(&ks, &x);
    let f0 = default_f0(mix) * (0.85 + 0.3 * rng.next());
    (ks, x, f0)
}

/// `chimera match identify [outdir] [--n 6] [--budget 160] [--seed 1] [--source]`: render `n` known
/// voices as recordings, match each, and print recovered against true.
fn identify_cmd(ctx: &Ctx, o: &Args) -> Result<(), String> {
    let dir = o.rest.get(1).cloned().unwrap_or_else(|| "out/match-identify".into());
    let labels = vowel_symbols(&o.vowels)?;
    let mut rng = Rng::new(o.seed);
    let t = Instant::now();
    let mut rows = Vec::new();
    for i in 0..o.n {
        let (ks, x, f0) = random_truth(&mut rng, o.source);
        let (mix, src) = voice_of(&ks, &x);
        let wav = synthetic_recording(mix, &src, &labels, f0)?;
        ctx.write_wav(&format!("{dir}/truth-{i}.wav"), &wav)?;
        let xs: Vec<f64> = wav.iter().map(|&v| v as f64).collect();
        let rec = analyse(&xs, FS, &labels)?;
        let m = fit_recording(&rec, o.source, o.experimental, o.budget, o.jobs)?;
        // the truth measured as a candidate: its tract, and the cost the fit would have there
        let (truth_tract, truth_cost) = {
            let mut fit = new_fit(&rec, ks.clone(), true, o.jobs);
            let u = fit.to_u(&x);
            let c = fit.eval(&u)?;
            (fit.evals[0].tract_cm, c)
        };
        let line = identify_row(i, &ks, &x, f0, truth_tract, truth_cost, &m);
        println!("{line}");
        rows.push((ks, x, truth_tract, m));
    }
    let summary = identify_summary(&rows);
    println!("{summary}");
    println!("{} voices in {} s ({} s each)", o.n, fixed(t.elapsed().as_secs_f64(), 0), fixed(t.elapsed().as_secs_f64() / o.n.max(1) as f64, 0));
    write_file(&format!("{dir}/summary.md"), &summary)?;
    Ok(())
}

fn identify_row(i: usize, ks: &[Knob], x: &[f64], f0: f64, tract: f64, truth_cost: f64, m: &Matched) -> String {
    let mut s = format!("voice {i}: f0 {} Hz, tract {} → {} cm, cost {} (preset) → {} (fit), {} at the truth; {} renders, {} s\n ", fixed(f0, 0), fixed(tract, 1), fixed(m.best.tract_cm, 1), fixed(m.start.cost, 2), fixed(m.best.cost, 2), fixed(truth_cost, 2), m.evals, fixed(m.secs, 0));
    for (j, (k, (t, f))) in ks.iter().zip(x.iter().zip(&m.best.x)).enumerate() {
        let _ = write!(s, "  {} {}→{}±{}", k.id(), fixed(*t, 2), fixed(*f, 2), fmt(m.ident.sd[j], 2));
    }
    for (k, t) in ks.iter().zip(x).skip(m.knobs.len()) {
        let _ = write!(s, "  {} {} (not fitted)", k.id(), fixed(*t, 2));
    }
    s
}

/// Mean absolute error per knob and of the physical quantities they make, over the voices.
fn identify_summary(rows: &[(Vec<Knob>, Vec<f64>, f64, Matched)]) -> String {
    let mut s = String::from("\n| quantity | mean abs error | largest | realistic span | median ± reported |\n|---|---|---|---|---|\n");
    let Some(ks) = rows.first().map(|r| r.3.knobs.clone()) else { return s };
    let mut line = |name: &str, errs: Vec<f64>, span: f64, sd: f64| {
        let mean = errs.iter().sum::<f64>() / errs.len() as f64;
        let max = errs.iter().cloned().fold(0.0, f64::max);
        let _ = writeln!(s, "| {name} | {} | {} | {} | {} |", fixed(mean, 3), fixed(max, 3), fmt(span, 2), fmt(sd, 3));
    };
    for (i, k) in ks.iter().enumerate() {
        let (lo, hi) = k.bounds(false);
        let mut sds: Vec<f64> = rows.iter().map(|r| r.3.ident.sd[i]).collect();
        line(k.id(), rows.iter().map(|r| (r.1[i] - r.3.best.x[i]).abs()).collect(), hi - lo, median(&mut sds));
    }
    let body = |r: &(Vec<Knob>, Vec<f64>, f64, Matched), fitted: bool| voice_of(&r.0, if fitted { &r.3.best.x } else { &r.1 }).0.body();
    line("tract length (cm)", rows.iter().map(|r| (r.2 - r.3.best.tract_cm).abs()).collect(), f64::NAN, f64::NAN);
    line("scale", rows.iter().map(|r| (body(r, false).scale - body(r, true).scale).abs()).collect(), f64::NAN, f64::NAN);
    line("pharynx (cm, 7·scale·stretch)", rows.iter().map(|r| { let (a, b) = (body(r, false), body(r, true)); (7.0 * a.scale * a.pharynx - 7.0 * b.scale * b.pharynx).abs() }).collect(), f64::NAN, f64::NAN);
    line("vibrating fold length (× a man's)", rows.iter().map(|r| { let (a, b) = (body(r, false), body(r, true)); (a.fold_length * a.scale - b.fold_length * b.scale).abs() }).collect(), f64::NAN, f64::NAN);
    line("open phase (offset)", rows.iter().map(|r| (body(r, false).open_phase - body(r, true).open_phase).abs()).collect(), f64::NAN, f64::NAN);
    line("velum leak (cm²)", rows.iter().map(|r| (body(r, false).velum_leak - body(r, true).velum_leak).abs()).collect(), f64::NAN, f64::NAN);
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use chimera::anatomy::human::BodyMix;

    fn labels(v: &str) -> Vec<(String, String)> {
        vowel_symbols(v).unwrap()
    }

    /// The method end to end on a CHIMERA voice with known settings, on a small budget: the vowels
    /// are found, and the fit lands on the true tract length and a lower cost than the best preset.
    #[test]
    fn a_known_voice_is_matched_back() {
        let truth = BodyMix { female: 0.8, ..BodyMix::MALE }.with(VoiceTrait::Size, 6.0).with(VoiceTrait::Open, 4.0);
        let src = SourcePatch::default();
        let vowels = labels("a,i,u");
        let wav = synthetic_recording(truth, &src, &vowels, 180.0).unwrap();
        let x: Vec<f64> = wav.iter().map(|&v| v as f64).collect();
        let rec = analyse(&x, FS, &vowels).unwrap();
        assert_eq!(rec.targets.len(), 3);
        assert!(rec.speech.is_none());
        assert!(rec.warnings.is_empty(), "{:?}", rec.warnings);
        let m = fit_recording(&rec, false, false, 45, 3).unwrap();
        let (mix, _) = voice_of(&m.knobs, &m.best.x);
        let truth_tract = {
            let ks = knobs(false);
            let tx: Vec<f64> = ks.iter().map(|k| match k { Knob::Female => truth.female, Knob::Child => truth.child, Knob::Trait(t) => truth.get(*t), _ => 0.0 }).collect();
            let fit = Fit::new(ks, rec.targets.clone(), rec.opts, false, 3, f64::NAN);
            fit.measure(&tx).unwrap().1
        };
        assert!(m.best.cost < m.start.cost, "{} → {}", m.start.cost, m.best.cost);
        assert!((m.best.tract_cm - truth_tract).abs() < 0.8, "tract {} vs true {truth_tract} ({mix:?})", m.best.tract_cm);
        let preset = preset_json(&m, &rec, "test");
        let body: BodyMix = serde_json::from_value(preset["body"].clone()).unwrap();
        assert!((body.female - mix.female).abs() < 0.01);
        let _: SourcePatch = serde_json::from_value(preset["source"].clone()).unwrap();
    }

    /// The app's fixtures (tests/fixtures): one in this writer's format, which the app's LOAD VOICE
    /// reads (tests/voice-file.test.ts), and SAVE VOICE's file of it, which has to read here the same.
    #[test]
    fn the_apps_voice_files_read_as_presets() {
        let read = |name: &str| -> (BodyMix, SourcePatch, serde_json::Value) {
            let path = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
            let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            assert_eq!(v["kind"], VOICE_KIND, "{name}");
            assert_eq!(v["version"], VOICE_VERSION, "{name}");
            let body: BodyMix = serde_json::from_value(v["body"].clone()).unwrap();
            let src: SourcePatch = serde_json::from_value(v["source"].clone()).unwrap();
            // as numbers: JavaScript writes 3.0 as 3
            let numbers = |m: &serde_json::Map<String, serde_json::Value>| m.iter().map(|(k, x)| (k.clone(), x.as_f64())).collect::<std::collections::BTreeMap<_, _>>();
            assert_eq!(numbers(&plugin_values(&body, &src)), numbers(v["plugin"].as_object().unwrap()), "{name}: plugin");
            (body, src, v)
        };
        let (body, src, matched) = read("match.voice.json");
        // the body as this writer writes it (a trait at 0 left out, except the throat)
        assert_eq!(serde_json::to_value(body).unwrap(), matched["body"]);
        let (saved_body, saved_src, _) = read("saved.voice.json");
        assert_eq!((saved_body, saved_src), (body, src));
    }

    #[test]
    fn too_few_vowels_is_an_error_that_says_what_to_record() {
        let x = vec![0.0; 48000];
        let e = analyse(&x, 48000.0, &labels("a,i")).err().unwrap();
        assert!(e.contains("found 0 sustained vowel(s) where 2 were asked for"), "{e}");
    }

    #[test]
    fn unknown_vowel_labels_are_refused() {
        assert!(vowel_symbols("a,q").is_err());
        assert_eq!(labels("a, e").len(), 2);
    }
}
