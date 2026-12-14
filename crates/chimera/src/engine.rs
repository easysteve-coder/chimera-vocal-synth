//! The instrument: one human voice (any body), the creatures, and the beatbox sequencer, driven by
//! commands. This is what the browser's AudioWorklet runs and what a DAW wraps as a source module.
//!
//! Contract (see docs/rust-engine.md):
//! - Commands take effect at once, between `render` calls. A host that needs sample accuracy
//!   splits its block at the event.
//! - `render` advances in 128-sample sub-blocks on an absolute sample count. The sequencer ticks at
//!   each sub-block boundary, so the output does not depend on the host's block size.
//! - Rendering, gestures, releases, artic/source/gate changes and beat edits allocate nothing once
//!   warm. A body or creature switch builds a new airway network (it allocates). A throat or another
//!   voice trait turned (`set_throat`, `set_trait`) changes the playing voice in place and
//!   allocates nothing.

use crate::anatomy::human::{ArticPatch, BodyMix, BodyName, VoiceTrait};
use crate::control::beat_player::BeatPlayer;
use crate::control::score::{Gesture, GestureScore};
use crate::creatures::types::CreatureDef;
use crate::creatures::voice::{CreatureTelemetry, CreatureVoice};
use crate::phonetics::beatbox::{BeatStep, MAX_SOUND_GESTURES};
use crate::voice::human_voice::{HumanVoice, SourcePatch, VoiceTelemetry, oversample_for};

/// Samples per sub-block: the browser's render quantum, kept for every host.
pub const SUB_BLOCK: usize = 128;
/// Gestures taken from one schedule command (as the TypeScript worklet did).
pub const MAX_SCHEDULE: usize = 4000;

/// Default pitch per body (Hz): the presets', blended geometrically in between.
pub fn default_f0(body: impl Into<BodyMix>) -> f64 {
    let body = body.into();
    let f = |b: BodyName| match b {
        BodyName::Male => 110.0,
        BodyName::Female => 205.0,
        BodyName::Child => 260.0,
    };
    match body.preset() {
        Some(b) => f(b),
        None => crate::math::exp(body.blend(|b| crate::math::ln(f(b)))),
    }
}

/// Identity of the voice the engine is playing (the browser's "ready" message).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoiceInfo {
    pub body: BodyMix,
    pub n_ph: usize,
    pub n_or: usize,
}

pub struct Engine {
    pub sample_rate: f64,
    body: BodyMix,
    voice: HumanVoice,
    /// the performer's breath (the voice's own gate also follows the score)
    gate_level: f64,
    /// samples rendered so far (sub-block phase)
    pos: u64,
    scratch: Vec<Gesture>,
    beat: BeatPlayer,
    /// a creature playing instead of the human voice (whose clock then stands still)
    creature: Option<CreatureVoice>,
    /// sleep when idle: see [`Engine::set_sleep`]
    sleep_enabled: bool,
    asleep: bool,
    /// this sub-block is silent: the engine was asleep and idle at its start
    sub_asleep: bool,
    /// samples of quiet, idle output in a row, and this sub-block's peak so far
    quiet: usize,
    sub_peak: f32,
    /// samples left of a glide to a changed target, during which the engine stays awake
    settle: usize,
}

/// How long a changed target keeps the engine awake (s): longer than the plugin's slowest glide
/// (600 ms).
const SLEEP_SETTLE: f64 = 0.8;

/// Output under this (about −100 dBFS) counts as quiet for sleeping.
const SLEEP_QUIET: f32 = 1e-5;
/// Quiet and idle this long (s) before the engine sleeps.
const SLEEP_AFTER: f64 = 0.5;

impl Engine {
    pub fn new(sample_rate: f64) -> Engine {
        crate::init();
        let body = BodyMix::MALE;
        Engine { sample_rate, body, voice: Self::make_voice(sample_rate, body), gate_level: 0.0, pos: 0, scratch: Vec::with_capacity(MAX_SCHEDULE), beat: BeatPlayer::new(), creature: None, sleep_enabled: false, asleep: false, sub_asleep: false, quiet: 0, sub_peak: 0.0, settle: 0 }
    }

    fn make_voice(fs: f64, body: BodyMix) -> HumanVoice {
        let mut v = HumanVoice::new(fs, body.body(), oversample_for(fs));
        v.set_source(&SourcePatch::f0(default_f0(body)));
        v
    }

