//! CHIMERA as an audio plugin: MIDI notes sing, speak or beatbox. nih-plug makes it a
//! CLAP plugin and `clap-wrapper` adds VST3 and AUv2 to the same binary. The editor is the system's
//! webview showing the React UI: WKWebView on macOS, WebView2 on Windows, and on Linux the user's web
//! browser. See docs/plugin.md.

use std::io::Read;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Instant;

use chimera::phonetics::english::EnglishG2P;
use chimera::phonetics::sing::VIBRATO_ENVELOPE;
use chimera::voice::human_voice::DEFAULT_SOURCE;
use nih_plug::prelude::*;

pub mod bridge;
#[cfg(target_os = "linux")]
mod browser;
pub mod close_mic;
pub mod core;
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod editor;
pub mod http;
pub mod speech;

use chimera::anatomy::human::BodyMix;
use chimera::engine::Engine;

use self::core::{BREATH_MAX, Core, Event, MIN_SAMPLE_RATE, Prepared, Settings, Shared, Transport, VoiceParams};

/// The pronouncing dictionary, parsed once (off the audio thread).
pub fn g2p() -> &'static EnglishG2P {
    static G2P: OnceLock<EnglishG2P> = OnceLock::new();
    G2P.get_or_init(|| {
        static GZ: &[u8] = include_bytes!("../../../public/data/cmudict.txt.gz");
        let mut text = String::new();
        let mut g = EnglishG2P::new();
        if flate2::read::GzDecoder::new(GZ).read_to_string(&mut text).is_ok() {
            g.load_dict(&text);
        }
        g
    })
}

/// Build the instrument from the project, as the host activates or restores it. `None` below
/// [`MIN_SAMPLE_RATE`].
///
/// The transaction comes before reading the settings: a command from the page then either finished
/// first, and is in them, or waits and finds a new revision, and is dropped. Read outside it, an edit
/// landing in between would be saved and shown but never reach the audio thread.
pub fn rebuild(params: &ChimeraParams, shared: &Shared, voice: VoiceParams, fs: f64) -> Option<Core> {
    let _together = shared.transaction();
    let settings = params.settings.read().unwrap_or_else(|e| e.into_inner()).clone();
    let prepared = Prepared::of(&settings, shared);
    shared.restart(fs);
    // below this the airway goes unstable: stay silent rather than refusing to activate, which
    // some hosts' plugin scans treat as an error
    let core = (fs >= MIN_SAMPLE_RATE).then(|| Core::new(fs, &settings, &prepared, voice, shared));
    shared.adopt(prepared);
    core
}

