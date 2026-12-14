//! Live singing from notes: the lyrics are syllables with a cursor, and each note sings the next
//! syllable at its pitch. A key pressed while the previous one is down sings legato; a "-" in the
//! lyrics holds the vowel onto a new pitch (melisma); releasing the sounding key while another is
//! down glides back to it; the release sings the coda. A note's loudness is its lung pressure,
//! which the caller sets ([`note_pressure`] for its velocity): the singer's gestures only shape
//! the breath over the syllable.
//!
//! Real time: once built, nothing here allocates or frees, so a plugin can call it from its audio
//! thread. Only [`syllables_from`] and building a [`Singer`] allocate; do those elsewhere and hand
//! the result to [`Singer::set_syllables`]. The browser has its own copy of this logic in
//! `src/ui/singing.ts`, which also keeps the piano roll.

use crate::anatomy::human::BodyMix;
use crate::control::score::Gesture;
use crate::engine::Engine;
use crate::phonetics::Syllable;
use crate::phonetics::planner::EXHALE_LABEL;
use crate::phonetics::sing::{LiveNoteOn, LiveSyllable, MelismaOptions, VIBRATO_ENVELOPE, VibratoEnvelope, plan_melisma_env_into, plan_note_off_into, plan_note_on_into};

/// Gestures planned on arrival start this far ahead of the voice clock (as the browser does).
const LEAD: f64 = 0.006;
/// Keys the singer tracks: one per MIDI note.
const MAX_KEYS: usize = 128;
/// Endings remembered, so a following note can silence their breath-out.
const MAX_TAILS: usize = 8;
/// Room for more gestures than a live note plans (18 segments at most).
const SCRATCH: usize = 256;

#[derive(Clone, Copy)]
struct Sounding {
    midi: u8,
    /// the syllable whose vowel is sounding (a melisma keeps its parent's, for the coda)
    syl: LiveSyllable,
    tag: f64,
}

/// Lyrics as a [`Singer`] holds them. Never empty: no words sing "ah". Allocates.
pub fn syllables_from(syllables: &[Syllable]) -> Vec<LiveSyllable> {
    if syllables.is_empty() {
        return vec![LiveSyllable::ah()];
    }
    syllables.iter().map(LiveSyllable::from).collect()
}

/// The softest lung pressure a played note gets (cmH2O), unless the breath itself is less. Every
/// body's folds still speak at 2.5 (male A2 to child G5, "ah" and "ee"), some 25-45 dB under
/// their sound at 7.2.
pub const SOFTEST_PRESSURE: f64 = 2.8;

/// The lung pressure (cmH2O) of a note played at this MIDI velocity, for a performer whose breath
/// at the on-screen keys' default velocity (96) is `breath`: pp to ff, as a singer does it. Down
/// to 0.32 of it at velocity 0 (not under [`SOFTEST_PRESSURE`]), up to 1.5 of it at 127 (not over
/// `max`). Over the folds' range the voice comes out some 15-20 dB louder from velocity 20 to 127,
/// and brighter: its pulses close harder (`tests/velocity.rs` in the plugin).
pub fn note_pressure(breath: f64, velocity: f64, max: f64) -> f64 {
    let v = if velocity.is_finite() { velocity.clamp(0.0, 127.0) } else { 96.0 };
    let f = if v <= 96.0 { 0.32 + 0.68 * v / 96.0 } else { 1.0 + 0.5 * (v - 96.0) / 31.0 };
    (breath * f).max(SOFTEST_PRESSURE.min(breath)).min(max.max(breath))
}

pub struct Singer {
    syllables: Vec<LiveSyllable>,
    cursor: usize,
    sung: Option<usize>,
    /// keys down, oldest first
    keys: Vec<u8>,
    sounding: Option<Sounding>,
    /// gesture tags: a note uses tag (articulation, breath) and tag + 1 (pitch, vibrato)
    next_tag: f64,
    /// endings (glide, coda) that may still be playing: tag, and tag + 1 for the breath-out
    tails: Vec<f64>,
    /// endings whose breath-out has not been dropped by a following note
    exhales_live: bool,
    scratch: Vec<Gesture>,
    pub body: BodyMix,
    /// vibrato depth on held vowels (cents)
    pub vibrato: f64,
    /// the consonants' length as a share of their sung length (see `LiveNoteOn::consonants`)
    pub consonants: f64,
    /// how a held vowel's vibrato comes in
    pub vibrato_env: VibratoEnvelope,
}