    pub fn info(&self) -> VoiceInfo {
        VoiceInfo { body: self.body, n_ph: self.voice.airway.n_ph, n_or: self.voice.airway.n_or }
    }

    pub fn voice(&self) -> &HumanVoice {
        &self.voice
    }

    pub fn voice_mut(&mut self) -> &mut HumanVoice {
        &mut self.voice
    }

    /// Switch the human body. The performer's settings carry over: source (pitch reset to the
    /// new body's default), posture, breath. Allocates (a new airway network).
    pub fn set_body(&mut self, body: impl Into<BodyMix>) -> VoiceInfo {
        let body: BodyMix = body.into();
        let mut next = Self::make_voice(self.sample_rate, body.clamped());
        self.install_voice(&mut next, body)
    }

    /// A voice ready for [`Engine::install_voice`] on an audio thread. Allocates, so build it
    /// elsewhere. It has rendered a moment of silence, because a voice's first control step sizes
    /// some of its buffers.
    pub fn prepare_voice(sample_rate: f64, body: impl Into<BodyMix>) -> Box<HumanVoice> {
        let body: BodyMix = body.into();
        let mut voice = Box::new(Self::make_voice(sample_rate, body.clamped()));
        voice.render(&mut [0.0; SUB_BLOCK]);
        voice
    }

    /// Switch to a voice built for this `body` and sample rate, as [`Engine::set_body`] does.
    /// Allocates and frees nothing: `voice` holds the old voice afterwards, for the caller to free
    /// where it may.
    pub fn install_voice(&mut self, voice: &mut HumanVoice, body: impl Into<BodyMix>) -> VoiceInfo {
        let body: BodyMix = body.into();
        let body = body.clamped();
        core::mem::swap(&mut self.voice, voice);
        let prev = voice;
        // a new throat alone keeps the pitch: it is the same person
        let same_person = (body.female, body.child) == (self.body.female, self.body.child);
        self.body = body;
        let mut src = SourcePatch::from_source(&prev.source);
        if !same_person {
            src.f0 = Some(default_f0(body));
        }
        self.voice.set_source(&src);
        let mut target = ArticPatch::default();
        for (k, x) in prev.artic.target.to_array().iter().enumerate() {
            target.values[k] = Some(*x);
        }
        self.voice.set_articulation(&target, Some(prev.artic.tip_free));
        // the performer's breath, not the voice's (which includes breath from the score)
        self.voice.set_gate(self.gate_level);
        self.voice.bend = prev.bend;
        self.voice.bend_sm = prev.bend_sm;
        self.voice.score_glide = prev.score_glide;
        self.voice.bend_glide = prev.bend_glide;
        // the new voice's clock starts at zero: keep the beat's phase across the switch, and
        // queue again the hits the old voice's score was holding (built for the new body)
        self.beat.body = body;
        self.beat.rebase(self.voice.clock - prev.clock);
        self.beat.rewind(self.voice.clock);
        // the new voice glides to what the old one was set to: awake until it's there
        self.stir();
        self.info()
    }

    /// Lengthen (+) or shorten the throat (cm, clamped into `BodyMix::THROAT_RANGE`) in the voice
    /// that is playing: its pharynx glides there (`HumanVoice::set_pharynx`) without a new network,
    /// so a dial can turn it while a note sounds. Allocates nothing. A throat far from the one the
    /// voice was built for is simulated on that voice's sections: see [`Engine::wants_rebuild`].
    pub fn set_throat(&mut self, cm: f64) {
        self.set_trait(VoiceTrait::Throat, cm);
    }

    /// Set one of the person's voice traits (clamped into its range) in the voice that is playing,
    /// as [`Engine::set_throat`] does the throat: it glides there over [`PHARYNX_GLIDE`] without a
    /// new network (`HumanVoice::set_body_live`), so a dial can turn it while a note sounds. The
    /// pitch stays: it is the same person. Allocates nothing; see [`Engine::wants_rebuild`].
    ///
    /// [`PHARYNX_GLIDE`]: crate::voice::human_voice::PHARYNX_GLIDE
    pub fn set_trait(&mut self, t: VoiceTrait, x: f64) {
        self.set_traits(self.body.with(t, x));
    }

    /// Set every voice trait to `traits`' (its blend is ignored: see [`Engine::set_trait`]).
    pub fn set_traits(&mut self, traits: BodyMix) {
        let body = self.body.with_traits_of(traits);
        if body == self.body {
            return;
        }
        self.body = body;
        self.beat.body = body;
        self.voice.set_body_live(body.body());
        self.stir();
    }

