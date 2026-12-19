//! The instrument on the audio thread, with no plugin-API types in it, so it can be tested
//! anywhere. [`Shared`] is everything it shares with the editor. See docs/plugin.md.
//!
//! Real time: [`Core::begin_block`], [`Core::event`], [`Core::render`], [`Core::end_block`] and
//! [`Core::reset`] don't block, allocate or free. The audio thread only `try_lock`s, and what it
//! replaces it hands back through [`Pending`] for the main thread to free.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU32, AtomicU64, Ordering};

use chimera::anatomy::human::{ArticKey, ArticPatch, BodyMix, NEUTRAL, VoiceTrait, rest_tip};
use chimera::control::score::{Gesture, Label};
use chimera::control::singer::{Singer, note_pressure, syllables_from};
use chimera::engine::{Engine, SUB_BLOCK};
use chimera::math::{exp, midi_to_hz, pow};
use chimera::phonetics::Syllable;
use chimera::phonetics::beatbox::{BEAT_PRESETS, BeatStep, beat_ready, parse_beat};
use chimera::phonetics::sing::{LiveSyllable, SHORTEST_CONSONANTS, VIBRATO_ENVELOPE, VibratoEnvelope};
use chimera::phonetics::mandarin::MandarinLexicon;
use chimera::phonetics::syllables::{Lang, by_lang_tags, lyrics_in, lyrics_in_with};
use chimera::voice::human_voice::{DEFAULT_SOURCE, HumanVoice, SCORE_GLIDE, SourcePatch, TELE_LABELS, VoiceTelemetry};
use serde::{Deserialize, Serialize};

use crate::close_mic::CloseMic;
use crate::g2p;
use crate::speech::{SpeechSettings, SpokenLine, plan_lines};

/// The lowest sample rate the engine is stable at (Hz): the airway gives NaN at 22.05 kHz.
pub const MIN_SAMPLE_RATE: f64 = 32000.0;
pub const DEFAULT_LYRICS: &str = "Hello there, I am a voice made of air.";
/// Notes from the on-screen keys waiting for the audio thread.
const MAX_UI_NOTES: usize = 256;
/// The wheel's default bend range, each way (semitones): the `bend_range` host parameter's default.
pub const BEND_RANGE: f32 = 2.0;
/// The most the `bend_range` host parameter allows, each way (semitones).
pub const BEND_RANGE_MAX: f32 = 24.0;
/// A note channel's pitch bend range in MPE, each way (semitones): the MPE default.
const MPE_BEND_RANGE: f64 = 48.0;
/// Full pressure raises the breath by this fraction of the velocity's breath.
const PRESSURE_DEPTH: f64 = 0.75;
/// How far a full slide moves the brightness from where the note started.
const SLIDE_DEPTH: f64 = 1.0;
/// A slide this soon after its note starts (s) is where the finger landed. A controller sends the
/// starting slide before the note, but clap-wrapper's VST3 layer passes on one value a block, at
/// the block's last one's time: after the note, by up to a block.
const SLIDE_LANDING: f64 = 0.05;
/// The Breath parameter's maximum (cmH2O): pressure doesn't push past it.
pub const BREATH_MAX: f32 = 22.0;
/// Pressure and brightness glide to a new value with this time constant (s), a step every this
/// many samples.
const EXPR_GLIDE: f64 = 0.012;
const EXPR_STEP: usize = 64;
/// Telemetry snapshots a second, while someone is watching (as the browser's ~60 Hz).
const TELEMETRY_RATE: f64 = 60.0;
/// A throat turned past what the playing voice's sections fit, or a new tract size, is rebuilt
/// (off the audio thread) once the voice traits have rested this long (s); the new voice goes in
/// when the old one is quiet.
pub const THROAT_REST: f64 = 0.3;
/// A poll keeps telemetry flowing for this long (s).
const WATCH_TIME: f64 = 0.25;
/// Output samples kept for the editor's spectrum: more than a poll's worth at any sample rate.
const SCOPE_SAMPLES: usize = 16384;
/// The key that speaks at the body's natural pitch, and how far a key may move it (semitones).
const SPEECH_ROOT: f64 = 60.0;
const SPEECH_RANGE: f64 = 24.0;
/// A spoken line's time 0 comes this long after its note (s), as on the website.
const SPEECH_LEAD: f64 = 0.03;
/// What Beatbox reports as latency, and how far after its point on the timeline each hit lands (s):
/// a little more than the slowest sound's set-up (174 ms). See docs/plugin.md, "Beatbox".
pub const BEAT_LATENCY: f64 = 0.18;
/// What Sing reports as latency (s): while the host plays, each note is heard this much in advance,
/// so its onset consonants can be sung before it and its vowel lands on the note, as a singer
/// times them. Longer than the onset of the longest cluster a syllable keeps (a note whose onset
/// takes longer starts as soon as it arrives). See docs/plugin.md, "Sing".
pub const SING_LATENCY: f64 = 0.2;
/// The longest gap between two notes the Legato dial bridges at 100 % (s): the next note is sung
/// on from the one before (its coda, then the onset, with no breath between) as if the keys had
/// overlapped. Shorter than `SING_LATENCY`, so while the host plays a note-off is still waiting when
/// the note that bridges it is heard, and a phrase's last note ends on time.
pub const LEGATO_BRIDGE: f64 = 0.15;
/// Host events waiting for their time in Sing while the host plays: more are played at once.
const MAX_AHEAD: usize = 512;
/// A note's onset, sung ahead, cuts the note before it short, but not below this (or how long it was played).
const KEEP_BEFORE_ONSET: f64 = 0.06;

/// What Sing holds back while the host plays.
#[derive(Clone, Copy, Debug)]
enum Ahead {
    Host(Event),
    /// a note-on, with the syllable it was planned for when it was heard and the consonants'
    /// share (Legato) its lead was planned with
    Sing(Event, usize, f64),
    /// a note-off a note heard after it bridges (Legato): its key lets go once that note has begun
    Bridged(u8),
    /// the host's timeline jumped (a loop, a seek): its notes from before end here
    Jump { restart: bool },
}

/// Did the timeline move other than by the last block? By samples where the host gives them, else
/// by beats. Not across a tempo change: nih-plug makes samples up from beats and beats from seconds
/// at the current tempo without saying so, and either moves when only the tempo changes.
fn leapt(t: &Transport, was: &Transport, fs: f64) -> bool {
    if !(t.playing && was.playing) || t.tempo != was.tempo {
        return false;
    }
    let block = was.samples.max(64);
    if let (Some(now), Some(last)) = (t.samples_at, was.samples_at) {
        return (now - (last + was.samples as i64)).abs() > block as i64;
    }
    match (t.beats, was.beats, t.tempo) {
        (Some(now), Some(last), Some(bpm)) if bpm > 0.0 => {
            let per_sample = bpm / 60.0 / fs;
            (now - (last + was.samples as f64 * per_sample)).abs() > block as f64 * per_sample
        }
        _ => false,
    }
}
/// Host notes from this one up hum, this many semitones down; below it they are pads.
const HUM_FROM: u8 = 60;
const HUM_DOWN: u8 = 24;
/// The tag of a hum held by a key (the singer's tags are positive), and how long it can last (s).
const HUM_TAG: f64 = -1.0;
const HUM_LEN: f64 = 3600.0;
const HUM: &str = "m";
/// A hit that isn't a step has no next step to last until (s), as on the website.
const BEAT_HIT_LEN: f64 = 0.18;
/// Pads pressed on the page waiting for the audio thread: more are dropped.
const MAX_UI_HITS: usize = 32;
/// [`Shared::spoken_line`]: nothing is being said.
pub const NOT_SPEAKING: i32 = -1;
/// [`Shared::spoken_line`]: the consonant chart's one-shot is being said.
pub const SAYING_PAD: i32 = -2;

/// What the MIDI keys do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// each note sings the next syllable
    #[default]
    Sing,
    /// the keys set the pitch of the posture the user has set, and breathe it
    Play,
    /// each note says the next line
    Speak,
    /// the sequencer follows the host, and notes are pads or a hum
    Beatbox,
}

/// The sound a host note plays in Beatbox: General MIDI's drum kit on the ten mouth sounds.
pub fn drum_pad(midi: u8) -> Option<&'static str> {
    Some(match midi {
        35 | 36 => "B",
        37 => "K",
        38 => "Pf",
        39 => "!",
        40 => "^K",
        41 | 43 | 45 | 47 | 48 | 50 => "P!",
        42 | 44 | 51 | 53 | 59 => "t",
        46 => "tss",
        49 | 52 | 55 | 57 => "kch",
        _ => return None,
    })
}

/// A saved beat.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BeatSettings {
    pub steps: Vec<Option<BeatStep>>,
    pub bpm: f64,
    pub swing: f64,
    /// the example it came from (none once edited)
    pub preset: Option<String>,
    /// the close-mic sound
    pub mic: bool,
    /// the sequencer follows the host's transport
    pub follow: bool,
}

impl Default for BeatSettings {
    fn default() -> Self {
        let p = &BEAT_PRESETS[0];
        BeatSettings { steps: parse_beat(p.text), bpm: p.bpm, swing: p.swing, preset: Some(p.name.to_string()), mic: true, follow: true }
    }
}

/// Who holds a key, in Beatbox: the same number means a different pitch from each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    Host,
    Ui,
}

/// A held key humming.
#[derive(Clone, Copy, Debug)]
struct Hum {
    owner: Owner,
    midi: u8,
    /// the pitch it sounds (MIDI)
    pitch: f64,
    accent: f64,
}

/// Current [`Settings`] schema version, the [`Settings::version`] of a project saved now.
/// Upstream's 2 moved the Play-mode mouth, tongue and throat articulators out of `Settings.artic`
/// into host parameters (keeping `ttX`/`ttY` and `tip_free`); this fork's own 2 (fork 0.2.1-de1
/// and later, before the upstream merge) moved `body.throat` into the `throat` parameter and kept
/// `Settings.artic`. Two different "2"s, so 3 marks a project that has both: `migrate_state` runs
/// the articulator move for anything older (it only fills parameters a project doesn't name, so
/// an upstream 2's own values win), and the throat from `body.throat` when `throat` is missing.
pub const SETTINGS_VERSION: u32 = 3;

/// A missing `version` field in legacy JSON deserializes as v1 so migration still runs.
fn legacy_settings_version() -> u32 {
    1
}

/// Metadata for a host-automatable articulator parameter: permanent ID, engine key, range
/// (matching `ARTIC_SPECS`), neutral default, and whether the host parameter is inverted
/// (`1 - value`, for Rounding).
#[derive(Clone, Copy, Debug)]
pub struct ArticParamDef {
    pub id: &'static str,
    pub key: ArticKey,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub invert: bool,
}

impl ArticParamDef {
    /// Convert an engine articulator value to its clamped host parameter value.
    pub fn from_artic(self, val: f64) -> f32 {
        let p = if self.invert { 1.0 - val } else { val };
        (p as f32).clamp(self.min, self.max)
    }

    /// Convert a host parameter value to its engine articulator value.
    pub fn to_artic(self, param: f32) -> f64 {
        if self.invert { 1.0 - param as f64 } else { param as f64 }
    }
}

/// Neutral resting tongue-tip coordinates (template cm) for `NEUTRAL` jaw and tongue body.
pub fn default_tip() -> (f32, f32) {
    let t = rest_tip(NEUTRAL.jaw, NEUTRAL.tb_x, NEUTRAL.tb_y);
    (t.x as f32, t.y as f32)
}