/// The host parameters. Their IDs are permanent once released: saved projects refer to them.
#[derive(Params)]
pub struct ChimeraParams {
    #[id = "gain"]
    pub gain: FloatParam,
    /// vibrato depth on held vowels (cents)
    #[id = "vibrato"]
    pub vibrato: FloatParam,
    #[id = "vibrato_rate"]
    pub vibrato_rate: FloatParam,
    /// lung pressure (cmH2O)
    #[id = "breath"]
    pub breath: FloatParam,
    #[id = "pressed"]
    pub pressed: FloatParam,
    #[id = "bright"]
    pub bright: FloatParam,
    #[id = "breathy"]
    pub breathy: FloatParam,
    #[id = "rough"]
    pub rough: FloatParam,
    #[id = "fry"]
    pub fry: FloatParam,
    /// the ways of singing, mixed on top of the voice (whisper, falsetto, belting, scream)
    #[id = "whisper"]
    pub whisper: FloatParam,
    #[id = "falsetto"]
    pub falsetto: FloatParam,
    #[id = "belt"]
    pub belt: FloatParam,
    #[id = "scream"]
    pub scream: FloatParam,
    /// the true folds' vibration broken up by hand (a rasp)
    #[id = "chaos"]
    pub chaos: FloatParam,
    /// the aryepiglottic folds vibrating at half the rate over a low larynx (a growl)
    #[id = "growl"]
    pub growl: FloatParam,
    #[id = "glide"]
    pub glide: FloatParam,
    /// the singer's ring: the tube narrowed just above the folds
    #[id = "ring"]
    pub ring: FloatParam,
    /// transport start or a loop puts the lyrics back at the start syllable
    #[id = "restart"]
    pub restart: BoolParam,
    /// MIDI channels 1–15 are MPE note channels (lower zone)
    #[id = "mpe"]
    pub mpe: BoolParam,
    /// Sing's timing: off ("Track"), notes are sung ahead of the host's time so a consonant lands
    /// before the beat, and the plugin reports that lead as latency for the host to compensate;
    /// on ("Live"), every note sounds the moment it is played, with no latency, as for playing in
    #[id = "live"]
    pub live: BoolParam,
    /// Sing: how long a gap between two notes is sung through, as if the keys had overlapped
    /// (0: every gap ends the note; 100 %: gaps up to `LEGATO_BRIDGE`)
    #[id = "legato"]
    pub legato: FloatParam,
    /// how a held vowel's vibrato comes in: its delay and its rise (s)
    #[id = "vibrato_delay"]
    pub vibrato_delay: FloatParam,
    #[id = "vibrato_rise"]
    pub vibrato_rise: FloatParam,
    /// the ways of singing's envelope: from each new note the dials switched on below wait the
    /// delay at 0, then rise to where they are set (s)
    #[id = "env_delay"]
    pub env_delay: FloatParam,
    #[id = "env_rise"]
    pub env_rise: FloatParam,
    #[id = "env_whisper"]
    pub env_whisper: BoolParam,
    #[id = "env_falsetto"]
    pub env_falsetto: BoolParam,
    #[id = "env_belt"]
    pub env_belt: BoolParam,
    #[id = "env_scream"]
    pub env_scream: BoolParam,
    #[id = "env_chaos"]
    pub env_chaos: BoolParam,
    #[id = "env_growl"]
    pub env_growl: BoolParam,
    /// the throat's length beyond the body's own (cm, `BodyMix::throat`): turned in the playing
    /// voice; past `BodyMix::THROAT_REALISTIC` it is experimental, and says so
    #[id = "throat"]
    pub throat: FloatParam,
    #[persist = "settings"]
    pub settings: RwLock<Settings>,
    /// the editor window's size (points)
    #[persist = "window"]
    pub window: RwLock<(u32, u32)>,
}

/// A time in seconds, shown in milliseconds.
fn seconds(name: &str, default: f64, min: f32, max: f32) -> FloatParam {
    FloatParam::new(name, default as f32, FloatRange::Skewed { min, max, factor: FloatRange::skew_factor(-1.0) }).with_unit(" ms").with_value_to_string(Arc::new(|v| format!("{:.0}", v * 1000.0))).with_string_to_value(Arc::new(|t| t.trim().trim_end_matches("ms").trim().parse::<f32>().ok().map(|v| v / 1000.0)))
}

/// The throat (cm): "+1.2 cm", and past what a person has "+5.0 cm (experimental)". The unit is
/// part of the value's text (not `with_unit`, which a host would put after the mark).
pub fn throat_param() -> FloatParam {
    let (lo, hi) = BodyMix::THROAT_RANGE;
    FloatParam::new("Throat", 0.0, FloatRange::Linear { min: lo as f32, max: hi as f32 })
        .with_step_size(0.1)
        .with_value_to_string(Arc::new(|v| {
            let v = (v * 10.0).round() / 10.0;
            let sign = if v > 0.0 { "+" } else if v < 0.0 { "-" } else { "" };
            let mark = if BodyMix::throat_experimental(v as f64) { " (experimental)" } else { "" };
            format!("{sign}{:.1} cm{mark}", v.abs())
        }))
        .with_string_to_value(Arc::new(|t| t.trim().trim_end_matches("(experimental)").trim().trim_end_matches("cm").trim().trim_start_matches('+').parse::<f32>().ok()))
}

fn percent(name: &str, default: f64) -> FloatParam {
    FloatParam::new(name, default as f32, FloatRange::Linear { min: 0.0, max: 1.0 }).with_unit(" %").with_value_to_string(formatters::v2s_f32_percentage(0)).with_string_to_value(formatters::s2v_f32_percentage())
}