    /// Whether a voice built for the current body (its traits included) would differ from the
    /// playing one beyond what the live traits move: a pharynx with other sections (the throat is
    /// now shorter than the playing voice's sections allow, so it is stretched, or longer, so it
    /// is simulated more coarsely), or another size (the trachea, nasal tube and ports are the
    /// built size's, and so is the output level's match). A host rebuilds then
    /// ([`Engine::prepare_voice`] for [`Engine::info`]'s body), once the control has rested and
    /// the voice is quiet, since a new voice starts from rest. Allocates nothing.
    pub fn wants_rebuild(&self) -> bool {
        self.creature.is_none() && !self.voice.built_for(self.body.body())
    }

    /// Nothing sounds or is on its way: no breath, score, beat or creature, the pitch and the
    /// throat settled (a moment for a host to swap in a rebuilt voice unheard).
    pub fn resting(&self) -> bool {
        self.idle()
    }

    pub fn set_artic(&mut self, values: &ArticPatch, tip_free: Option<bool>) {
        let before = (self.voice.artic.target, self.voice.artic.tip_free);
        self.voice.set_articulation(values, tip_free);
        if (self.voice.artic.target, self.voice.artic.tip_free) != before {
            self.stir();
        }
    }

    pub fn set_source(&mut self, values: &SourcePatch) {
        let before = self.voice.source;
        self.voice.set_source(values);
        if self.voice.source != before {
            self.stir();
        }
    }

    /// Bend the voice's pitch by this ratio (1: none), on top of whatever it is singing.
    pub fn set_bend(&mut self, ratio: f64) {
        if ratio != self.voice.bend {
            self.stir();
        }
        self.voice.bend = ratio;
    }

    /// A target moved: stay awake while the voice glides to it, so a posture or a pitch set in a
    /// pause is reached by the next note, as it is when the engine runs on.
    fn stir(&mut self) {
        if self.sleep_enabled {
            self.settle = (SLEEP_SETTLE * self.sample_rate) as usize;
            self.quiet = 0;
        }
    }

    /// Pitch glide time constant while a score controls pitch (s), floored at 30 ms.
    pub fn set_score_glide(&mut self, seconds: f64) {
        self.voice.score_glide = seconds;
    }

    /// Optional pitch-bend glide time constant override (s); `None` uses 30 ms while scored and
    /// `source.glide` otherwise.
    pub fn set_bend_glide(&mut self, seconds: Option<f64>) {
        self.voice.bend_glide = seconds;
    }

    pub fn set_gate(&mut self, level: f64) {
        if level != self.gate_level {
            self.stir();
        }
        self.gate_level = level;
        self.voice.set_gate(level);
        if let Some(c) = self.creature.as_mut() {
            c.set_gate(level);
        }
    }

    // ---------------------------------------------------------------- creatures