impl Default for Singer {
    fn default() -> Self {
        Self::new()
    }
}

impl Singer {
    pub fn new() -> Singer {
        Singer {
            syllables: vec![LiveSyllable::ah()],
            cursor: 0,
            sung: None,
            keys: Vec::with_capacity(MAX_KEYS),
            sounding: None,
            next_tag: 2.0,
            tails: Vec::with_capacity(MAX_TAILS + 1),
            exhales_live: false,
            scratch: Vec::with_capacity(SCRATCH),
            body: BodyMix::MALE,
            vibrato: 35.0,
            consonants: 1.0,
            vibrato_env: VIBRATO_ENVELOPE,
        }
    }

    /// The syllable the next note sings.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// How many syllables the lyrics have (at least one).
    pub fn syllable_count(&self) -> usize {
        self.syllables.len()
    }

    /// The syllable being sung now.
    pub fn sung(&self) -> Option<usize> {
        self.sung
    }

    /// The MIDI note sounding now.
    pub fn sounding_note(&self) -> Option<u8> {
        self.sounding.as_ref().map(|s| s.midi)
    }

    /// Whether any key is down.
    pub fn any_key_down(&self) -> bool {
        !self.keys.is_empty()
    }

    /// New lyrics from [`syllables_from`]: the cursor goes back to the first syllable, a note
    /// still sounding keeps its own coda. Returns the old lyrics, for the caller to free
    /// somewhere it may. An empty `Vec` is ignored and handed back.
    pub fn set_syllables(&mut self, syllables: Vec<LiveSyllable>) -> Vec<LiveSyllable> {
        if syllables.is_empty() {
            return syllables;
        }
        self.cursor = 0;
        self.sung = None;
        core::mem::replace(&mut self.syllables, syllables)
    }

    /// Point the cursor at a syllable (clamped to the lyrics).
    pub fn set_cursor(&mut self, i: usize) {
        self.cursor = i.min(self.syllables.len() - 1);
    }

    fn take_tag(&mut self) -> f64 {
        let t = self.next_tag;
        self.next_tag += 2.0;
        t
    }

    /// The syllable a melisma at index i continues.
    fn parent_of(&self, i: usize) -> LiveSyllable {
        self.syllables[..=i].iter().rev().find(|s| !s.melisma).copied().unwrap_or_else(LiveSyllable::ah)
    }

    fn start_note(&mut self, e: &mut Engine, syl: LiveSyllable, midi: u8) {
        let tag = self.take_tag();
        // earlier codas may finish, but their breath-out must not open the folds on this onset
        if self.exhales_live {
            for t in &self.tails {
                e.release(t + 1.0);
            }
        }
        self.exhales_live = false;
        let from = self.sounding.take();
        if let Some(f) = &from {
            e.release(f.tag);
            e.release(f.tag + 1.0);
        }
        self.scratch.clear();
        let o = LiveNoteOn { body: self.body, vibrato: self.vibrato, tag, legato_from: from.map(|f| (f.syl, f.midi as f64)), consonants: self.consonants, vibrato_env: self.vibrato_env };
        let _ = plan_note_on_into(&syl, midi as f64, &o, &mut self.scratch);
        e.schedule(&self.scratch, LEAD, false);
        self.sounding = Some(Sounding { midi, syl, tag });
    }

    /// The held vowel moves to a new pitch (melisma, or back to a key still down).
    fn glide(&mut self, e: &mut Engine, midi: u8) {
        let Some(s) = self.sounding.as_mut() else { return };
        e.release(s.tag + 1.0);
        s.midi = midi;
        let tag = s.tag;
        self.scratch.clear();
        plan_melisma_env_into(midi as f64, &MelismaOptions { vibrato: self.vibrato, tag }, self.vibrato_env, &mut self.scratch);
        e.schedule(&self.scratch, LEAD, false);
    }

