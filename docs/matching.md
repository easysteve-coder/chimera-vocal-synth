# Matching a recorded voice: `chimera match`

`chimera match` listens to a recording of a person holding a few vowels and finds the CHIMERA
voice that measures most like it: the body blend (male, female, child) and four of the five voice
traits (throat, size, open, nasal; [architecture.md §3](architecture.md#3-anatomy--articulation-human-first-others-as-parametric-variants);
fold length stays the body's own, see Limits),
and with `--source` also the breathiness, pressed and roughness dials. It writes them as a voice
preset and a report.

It is analysis by synthesis over the physical model: CHIMERA sings the same vowels at the same
pitch, the same code measures both, and an optimiser turns the dials until the measures agree.
Nothing is copied from the recording into the sound: the result is a setting of the model's
anatomy and source, so the voice keeps sounding like CHIMERA, with the person's size, vowel colour
and voice quality as far as the model can make them.

**It is not a voice clone.** It doesn't copy prosody, accent, timing, a speaking style, or a
singer's technique, and it doesn't make CHIMERA say what the person said. Use it on your own voice,
or on someone's who has agreed to it.

## Recording

- **What to say.** After a moment of silence, the five vowels **a e i o u** in that order (as in
  German *Vater, See, Sie, so, Schuh*), each held steady for 2–3 seconds on one comfortable
  speaking pitch at a normal loudness, with a pause of about a second between them. Then, if you
  like, a sentence or two in your normal speaking voice: it gives the preset its pitch and the
  report your speech's pitch range and voice quality; the fit itself uses the vowels.
- **How.** A WAV file at any rate from 16 kHz (16/24/32-bit or float, mono or stereo: channels are
  averaged), a microphone 20–30 cm away in a quiet, soft room. No effects: no compression, noise
  suppression, reverb or auto-gain (a phone's voice memo app often adds them; a USB microphone into
  Audacity or QuickTime doesn't).
- **Level.** Peaks around −12 dBFS, never clipping. The measures are level-independent, so the
  exact level doesn't matter, only that it's well above the room's noise and never distorted.
- **Other vowels.** `--vowels` names others or fewer, in the order sung, as CHIMERA's IPA symbols
  (`--vowels a,i,u`, `--vowels ɑ,i,u,ɛ`).

## Running it

```sh
cargo build --release -p chimera-cli
target/release/chimera match me.wav                 # → me.voice.json and me.voice.md
target/release/chimera match me.wav --source        # also breathiness, pressed and roughness
target/release/chimera match me.wav --experimental  # traits past what a person has
```

`--budget` sets the number of renders (default 160, 40–70 s on five threads, `--jobs`; with
`--source` 240, about 1.5 minutes), `--out` and `--report` the files. The terminal shows the report;
it is also written next to the preset.

## The preset

`me.voice.json`:

- `body`: the blend and traits as the engine's `BodyMix` and the app's body read them
  (`{ "female": 0.84, "child": 0, "throat": 0.4, "size": 3, … }`);
- `source`: a `SourcePatch` (`f0`, the speaker's median speaking pitch, and with `--source` the
  breathiness, tension and roughness);
- `plugin`: the same as the plugin's host parameters (`throat`, `size`, `folds` (always 0), `open`,
  `nasal`, and with `--source` `breathy`, `pressed`, `rough`);
- `match`: what was fitted, each value with its uncertainty and how well the recording pins it.

`kind` (`chimera-voice`) and `version` (1) say what the file is.

## Loading the result

In the app or the plugin: open the VOICE row (the toggle beside the body triangle), press **LOAD
VOICE** and choose `me.voice.json`. It sets the body blend, the five traits (a trait the file leaves
out is the body's own), the pitch (`source.f0`, Play's) and, if the file has them (`--source`),
Breathy, Pressed and Rough, all at once; the row says `Loaded: me.voice.json`. A value past a dial's
range is set to its end and the row counts it; a file that isn't a voice file, or one from a newer
version, is refused with the reason, and nothing changes. `match` (the fit's uncertainties) is not
read. In the plugin the traits and the three dials move as host parameters, each as a gesture, so
the host records them (docs/plugin.md, "Loading a voice").

**SAVE VOICE** writes the voice as it is now (body, traits, pitch, Breathy, Pressed, Rough) in the
same format, without `match`: to keep a voice or pass it on. The browser saves it as a download; the
plugin in the Downloads folder.

## What is measured, and why

Every measure is a ratio within the recording, so the microphone's gain and the distance don't
matter. Each signal is resampled to 16 kHz and high-passed at 50 Hz first
(`crates/chimera-cli/src/voicematch/features.rs`).

| measure | what it says | moved by |
|---|---|---|
| F1–F4 (LPC, order 10 at twice a ceiling of 5000/5500/6500 Hz chosen by the speaker's pitch, medians over 25 ms frames, each frame's peaks assigned to the nearest median) | the tract's size and its pharynx-to-mouth proportion; the vowel space | the blend, `size`, `throat` |
| H1\*−H2\* (Iseli & Alwan 2004's correction for F1 and F2) | the open quotient: a softer, breathier source has a strong first harmonic | `open`, the blend, breathiness, pressed |
| alpha ratio (1–5 kHz against 50 Hz–1 kHz) | the spectral tilt: how abruptly the folds close | pressed, the blend, `open` |
| CPP (Hillenbrand et al. 1994) and HNR (autocorrelation) | periodicity against breath noise | breathiness, roughness |
| A1−P0 (Chen 1997), where F1 is high enough | nasality: the nasal pole near 250 Hz against the harmonic at F1 | `nasal` |
| jitter and shimmer (cycle to cycle; fitted only with `--source`) | cycle-to-cycle irregularity | roughness |
| apparent vocal tract length (formant spacing, Reby & McComb 2003) | reported only | |
| speech: pitch median and 5–95 % range, H1−H2, CPP, alpha | reported; the median is the preset's pitch | |

The vowels are found as the first voiced runs that last at least 0.6 s with their pitch within
3 semitones; the middle of each (a fifth cut from both ends, at most 1.5 s) is measured. A warning
says when the vowels don't look like their labels (/i/'s F2 below /a/'s, say), below 200 Hz only:
at a higher pitch LPC follows the harmonics (a 238 Hz /i/ read F1 471, F2 967 Hz). That doesn't
harm the fit, since CHIMERA's vowels are read the same way at the same pitch, but the "formants" of
a high voice are then partly its harmonics, and the formant terms weigh less in practice.

## How it fits

`crates/chimera-cli/src/voicematch/fit.rs`. A candidate voice sings each recorded vowel for 0.6 s
at that vowel's measured pitch (the calibrated vowel of its blend, `vowel_artic`); its last 0.35 s
are measured. Each measure's difference counts in units of a tolerance (formants 4 %, H1\*−H2\*
2 dB, alpha and CPP 1.5 dB, HNR 2 dB, A1−P0 2.5 dB), weighted (F3 0.7, F4 0.4, CPP and A1−P0
0.7, HNR 0.5), squared, and past 2.5 units linear (Huber), so one misread measure can't rule the
fit.

A weak prior keeps what the recording doesn't show at the body's own: each trait and source dial
costs (value / its realistic half-span)² / 4, and the blend costs the distance from its default
pitch to the speaker's (in units of a factor 1.35). Without it, the blend and the traits trade
freely: a female body and a male one with a smaller tract and shorter pharynx can measure alike.

The search starts from the three bodies and two blends with every trait at zero, then runs
Nelder–Mead over every knob in the unit cube of their ranges from the best of them, and once more
with a smaller simplex. Fitting the body on the formants first and the source after was tried
(so that a voice quality the model can't reach wouldn't pull the blend): on 10 known voices it
stopped at about twice the truth's cost where the joint search reaches it, and it didn't change the
blend of the real speakers that had suggested it. With `--source`, nine knobs at once got stuck
(5–13 times the truth's cost), so the body and traits are fitted first with half the budget and all
nine go on from there. The search is deterministic: the same recording and budget give the same
preset.

At the end, one render per knob gives the measures' sensitivity, and from it each knob's standard
deviation from the recording alone (Gauss–Newton, no prior) and its strongest trade-off with
another knob. The report calls a knob "well" determined below 15 % of its realistic span, "partly"
below 40 %, otherwise "poorly": the recording hardly moves it, and the prior holds it.

## How well it works

### Known voices

`chimera match identify` renders CHIMERA voices with random settings as recordings (the five
vowels held 1.3 s each, from rest, pitch near the blend's default ×0.85–1.15, a third men, a third
women, a third anywhere between the three bodies; traits up to 80 % of their realistic range, fold
length too, which the fit doesn't turn), finds their vowels and matches them. Ten voices, the
default budget (160 renders, about 45 s each on this machine, five threads; seed 1):

| quantity | mean abs error | largest | realistic span |
|---|---|---|---|
| tract length (glottis to lips) | 0.07 cm | 0.23 cm | |
| body scale (all lengths) | 0.006 | 0.016 | |
| pharynx length | 0.11 cm | 0.33 cm | |
| open phase | 0.012 | 0.051 | |
| velum leak (`nasal`) | 0.013 cm² | 0.062 | 0–0.2 |
| `female` | 0.08 | 0.27 | 0–1 |
| `child` | 0.06 | 0.21 | 0–1 |
| `throat` | 0.14 cm | 0.41 | 4.5 |
| `size` | 1.0 % | 2.3 | 20 |
| `open` | 1.3 points | 4.0 | 18 |

The fit reaches the cost the true settings have (0.24–1.11, against 0.28–0.99 at the truth; the
best body preset without traits: 1.9–27.6), so what's left is the measures' own noise between a
1.3 s held vowel and a 0.6 s render. The physical quantities come back closer than the knobs: the
blend and the traits trade a little (a woman's body with a larger tract, or a blend nearer the
man's with a shorter one), which the prior settles.

With `--source` (six voices, 240 renders, about 85 s each; seed 2) the source settings come back
to 0.10 (breathiness), 0.08 (pressed) and 0.05 (roughness) on average, and the tract to 0.26 cm,
but `open` trades with breathiness and pressed (5.5 points off on average), and two voices of six
stopped at 8 and 4 times the truth's cost. So it is an option, not the default.

### Real voices

`chimera match tsp` runs the method on the TSP speakers (docs/speech-comparison.md). They read
sentences and hold no vowel, so each speaker's stressed /ɑ i u ɛ æ/ of at least 110 ms are pooled
from the forced alignment: shorter, coarticulated vowels, Canadian English's fronted /u/ (FA's F2
1467 Hz against CHIMERA's 1000), and voice quality measured over a sentence's moving pitch. Twelve
speakers, the default budget:

| | fitted tract (cm) | apparent VTL, recording / CHIMERA (cm) | body |
|---|---|---|---|
| 6 men (MA–MG) | 17.4–19.2, mean 18.3 | 16.2–18.5 / 16.2–18.1 | all male (male weight 0.87–1) |
| 6 women (FA–FF) | 14.8–16.9, mean 16.0 | 14.3–15.5 / 14.1–15.8 | male weights 0.37–0.91: not female |

The size comes out right: the apparent tract lengths agree within about 1 cm, and men and women
separate by 2.3 cm, as adult tracts do (Fitch & Giedd 1999). The women's blend doesn't: their
spoken vowels' formant patterns sit nearer CHIMERA's male vowels made smaller than its female ones.
Their costs stay high (27–42; known voices: under 1.2), mostly the voice measures: a sentence's
vowels measure 7–20 dB less HNR and 2–7 dB less CPP than CHIMERA's held vowels, which no setting
reaches. The men also show 3–6 dB less H1\*−H2\* and a brighter tilt (alpha 2–10 dB higher) than
CHIMERA's male voice: `open` went to the bottom of its realistic range (−6.4 to −8) for all six. Held vowels, as the recording instructions ask, are what the method is for; no real
recording of held vowels was at hand to test it with.

## Limits

- **Order matters.** The vowels are taken in the order of `--vowels`; one skipped or repeated
  shifts the labels. Check the report's times and formants.
- **The vowels decide.** Speech is measured but not fitted: CHIMERA would have to say the same
  sentence with the same timing.
- **Fold length isn't fitted.** It changes how much air a cycle lets through, so mostly the level,
  which a level-independent measure can't see. With it free, 10 known voices came back 10.7 points
  off on average (of a ±20 % range), and the measures alone pinned it to ±34 %: noise. It stays the
  body's own (0); set it by ear.
- **The model's limits stay.** A voice the model can't make (a very creaky, very nasal or a
  singer's trained voice) gets the nearest one it can, and the report's residuals say how far off
  that is.
- **A real voice is not a CHIMERA voice.** The identifiability numbers above come from CHIMERA's
  own voices, where the model is exactly right. On a person, the formant fit is limited by how
  well CHIMERA's calibrated vowels match that person's vowels; the report's residuals show it.