/// All 15 Play-mode mouth, tongue and throat host parameters added in Settings v2.
/// Ranges match the engine's `ARTIC_SPECS` (and 2D anatomy handle bounds) so v1 poses and handle
/// drags are preserved without truncation and every place of articulation is reachable.
pub fn artic_param_defs() -> [ArticParamDef; 15] {
    let (tx, ty) = default_tip();
    [
        ArticParamDef { id: "rounding", key: ArticKey::LipWidth, min: 0.0, max: 1.0, default: (1.0 - NEUTRAL.lip_width) as f32, invert: true },
        ArticParamDef { id: "lips_open", key: ArticKey::LipAp, min: -0.4, max: 2.4, default: NEUTRAL.lip_ap as f32, invert: false },
        ArticParamDef { id: "lip_protrude", key: ArticKey::LipProt, min: -0.2, max: 1.5, default: NEUTRAL.lip_prot as f32, invert: false },
        ArticParamDef { id: "jaw", key: ArticKey::Jaw, min: -0.1, max: 2.6, default: NEUTRAL.jaw as f32, invert: false },
        ArticParamDef { id: "tongue_x", key: ArticKey::TbX, min: 1.0, max: 4.8, default: NEUTRAL.tb_x as f32, invert: false },
        ArticParamDef { id: "tongue_y", key: ArticKey::TbY, min: 4.8, max: 9.2, default: NEUTRAL.tb_y as f32, invert: false },
        ArticParamDef { id: "tongue_tip_x", key: ArticKey::TtX, min: 3.5, max: 8.0, default: tx, invert: false },
        ArticParamDef { id: "tongue_tip_y", key: ArticKey::TtY, min: 5.0, max: 10.8, default: ty, invert: false },
        ArticParamDef { id: "tongue_root", key: ArticKey::Root, min: -1.0, max: 1.0, default: NEUTRAL.root as f32, invert: false },
        ArticParamDef { id: "tip_curl", key: ArticKey::TtCurl, min: 0.0, max: 1.0, default: NEUTRAL.tt_curl as f32, invert: false },
        ArticParamDef { id: "labiodental", key: ArticKey::Labiodental, min: 0.0, max: 1.0, default: NEUTRAL.labiodental as f32, invert: false },
        ArticParamDef { id: "lateral", key: ArticKey::Lateral, min: 0.0, max: 1.0, default: NEUTRAL.lateral as f32, invert: false },
        ArticParamDef { id: "soft_palate", key: ArticKey::Velum, min: -0.25, max: 1.4, default: NEUTRAL.velum as f32, invert: false },
        ArticParamDef { id: "larynx", key: ArticKey::Larynx, min: -1.6, max: 1.6, default: NEUTRAL.larynx as f32, invert: false },
        ArticParamDef { id: "false_folds", key: ArticKey::Ventricular, min: 0.0, max: 1.0, default: NEUTRAL.ventricular as f32, invert: false },
    ]
}

/// The pre-existing `ring` host parameter (Sing's Ring / Play's Twang: `ArticKey::Epilarynx`).
pub const RING_PARAM_DEF: ArticParamDef = ArticParamDef { id: "ring", key: ArticKey::Epilarynx, min: 0.0, max: 1.0, default: NEUTRAL.epilarynx as f32, invert: false };

/// Whether `k` is owned by a host parameter.
pub fn is_param_artic(k: ArticKey) -> bool {
    k == RING_PARAM_DEF.key || artic_param_defs().iter().any(|d| d.key == k)
}

/// What a project saves besides the host parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// see [`SETTINGS_VERSION`]; a project without one is version 1
    #[serde(default = "legacy_settings_version")]
    pub version: u32,
    pub lyrics: String,
    /// the language Latin-script lyrics and spoken words are read in (other scripts by their own)
    pub lang: Lang,
    pub body: BodyMix,
    pub mode: Mode,
    /// Legacy v1 posture storage; empty in version 2+ (migrated to host parameters by `migrate_state`).
    pub artic: ArticPatch,
    /// When true, the tongue tip rests behind the lower incisors (`rest_tip`); automating or moving
    /// `tongue_tip_x`/`tongue_tip_y` pins it (`false`), and dragging the vowel map or double-clicking
    /// the tip frees it again.
    pub tip_free: bool,
    pub voiced: bool,
    /// the pitch set by hand, in Play mode (Hz)
    pub f0: f64,
    /// where the lyrics restart when the transport starts
    pub start_syllable: usize,
    pub speech: SpeechSettings,
    pub beat: BeatSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { version: SETTINGS_VERSION, lyrics: DEFAULT_LYRICS.to_string(), lang: Lang::En, body: BodyMix::MALE, mode: Mode::Sing, artic: ArticPatch::default(), tip_free: true, voiced: true, f0: 110.0, start_syllable: 0, speech: SpeechSettings::default(), beat: BeatSettings::default() }
    }
}

/// The host parameters' values for one block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoiceParams {
    pub vibrato: f32,
    pub vibrato_rate: f32,
    pub breath: f32,
    pub pressed: f32,
    pub bright: f32,
    pub breathy: f32,
    pub rough: f32,
    pub fry: f32,
    pub whisper: f32,
    pub falsetto: f32,
    pub belt: f32,
    pub scream: f32,
    pub chaos: f32,
    pub growl: f32,
    pub glide: f32,
    /// the wheel's bend range, each way (semitones, 0..`BEND_RANGE_MAX`); MPE note channels keep
    /// their own ±48
    pub bend_range: f32,
    pub ring: f32,
    pub restart: bool,
    /// MIDI channels 1–15 are MPE note channels, each with its own bend and slide
    pub mpe: bool,
    /// Sing's timing for playing in: no lead, no latency (see the `live` parameter)
    pub live: bool,
    /// 0..1: how long a gap between two notes Sing bridges, up to `LEGATO_BRIDGE`
    pub legato: f32,
    /// how a held vowel's vibrato comes in: after this delay (s), over this rise (s)
    pub vibrato_delay: f32,
    pub vibrato_rise: f32,
    /// the ways of singing's envelope: from each new note (not a legato one) the dials marked in
    /// `env_styles` wait `env_delay` (s) at 0, then rise to their value over `env_rise` (s)
    pub env_delay: f32,
    pub env_rise: f32,
    /// whisper, falsetto, belt, scream, chaos, growl
    pub env_styles: [bool; 6],
    /// the throat's length beyond the body's own (cm, `BodyMix::throat`), turned in the playing voice
    pub throat: f32,
    /// the other voice traits (`VoiceTrait`: size %, folds %, open points, nasal cm²), turned the same way
    pub size: f32,
    pub folds: f32,
    pub open: f32,
    pub nasal: f32,
    /// Play-mode mouth, tongue and throat articulators (in host parameter units)
    pub rounding: f32,
    pub lips_open: f32,
    pub lip_protrude: f32,
    pub jaw: f32,
    pub tongue_x: f32,
    pub tongue_y: f32,
    pub tongue_tip_x: f32,
    pub tongue_tip_y: f32,
    pub tongue_root: f32,
    pub tip_curl: f32,
    pub labiodental: f32,
    pub lateral: f32,
    pub soft_palate: f32,
    pub larynx: f32,
    pub false_folds: f32,
}

impl Default for VoiceParams {
    /// The host parameters' defaults (`ChimeraParams::default`).
    fn default() -> Self {
        let s = DEFAULT_SOURCE;
        let (tx, ty) = default_tip();
        VoiceParams {
            vibrato: 35.0,
            vibrato_rate: s.vibrato_rate as f32,
            breath: s.pressure as f32,
            pressed: s.tension as f32,
            bright: s.brightness as f32,
            breathy: s.breathiness as f32,
            rough: s.roughness as f32,
            fry: s.fry as f32,
            whisper: s.whisper as f32,
            falsetto: s.falsetto as f32,
            belt: s.belt as f32,
            scream: s.scream as f32,
            chaos: s.chaos as f32,
            growl: s.growl as f32,
            glide: SCORE_GLIDE as f32,
            bend_range: BEND_RANGE,
            ring: NEUTRAL.epilarynx as f32,
            restart: true,
            mpe: true,
            live: false,
            legato: 0.5,
            vibrato_delay: 0.0,
            vibrato_rise: VIBRATO_ENVELOPE.rise as f32,
            env_delay: 0.0,
            env_rise: 0.0,
            env_styles: [false, false, false, true, true, true],
            throat: 0.0,
            size: 0.0,
            folds: 0.0,
            open: 0.0,
            nasal: 0.0,
            rounding: (1.0 - NEUTRAL.lip_width) as f32,
            lips_open: NEUTRAL.lip_ap as f32,
            lip_protrude: NEUTRAL.lip_prot as f32,
            jaw: NEUTRAL.jaw as f32,
            tongue_x: NEUTRAL.tb_x as f32,
            tongue_y: NEUTRAL.tb_y as f32,
            tongue_tip_x: tx,
            tongue_tip_y: ty,
            tongue_root: NEUTRAL.root as f32,
            tip_curl: NEUTRAL.tt_curl as f32,
            labiodental: NEUTRAL.labiodental as f32,
            lateral: NEUTRAL.lateral as f32,
            soft_palate: NEUTRAL.velum as f32,
            larynx: NEUTRAL.larynx as f32,
            false_folds: NEUTRAL.ventricular as f32,
        }
    }
}

impl VoiceParams {
    /// The voice traits these parameters set (a `BodyMix` whose blend is the male's: take them
    /// with `BodyMix::with_traits_of`), each as the f64 it stands for ([`exact`]).
    pub fn traits(&self) -> BodyMix {
        let b = BodyMix::MALE;
        b.with(VoiceTrait::Throat, exact(self.throat)).with(VoiceTrait::Size, exact(self.size)).with(VoiceTrait::Folds, exact(self.folds)).with(VoiceTrait::Open, exact(self.open)).with(VoiceTrait::Nasal, exact(self.nasal))
    }
}

/// A time dial's value (s) as the f64 it stands for: to a tenth of a millisecond, so a default that
/// came through f32 is the constant it was (0.3, not 0.30000001).
fn exact(v: f32) -> f64 {
    (v as f64 * 1e4).round() / 1e4
}

/// How often the style envelope sets its dials while it rises (samples).
const ENV_STEP: usize = 128;

/// What the host says about the transport this block.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Transport {
    pub playing: bool,
    /// where it is (beats where the host gives them), to notice a loop or a seek
    pub position: Option<f64>,
    /// where it is in samples, if the host says: steady through tempo changes, to notice any jump
    pub samples_at: Option<i64>,
    /// where it is in beats, and its tempo, if the host says
    pub beats: Option<f64>,
    pub tempo: Option<f64>,
    /// samples in this block
    pub samples: usize,
}

/// A host event, at the point in the block [`Core::event`] is called. Channels are 0–15.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// `velocity` in MIDI units (0–127)
    NoteOn { midi: u8, velocity: f64, channel: u8 },
    NoteOff { midi: u8 },
    /// all notes off, all sound off, a choke
    AllOff,
    /// 0..1, 0.5 centred
    Bend { channel: u8, value: f32 },
    /// channel pressure, 0..1
    Pressure { channel: u8, value: f32 },
    /// poly pressure, 0..1
    KeyPressure { midi: u8, value: f32 },
    /// CC 74, 0..1
    Slide { channel: u8, value: f32 },
}

/// A note from the on-screen keys.
#[derive(Clone, Copy, Debug)]
pub struct UiNote {
    pub midi: u8,
    pub velocity: f64,
    pub on: bool,
}