    /// How long after it is played a note's vowel would start (s), were it to sing syllable `at`
    /// (wrapping; `cursor()` is the next note's) and, if `legato`, sung while the note before it
    /// (syllable `before`, else the one before `at`) still sounds: its onset
    /// consonants (and a legato note's glide and coda before them) come first. A caller that hears
    /// of notes before they are due plays each this much early, so the vowels land on the notes.
    /// Plans into the scratch buffer (no allocation).
    pub fn vowel_lead(&mut self, at: usize, before: Option<usize>, midi: u8, legato: bool) -> f64 {
        let n = self.syllables.len();
        let i = at % n;
        let syl = self.syllables[i];
        if syl.melisma {
            return LEAD; // the vowel goes on (or starts again without its onset)
        }
        let before = before.map_or((i + n - 1) % n, |b| b.min(n - 1));
        let from = if legato { Some((self.parent_of(before), midi as f64)) } else { None };
        self.scratch.clear();
        let o = LiveNoteOn { body: self.body, vibrato: self.vibrato, tag: 0.0, legato_from: from, consonants: self.consonants, vibrato_env: self.vibrato_env };
        let vowel = plan_note_on_into(&syl, midi as f64, &o, &mut self.scratch);
        self.scratch.clear();
        LEAD + vowel.max(0.0)
    }

    /// A key went down. Its velocity is the caller's: the lung pressure ([`note_pressure`]).
    pub fn note_on(&mut self, e: &mut Engine, midi: u8) {
        self.keys.retain(|&k| k != midi);
        self.keys.push(midi);
        let i = self.cursor % self.syllables.len();
        let syl = self.syllables[i];
        if syl.melisma && self.sounding.is_some() {
            self.glide(e, midi);
        } else if syl.melisma {
            // a melisma with nothing held: sing its vowel again, without the onset
            let parent = LiveSyllable { onset: Default::default(), ..self.parent_of(i) };
            self.start_note(e, parent, midi);
        } else {
            self.start_note(e, syl, midi);
        }
        self.sung = Some(i);
        self.cursor = (i + 1) % self.syllables.len();
    }

    /// A key went up.
    pub fn note_off(&mut self, e: &mut Engine, midi: u8) {
        self.keys.retain(|&k| k != midi);
        let Some(s) = self.sounding else { return };
        if s.midi != midi {
            return;
        }
        if let Some(&k) = self.keys.last() {
            self.glide(e, k);
            return;
        }
        self.sounding = None;
        e.release(s.tag);
        e.release(s.tag + 1.0);
        self.sung = None;
        // a melisma comes next: this vowel carries on there, and the coda waits for the chain's end
        if self.syllables.get(self.cursor).is_some_and(|n| n.melisma) {
            return;
        }
        self.scratch.clear();
        plan_note_off_into(&s.syl, midi as f64, self.body, self.consonants, &mut self.scratch);
        if self.scratch.is_empty() {
            return;
        }
        let tag = self.take_tag();
        for g in self.scratch.iter_mut() {
            g.tag = Some(if g.label.is_some_and(|l| l.as_str() == EXHALE_LABEL) { tag + 1.0 } else { tag });
        }
        e.schedule(&self.scratch, LEAD, false);
        self.tails.push(tag);
        if self.tails.len() > MAX_TAILS {
            self.tails.remove(0); // long finished by now
        }
        self.exhales_live = true;
    }

    /// Stop everything sung (transport stop, all-notes-off, reset). The cursor stays.
    pub fn stop_all(&mut self, e: &mut Engine) {
        if let Some(s) = self.sounding.take() {
            e.release(s.tag);
            e.release(s.tag + 1.0);
        }
        for t in &self.tails {
            e.release(*t);
            e.release(t + 1.0);
        }
        self.tails.clear();
        self.exhales_live = false;
        self.keys.clear();
        self.sung = None;
    }
}