impl Default for ChimeraParams {
    fn default() -> Self {
        let s = DEFAULT_SOURCE;
        Self {
            gain: FloatParam::new("Gain", 0.0, FloatRange::Linear { min: -30.0, max: 12.0 }).with_smoother(SmoothingStyle::Linear(20.0)).with_step_size(0.1).with_unit(" dB"),
            vibrato: FloatParam::new("Vibrato", 35.0, FloatRange::Linear { min: 0.0, max: 120.0 }).with_step_size(1.0).with_unit(" ct"),
            vibrato_rate: FloatParam::new("Vibrato Rate", s.vibrato_rate as f32, FloatRange::Linear { min: 3.5, max: 7.5 }).with_step_size(0.1).with_unit(" Hz"),
            breath: FloatParam::new("Breath", s.pressure as f32, FloatRange::Linear { min: 2.0, max: BREATH_MAX }).with_step_size(0.1).with_unit(" cmH2O"),
            pressed: percent("Pressed", s.tension),
            bright: percent("Bright", s.brightness),
            breathy: percent("Breathy", s.breathiness),
            rough: percent("Rough", s.roughness),
            fry: percent("Fry", s.fry),
            whisper: percent("Whisper", s.whisper),
            falsetto: percent("Falsetto", s.falsetto),
            belt: percent("Belt", s.belt),
            scream: percent("Scream", s.scream),
            chaos: percent("Chaos", s.chaos),
            growl: percent("Growl", s.growl),
            glide: FloatParam::new("Glide", s.glide as f32, FloatRange::Skewed { min: 0.005, max: 0.6, factor: FloatRange::skew_factor(-2.0) }).with_unit(" ms").with_value_to_string(Arc::new(|v| format!("{:.0}", v * 1000.0))).with_string_to_value(Arc::new(|t| t.trim().trim_end_matches("ms").trim().parse::<f32>().ok().map(|v| v / 1000.0))),
            ring: percent("Ring", 0.0),
            restart: BoolParam::new("Restart Lyrics On Play", true),
            mpe: BoolParam::new("MPE", true),
            live: BoolParam::new("Live Timing", false),
            legato: percent("Legato", 0.5),
            // from 80 ms before the vowel: how it always bloomed (a project from before it sings so)
            vibrato_delay: seconds("Vibrato Delay", 0.0, VIBRATO_ENVELOPE.delay as f32, 2.0),
            vibrato_rise: seconds("Vibrato Rise", VIBRATO_ENVELOPE.rise, 0.01, 2.0),
            env_delay: seconds("Style Delay", 0.0, 0.0, 2.0),
            env_rise: seconds("Style Rise", 0.0, 0.0, 3.0),
            env_whisper: BoolParam::new("Envelope Whisper", false),
            env_falsetto: BoolParam::new("Envelope Falsetto", false),
            env_belt: BoolParam::new("Envelope Belt", false),
            env_scream: BoolParam::new("Envelope Scream", true),
            env_chaos: BoolParam::new("Envelope Chaos", true),
            env_growl: BoolParam::new("Envelope Growl", true),
            throat: throat_param(),
            settings: RwLock::new(Settings::default()),
            window: RwLock::new(bridge::WINDOW_DEFAULT),
        }
    }
}

impl ChimeraParams {
    pub fn voice(&self) -> VoiceParams {
        VoiceParams {
            vibrato: self.vibrato.value(),
            vibrato_rate: self.vibrato_rate.value(),
            breath: self.breath.value(),
            pressed: self.pressed.value(),
            bright: self.bright.value(),
            breathy: self.breathy.value(),
            rough: self.rough.value(),
            fry: self.fry.value(),
            whisper: self.whisper.value(),
            falsetto: self.falsetto.value(),
            belt: self.belt.value(),
            scream: self.scream.value(),
            chaos: self.chaos.value(),
            growl: self.growl.value(),
            glide: self.glide.value(),
            ring: self.ring.value(),
            restart: self.restart.value(),
            mpe: self.mpe.value(),
            live: self.live.value(),
            legato: self.legato.value(),
            vibrato_delay: self.vibrato_delay.value(),
            vibrato_rise: self.vibrato_rise.value(),
            env_delay: self.env_delay.value(),
            env_rise: self.env_rise.value(),
            env_styles: [self.env_whisper.value(), self.env_falsetto.value(), self.env_belt.value(), self.env_scream.value(), self.env_chaos.value(), self.env_growl.value()],
            throat: self.throat.value(),
        }
    }
}

/// Work for nih-plug's background thread.
pub enum Task {
    /// build a voice for this body (`Core::wants_voice`)
    Voice(BodyMix),
}