/// What the editor has asked of the audio thread and it hasn't taken yet. Values merge, so a host
/// that stops processing can't make this grow; only notes queue, and they are bounded.
#[derive(Default)]
pub struct Pending {
    pub artic: ArticPatch,
    pub source: SourcePatch,
    pub hold: Option<bool>,
    pub mode: Option<Mode>,
    pub cursor: Option<usize>,
    pub speech_cursor: Option<usize>,
    /// say the next line (the Speak button)
    pub speak_next: bool,
    pub stop_speech: bool,
    pub beat_bpm: Option<f64>,
    pub beat_swing: Option<f64>,
    pub beat_playing: Option<bool>,
    pub mic: Option<bool>,
    pub follow_host: Option<bool>,
    beat_steps: Option<Vec<Option<BeatStep>>>,
    hits: Vec<BeatStep>,
    voice: Option<(Box<HumanVoice>, BodyMix)>,
    /// `voice` is a rebuild for a throat turned, not a new body: it waits for the voice to fall
    /// quiet (asleep), and no note is stopped for it
    voice_when_quiet: bool,
    syllables: Option<Vec<LiveSyllable>>,
    speech: Option<NewSpeech>,
    pad: Option<(Vec<Gesture>, u32)>,
    notes: Vec<UiNote>,
    /// release every key the UI holds (the window closed, or notes were dropped)
    clear_ui_keys: bool,
    /// what the audio thread replaced, for the main thread to free
    retired_voice: Option<Box<HumanVoice>>,
    retired_syllables: Option<Vec<LiveSyllable>>,
    retired_speech: Option<Vec<Vec<Gesture>>>,
    retired_pad: Option<Vec<Gesture>>,
    retired_steps: Option<Vec<Option<BeatStep>>>,
    /// the rate a new voice must have (0: not active)
    sample_rate: f64,
}

/// New plans for the spoken lines.
struct NewSpeech {
    plans: Vec<Vec<Gesture>>,
    generation: u32,
    /// the text changed: back to its first line
    reset: bool,
}

/// What's worked out from a project's text, off the audio thread.
pub struct Prepared {
    pub syllables: Vec<Syllable>,
    pub speech: Vec<SpokenLine>,
    pub generation: u32,
}

impl Prepared {
    pub fn of(settings: &Settings, shared: &Shared) -> Prepared {
        Prepared { syllables: read_lyrics(&settings.lyrics, settings.lang), speech: plan_lines(&settings.speech, settings.lang, settings.body, g2p()), generation: shared.next_generation() }
    }
}

/// Lyrics → sung syllables, Latin script read as `lang` (Han characters have no lexicon here;
/// German reads through its lexicon, unpacked the first time German lyrics are read).
pub fn read_lyrics(text: &str, lang: Lang) -> Vec<Syllable> {
    if lang == Lang::De || by_lang_tags(text, lang).iter().any(|(l, _)| *l == Lang::De) {
        lyrics_in_with(text, g2p(), &MandarinLexicon::new(), crate::de_lexicon(), lang)
    } else {
        lyrics_in(text, g2p(), &MandarinLexicon::new(), lang)
    }
}

/// The spoken lines and the last one-shot, for the editor to show. Each set of plans has a
/// generation, so the page can tell a plan from the one really sounding.
#[derive(Default)]
pub struct SpeechDoc {
    pub lines: Vec<SpokenLine>,
    pub lines_generation: u32,
    pub pad: Option<SpokenLine>,
    pub pad_generation: u32,
}

fn gestures_of(lines: &[SpokenLine]) -> Vec<Vec<Gesture>> {
    lines.iter().map(|l| l.plan.gestures.clone()).collect()
}

/// An f32 in an atomic (bit pattern).
#[derive(Default)]
pub struct AtomicF32(AtomicU32);

impl AtomicF32 {
    pub fn load(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
    pub fn store(&self, x: f32) {
        self.0.store(x.to_bits(), Ordering::Relaxed)
    }
    pub fn swap(&self, x: f32) -> f32 {
        f32::from_bits(self.0.swap(x.to_bits(), Ordering::Relaxed))
    }
}

/// The latest telemetry, for the editor.
pub struct TelemetryFrame {
    pub block: Vec<f64>,
    pub labels: [u8; TELE_LABELS],
    pub body: BodyMix,
    /// not read yet
    pub fresh: bool,
}

impl Default for TelemetryFrame {
    fn default() -> Self {
        TelemetryFrame { block: Vec::new(), labels: [0; TELE_LABELS], body: BodyMix::MALE, fresh: false }
    }
}

/// What the editor and the audio thread share.
#[derive(Default)]
pub struct Shared {
    pending: Mutex<Pending>,
    dirty: AtomicBool,
    /// held while the project's settings and `pending` change together, so an edit from the page
    /// and a restore can't interleave. Never touched on the audio thread.
    transaction: Mutex<()>,
    pub telemetry: Mutex<TelemetryFrame>,
    /// the output since the editor last read it, for its spectrum (never grows past its capacity)
    pub scope: Mutex<Vec<f32>>,
    /// samples of telemetry still wanted
    watch: AtomicI64,
    pub syllables: Mutex<Vec<Syllable>>,
    /// bumped when `syllables` changes
    pub syllables_version: AtomicU32,
    /// bumped when a state restore replaces everything
    pub revision: AtomicU32,
    /// Single source of truth for whether Play's tongue tip is pinned (`true` = pinned to
    /// `tongue_tip_x`/`tongue_tip_y`, `false` = free, following `rest_tip`). Shared lock-free
    /// between `PersistedSettings`, tip parameter callbacks, `Bridge`, `/poll` and `Core` so save,
    /// rendering and editor always observe the same ordered state.
    pub tip_pinned: Arc<AtomicBool>,
    /// True when `ChimeraParams` callbacks (or `ui_harness`) drive `tip_pinned` directly; false in
    /// standalone `Core` unit tests that pass `VoiceParams` without `ChimeraParams`.
    pub callbacks_drive_tip: AtomicBool,
    pub cursor: AtomicI32,
    /// syllable sounding now (−1: none)
    pub sung: AtomicI32,
    /// MIDI note sounding now (−1: none)
    pub note: AtomicI32,
    /// bumped by every press, so the editor can tell a new note from the same pitch held
    pub note_serial: AtomicU32,
    pub speech: Mutex<SpeechDoc>,
    generations: AtomicU32,
    /// the line a note says next
    pub speech_cursor: AtomicI32,
    /// bumped whenever what's being said changes, and written last: read it first
    pub spoken_serial: AtomicU32,
    /// the line being said ([`NOT_SPEAKING`], [`SAYING_PAD`])
    pub spoken_line: AtomicI32,
    /// the generation of the plan being said
    pub spoken_generation: AtomicU32,
    /// the voice clock at the plan's time 0 (f64 bits)
    pub spoken_t0: AtomicU64,
    /// the step under the playhead (−1: none)
    pub beat_step: AtomicI32,
    /// the pattern is running, and whether that's the host's doing
    pub beat_running: AtomicBool,
    pub beat_following: AtomicBool,
    /// the host's tempo (f64 bits; 0: not known)
    pub host_bpm: AtomicU64,
    pub playing: AtomicBool,
    /// time spent in `process` and audio time rendered since the editor last read them (ns), and
    /// the worst block (a fraction of its duration)
    pub busy_ns: AtomicU64,
    pub audio_ns: AtomicU64,
    pub load_peak: AtomicF32,
    sample_rate: AtomicU64,
    /// the engine stopped (a panic, or a non-finite sample): silent until it is re-created
    pub faulted: AtomicBool,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, Pending> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// See [`Shared::transaction`](#structfield.transaction). Don't call into the host under this.
    pub fn transaction(&self) -> std::sync::MutexGuard<'_, ()> {
        self.transaction.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Change what the audio thread will take next. Main thread.
    pub fn edit(&self, f: impl FnOnce(&mut Pending)) {
        let mut p = self.lock();
        f(&mut p);
        self.dirty.store(true, Ordering::Release);
    }

    /// A note from the on-screen keys. If the queue is full, every UI key lifts instead, so a
    /// dropped release can't leave a note stuck.
    pub fn ui_note(&self, note: UiNote) {
        self.edit(|p| {
            if p.notes.len() < MAX_UI_NOTES {
                p.notes.push(note);
            } else {
                p.notes.clear();
                p.clear_ui_keys = true;
            }
        });
    }

    /// Lift every key the UI holds (the window closed).
    pub fn clear_ui_keys(&self) {
        self.edit(|p| {
            p.notes.clear();
            p.clear_ui_keys = true;
        });
    }

    /// Send a voice built off the audio thread. Dropped if it isn't for the current sample rate.
    pub fn send_voice(&self, voice: Box<HumanVoice>, body: BodyMix) {
        let mut p = self.lock();
        if voice.fs_out != p.sample_rate {
            drop(p);
            return;
        }
        let freed = (p.retired_voice.take(), p.voice.replace((voice, body)));
        p.voice_when_quiet = false;
        self.dirty.store(true, Ordering::Release);
        drop(p);
        drop(freed); // outside the lock: the audio thread must not find it busy for this long
    }

    /// Send a voice rebuilt for a throat turned live ([`Core::wants_voice`]), built off the audio
    /// thread. The audio thread swaps it in once its voice is quiet. Dropped if it isn't for the
    /// current sample rate, or a new body's voice is waiting (built for the current throat).
    pub fn send_throat_voice(&self, voice: Box<HumanVoice>, body: BodyMix) {
        let mut p = self.lock();
        if voice.fs_out != p.sample_rate || (p.voice.is_some() && !p.voice_when_quiet) {
            drop(p);
            return;
        }
        let freed = (p.retired_voice.take(), p.voice.replace((voice, body)));
        p.voice_when_quiet = true;
        self.dirty.store(true, Ordering::Release);
        drop(p);
        drop(freed);
    }

    /// New lyrics: for the audio thread, and for the editor to show.
    pub fn send_lyrics(&self, syllables: Vec<Syllable>) {
        let live = syllables_from(&syllables);
        *self.syllables.lock().unwrap_or_else(|e| e.into_inner()) = syllables;
        self.syllables_version.fetch_add(1, Ordering::Relaxed);
        let mut p = self.lock();
        let freed = (p.retired_syllables.take(), p.syllables.replace(live));
        self.dirty.store(true, Ordering::Release);
        drop(p);
        drop(freed);
    }

