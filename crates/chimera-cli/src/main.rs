//! `chimera`: offline renders to WAV, speech diagnostics and table calibration over the CHIMERA
//! engine. Ports of the TypeScript tools (`tools/render-*.ts`, `speech-diagnostics.ts`,
//! `calibrate-*.ts`) with their arguments, defaults and printed summaries. Spectrograms of the
//! WAVs: `bun tools/spectrogram.ts in.wav out.png [title] [maxFreq] [windowMs]`.

mod calibrate;
mod compare;
mod diagnose;
mod js;
mod render;
mod voicematch;
mod wav;

use chimera::anatomy::human::{BodyMix, HumanBody, VoiceTrait};
use std::sync::OnceLock;
use chimera::phonetics::syllables::Lang;
use std::process::ExitCode;

const USAGE: &str = "\
usage: chimera <command> [args] [--float]

  render speech  <out> [\"ipa / ipa\"] [male|female|child]
  render text    <out> [\"English text.\"] [male|female|child]
  render turkish <out> [\"Türkçe metin.\"] [male|female|child]
  render finnish <out> [\"Suomenkielinen teksti.\"] [male|female|child]
  render german <out> [\"Deutscher Text.\"] [male|female|child]
  render song    [outdir] [male|female|child]
  render notes   <in.json> <out> [male|female|child] [--artic tracks.json] [--tele voice.tele]
                 (melody file; midi <= 0 is a rest; \"lang\": \"tr\" or \"fi\" reads Latin-script lyrics as Turkish or Finnish;
                 --artic also writes the articulators at 100 Hz)
  render beatbox [outdir] [preset name | pattern] [male|female|child] [bpm] [bars]
  render creature [creatureId] [outdir]
  render vowels  [male|female|child] [out]
  syllables      \"lyrics\" [en|tr|fi]  (what the language front ends read: one JSON syllable per sung
                 note; tr/fi read Latin script as Turkish or Finnish)
  diagnose       [outdir]
  compare csd    [csd-dir] [outdir] [--songs a|b|all|en001a,…] [--body female] [--jobs n]
                 [--against earlier/score.json]  (score.json: distance to the singer, and the verdict)
  compare tsp    [tsp-dir] [outdir] [--speakers FA,MA,…] [--jobs n] [--dump]
                 [--against earlier/score.json]  (distance to 23 real speakers, phone by phone)
  match          <recording.wav> [--vowels a,e,i,o,u] [--out preset.json] [--report report.md]
                 [--experimental] [--source] [--budget renders] [--jobs n]
                 (fits the body blend and voice traits so the recording's sustained vowels and CHIMERA's
                 measure alike: a voice preset and a report; docs/matching.md)
  match identify [outdir] [--n 6] [--budget renders] [--seed s] [--source]
                 (the same on CHIMERA voices with known settings: recovered against true)
  match tsp      [tsp-dir] [outdir] [--speakers FA,MA,…] [--budget renders]
                 (the real TSP speakers, their stressed vowels pooled from the alignment)
  calibrate vowels     [male|female|child|all] [--missing] [--out file]
                       (--missing: fit only vowels the table lacks; existing entries stay untouched)
  calibrate consonants [--out file]

Output names are stems (<out>.wav). --float writes 32-bit float WAVs instead of 16-bit PCM.
--trait <id>=<value> (repeatable) sets a voice trait of the body, as the app's VOICE dials do;
CHIMERA_<ID>=<value> does the same (the flag wins). 0 is the body's own:
  throat  cm   pharynx longer (+) or shorter   (person -1.5..3,  at most -3..8)
  size    %    whole vocal tract scaled         (person -10..10,  at most -25..30)
  folds   %    vibrating vocal folds' length    (person -20..20,  at most -50..60)
  open    pt   open quotient's offset           (person -8..10,   at most -20..20)
  nasal   cm²  velum's leak into the nose       (person 0..0.2,   at most 0..0.6)
Calibration writes the tables the engine embeds, in crates/chimera/src/phonetics/.";

/// The output rate of every render.
pub const FS: f64 = 48000.0;

/// The repository root (data files and the generated tables are found from here).
pub fn repo_path(rel: &str) -> String {
    format!("{}/../../{rel}", env!("CARGO_MANIFEST_DIR"))
}

/// Options shared by every command.
pub struct Ctx {
    /// write 32-bit float WAVs
    pub float: bool,
}

impl Ctx {
    pub fn write_wav(&self, path: &str, x: &[f32]) -> Result<(), String> {
        wav::write(path, x, FS as u32, self.float).map_err(|e| format!("{path}: {e}"))
    }
}

/// The body for a name (`male`, `female`, `child`), with the voice traits of [`body_mix`].
pub fn body(name: &str) -> Result<HumanBody, String> {
    Ok(body_mix(name)?.body())
}

/// The `--trait <id>=<value>` flags, once parsed (`run`).
static TRAIT_FLAGS: OnceLock<Vec<(VoiceTrait, f64)>> = OnceLock::new();

/// A trait's value from `id=value` text.
fn parse_trait(text: &str) -> Result<(VoiceTrait, f64), String> {
    let ids = || VoiceTrait::ALL.map(|t| t.spec().id).join(", ");
    let (id, value) = text.split_once('=').ok_or_else(|| format!("--trait {text:?}: want <id>=<value>, id one of {}", ids()))?;
    let t = VoiceTrait::from_id(id.trim()).ok_or_else(|| format!("--trait {id:?}: no such trait; have {}", ids()))?;
    let x = value.trim().parse::<f64>().map_err(|_| format!("--trait {id}={value:?} is not a number of {}", t.spec().unit))?;
    Ok((t, x))
}

/// The app's body mix for a body preset (female 0..1, child 0..1), as `src/ui/body.ts` PRESETS,
/// with the voice traits (`BodyMix::with`, clamped into their ranges; 0 when unset): each from
/// `CHIMERA_<ID>` (`CHIMERA_THROAT=1.2`, `CHIMERA_SIZE=-5`), then from the `--trait` flags.
pub fn body_mix(name: &str) -> Result<BodyMix, String> {
    let (f, c) = match name {
        "male" => (0.0, 0.0),
        "female" => (1.0, 0.0),
        "child" => (0.0, 1.0),
        _ => return Err(format!("unknown body {name:?}; have male, female, child")),
    };
    let mut b = BodyMix::new(f, c);
    for t in VoiceTrait::ALL {
        let var = format!("CHIMERA_{}", t.spec().id.to_uppercase());
        if let Ok(x) = std::env::var(&var) {
            let x = x.trim().parse::<f64>().map_err(|_| format!("{var}={x:?} is not a number of {}", t.spec().unit))?;
            b = b.with(t, x);
        }
    }
    for &(t, x) in TRAIT_FLAGS.get().map_or(&[][..], Vec::as_slice) {
        b = b.with(t, x);
    }
    Ok(b)
}

/// `<out>.wav` for an output stem (a trailing `.wav` is accepted too).
pub fn wav_name(stem: &str) -> String {
    format!("{}.wav", stem.strip_suffix(".wav").unwrap_or(stem))
}

pub fn peak(x: &[f32]) -> f64 {
    x.iter()
        .fold(0.0f64, |p, &v| chimera::math::js_max(p, (v as f64).abs()))
}

/// Positional argument `i`, or a default.
pub fn arg<'a>(a: &'a [String], i: usize, default: &'a str) -> &'a str {
    a.get(i).map(String::as_str).unwrap_or(default)
}

fn run(args: Vec<String>) -> Result<(), String> {
    let float = args.iter().any(|a| a == "--float");
    let args: Vec<String> = args.into_iter().filter(|a| a != "--float").collect();
    let (args, traits) = trait_flags(args)?;
    if !traits.is_empty() && args.first().is_some_and(|a| a == "calibrate") {
        return Err("calibrate fits the bodies' own tables: --trait doesn't apply".to_string());
    }
    if !traits.is_empty() && args.first().is_some_and(|a| a == "match") {
        return Err("match fits the traits itself: --trait doesn't apply".to_string());
    }
    let _ = TRAIT_FLAGS.set(traits);
    let ctx = Ctx { float };
    let cmd: Vec<&str> = args.iter().take(2).map(String::as_str).collect();
    match cmd.as_slice() {
        ["render", kind, ..] => {
            let rest = &args[2..];
            match *kind {
                "speech" => render::speech(&ctx, rest),
                "text" => render::text(&ctx, rest),
                "turkish" => render::turkish(&ctx, rest),
                "finnish" => render::finnish(&ctx, rest),
                "german" => render::german(&ctx, rest),
                "song" => render::song(&ctx, rest),
                "styles" => render::styles(&ctx, rest),
                "growltext" => render::growl_text(&ctx, rest),
                "notes" => render::notes(&ctx, rest),
                "beatbox" => render::beatbox(&ctx, rest),
                "creature" => render::creature(&ctx, rest),
                "vowels" => render::vowels(&ctx, rest),
                _ => Err(format!("unknown render kind {kind:?}\n\n{USAGE}")),
            }
        }
        ["compare", "csd", ..] => compare::csd(&ctx, &args[2..]),
        ["compare", "tsp", ..] => compare::tsp::run(&ctx, &args[2..]),
        ["diagnose", ..] => diagnose::run(&ctx, &args[1..]),
        ["match", ..] => voicematch::run(&ctx, &args[1..]),
        ["syllables", text] => {
            let lang = match args.get(2).map(String::as_str) {
                None | Some("en") => Lang::En,
                Some("tr") => Lang::Tr,
                Some("fi") => Lang::Fi,
                Some("de") => Lang::De,
                Some(l) => return Err(format!("no front end for {l}: en, tr, fi or de")),
            };
            render::sung_lyrics(text, lang).and_then(|s| serde_json::to_string(&s).map_err(|e| e.to_string())).map(|j| println!("{j}"))
        }
        ["calibrate", "vowels", ..] => calibrate::vowels(&args[2..]),
        ["calibrate", "consonants", ..] => calibrate::consonants(&args[2..]),
        ["help" | "--help" | "-h", ..] => {
            println!("{USAGE}");
            Ok(())
        }
        _ => Err(USAGE.to_string()),
    }
}

/// The arguments without the `--trait <id>=<value>` flags, and those flags' traits.
fn trait_flags(args: Vec<String>) -> Result<(Vec<String>, Vec<(VoiceTrait, f64)>), String> {
    let (mut rest, mut traits) = (Vec::new(), Vec::new());
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        if a == "--trait" {
            let v = it.next().ok_or("--trait wants <id>=<value>")?;
            traits.push(parse_trait(&v)?);
        } else if let Some(v) = a.strip_prefix("--trait=") {
            traits.push(parse_trait(v)?);
        } else {
            rest.push(a);
        }
    }
    Ok((rest, traits))
}

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