    /// Play a creature instead of the human voice (`None`: back to the human), starting from
    /// these settings (param index, value). Returns its definition. Allocates (a new airway).
    pub fn set_creature(&mut self, def: Option<&'static CreatureDef>, initial: &[(usize, f64)]) -> Option<&'static CreatureDef> {
        self.creature = def.map(|d| {
            let mut c = CreatureVoice::new(d, self.sample_rate, initial);
            c.set_gate(self.gate_level);
            c
        });
        def
    }

    pub fn creature(&self) -> Option<&CreatureVoice> {
        self.creature.as_ref()
    }

    /// The performer's settings for the creature (param index, value).
    pub fn set_creature_params(&mut self, values: &[(usize, f64)]) {
        if let Some(c) = self.creature.as_mut() {
            c.set_params(values);
        }
    }

    /// Play a call of the creature (its index in the def); `pitch` scales its pitch params.
    pub fn play_call(&mut self, call: usize, pitch: Option<f64>, amp: Option<f64>) {
        if let Some(c) = self.creature.as_mut() {
            c.play_call(call, pitch, amp.unwrap_or(1.0));
        }
    }

    pub fn stop_call(&mut self) {
        if let Some(c) = self.creature.as_mut() {
            c.stop_call();
        }
    }

    /// The creature's telemetry (see [`CreatureVoice::telemetry`]); false when the human plays.
    pub fn creature_telemetry(&mut self, out: &mut CreatureTelemetry) -> bool {
        match self.creature.as_mut() {
            Some(c) => {
                c.telemetry(out);
                true
            }
            None => false,
        }
    }

    /// Schedule gestures planned with times relative to "now": they are shifted onto the voice
    /// clock by `clock + lead`. Returns that offset (the plan's time 0 on the voice clock).
    pub fn schedule(&mut self, gestures: &[Gesture], lead: f64, replace: bool) -> f64 {
        let off = self.voice.clock + lead;
        self.scratch.clear();
        for g in gestures.iter().take(MAX_SCHEDULE) {
            let mut g = *g;
            g.t0 += off;
            g.t1 += off;
            self.scratch.push(g);
        }
        if replace {
            self.voice.cancel_score();
        }
        self.voice.schedule(&self.scratch);
        off
    }

    /// The vibrato depth (cents) of sung notes already scheduled, the sounding one included.
    pub fn set_sung_vibrato(&mut self, cents: f64) {
        self.voice.score.set_vibrato(cents);
    }

    pub fn stop_speech(&mut self) {
        self.voice.cancel_score();
    }

    /// End the open-ended gestures with this tag now (a sung note released).
    pub fn release(&mut self, tag: f64) {
        self.voice.release(tag);
    }

    pub fn score(&self) -> &GestureScore {
        &self.voice.score
    }

    /// How many of the human voice's decaying states are denormal numbers (for tests: none should
    /// be; see `AirwayNetwork::flush_tiny`).
    pub fn denormal_states(&self) -> usize {
        self.voice.denormal_states()
    }

    /// The voice clock (s): the time base of scheduled gestures.
    pub fn clock(&self) -> f64 {
        self.voice.clock
    }

    /// Sleep when idle (a plugin's choice; off by default, so offline renders and tests run every
    /// sample). Nothing scheduled or still to sound, no breath held, no beat, no creature, and the
    /// output quiet for [`SLEEP_AFTER`]: the airway stops (its clock runs on) and the output is
    /// silence. The first gesture scheduled, breath set, beat started or target changed wakes it on
    /// the sample of the next `render` (a host splits its blocks at events), from the state it fell
    /// asleep in (silent and at rest, so it continues as if it had run on); a changed target keeps
    /// it awake for [`SLEEP_SETTLE`], while the voice glides there. Idle instances then cost next to
    /// nothing, where each cost as much as a singing one.
    pub fn set_sleep(&mut self, on: bool) {
        self.sleep_enabled = on;
        if !on {
            self.asleep = false;
            self.sub_asleep = false;
            self.quiet = 0;
            self.sub_peak = 0.0;
            self.settle = 0;
        }
    }

    /// Whether the engine is asleep (see [`Engine::set_sleep`]).
    pub fn asleep(&self) -> bool {
        self.asleep
    }

    /// Nothing will sound unless something new arrives.
    fn idle(&self) -> bool {
        self.settle == 0 && self.voice.pitch_settled() && self.voice.body_settled() && self.creature.is_none() && self.gate_level <= 0.0 && !self.beat.playing && !self.beat.following() && self.voice.score.end <= self.voice.clock
    }

    /// Render `out.len()` samples. Sleeping is decided at sub-block boundaries on the engine's own
    /// sample count, so the output doesn't depend on how a host cuts its blocks.
    pub fn render(&mut self, out: &mut [f32]) {
        // something arrived (a host splits its block at each event): wake on this very sample, not
        // at the next sub-block. The sequencer still ticks only on the sub-block grid
        if self.sub_asleep && !self.idle() {
            self.sub_asleep = false;
            self.asleep = false;
            self.quiet = 0;
        }
        let mut i = 0;
        while i < out.len() {
            let phase = (self.pos % SUB_BLOCK as u64) as usize;
            if phase == 0 {
                self.sub_asleep = self.asleep && self.idle();
                if self.asleep && !self.sub_asleep {
                    self.asleep = false;
                    self.quiet = 0;
                }
                if !self.sub_asleep {
                    self.sub_block_start();
                }
            }
            let n = (SUB_BLOCK - phase).min(out.len() - i);
            let part = &mut out[i..i + n];
            if self.sub_asleep {
                part.fill(0.0);
                self.voice.skip(n);
            } else {
                match self.creature.as_mut() {
                    Some(c) => c.render(part),
                    None => self.voice.render(part),
                }
                if self.sleep_enabled {
                    self.sub_peak = part.iter().fold(self.sub_peak, |m, x| m.max(x.abs()));
                    self.settle = self.settle.saturating_sub(n);
                }
            }
            i += n;
            self.pos += n as u64;
            if self.sleep_enabled && !self.sub_asleep && self.pos % SUB_BLOCK as u64 == 0 {
                if self.sub_peak < SLEEP_QUIET && self.idle() {
                    self.quiet += SUB_BLOCK;
                    if self.quiet as f64 >= SLEEP_AFTER * self.sample_rate {
                        self.asleep = true;
                    }
                } else {
                    self.quiet = 0;
                }
                self.sub_peak = 0.0;
            }
        }
    }

    /// Per-sub-block bookkeeping: the sequencer schedules the hits within its horizon.
    fn sub_block_start(&mut self) {
        if self.creature.is_some() {
            return; // the human voice (and its sequencer) waits while a creature plays
        }
        let voice = &mut self.voice;
        let clock = voice.clock;
        self.beat.tick(clock, &mut |gs| voice.schedule(gs));
    }

    // ---------------------------------------------------------------- beatbox sequencer

    /// Replace the pattern (at most 128 steps; `None` is a rest).
    pub fn set_beat_steps(&mut self, steps: &[Option<BeatStep>]) {
        self.beat.set_steps(steps);
    }

    /// Change tempo/swing (`None`: keep). The next unscheduled step keeps its time.
    pub fn set_beat_tempo(&mut self, bpm: Option<f64>, swing: Option<f64>) {
        let b = &mut self.beat;
        b.set_tempo(bpm.unwrap_or(b.bpm), swing.unwrap_or(b.swing));
    }

    /// Start or stop the sequencer. Stopping also silences hits already scheduled.
    pub fn set_beat_playing(&mut self, playing: bool) {
        if playing && !self.beat.playing {
            self.beat.start(self.voice.clock);
        }
        if !playing && self.beat.playing {
            self.beat.stop();
            // hits already scheduled within the horizon would still sound
            self.voice.cancel_score();
        }
    }

    pub fn beat(&self) -> &BeatPlayer {
        &self.beat
    }

    /// Run the sequencer from a host's transport for this block: see [`BeatPlayer::follow`].
    pub fn beat_follow(&mut self, beats: f64, beats_end: f64, bpm: f64, delay: f64) {
        let voice = &mut self.voice;
        let clock = voice.clock;
        self.beat.follow(clock, beats, beats_end, bpm, delay, &mut |gs| voice.schedule(gs));
    }

    /// Stop following the host. Hits already scheduled would still sound, so they go too.
    pub fn beat_stop_following(&mut self) {
        if self.beat.following() {
            self.beat.stop_following();
            self.voice.cancel_score();
        }
    }

    /// Set-up time this sound needs before its hit (s). No allocation.
    pub fn beat_lead(&mut self, id: &str) -> f64 {
        BeatPlayer::lead_in_with(id, self.body, &mut self.scratch)
    }

    /// Play one sound with its acoustic hit at `hit` on the voice clock, lasting `len` unless it's
    /// released earlier by `tag`. No allocation.
    pub fn beat_hit_at(&mut self, step: &BeatStep, hit: f64, len: f64, tag: Option<f64>) {
        self.scratch.clear();
        self.beat.gestures(step, hit, len, &mut self.scratch);
        if tag.is_some() {
            for g in self.scratch.iter_mut() {
                g.tag = tag;
            }
        }
        self.voice.schedule(&self.scratch);
    }

    /// End the gestures with this tag at this time on the voice clock.
    pub fn release_at(&mut self, tag: f64, t: f64) {
        self.voice.score.release(tag, t);
    }

    /// Play one beatbox sound as soon as the mouth can make it.
    pub fn beat_hit(&mut self, step: &BeatStep) {
        self.scratch.clear();
        let hit = self.voice.clock + BeatPlayer::lead_in_with(step.id.as_str(), self.body, &mut self.scratch);
        self.scratch.clear();
        self.beat.gestures(step, hit, 0.18, &mut self.scratch);
        debug_assert!(self.scratch.len() <= MAX_SOUND_GESTURES);
        self.voice.schedule(&self.scratch);
    }

    /// The beat step under the playhead (−1 when the sequencer is stopped).
    pub fn beat_step(&self) -> i64 {
        self.beat.step_at(self.voice.clock)
    }

    pub fn telemetry(&mut self, out: &mut VoiceTelemetry) {
        self.voice.telemetry(out);
    }
}