    /// A number no set of speech plans has had.
    pub fn next_generation(&self) -> u32 {
        self.generations.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// New plans for the lines: for the audio thread, and for the editor to show.
    pub fn send_speech(&self, lines: Vec<SpokenLine>, reset: bool) {
        let generation = self.next_generation();
        let plans = gestures_of(&lines);
        {
            let mut doc = self.speech.lock().unwrap_or_else(|e| e.into_inner());
            doc.lines = lines;
            doc.lines_generation = generation;
        }
        let mut p = self.lock();
        let reset = reset || p.speech.as_ref().is_some_and(|s| s.reset);
        let freed = (p.retired_speech.take(), p.speech.replace(NewSpeech { plans, generation, reset }));
        self.dirty.store(true, Ordering::Release);
        drop(p);
        drop(freed);
    }

    /// A new pattern for the sequencer.
    pub fn send_beat_steps(&self, steps: Vec<Option<BeatStep>>) {
        let mut p = self.lock();
        let freed = (p.retired_steps.take(), p.beat_steps.replace(steps));
        self.dirty.store(true, Ordering::Release);
        drop(p);
        drop(freed);
    }

    /// A pad pressed on the page. If too many are waiting (a host that stopped processing), it's lost.
    pub fn ui_hit(&self, step: BeatStep) {
        self.edit(|p| {
            if p.hits.len() < MAX_UI_HITS {
                p.hits.push(step);
            }
        });
    }

    /// Say this once, now, if Speak is the mode (the consonant chart).
    pub fn send_pad(&self, line: SpokenLine) {
        let generation = self.next_generation();
        let gestures = line.plan.gestures.clone();
        {
            let mut doc = self.speech.lock().unwrap_or_else(|e| e.into_inner());
            doc.pad = Some(line);
            doc.pad_generation = generation;
        }
        let mut p = self.lock();
        let freed = (p.retired_pad.take(), p.pad.replace((gestures, generation)));
        self.dirty.store(true, Ordering::Release);
        drop(p);
        drop(freed);
    }

    /// What was prepared for a new [`Core`], for the editor to show.
    pub fn adopt(&self, prepared: Prepared) {
        *self.syllables.lock().unwrap_or_else(|e| e.into_inner()) = prepared.syllables;
        self.syllables_version.fetch_add(1, Ordering::Relaxed);
        let mut doc = self.speech.lock().unwrap_or_else(|e| e.into_inner());
        doc.lines = prepared.speech;
        doc.lines_generation = prepared.generation;
    }

    /// Start afresh, as `initialize` does: nothing queued is for the new [`Core`].
    pub fn restart(&self, sample_rate: f64) {
        let fresh = Pending { sample_rate, notes: Vec::with_capacity(MAX_UI_NOTES), hits: Vec::with_capacity(MAX_UI_HITS), ..Default::default() };
        let mut p = self.lock();
        let old = std::mem::replace(&mut *p, fresh);
        // under the same lock: an edit published right after must keep its notification
        self.dirty.store(false, Ordering::Release);
        drop(p);
        drop(old);
        let mut scope = self.scope.lock().unwrap_or_else(|e| e.into_inner());
        scope.clear();
        scope.reserve_exact(SCOPE_SAMPLES);
        drop(scope);
        self.sample_rate.store(sample_rate.to_bits(), Ordering::Relaxed);
        self.faulted.store(false, Ordering::Relaxed);
        self.revision.fetch_add(1, Ordering::Relaxed);
    }

    /// The current sample rate (0: not active).
    pub fn sample_rate(&self) -> f64 {
        f64::from_bits(self.sample_rate.load(Ordering::Relaxed))
    }

    /// Keep this block of output for the editor, if someone is looking. On the audio thread: a busy
    /// lock or a slow editor loses some of the display, never time.
    pub fn feed_scope(&self, block: &[f32]) {
        if self.watch.load(Ordering::Relaxed) <= 0 {
            return;
        }
        if let Ok(mut scope) = self.scope.try_lock() {
            let room = scope.capacity() - scope.len();
            scope.extend_from_slice(&block[..block.len().min(room)]);
        }
    }

    /// Someone is looking: collect telemetry for a little longer.
    pub fn watch(&self) {
        self.watch.store((WATCH_TIME * self.sample_rate()) as i64, Ordering::Relaxed);
    }

    /// Account for one block's cost.
    pub fn note_load(&self, busy_ns: u64, samples: usize) {
        let audio = (samples as f64 / self.sample_rate() * 1e9) as u64;
        self.busy_ns.fetch_add(busy_ns, Ordering::Relaxed);
        self.audio_ns.fetch_add(audio, Ordering::Relaxed);
        let used = busy_ns as f32 / audio.max(1) as f32;
        if used > self.load_peak.load() {
            self.load_peak.store(used);
        }
    }
}

/// Sing mode's note-to-note glide state, driven purely by key presses and releases.
#[derive(Clone, Copy, Debug, PartialEq)]
enum SingGlide {
    /// Detached note or silence: 30 ms scored, 60 ms unscored.
    Off,
    /// Key held after a note-to-note move (legato, held melisma, or key-release fallback):
    /// follows the Glide parameter (30 ms floor; 60 ms floor during unscored consonant gaps).
    Active,
    /// Every key released from `Active`: finishes any in-flight scored release/coda at the
    /// latched glide time constant while unscored rest recovery uses 60 ms and rest automation
    /// does not affect either.
    Tail(f64),
}

pub struct Core {
    engine: Engine,
    singer: Singer,
    mode: Mode,
    params: VoiceParams,
    /// the Hold breath toggle (Play)
    hold: bool,
    /// when true the tongue tip rests behind the lower incisors (`rest_tip`); moving `tongue_tip_x`
    /// or `tongue_tip_y` pins it (`false`), and `Pending.tip_free = Some(true)` frees it again
    tip_free: bool,
    /// keys down in Play, oldest first
    play_keys: Vec<u8>,
    /// Sing's note-to-note glide state
    sing_glide: SingGlide,
    /// keys down per owner, as bit masks: a pitch lifts when its last owner lets go
    host_keys: u128,
    ui_keys: u128,
    start_syllable: usize,
    transport: Transport,
    tele: VoiceTelemetry,
    block: Vec<f64>,
    labels: [u8; TELE_LABELS],
    /// presses so far (see [`Shared::note_serial`])
    presses: u32,
    /// each line's gestures, and the generation of those plans
    speech: Vec<Vec<Gesture>>,
    speech_generation: u32,
    speech_cursor: usize,
    speech_start: usize,
    /// the last one-shot, kept until the main thread can free it
    pad: Vec<Gesture>,
    /// what's being said, as [`Shared`] shows it
    spoken_serial: u32,
    spoken_line: i32,
    spoken_generation: u32,
    spoken_t0: f64,
    /// pitch ratio from the key that said this line
    key_bend: f64,
    /// each channel's bend, pressure and slide, and its slide when its last note started
    bend: [f32; 16],
    pressure: [f32; 16],
    slide: [f32; 16],
    slide_origin: [f32; 16],
    /// samples left of each channel's landing (`SLIDE_LANDING` after a note starts, `landing`
    /// samples): a slide in it is where the finger landed, not a move
    slide_landing: [usize; 16],
    landing: usize,
    /// the last bend from any channel: the wheel when MPE is off
    last_bend: f32,
    /// the channel each key last started on (the on-screen keys: 0)
    note_channel: [u8; 128],
    /// the last note started (Speak, Beatbox)
    last_on: Option<u8>,
    /// the note whose channel's expression moves the voice, and that channel
    expr_note: Option<u8>,
    expr_channel: u8,
    /// each key's poly pressure
    key_pressure: [f32; 128],
    /// each key's velocity when it was last pressed (MIDI units)
    key_velocity: [f64; 128],
    /// the pressure and brightness the engine has now. They glide to `expression()`: a step every
    /// `EXPR_STEP` samples (`expr_left` to the next), each `expr_coef` of the way left
    expr_now: (f64, f64),
    expr_moving: bool,
    expr_left: usize,
    expr_coef: f64,
    /// the sequencer is following the host's transport
    following: bool,
    follow_host: bool,
    /// the host is playing, as of this block: what was queued before it starts is for its timeline
    host_playing: bool,
    /// the user's tempo: following the host overwrites the sequencer's
    beat_bpm: f64,
    mic_on: bool,
    close_mic: CloseMic,
    /// keys humming in Beatbox, oldest first
    hums: Vec<Hum>,
    /// Sing while the host plays: what was heard and the sample (on `clock`) each is due. In the
    /// order heard, and so in time order too: a note-on moved earlier takes what is before it along.
    ahead: VecDeque<(u64, Ahead)>,
    /// samples rendered since the start
    clock: u64,
    /// nothing heard later may be moved before this (the last note-on, all-off or jump queued)
    barrier: u64,
    /// the last note-on queued: when it was heard, and when it is due
    ahead_on: (u64, u64),
    /// the syllable the next note heard will sing, the note-ons queued, and the host's keys as of the events heard
    plan_next: usize,
    /// the syllable of the note heard last (sounding, or queued), for a legato onset's coda
    plan_last: Option<usize>,
    ahead_sings: usize,
    heard_keys: u128,
    /// when the last note-off was heard (on `clock`), for a note that bridges it
    off_heard: Option<u64>,
    /// the host's keys let go but still held for the next note (Legato), and when they let go anyway
    pending_lift: u128,
    lift_due: u64,
    /// the style envelope: where it started (on `clock`), and whether it is still on its way
    env_start: Option<u64>,
    env_running: bool,
    /// whether the last block timed Sing for the track (the host playing, Live off)
    was_track: bool,
    /// samples until the next telemetry snapshot
    tele_due: i64,
    tele_every: i64,
    /// when a voice trait last moved (on `clock`), and whether a voice for them has been asked for
    traits_moved: u64,
    voice_asked: bool,
}

impl Core {
    /// Build the instrument from a project's state. Allocates: not on the audio thread.
    pub fn new(sample_rate: f64, settings: &Settings, prepared: &Prepared, params: VoiceParams, shared: &Shared) -> Core {
        // the male with the longest throat is the largest airway at this rate, so telemetry sized
        // for it fits any body the editor may send
        let mut engine = Engine::new(sample_rate);
        let mut tele = VoiceTelemetry::default();
        let mut block = Vec::new();
        let info = engine.set_body(BodyMix::with_throat(0.0, 0.0, BodyMix::THROAT_RANGE.1));
        tele.reserve(info.n_ph + info.n_or, &mut block);
        // the other buffer of the swap with the editor
        let mut frame = shared.telemetry.lock().unwrap_or_else(|e| e.into_inner());
        frame.block = Vec::with_capacity(block.capacity());
        frame.fresh = false;
        drop(frame);

        // the throat is a host parameter: the voice is built for its value
        let body = settings.body.with_traits_of(params.traits());
        engine.set_body(body);
        // an instance that isn't sounding costs nothing: a host with several of them on one audio
        // thread had each simulate an idle airway at full cost
        engine.set_sleep(true);
        let mut singer = Singer::new();
        singer.body = body;
        let _ = singer.set_syllables(syllables_from(&prepared.syllables));
        singer.set_cursor(settings.start_syllable);
        let mut core = Core {
            engine,
            singer,
            mode: settings.mode,
            params,
            hold: false,
            tip_free: settings.tip_free,
            play_keys: Vec::with_capacity(128),
            sing_glide: SingGlide::Off,
            host_keys: 0,
            ui_keys: 0,
            start_syllable: settings.start_syllable,
            transport: Transport::default(),
            tele,
            block,
            labels: [0; TELE_LABELS],
            presses: 0,
            speech_cursor: settings.speech.start_line.min(prepared.speech.len().saturating_sub(1)),
            speech_start: settings.speech.start_line.min(prepared.speech.len().saturating_sub(1)),
            speech: gestures_of(&prepared.speech),
            speech_generation: prepared.generation,
            pad: Vec::new(),
            spoken_serial: shared.spoken_serial.load(Ordering::Relaxed).wrapping_add(1),
            spoken_line: NOT_SPEAKING,
            spoken_generation: 0,
            spoken_t0: 0.0,
            key_bend: 1.0,
            bend: [0.5; 16],
            pressure: [0.0; 16],
            slide: [0.5; 16],
            slide_origin: [0.5; 16],
            slide_landing: [0; 16],
            landing: (SLIDE_LANDING * sample_rate) as usize,
            last_bend: 0.5,
            note_channel: [0; 128],
            last_on: None,
            expr_note: None,
            expr_channel: 0,
            key_pressure: [0.0; 128],
            key_velocity: [96.0; 128],
            expr_now: (0.0, 0.0),
            expr_moving: false,
            expr_left: 0,
            expr_coef: 1.0 - exp(-(EXPR_STEP as f64 / sample_rate) / EXPR_GLIDE),
            following: false,
            follow_host: settings.beat.follow,
            host_playing: false,
            beat_bpm: settings.beat.bpm,
            mic_on: settings.beat.mic,
            close_mic: CloseMic::new(sample_rate),
            hums: Vec::with_capacity(2 * 128),
            ahead: VecDeque::with_capacity(MAX_AHEAD),
            clock: 0,
            barrier: 0,
            ahead_on: (0, 0),
            plan_next: 0,
            plan_last: None,
            ahead_sings: 0,
            heard_keys: 0,
            off_heard: None,
            pending_lift: 0,
            lift_due: 0,
            env_start: None,
            env_running: false,
            was_track: false,
            tele_due: 0,
            tele_every: (sample_rate / TELEMETRY_RATE) as i64,
            traits_moved: 0,
            voice_asked: false,
        };
        core.engine.set_source(&SourcePatch { f0: Some(settings.f0), voiced: Some(settings.voiced), ..Default::default() });
        core.engine.set_beat_steps(&settings.beat.steps);
        core.engine.set_beat_tempo(Some(settings.beat.bpm), Some(settings.beat.swing));
        shared.tip_pinned.store(!settings.tip_free, Ordering::Release);
        core.apply_params_with_snap(true);
        core.settle_expression();
        // a voice's first control step sizes some of its buffers: not on the audio thread
        core.engine.render(&mut [0.0; SUB_BLOCK]);
        core
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    pub fn singer(&self) -> &Singer {
        &self.singer
    }

    /// The line a note says next.
    pub fn speech_cursor(&self) -> usize {
        self.speech_cursor
    }

    /// The latency to report to the host: Beatbox's and Sing's (for their notes' lead-in).
    pub fn latency_samples(&self) -> u32 {
        match self.mode {
            Mode::Beatbox => (BEAT_LATENCY * self.engine.sample_rate).round() as u32,
            Mode::Sing if self.params.live => 0,
            Mode::Sing => (SING_LATENCY * self.engine.sample_rate).round() as u32,
            Mode::Play | Mode::Speak => 0,
        }
    }

    /// Pitch glide time constants `(source_glide, score_glide, bend_glide)` for the current mode
    /// and Sing state.
    fn glide_times(&self) -> (f64, f64, Option<f64>) {
        match self.mode {
            Mode::Sing => match self.sing_glide {
                SingGlide::Active => {
                    let g = (self.params.glide as f64).max(SCORE_GLIDE);
                    (g.max(DEFAULT_SOURCE.glide), g, Some(SCORE_GLIDE))
                }
                SingGlide::Tail(g) => (DEFAULT_SOURCE.glide, g, Some(SCORE_GLIDE)),
                SingGlide::Off => (DEFAULT_SOURCE.glide, SCORE_GLIDE, Some(SCORE_GLIDE)),
            },
            // Glide is the keys' portamento; a bend follows the wheel at 30 ms, as in Sing
            Mode::Play => (self.params.glide as f64, SCORE_GLIDE, Some(SCORE_GLIDE)),
            Mode::Speak | Mode::Beatbox => (DEFAULT_SOURCE.glide, SCORE_GLIDE, None),
        }
    }

    fn apply_glide(&mut self) {
        let (source_glide, score_glide, bend_glide) = self.glide_times();
        self.engine.set_score_glide(score_glide);
        self.engine.set_bend_glide(bend_glide);
        self.engine.set_source(&SourcePatch { glide: Some(source_glide), ..Default::default() });
    }

    fn apply_params(&mut self) {
        self.apply_params_with_snap(false);
    }

    fn apply_params_with_snap(&mut self, snap: bool) {
        let p = self.params;
        if self.singer.vibrato != p.vibrato as f64 {
            self.singer.vibrato = p.vibrato as f64;
            self.engine.set_sung_vibrato(self.singer.vibrato);
        }
        self.singer.vibrato_env = VibratoEnvelope { delay: exact(p.vibrato_delay), rise: exact(p.vibrato_rise) };
        // a legato line sings its consonants shorter, down to `SHORTEST_CONSONANTS` at 100 %
        let l = if p.legato.is_finite() { p.legato.clamp(0.0, 1.0) as f64 } else { 0.0 };
        self.singer.consonants = 1.0 - (1.0 - SHORTEST_CONSONANTS) * l;
        // while singing, the notes' own gestures carry the vibrato: a base depth would shake the onset
        let depth = if self.mode == Mode::Play { p.vibrato as f64 } else { 0.0 };
        let (source_glide, score_glide, bend_glide) = self.glide_times();
        self.engine.set_score_glide(score_glide);
        self.engine.set_bend_glide(bend_glide);
        // the Breath and Bright dials glide, with the pressure and slide on them (`render`)
        self.engine.set_source(&SourcePatch {
            vibrato_depth: Some(depth),
            vibrato_rate: Some(p.vibrato_rate as f64),
            tension: Some(p.pressed as f64),
            breathiness: Some(p.breathy as f64),
            roughness: Some(p.rough as f64),
            fry: Some(p.fry as f64),
            glide: Some(source_glide),
            ..Default::default()
        });
        self.apply_artic(snap);
        self.apply_styles();
        self.glide_expression();
        // the MPE switch changes which channels bend what
        self.update_bend();
    }

    /// Apply the authoritative base articulation for the current mode.
    ///
    /// - In `Play`, every mouth, tongue and throat host parameter drives the airway directly (with
    ///   `tongue_tip_x`/`tongue_tip_y` active when `!tip_free`, and `rest_tip` when `tip_free`).
    /// - In `Sing` and `Speak`, the base stays neutral so a held Play posture or automation lane
    ///   never fights planned gestures or leaves the soft palate open during oral sounds.
    /// - In `Beatbox`, the base is the body's ready posture (`beat_ready`), without mutating Play's
    ///   host parameters.
    /// - `ring` (epilarynx) applies in every mode: Sing exposes it as Ring and Play as Twang.
    ///
    /// When `snap` is true (at `Core::new` and on mode transitions, when nothing is sounding), live
    /// articulator positions and velocities jump to the new posture so the very first note or hit
    /// after switching modes never sounds through the previous mode's posture.
    fn apply_artic(&mut self, snap: bool) {
        let p = self.params;
        let mut a = ArticPatch::default();
        for k in ArticKey::ALL {
            a.set(k, NEUTRAL.get(k));
        }
        let tip_free = match self.mode {
            Mode::Play => {
                a.set(ArticKey::LipWidth, 1.0 - p.rounding as f64);
                a.set(ArticKey::LipAp, p.lips_open as f64);
                a.set(ArticKey::LipProt, p.lip_protrude as f64);
                a.set(ArticKey::Jaw, p.jaw as f64);
                a.set(ArticKey::TbX, p.tongue_x as f64);
                a.set(ArticKey::TbY, p.tongue_y as f64);
                a.set(ArticKey::Root, p.tongue_root as f64);
                a.set(ArticKey::TtCurl, p.tip_curl as f64);
                a.set(ArticKey::Labiodental, p.labiodental as f64);
                a.set(ArticKey::Lateral, p.lateral as f64);
                a.set(ArticKey::Velum, p.soft_palate as f64);
                a.set(ArticKey::Larynx, p.larynx as f64);
                a.set(ArticKey::Ventricular, p.false_folds as f64);
                if !self.tip_free {
                    a.set(ArticKey::TtX, p.tongue_tip_x as f64);
                    a.set(ArticKey::TtY, p.tongue_tip_y as f64);
                }
                self.tip_free
            }
            Mode::Sing | Mode::Speak => true,
            Mode::Beatbox => {
                a.merge(&beat_ready(self.engine.info().body));
                true
            }
        };
        if tip_free {
            let rest = rest_tip(
                a.get(ArticKey::Jaw).unwrap_or(NEUTRAL.jaw),
                a.get(ArticKey::TbX).unwrap_or(NEUTRAL.tb_x),
                a.get(ArticKey::TbY).unwrap_or(NEUTRAL.tb_y),
            );
            a.set(ArticKey::TtX, rest.x);
            a.set(ArticKey::TtY, rest.y);
        }
        a.set(ArticKey::Epilarynx, p.ring as f64);
        if snap {
            let v = self.engine.voice_mut();
            v.artic.tip_free = tip_free;
            v.artic.snap(&a);
            let x = v.artic.x;
            v.airway.apply(&x, 0.0);
            v.airway.net.snap_to_targets();
        } else {
            self.engine.set_artic(&a, Some(tip_free));
        }
    }

    /// The engine's bend: the key's transposition, the wheel, and the sounding note's own bend.
    fn update_bend(&mut self) {
        let mpe = self.params.mpe;
        let wheel = if mpe { self.bend[0] } else { self.last_bend };
        let ch = self.expr_channel as usize;
        let note = if mpe && ch != 0 { pow(2.0, (self.bend[ch] as f64 - 0.5) * 2.0 * MPE_BEND_RANGE / 12.0) } else { 1.0 };
        // a NaN range would bend the voice to NaN: silence
        let range = if self.params.bend_range.is_finite() { self.params.bend_range.clamp(0.0, BEND_RANGE_MAX) } else { BEND_RANGE } as f64;
        self.engine.set_bend(self.key_bend * pow(2.0, (wheel as f64 - 0.5) * 2.0 * range / 12.0) * note);
    }

    /// The lung pressure and brightness, with the sounding note's velocity, pressure and slide on
    /// the dials. The Breath dial is the pressure at velocity 96; a sung or played note's velocity
    /// moves it (`note_pressure`) and its aftertouch adds to that, up to `BREATH_MAX`. A release
    /// keeps the last note's.
    fn expression(&self) -> (f64, f64) {
        let ch = self.expr_channel as usize;
        let press = self.pressure[ch].max(self.expr_note.map_or(0.0, |note| self.key_pressure[note as usize])) as f64;
        let dial = self.params.breath as f64;
        let played = match (self.mode, self.expr_note) {
            (Mode::Sing | Mode::Play, Some(note)) => note_pressure(dial, self.key_velocity[note as usize], BREATH_MAX as f64),
            _ => dial,
        };
        let breath = (played * (1.0 + PRESSURE_DEPTH * press)).min(BREATH_MAX as f64);
        let slide = if self.params.mpe { (self.slide[ch] - self.slide_origin[ch]) as f64 * SLIDE_DEPTH } else { 0.0 };
        (breath, (self.params.bright as f64 + slide).clamp(0.0, 1.0))
    }

    /// The pressure, the slide or their dials moved: glide there. Controllers come in steps (7-bit
    /// ones, and through the VST3 layer once a block), which the voice would otherwise repeat.
    fn glide_expression(&mut self) {
        if !self.expr_moving {
            self.expr_moving = true;
            self.expr_left = 0;
        }
    }

    /// One step of the glide.
    fn step_expression(&mut self) {
        let (pressure, brightness) = self.expression();
        let (dp, db) = (pressure - self.expr_now.0, brightness - self.expr_now.1);
        if dp.abs() < 0.01 && db.abs() < 0.001 {
            self.expr_now = (pressure, brightness);
            self.expr_moving = false;
        } else {
            self.expr_now.0 += dp * self.expr_coef;
            self.expr_now.1 += db * self.expr_coef;
        }
        self.engine.set_source(&SourcePatch { pressure: Some(self.expr_now.0), brightness: Some(self.expr_now.1), ..Default::default() });
    }

    /// Put the pressure and brightness where they are going, at once.
    fn settle_expression(&mut self) {
        self.expr_now = self.expression();
        self.expr_moving = false;
        self.engine.set_source(&SourcePatch { pressure: Some(self.expr_now.0), brightness: Some(self.expr_now.1), ..Default::default() });
    }

    /// The note now sounding: its channel's expression moves the voice. With nothing sounding the
    /// last one's channel stays, so a release tail keeps following it.
    fn sounding(&self) -> Option<u8> {
        match self.mode {
            Mode::Sing => self.singer.sounding_note(),
            Mode::Play => self.play_keys.last().copied(),
            Mode::Speak | Mode::Beatbox => self.last_on,
        }
    }

    /// A key starts a note on this channel (before it is pressed).
    fn note_started(&mut self, midi: u8, channel: u8) {
        let ch = channel as usize;
        self.note_channel[midi as usize] = channel;
        self.slide_origin[ch] = self.slide[ch];
        self.slide_landing[ch] = self.landing;
        // a controller needn't send a closing zero
        self.key_pressure[midi as usize] = 0.0;
        self.last_on = Some(midi);
    }

    /// A key went down or up: follow the note now sounding.
    fn follow_expression(&mut self) {
        let Some(note) = self.sounding() else { return };
        self.expr_note = Some(note);
        self.expr_channel = self.note_channel[note as usize];
        // the same key on the same channel still starts its slide over
        self.update_bend();
        self.glide_expression();
    }

    /// Every channel's bend, pressure and slide back to rest.
    fn clear_expression(&mut self) {
        self.bend = [0.5; 16];
        self.last_bend = 0.5;
        self.pressure = [0.0; 16];
        self.slide = [0.5; 16];
        self.slide_origin = [0.5; 16];
        self.key_pressure = [0.0; 128];
        self.update_bend();
        self.glide_expression();
    }

    fn update_gate(&mut self) {
        let on = self.mode == Mode::Play && (self.hold || !self.play_keys.is_empty());
        self.engine.set_gate(if on { 1.0 } else { 0.0 });
    }

    fn press(&mut self, midi: u8, velocity: f64) {
        self.presses = self.presses.wrapping_add(1);
        self.key_velocity[midi as usize] = velocity;
        match self.mode {
            Mode::Sing => self.start_envelope(self.singer.sounding_note().is_some()),
            Mode::Play => self.start_envelope(!self.play_keys.is_empty()),
            Mode::Speak | Mode::Beatbox => {}
        }
        match self.mode {
            Mode::Sing => {
                match self.singer.sounding_note() {
                    Some(prev) if prev != midi => self.sing_glide = SingGlide::Active,
                    Some(_) => {}
                    None => self.sing_glide = SingGlide::Off,
                }
                self.apply_glide();
                self.singer.note_on(&mut self.engine, midi);
            }
            Mode::Play => {
                self.play_keys.retain(|&k| k != midi);
                self.play_keys.push(midi);
                self.engine.set_source(&SourcePatch::f0(midi_to_hz(midi as f64)));
                self.update_gate();
            }
            Mode::Speak => {
                let semitones = (midi as f64 - SPEECH_ROOT).clamp(-SPEECH_RANGE, SPEECH_RANGE);
                self.say_next(pow(2.0, semitones / 12.0));
            }
            // by owner: see `beat_key`
            Mode::Beatbox => {}
        }
    }

    fn lift(&mut self, midi: u8) {
        match self.mode {
            Mode::Sing => {
                let was = self.singer.sounding_note();
                self.singer.note_off(&mut self.engine, midi);
                let now = self.singer.sounding_note();
                if now.is_none() {
                    if matches!(self.sing_glide, SingGlide::Active) {
                        self.sing_glide = SingGlide::Tail((self.params.glide as f64).max(SCORE_GLIDE));
                        self.apply_glide();
                    }
                } else if now != was {
                    self.sing_glide = SingGlide::Active;
                    self.apply_glide();
                }
            }
            // a line is a one-shot: it ends by itself, or when the next one cuts it
            Mode::Speak => {}
            Mode::Beatbox => {}
            Mode::Play => {
                self.play_keys.retain(|&k| k != midi);
                // fall back to the most recent note still held (legato)
                if let Some(&last) = self.play_keys.last() {
                    self.engine.set_source(&SourcePatch::f0(midi_to_hz(last as f64)));
                }
                self.update_gate();
            }
        }
    }

    /// Stop everything the keys are doing, and what was heard ahead.
    fn stop_notes(&mut self) {
        self.ahead.clear();
        self.heard_keys = 0;
        self.off_heard = None;
        self.ahead_sings = 0;
        self.barrier = 0;
        self.ahead_on = (0, 0);
        self.halt();
    }

    /// Stop everything the keys are doing now (an all-off from the queue: what was heard after it stays).
    fn halt(&mut self) {
        self.singer.stop_all(&mut self.engine);
        self.pending_lift = 0;
        // the next note starts the styles' envelope afresh; until then they stand at their dials
        self.env_start = None;
        self.apply_styles();
        self.sing_glide = SingGlide::Off;
        self.apply_glide();
        self.play_keys.clear();
        self.host_keys = 0;
        self.ui_keys = 0;
        if self.mode == Mode::Speak {
            self.stop_speaking();
        }
        if self.mode == Mode::Beatbox {
            self.hums.clear();
            let now = self.engine.clock();
            self.engine.release_at(HUM_TAG, now);
        }
        self.update_gate();
    }

    /// When a sound asked for now should land: `BEAT_LATENCY` on, while the host's timeline is
    /// running and it compensates; otherwise as soon as the mouth can make it.
    fn beat_time(&mut self, id: &str) -> f64 {
        let wait = if self.host_playing { BEAT_LATENCY } else { self.engine.beat_lead(id) };
        self.engine.clock() + wait
    }

    /// A sound from a pad, or from a host note on the drum map.
    fn beat_hit(&mut self, step: BeatStep) {
        let hit = self.beat_time(step.id.as_str());
        self.engine.beat_hit_at(&step, hit, BEAT_HIT_LEN, None);
    }

    /// Hum this key's pitch, in place of whatever was humming.
    fn start_hum(&mut self, hum: Hum) {
        let hit = self.beat_time(HUM);
        self.engine.release_at(HUM_TAG, hit);
        let step = BeatStep { id: Label::new(HUM), note: Some(hum.pitch), accent: Some(hum.accent) };
        self.engine.beat_hit_at(&step, hit, HUM_LEN, Some(HUM_TAG));
    }

    /// The hums changed: the newest key held hums, or nothing does. `top` is what was humming.
    fn resolve_hums(&mut self, top: Option<(Owner, u8)>) {
        let now = self.hums.last().copied();
        match now {
            Some(h) if top != Some((h.owner, h.midi)) => self.start_hum(h),
            Some(_) => {}
            None if top.is_some() => {
                let t = self.beat_time(HUM);
                self.engine.release_at(HUM_TAG, t);
            }
            None => {}
        }
    }

    /// A key went down or up in Beatbox. The two owners' numbers mean different pitches, so the
    /// shared press and release masks don't apply here.
    fn beat_key(&mut self, owner: Owner, midi: u8, velocity: f64, on: bool) {
        let accent = (velocity / 100.0).clamp(0.4, 1.25);
        let pitch = match owner {
            Owner::Ui => midi as f64,
            Owner::Host if midi >= HUM_FROM => (midi - HUM_DOWN) as f64,
            Owner::Host => {
                if on && let Some(id) = drum_pad(midi) {
                    self.presses = self.presses.wrapping_add(1);
                    self.beat_hit(BeatStep { id: Label::new(id), note: None, accent: Some(accent) });
                }
                return;
            }
        };
        let top = self.hums.last().map(|h| (h.owner, h.midi));
        self.hums.retain(|h| !(h.owner == owner && h.midi == midi));
        if on {
            self.presses = self.presses.wrapping_add(1);
            self.hums.push(Hum { owner, midi, pitch, accent });
            // a repeat of the key humming is a new note
            if top == Some((owner, midi)) {
                let h = self.hums[self.hums.len() - 1];
                self.start_hum(h);
                return;
            }
        }
        self.resolve_hums(top);
    }

    /// Follow the host's transport with the sequencer, or stop following it.
    fn follow_beat(&mut self, t: Transport) {
        let host = if self.mode == Mode::Beatbox && self.follow_host && t.playing { t.beats.zip(t.tempo).filter(|(_, bpm)| *bpm > 0.0) } else { None };
        match host {
            Some((beats, bpm)) => {
                if !self.following {
                    self.engine.set_beat_playing(false);
                    self.following = true;
                }
                let end = beats + t.samples as f64 / self.engine.sample_rate * bpm / 60.0;
                self.engine.beat_follow(beats, end, bpm, BEAT_LATENCY);
            }
            None if self.following => self.stop_following(),
            None => {}
        }
    }

    fn stop_following(&mut self) {
        self.following = false;
        self.engine.beat_stop_following();
        self.engine.set_beat_tempo(Some(self.beat_bpm), None);
        self.hum_again();
    }

    /// Stopping the sequencer clears the score, a hum still held with it.
    fn hum_again(&mut self) {
        if let Some(h) = self.hums.last().copied() {
            self.start_hum(h);
        }
    }

    fn mark_spoken(&mut self, line: i32, generation: u32, t0: f64) {
        self.spoken_serial = self.spoken_serial.wrapping_add(1);
        self.spoken_line = line;
        self.spoken_generation = generation;
        self.spoken_t0 = t0;
    }

    /// Say the next line, at this pitch ratio. The whole contour moves through the bend, so a plan
    /// isn't rebuilt per note.
    fn say_next(&mut self, key_bend: f64) {
        if self.speech_cursor >= self.speech.len() {
            return;
        }
        self.key_bend = key_bend;
        self.update_bend();
        let t0 = self.engine.schedule(&self.speech[self.speech_cursor], SPEECH_LEAD, true);
        self.mark_spoken(self.speech_cursor as i32, self.speech_generation, t0);
        self.speech_cursor = (self.speech_cursor + 1) % self.speech.len();
    }

    fn stop_speaking(&mut self) {
        self.engine.stop_speech();
        if self.spoken_line != NOT_SPEAKING {
            self.mark_spoken(NOT_SPEAKING, 0, 0.0);
        }
        self.key_bend = 1.0;
        self.update_bend();
    }

    fn lift_ui_keys(&mut self) {
        if self.mode == Mode::Beatbox {
            let top = self.hums.last().map(|h| (h.owner, h.midi));
            self.hums.retain(|h| h.owner != Owner::Ui);
            self.resolve_hums(top);
            return;
        }
        let mine = self.ui_keys;
        self.ui_keys = 0;
        for midi in 0..128u8 {
            let bit = 1u128 << midi;
            if mine & bit != 0 && self.host_keys & bit == 0 {
                self.lift(midi);
            }
        }
    }

    /// Take what the editor has sent, if the lock is free.
    fn intake(&mut self, shared: &Shared) {
        if !shared.dirty.load(Ordering::Acquire) {
            return;
        }
        let Ok(mut p) = shared.pending.try_lock() else { return };
        shared.dirty.store(false, Ordering::Release);
        if p.voice_when_quiet && p.voice.is_some() && !self.engine.asleep() {
            // a voice trait's rebuild waits for silence: look again next block
            shared.dirty.store(true, Ordering::Release);
        } else if let Some((mut voice, body)) = p.voice.take() {
            // the new voice has no score: a sung note would hang, and its coda has nowhere to go
            if !p.voice_when_quiet {
                self.stop_notes();
            }
            p.voice_when_quiet = false;
            self.engine.install_voice(&mut voice, body);
            self.singer.body = body;
            p.retired_voice = Some(voice);
            self.voice_asked = false;
            // Beatbox's ready posture depends on the body
            self.apply_artic(true);
        }
        if let Some(syllables) = p.syllables.take() {
            p.retired_syllables = Some(self.singer.set_syllables(syllables));
            self.start_syllable = 0;
            self.plan_next = 0; // notes already heard keep theirs (clamped to the new lyrics)
        }
        if let Some(new) = p.speech.take() {
            p.retired_speech = Some(std::mem::replace(&mut self.speech, new.plans));
            self.speech_generation = new.generation;
            let last = self.speech.len().saturating_sub(1);
            self.speech_cursor = if new.reset { 0 } else { self.speech_cursor.min(last) };
            self.speech_start = if new.reset { 0 } else { self.speech_start.min(last) };
        }
        if let Some(mode) = p.mode.take()
            && mode != self.mode
        {
            self.stop_notes();
            if self.mode == Mode::Beatbox {
                self.stop_following();
                self.engine.set_beat_playing(false);
                // a pad's hit may still be on its way, with no sequencer to have cancelled it
                self.engine.stop_speech();
            }
            self.mode = mode;
            self.hold = false;
            self.update_gate();
            // Snap the destination mode's base posture so a note or hit in the same block never
            // sounds through the previous mode's posture (e.g. an open Play velum).
            self.apply_params_with_snap(true);
        }
        if p.source != SourcePatch::default() {
            self.engine.set_source(&p.source);
            p.source = SourcePatch::default();
        }
        if !p.artic.is_empty() {
            p.artic = ArticPatch::default();
            self.apply_artic(false);
        }
        if let Some(hold) = p.hold.take() {
            self.hold = hold;
            self.update_gate();
        }
        if let Some(i) = p.cursor.take() {
            self.singer.set_cursor(i);
            // for the next note heard: one heard already sings what it was planned with
            self.plan_next = self.singer.cursor();
            // picked while stopped: that is where playing starts from
            if !self.transport.playing {
                self.start_syllable = self.singer.cursor();
            }
        }
        if let Some(i) = p.speech_cursor.take() {
            self.speech_cursor = i.min(self.speech.len().saturating_sub(1));
            if !self.transport.playing {
                self.speech_start = self.speech_cursor;
            }
        }
        if let Some((gestures, generation)) = p.pad.take() {
            let old = std::mem::replace(&mut self.pad, gestures);
            p.retired_pad = Some(old);
            if self.mode == Mode::Speak {
                self.key_bend = 1.0;
                self.update_bend();
                let t0 = self.engine.schedule(&self.pad, SPEECH_LEAD, true);
                self.mark_spoken(SAYING_PAD, generation, t0);
            }
        }
        if let Some(steps) = p.beat_steps.take() {
            self.engine.set_beat_steps(&steps);
            p.retired_steps = Some(steps);
        }
        if p.beat_bpm.is_some() || p.beat_swing.is_some() {
            self.beat_bpm = p.beat_bpm.unwrap_or(self.beat_bpm);
            self.engine.set_beat_tempo(p.beat_bpm.take(), p.beat_swing.take());
        }
        if let Some(on) = p.mic.take() {
            self.mic_on = on;
        }
        if let Some(on) = p.follow_host.take() {
            self.follow_host = on;
        }
        if let Some(on) = p.beat_playing.take()
            && self.mode == Mode::Beatbox
            && !self.following
        {
            let was = self.engine.beat().playing;
            self.engine.set_beat_playing(on);
            if was && !on {
                self.hum_again();
            }
        }
        let Pending { hits, .. } = &mut *p;
        for step in hits.drain(..) {
            if self.mode == Mode::Beatbox {
                self.beat_hit(step);
            }
        }
        if std::mem::take(&mut p.speak_next) && self.mode == Mode::Speak {
            self.say_next(1.0);
        }
        if std::mem::take(&mut p.stop_speech) && self.mode == Mode::Speak {
            self.stop_speaking();
        }
        if p.clear_ui_keys {
            p.clear_ui_keys = false;
            self.lift_ui_keys();
            self.follow_expression();
        }
        let Pending { notes, .. } = &mut *p;
        for n in notes.drain(..) {
            if self.mode == Mode::Beatbox {
                if n.on {
                    self.note_started(n.midi & 127, 0);
                }
                self.beat_key(Owner::Ui, n.midi & 127, n.velocity, n.on);
                self.follow_expression();
                continue;
            }
            let bit = 1u128 << (n.midi & 127);
            if n.on {
                self.ui_keys |= bit;
                // a key held for Legato is the UI's now
                self.pending_lift &= !bit;
                // a key the host already holds stays the host's note, on its channel
                if self.host_keys & bit == 0 {
                    self.note_started(n.midi & 127, 0);
                    self.press(n.midi & 127, n.velocity);
                    self.lift_pending();
                }
            } else {
                let held = self.ui_keys & bit != 0;
                self.ui_keys &= !bit;
                if held && self.host_keys & bit == 0 {
                    self.lift(n.midi & 127);
                }
            }
            self.follow_expression();
        }
    }

    fn follow_transport(&mut self, t: Transport, shared: &Shared) {
        let was = self.transport;
        let started = t.playing && !was.playing;
        // back: by samples where the host gives them; beats made up at a new tempo move without a jump
        let jumped = t.playing
            && was.playing
            && t.tempo == was.tempo
            && match (t.samples_at, was.samples_at) {
                (Some(now), Some(last)) => now < last,
                _ => matches!((t.position, was.position), (Some(now), Some(last)) if now < last - 1e-3),
            };
        let restart = (started || jumped) && self.params.restart;
        if self.mode == Mode::Sing && t.playing && (jumped || leapt(&t, &was, self.engine.sample_rate)) {
            // what was heard before belongs before the jump, and is heard so once the host compensates:
            // it plays out, and the jump comes after it
            if self.params.live {
                self.run(Ahead::Jump { restart });
            } else {
                self.queue(Ahead::Jump { restart });
            }
        } else if restart {
            self.singer.set_cursor(self.start_syllable);
        }
        if restart {
            self.speech_cursor = self.speech_start;
        }
        if was.playing && !t.playing {
            self.stop_notes();
        }
        self.transport = t;
        self.follow_beat(t);
        shared.playing.store(t.playing, Ordering::Relaxed);
    }

    /// Start of a block: what the editor sent, the host parameters, the transport.
    pub fn begin_block(&mut self, params: &VoiceParams, transport: Transport, shared: &Shared) {
        self.host_playing = transport.playing;
        let params_changed = *params != self.params;
        let to_live = params.live && !self.params.live;
        let tip_moved = params.tongue_tip_x != self.params.tongue_tip_x || params.tongue_tip_y != self.params.tongue_tip_y;
        self.params = *params;
        // Read `tip_pinned` before `intake` so a mode switch into Play in the same block snaps
        // directly to the new tip state rather than snapping to the previous one.
        if tip_moved && !shared.callbacks_drive_tip.load(Ordering::Relaxed) {
            shared.tip_pinned.store(true, Ordering::Release);
        }
        let tip_free = !shared.tip_pinned.load(Ordering::Acquire);
        let tip_free_changed = tip_free != self.tip_free;
        self.tip_free = tip_free;
        self.intake(shared);
        // the voice traits turn the playing voice (the throat its pharynx, …), also while a note
        // sounds (no new voice)
        let now = self.engine.info().body;
        if now.with_traits_of(params.traits()) != now {
            self.engine.set_traits(params.traits());
            self.traits_moved = self.clock;
            self.voice_asked = false;
        }
        if params_changed || tip_free_changed {
            self.apply_params();
            if to_live {
                // what was heard ahead plays now, in order: from here on nothing waits
                while let Some((_, q)) = self.ahead.pop_front() {
                    self.run(q);
                }
            }
        }
        // Sing timed for the track from here: plan from the keys actually held, with no key held
        // for a played-in Legato and no times left from before (and before a jump in this block
        // clears them)
        let track = self.mode == Mode::Sing && self.host_playing && !self.params.live;
        if track && !self.was_track {
            self.lift_pending();
            self.heard_keys = self.host_keys;
            self.off_heard = None;
            self.barrier = self.clock;
            self.ahead_on = (self.clock, self.clock);
        }
        self.was_track = track;
        self.follow_transport(transport, shared);
    }

    /// A host event. Render up to its sample first. In Sing, while the host plays (and compensates
    /// the reported latency), it is played `SING_LATENCY` later, a note-on earlier by its onset.
    pub fn event(&mut self, ev: Event) {
        if self.mode == Mode::Sing && self.host_playing && !self.params.live {
            self.queue(Ahead::Host(ev));
        } else if let Event::NoteOff { midi } = ev
            && self.mode == Mode::Sing
            && self.bridge_samples() > 0
        {
            // played in: nothing says whether a note follows, so the key holds for the gap Legato
            // bridges, and lets go then if none came
            let due = self.clock + self.bridge_samples();
            self.key_up(midi, Some(due));
        } else {
            self.play(ev);
        }
    }

    /// Sing ahead: queue what was heard for its time.
    fn queue(&mut self, q: Ahead) {
        if self.ahead.len() >= MAX_AHEAD {
            // out of room (no allocation here): everything heard plays now, still in order
            while let Some((_, q)) = self.ahead.pop_front() {
                self.run(q);
            }
        }
        if self.ahead.is_empty() {
            self.plan_next = self.singer.cursor();
            self.plan_last = self.singer.sung();
        }
        let fs = self.engine.sample_rate;
        let latency = (SING_LATENCY * fs).round() as u64;
        let mut due = self.clock + latency;
        let mut q = q;
        match q {
            Ahead::Host(ev @ Event::NoteOn { midi, .. }) => {
                let bit = 1u128 << (midi & 127);
                let mut legato = self.heard_keys & !bit != 0 || (self.bridge_samples() > 0 && self.heard_keys & bit != 0);
                // with no key down, a note heard soon enough after the last one ended sings on from
                // it: the note-offs since the last note-on (still waiting) let go after it instead
                let bridge = self.bridge_samples();
                if !legato && self.heard_keys == 0 && bridge > 0 && self.off_heard.is_some_and(|t| self.clock - t <= bridge) {
                    for (_, w) in self.ahead.iter_mut().rev() {
                        match *w {
                            // nothing before the last note, or across a jump or an all-off
                            Ahead::Sing(..) | Ahead::Jump { .. } | Ahead::Host(Event::AllOff) => break,
                            Ahead::Host(Event::NoteOff { midi: m }) => {
                                *w = Ahead::Bridged(m);
                                legato = true;
                            }
                            _ => {}
                        }
                    }
                }
                let syl = self.plan_next;
                let lead = self.singer.vowel_lead(syl, self.plan_last, midi & 127, legato);
                self.plan_last = Some(syl);
                self.plan_next = (syl + 1) % self.singer.syllable_count();
                self.ahead_sings += 1;
                q = Ahead::Sing(ev, syl, self.singer.consonants);
                // as early as its onset needs, but after what was heard earlier, and the note before
                // keeps the time it was played for, up to `KEEP_BEFORE_ONSET`
                let (heard, last_due) = self.ahead_on;
                let keep = (self.clock - heard).min((KEEP_BEFORE_ONSET * fs).round() as u64);
                due = (due - ((lead * fs).round().max(0.0) as u64).min(latency)).max(self.barrier).max(last_due + keep);
                self.barrier = due;
                self.ahead_on = (self.clock, due);
                self.heard_keys |= bit;
            }
            Ahead::Host(Event::NoteOff { midi }) => {
                let bit = 1u128 << (midi & 127);
                // a phrase ends with the last key heard let go (not a stray note-off)
                if self.heard_keys & bit != 0 {
                    self.heard_keys &= !bit;
                    if self.heard_keys == 0 {
                        self.off_heard = Some(self.clock);
                    }
                }
            }
            Ahead::Host(Event::AllOff) => {
                self.barrier = due;
                self.heard_keys = 0;
                self.off_heard = None;
            }
            // not a barrier: the first note after it may start its onset before it, and the old notes
            // end there (as a note's onset cuts the one before it)
            Ahead::Jump { restart } => {
                self.heard_keys = 0;
                self.off_heard = None;
                if restart {
                    self.plan_next = self.start_syllable.min(self.singer.syllable_count() - 1);
                }
            }
            Ahead::Host(_) | Ahead::Sing(..) | Ahead::Bridged(_) => {}
        }
        // what was heard just before a note-on moved earlier (the last note's end, the new note's
        // channel bend) comes along, so the order stays as heard
        for (d, _) in self.ahead.iter_mut().rev() {
            if *d <= due {
                break;
            }
            *d = due;
        }
        self.ahead.push_back((due, q));
    }

    /// Something queued, now that it is due.
    fn run(&mut self, q: Ahead) {
        match q {
            Ahead::Host(Event::AllOff) => self.halt(),
            Ahead::Host(ev) => self.play(ev),
            // the note that bridges it comes next: until then (or should it not) the key holds
            Ahead::Bridged(midi) => {
                let due = self.clock + self.bridge_samples() + (SING_LATENCY * self.engine.sample_rate).round() as u64;
                self.key_up(midi, Some(due));
            }
            Ahead::Sing(ev, syl, share) => {
                self.singer.set_cursor(syl);
                // sung as its lead was planned, whatever the dial has moved to since
                let now = self.singer.consonants;
                self.singer.consonants = share;
                self.play(ev);
                self.singer.consonants = now;
                self.ahead_sings -= 1;
                if self.ahead_sings == 0 {
                    // the last one heard: from here on what was picked since (or simply the next)
                    self.singer.set_cursor(self.plan_next);
                }
            }
            Ahead::Jump { restart } => {
                // the host's notes from before the jump end here, whether or not it sends their ends
                let keys = (self.host_keys | self.pending_lift) & !self.ui_keys;
                self.host_keys = 0;
                self.pending_lift = 0;
                for midi in 0..128u8 {
                    if keys & (1u128 << midi) != 0 {
                        self.lift(midi);
                    }
                }
                if restart {
                    self.singer.set_cursor(self.start_syllable);
                }
                self.follow_expression();
            }
        }
    }

    /// The style envelope's delay and rise (s), 0 for an unset or odd value.
    fn env_times(&self) -> (f64, f64) {
        let fin = |v: f32| if v.is_finite() { exact(v.max(0.0)) } else { 0.0 };
        (fin(self.params.env_delay), fin(self.params.env_rise))
    }

    /// Whether the style envelope acts at all: some dial switched on, some time set, and a mode that
    /// plays notes.
    fn env_enabled(&self) -> bool {
        let (delay, rise) = self.env_times();
        delay + rise > 0.0 && self.params.env_styles.iter().any(|b| *b) && matches!(self.mode, Mode::Sing | Mode::Play)
    }

    /// The sample the style envelope reaches its top on.
    fn env_end(&self) -> u64 {
        let (delay, rise) = self.env_times();
        self.env_start.unwrap_or(0) + ((delay + rise) * self.engine.sample_rate).ceil() as u64
    }

    /// Where the style envelope is (0..1): 1 once it has risen, or with no envelope.
    fn env_level(&self) -> f64 {
        let Some(start) = self.env_start else { return 1.0 };
        if !self.env_enabled() {
            return 1.0;
        }
        let (delay, rise) = self.env_times();
        // at the last point of its grid (see `render_lifting`): set between them, by a dial moved
        // or a block's edge, it gives what the grid gave
        let end = self.env_end();
        let k = self.clock.saturating_sub(start);
        let at = if self.clock >= end { end } else { start + k - k % ENV_STEP as u64 };
        let t = (at - start) as f64 / self.engine.sample_rate;
        if t < delay {
            0.0
        } else if rise <= 0.0 {
            1.0
        } else {
            let x = ((t - delay) / rise).min(1.0);
            x * x * (3.0 - 2.0 * x)
        }
    }

    /// The ways of singing at their dials, those under the envelope where it is now.
    fn apply_styles(&mut self) {
        let p = self.params;
        let e = self.env_level();
        // a change of its times or switches can set it going again (or stop it)
        self.env_running = e < 1.0;
        let at = |v: f32, i: usize| v as f64 * if p.env_styles[i] { e } else { 1.0 };
        self.engine.set_source(&SourcePatch { whisper: Some(at(p.whisper, 0)), falsetto: Some(at(p.falsetto, 1)), belt: Some(at(p.belt, 2)), scream: Some(at(p.scream, 3)), chaos: Some(at(p.chaos, 4)), growl: Some(at(p.growl, 5)), ..Default::default() });
    }

    /// A note began: a new one (not sung on from a held one) starts the style envelope again.
    fn start_envelope(&mut self, legato: bool) {
        if legato {
            return;
        }
        self.env_start = Some(self.clock);
        if self.env_enabled() {
            self.apply_styles();
        }
    }

    /// The longest gap between notes the Legato dial bridges now (samples).
    fn bridge_samples(&self) -> u64 {
        let l = if self.params.legato.is_finite() { self.params.legato.clamp(0.0, 1.0) as f64 } else { 0.0 };
        (l * LEGATO_BRIDGE * self.engine.sample_rate).round() as u64
    }

    /// A host key let go. With `hold_until`, in Sing and with no other host key down, the note it
    /// sounds is held for the next one (Legato) until then at most.
    fn key_up(&mut self, midi: u8, hold_until: Option<u64>) {
        let midi = midi & 127;
        let bit = 1u128 << midi;
        if self.mode == Mode::Beatbox {
            self.beat_key(Owner::Host, midi, 0.0, false);
        } else {
            let held = self.host_keys & bit != 0;
            self.host_keys &= !bit;
            if held && self.ui_keys & bit == 0 {
                match hold_until {
                    Some(due) if self.mode == Mode::Sing && self.host_keys == 0 && self.singer.sounding_note() == Some(midi) => {
                        self.pending_lift |= bit;
                        self.lift_due = due;
                    }
                    _ => self.lift(midi),
                }
            }
        }
        self.follow_expression();
    }

    /// Let go of the keys held for Legato.
    fn lift_pending(&mut self) {
        let keys = self.pending_lift;
        self.pending_lift = 0;
        if keys == 0 {
            return;
        }
        for midi in 0..128u8 {
            // a pitch someone holds again is theirs, not this release's
            let bit = 1u128 << midi;
            if keys & bit != 0 && (self.host_keys | self.ui_keys) & bit == 0 {
                self.lift(midi);
            }
        }
    }

    /// A host event, now.
    fn play(&mut self, ev: Event) {
        match ev {
            Event::NoteOn { midi, velocity, channel } => {
                let midi = midi & 127;
                let bit = 1u128 << midi;
                if self.mode == Mode::Beatbox {
                    self.note_started(midi, channel & 15);
                    self.beat_key(Owner::Host, midi, velocity, true);
                } else {
                    self.host_keys |= bit;
                    // a key held for Legato and played again is simply a new note on it
                    self.pending_lift &= !bit;
                    // a repeat from the same owner is a new note; a key the UI already holds isn't
                    if self.ui_keys & bit == 0 {
                        self.note_started(midi, channel & 15);
                        self.press(midi, velocity);
                    }
                    // the keys held for it let go now that it has begun
                    self.lift_pending();
                }
                self.follow_expression();
            }
            Event::NoteOff { midi } => self.key_up(midi, None),
            // not a controller reset: the wheel stays where it is
            Event::AllOff => self.stop_notes(),
            Event::Bend { channel, value } => {
                self.bend[(channel & 15) as usize] = value;
                self.last_bend = value;
                self.update_bend();
            }
            Event::Pressure { channel, value } => {
                self.pressure[(channel & 15) as usize] = value;
                if channel & 15 == self.expr_channel {
                    self.glide_expression();
                }
            }
            Event::KeyPressure { midi, value } => {
                self.key_pressure[(midi & 127) as usize] = value;
                if Some(midi & 127) == self.expr_note {
                    self.glide_expression();
                }
            }
            Event::Slide { channel, value } => {
                let ch = (channel & 15) as usize;
                self.slide[ch] = value;
                if self.slide_landing[ch] > 0 {
                    self.slide_origin[ch] = value;
                }
                if self.params.mpe && channel & 15 == self.expr_channel {
                    self.glide_expression();
                }
            }
        }
    }

    pub fn render(&mut self, out: &mut [f32]) {
        let mut rest = out;
        while let Some(&(due, q)) = self.ahead.front() {
            if due > self.clock {
                let n = ((due - self.clock) as usize).min(rest.len());
                if n == 0 {
                    break;
                }
                let (now, later) = std::mem::take(&mut rest).split_at_mut(n);
                self.render_lifting(now);
                rest = later;
                if due > self.clock {
                    break; // the block ended first
                }
            }
            self.ahead.pop_front();
            self.run(q);
        }
        self.render_lifting(rest);
    }

    /// Render, letting go of the keys held for Legato when their time comes, and stepping the
    /// style envelope while it rises.
    fn render_lifting(&mut self, out: &mut [f32]) {
        let mut rest = out;
        loop {
            // nothing left to render: a note-on on this very sample may still take the held key
            if rest.is_empty() {
                break;
            }
            if self.pending_lift != 0 && self.lift_due <= self.clock {
                self.lift_pending();
            }
            let mut n = if self.pending_lift != 0 { ((self.lift_due - self.clock) as usize).min(rest.len()) } else { rest.len() };
            if self.env_running {
                // on a grid counted from the note's start, so where the host's blocks fall changes nothing
                let k = (self.clock - self.env_start.unwrap_or(self.clock)) as usize;
                let end = self.env_end();
                if k % ENV_STEP == 0 || self.clock >= end {
                    self.apply_styles();
                }
                if self.env_running {
                    n = n.min(ENV_STEP - k % ENV_STEP);
                    if end > self.clock {
                        n = n.min((end - self.clock) as usize);
                    }
                }
            }
            let (now, later) = std::mem::take(&mut rest).split_at_mut(n);
            self.render_now(now);
            rest = later;
        }
    }

    fn render_now(&mut self, out: &mut [f32]) {
        self.clock += out.len() as u64;
        for left in &mut self.slide_landing {
            *left = left.saturating_sub(out.len());
        }
        let mut rest = &mut *out;
        while self.expr_moving && !rest.is_empty() {
            if self.expr_left == 0 {
                self.step_expression();
                self.expr_left = EXPR_STEP;
            }
            let n = self.expr_left.min(rest.len());
            let (now, later) = std::mem::take(&mut rest).split_at_mut(n);
            self.engine.render(now);
            self.expr_left -= n;
            rest = later;
        }
        self.engine.render(rest);
        if self.mode == Mode::Beatbox && self.mic_on {
            self.close_mic.process(out);
        }
    }

    /// End of a block of `samples`: tell the editor where things are.
    /// The body to build a new voice for (off the audio thread, then
    /// [`Shared::send_throat_voice`]), once: the voice traits have rested [`THROAT_REST`] and the
    /// playing voice no longer fits them (the throat's sections or the tract's size:
    /// `Engine::wants_rebuild`). Allocates nothing.
    pub fn wants_voice(&mut self) -> Option<BodyMix> {
        let rest = (THROAT_REST * self.engine.sample_rate) as u64;
        if self.voice_asked || self.clock < self.traits_moved + rest || !self.engine.wants_rebuild() {
            return None;
        }
        self.voice_asked = true;
        Some(self.engine.info().body)
    }

    pub fn end_block(&mut self, samples: usize, shared: &Shared) {
        shared.cursor.store(self.singer.cursor() as i32, Ordering::Relaxed);
        shared.sung.store(self.singer.sung().map_or(-1, |i| i as i32), Ordering::Relaxed);
        let note = match self.mode {
            Mode::Sing => self.singer.sounding_note().map_or(-1, |m| m as i32),
            Mode::Play => self.play_keys.last().map_or(-1, |m| *m as i32),
            Mode::Speak | Mode::Beatbox => -1,
        };
        shared.note.store(note, Ordering::Relaxed);
        shared.note_serial.store(self.presses, Ordering::Relaxed);
        shared.speech_cursor.store(self.speech_cursor as i32, Ordering::Relaxed);
        shared.spoken_line.store(self.spoken_line, Ordering::Relaxed);
        shared.spoken_generation.store(self.spoken_generation, Ordering::Relaxed);
        shared.spoken_t0.store(self.spoken_t0.to_bits(), Ordering::Relaxed);
        shared.spoken_serial.store(self.spoken_serial, Ordering::Release);
        shared.beat_step.store(self.engine.beat_step() as i32, Ordering::Relaxed);
        shared.beat_running.store(self.following || self.engine.beat().playing, Ordering::Relaxed);
        shared.beat_following.store(self.following, Ordering::Relaxed);
        shared.host_bpm.store(self.transport.tempo.unwrap_or(0.0).to_bits(), Ordering::Relaxed);
        let n = samples as i64;
        if shared.watch.fetch_sub(n, Ordering::Relaxed) <= 0 {
            shared.watch.store(0, Ordering::Relaxed);
            return;
        }
        self.tele_due -= n;
        if self.tele_due > 0 {
            return;
        }
        self.tele_due = self.tele_every;
        self.engine.telemetry(&mut self.tele);
        self.tele.write_flat(&mut self.block, &mut self.labels);
        if let Ok(mut frame) = shared.telemetry.try_lock() {
            std::mem::swap(&mut frame.block, &mut self.block);
            frame.labels = self.labels;
            frame.body = self.engine.info().body;
            frame.fresh = true;
        }
    }

    /// Back to the start of the lyrics, with nothing sounding. Not a full DSP reset: see
    /// docs/plugin.md.
    pub fn reset(&mut self) {
        self.stop_notes();
        self.stop_following();
        self.engine.set_beat_playing(false);
        self.engine.stop_speech();
        self.key_bend = 1.0;
        self.clear_expression();
        self.singer.set_cursor(self.start_syllable);
        self.speech_cursor = self.speech_start;
        self.transport = Transport::default();
    }
}