/// The throat a project's saved settings (JSON) hold (cm; 0 if none), for one saved before the
/// throat was a host parameter.
pub fn saved_throat(settings: Option<&str>) -> f64 {
    let Some(json) = settings else { return 0.0 };
    let throat = serde_json::from_str::<serde_json::Value>(json).ok().and_then(|v| v.get("body")?.get("throat")?.as_f64()).unwrap_or(0.0);
    BodyMix::with_throat(0.0, 0.0, throat).throat
}

pub struct Chimera {
    params: Arc<ChimeraParams>,
    shared: Arc<Shared>,
    /// None until active, and below [`MIN_SAMPLE_RATE`]
    core: Option<Core>,
    mono: Vec<f32>,
}

impl Default for Chimera {
    fn default() -> Self {
        Self { params: Arc::new(ChimeraParams::default()), shared: Arc::new(Shared::default()), core: None, mono: Vec::new() }
    }
}

/// A host note event as the core sees it.
fn core_event(ev: &NoteEvent<()>) -> Option<Event> {
    Some(match *ev {
        NoteEvent::NoteOn { note, velocity, channel, .. } => Event::NoteOn { midi: note, velocity: (velocity * 127.0) as f64, channel },
        NoteEvent::NoteOff { note, .. } => Event::NoteOff { midi: note },
        NoteEvent::Choke { .. } | NoteEvent::MidiCC { cc: 120 | 123, .. } => Event::AllOff,
        NoteEvent::MidiPitchBend { channel, value, .. } => Event::Bend { channel, value },
        NoteEvent::MidiChannelPressure { channel, pressure, .. } => Event::Pressure { channel, value: pressure },
        NoteEvent::PolyPressure { note, pressure, .. } => Event::KeyPressure { midi: note, value: pressure },
        NoteEvent::MidiCC { channel, cc: 74, value, .. } => Event::Slide { channel, value },
        _ => return None,
    })
}

