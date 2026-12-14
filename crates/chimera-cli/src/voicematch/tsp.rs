//! `chimera match tsp [tsp-dir] [--speakers FA,MA,…]`: the method on real voices, the TSP speakers
//! (docs/speech-comparison.md). They read sentences and hold no vowel, so each speaker's stressed
//! vowels are pooled from the forced alignment instead: every token of /ɑ i u ɛ æ/ of at least
//! 110 ms, its middle 60 % measured, the medians per vowel taken as that vowel's measures. Spoken
//! vowels are shorter and less extreme than held ones (undershoot), so this is a check of the blend
//! and the tract's size, not of the whole method. Each speaker's report goes to `[outdir]/<speaker>.md`.

use super::features::{AFS, Opts, SpeechMeas, VowelMeas, measure_vowel, median, percentile, prepare, track};
use super::fit::Target;
use super::{Recording, apparent_vtl, body_label, fit_recording, fmt, report, voice_of, write_file};
use crate::js::fixed;
use crate::repo_path;
use std::collections::BTreeMap;
use std::io::Read;

/// ARPAbet stressed vowels and CHIMERA's symbols for them (the monophthongs).
const VOWELS: [(&str, &str); 5] = [("AA1", "ɑ"), ("IY1", "i"), ("UW1", "u"), ("EH1", "ɛ"), ("AE1", "æ")];
const MIN_TOKEN: f64 = 0.11;

/// Each recording's speaker, and the stressed vowels' tokens (recording, start, end, symbol).
fn tokens() -> Result<(BTreeMap<String, String>, Vec<(String, f64, f64, &'static str)>), String> {
    let path = repo_path("tools/tsp/sentences.tsv");
    let sentences = std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
    let speaker: BTreeMap<String, String> = sentences.lines().filter_map(|l| { let mut f = l.split('\t'); Some((f.next()?.to_string(), f.next()?.to_string())) }).collect();
    let path = repo_path("tools/tsp/alignment.tsv.gz");
    let gz = std::fs::read(&path).map_err(|e| format!("{path}: {e}"))?;
    let mut text = String::new();
    flate2::read::GzDecoder::new(&gz[..]).read_to_string(&mut text).map_err(|e| format!("{path}: {e}"))?;
    let mut out = Vec::new();
    for l in text.lines() {
        let f: Vec<&str> = l.split('\t').collect();
        if f.len() < 5 || f[1] != "phone" || !speaker.contains_key(f[0]) {
            continue;
        }
        let Some(&(_, ipa)) = VOWELS.iter().find(|(a, _)| *a == f[4]) else { continue };
        let (t0, t1) = (f[2].parse::<f64>().map_err(|e| e.to_string())?, f[3].parse::<f64>().map_err(|e| e.to_string())?);
        if t1 - t0 >= MIN_TOKEN {
            out.push((f[0].to_string(), t0, t1, ipa));
        }
    }
    Ok((speaker, out))
}

/// The median of each measure over a vowel's tokens.
fn pooled(ms: &[VowelMeas]) -> VowelMeas {
    let med = |f: &dyn Fn(&VowelMeas) -> f64| median(&mut ms.iter().map(f).collect::<Vec<_>>());
    let mut formants = [f64::NAN; 4];
    let mut bw = [f64::NAN; 4];
    for k in 0..4 {
        formants[k] = med(&|m| m.formants[k]);
        bw[k] = med(&|m| m.bw[k]);
    }
    VowelMeas { f0: med(&|m| m.f0), formants, bw, h1h2: med(&|m| m.h1h2), alpha: med(&|m| m.alpha), cpp: med(&|m| m.cpp), hnr: med(&|m| m.hnr), a1p0: med(&|m| m.a1p0), jitter: med(&|m| m.jitter), shimmer: med(&|m| m.shimmer), secs: ms.iter().map(|m| m.secs).sum() }
}

/// A speaker's pooled vowels as a recording.
fn speaker_recording(tsp: &str, spk: &str, speaker: &BTreeMap<String, String>, toks: &[(String, f64, f64, &'static str)]) -> Result<Recording, String> {
    let mut audio: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
    let mut f0s = Vec::new();
    for (rec, s) in speaker {
        if s != spk {
            continue;
        }
        let (x, fs) = crate::wav::read(&format!("{tsp}/48k/{spk}/{rec}.wav"))?;
        let y = prepare(&x, fs);
        let tr = track(&y);
        let voiced = tr.voiced();
        f0s.extend(tr.f0.iter().zip(&voiced).filter(|(_, v)| **v).map(|(f, _)| *f));
        audio.insert(rec.as_str(), y);
    }
    if audio.is_empty() {
        return Err(format!("no recordings of speaker {spk} under {tsp}/48k/{spk}"));
    }
    let f0_median = median(&mut f0s.clone());
    let opts = Opts::for_f0(f0_median);
    let mut targets = Vec::new();
    for (_, ipa) in VOWELS {
        let ms: Vec<VowelMeas> = toks
            .iter()
            .filter(|t| t.3 == ipa && audio.contains_key(t.0.as_str()))
            .filter_map(|(rec, t0, t1, _)| {
                let y = &audio[rec.as_str()];
                let d = t1 - t0;
                let (a, b) = (((t0 + 0.2 * d) * AFS) as usize, (((t1 - 0.2 * d) * AFS) as usize).min(y.len()));
                (b > a).then(|| measure_vowel(&y[a..b], &opts)).filter(|m| m.f0.is_finite())
            })
            .collect();
        if ms.len() >= 3 {
            targets.push(Target { label: ipa.to_string(), ipa: ipa.to_string(), meas: pooled(&ms) });
        }
    }
    let speech = SpeechMeas { voiced_secs: f0s.len() as f64 * 0.01, f0_median, f0_p5: percentile(&f0s, 0.05), f0_p95: percentile(&f0s, 0.95), range_st: 12.0 * (percentile(&f0s, 0.95) / percentile(&f0s, 0.05)).log2(), h1h2: f64::NAN, cpp: f64::NAN, alpha: f64::NAN };
    let secs = audio.values().map(|y| y.len() as f64 / AFS).sum();
    Ok(Recording { targets, spans: Vec::new(), speech: Some(speech), opts, secs, rate: AFS, warnings: Vec::new() })
}

pub fn run(rest: &[String], speakers: Option<&str>, source: bool, experimental: bool, budget: usize, jobs: usize) -> Result<(), String> {
    let home = std::env::var("HOME").unwrap_or_default();
    let tsp = rest.get(1).cloned().unwrap_or_else(|| format!("{home}/datasets/tsp"));
    let out = rest.get(2).cloned().unwrap_or_else(|| "out/match-tsp".into());
    let (speaker, toks) = tokens()?;
    let all: Vec<String> = speaker.values().cloned().collect::<std::collections::BTreeSet<_>>().into_iter().collect();
    let chosen: Vec<String> = match speakers {
        Some(s) => s.split(',').map(|x| x.trim().to_string()).collect(),
        None => all,
    };
    println!("| speaker | f0 Hz | body | throat | size | open | nasal | tract cm | VTL rec / fit | cost preset → fit | s |");
    println!("|---|---|---|---|---|---|---|---|---|---|---|");
    for spk in &chosen {
        let rec = speaker_recording(&tsp, spk, &speaker, &toks)?;
        let m = fit_recording(&rec, source, experimental, budget, jobs)?;
        write_file(&format!("{out}/{spk}.md"), &report(&format!("TSP speaker {spk} (pooled stressed vowels)"), &rec, &m))?;
        let (mix, _) = voice_of(&m.knobs, &m.best.x);
        let rec_meas: Vec<VowelMeas> = rec.targets.iter().map(|t| t.meas).collect();
        println!(
            "| {spk} | {} | {} | {} | {} | {} | {} | {} | {} / {} | {} → {} | {} |",
            fixed(rec.speech.map_or(f64::NAN, |s| s.f0_median), 0),
            body_label(mix),
            fixed(mix.throat, 1),
            fixed(mix.size, 1),
            fixed(mix.open, 1),
            fixed(mix.nasal, 2),
            fixed(m.best.tract_cm, 1),
            fmt(apparent_vtl(&rec_meas), 1),
            fmt(apparent_vtl(&m.best.meas), 1),
            fixed(m.start.cost, 2),
            fixed(m.best.cost, 2),
            fixed(m.secs, 0)
        );
    }
    Ok(())
}