impl Plugin for Chimera {
    const NAME: &'static str = "CHIMERA";
    const VENDOR: &'static str = "CHIMERA";
    const URL: &'static str = "https://github.com/jamesondh/chimera-vocal-synth";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout { main_input_channels: None, main_output_channels: NonZeroU32::new(2), ..AudioIOLayout::const_default() },
        AudioIOLayout { main_input_channels: None, main_output_channels: NonZeroU32::new(1), ..AudioIOLayout::const_default() },
    ];
    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;
    const SAMPLE_ACCURATE_AUTOMATION: bool = false;

    type SysExMessage = ();
    type BackgroundTask = Task;

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    // A project saved before the ways of singing has no value for them, and nih-plug leaves a
    // parameter a state doesn't name as it was: restored into an instance with a scream set, the
    // old project would scream. Such a project sings plainly (0 %), as it did.
    fn filter_state(state: &mut PluginState) {
        for id in ["whisper", "falsetto", "belt", "scream", "chaos", "growl"] {
            state.params.entry(id.to_string()).or_insert(nih_plug::wrapper::state::ParamValue::F32(0.0));
        }
        // and it was timed for the track, and sang every gap between notes as a gap
        state.params.entry("live".to_string()).or_insert(nih_plug::wrapper::state::ParamValue::Bool(false));
        state.params.entry("legato".to_string()).or_insert(nih_plug::wrapper::state::ParamValue::F32(0.0));
        // and had no envelopes: its vibrato bloomed as the defaults do, its styles stood still
        use nih_plug::wrapper::state::ParamValue;
        for (id, v) in [("vibrato_delay", VIBRATO_ENVELOPE.delay as f32), ("vibrato_rise", VIBRATO_ENVELOPE.rise as f32), ("env_delay", 0.0), ("env_rise", 0.0)] {
            state.params.entry(id.to_string()).or_insert(ParamValue::F32(v));
        }
        for (id, on) in [("env_whisper", false), ("env_falsetto", false), ("env_belt", false), ("env_scream", true), ("env_chaos", true), ("env_growl", true)] {
            state.params.entry(id.to_string()).or_insert(ParamValue::Bool(on));
        }
        // and kept its throat in its settings (version 1): it becomes the parameter's value
        if !state.params.contains_key("throat") {
            state.params.insert("throat".to_string(), ParamValue::F32(saved_throat(state.fields.get("settings").map(String::as_str)) as f32));
        }
    }

    // a voice rebuilt for a throat turned live: built here, off the audio thread
    fn task_executor(&mut self) -> TaskExecutor<Self> {
        let shared = self.shared.clone();
        Box::new(move |task| match task {
            Task::Voice(body) => {
                let fs = shared.sample_rate();
                if fs >= MIN_SAMPLE_RATE {
                    shared.send_throat_voice(Engine::prepare_voice(fs, body), body);
                }
            }
        })
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        Some(Box::new(editor::WebEditor::new(self.params.clone(), self.shared.clone())))
    }

    #[cfg(target_os = "linux")]
    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        Some(Box::new(browser::BrowserEditor::new(self.params.clone(), self.shared.clone())))
    }

    // Runs where the host activates or restores, with `process` held off by nih-plug's plugin lock.
    fn initialize(&mut self, _layout: &AudioIOLayout, config: &BufferConfig, context: &mut impl InitContext<Self>) -> bool {
        let fs = config.sample_rate as f64;
        self.core = rebuild(&self.params, &self.shared, self.params.voice(), fs);
        match &self.core {
            Some(core) => context.set_latency_samples(core.latency_samples()),
            None => nih_error!("CHIMERA needs a sample rate of at least {MIN_SAMPLE_RATE} Hz; it stays silent"),
        }
        self.mono = vec![0.0; config.max_buffer_size as usize];
        true
    }

    fn reset(&mut self) {
        if let Some(core) = self.core.as_mut() {
            core.reset();
        }
    }

    fn process(&mut self, buffer: &mut Buffer, _aux: &mut AuxiliaryBuffers, context: &mut impl ProcessContext<Self>) -> ProcessStatus {
        let started = Instant::now();
        let n = buffer.samples();
        let out = buffer.as_slice();
        let (shared, params) = (self.shared.clone(), self.params.clone());
        let (Some(core), false, true) = (self.core.as_mut(), shared.faulted.load(Ordering::Relaxed), n <= self.mono.len()) else {
            for ch in out.iter_mut() {
                ch.fill(0.0);
            }
            return ProcessStatus::KeepAlive;
        };
        let mono = &mut self.mono[..n];

        let ok = catch_unwind(AssertUnwindSafe(|| {
            let t = context.transport();
            let beats = t.pos_beats();
            let transport = Transport { playing: t.playing, position: beats.or_else(|| t.pos_samples().map(|s| s as f64)), samples_at: t.pos_samples(), beats, tempo: t.tempo, samples: n };
            core.begin_block(&params.voice(), transport, &shared);
            // Beatbox has latency and the other modes don't: nih-plug tells the host if this changed
            context.set_latency_samples(core.latency_samples());
            // split the block at each event, so notes start on their sample
            let mut at = 0;
            while let Some(ev) = context.next_event() {
                let t = (ev.timing() as usize).min(n);
                if t > at {
                    core.render(&mut mono[at..t]);
                    at = t;
                }
                if let Some(e) = core_event(&ev) {
                    core.event(e);
                }
            }
            if at < n {
                core.render(&mut mono[at..n]);
            }
            core.end_block(n, &shared);
            if let Some(body) = core.wants_voice() {
                context.execute_background(Task::Voice(body));
            }
        }));
        // a panic, or a non-finite sample (an unstable airway): silence, for good, rather than
        // sending NaN into the host's mix bus
        if ok.is_err() || !mono.iter().all(|x| x.is_finite()) {
            shared.faulted.store(true, Ordering::Relaxed);
            for ch in out.iter_mut() {
                ch.fill(0.0);
            }
            return ProcessStatus::KeepAlive;
        }

        shared.feed_scope(mono);
        for x in mono.iter_mut() {
            *x *= util::db_to_gain_fast(params.gain.smoothed.next());
        }
        for ch in out.iter_mut() {
            ch.copy_from_slice(mono);
        }
        shared.note_load(started.elapsed().as_nanos() as u64, n);
        ProcessStatus::KeepAlive
    }
}

impl ClapPlugin for Chimera {
    const CLAP_ID: &'static str = "com.github.jamesondh.chimera";
    const CLAP_DESCRIPTION: Option<&'static str> = Some("Physical-modelling singing voice");
    const CLAP_MANUAL_URL: Option<&'static str> = Some(Self::URL);
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::Instrument, ClapFeature::Synthesizer, ClapFeature::Mono, ClapFeature::Stereo];
}

nih_export_clap!(Chimera);
clap_wrapper::export_vst3!();
clap_wrapper::export_auv2!();
