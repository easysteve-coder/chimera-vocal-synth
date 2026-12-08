# German

Speak and Sing read German once you choose it: **DE**, next to the other language chips in Speak
and next to the lyrics in Sing, in the web app and in the plugin. German is written in Latin
letters, so the lyrics router can't tell it from English by script
([language-front-ends.md](language-front-ends.md)); English stays the default. Toned pinyin,
Hangul, Cyrillic and Han characters in the same lyrics still go to their own front ends.

`crates/chimera/src/phonetics/german.rs` reads standard German spelling by rule, with no
dictionary. `chimera syllables "<Text>" de` prints what it reads, `chimera render german <out>
"<Text>"` says it.

## Writing it

- Type it as you'd write it, with `ä ö ü ß` (a decomposed umlaut works too).
- In Sing, words split where German hyphenates them: one consonant opens the next note
  (`Na-me`, `A-bend`), a doubled consonant is one sound at the next note's start (`Son-ne`,
  `Zu-cker`), and a cluster splits before the longest onset German has (`Fens-ter`,
  `Ge-schwis-ter`). Hyphens split a word your way (`Him-mel`), and `-` alone holds the previous
  vowel onto the next note.
- A tag switches the language mid-text, in Sing and in the plugin's Speak: `{de}Ich liebe
  {en}open source`. The tags are `{en} {de} {tr} {fi}`; one holds until the next, across lines.
- Numbers are read out in Speak (`21` → `einundzwanzig`, `3,5` → `drei Komma fünf`, `1.000` →
  `eintausend`).
- A spelling the rules read wrong can be fixed by writing it as it sounds (`Ka-bi-ne` for a long
  vowel the rules call short), or by freezing the syllables to JSON and editing them
  ([language-front-ends.md](language-front-ends.md), "The one format").

## What it does

| | |
|---|---|
| Vowel length | Long: a doubled vowel (`Boot`), `ie`, a vowel before a silent `h` (`sehr`, `Ruhe`) or `ß` (`Straße`), a vowel before one consonant and a vowel (`Name`), a stressed vowel before one final consonant (`Tag`, `gut`), a verb stem before `-t -st` (`lebt`, `sagt`). Short: before a doubled consonant, `ck`, `tz`, `ch`, `sch`, `x` or a cluster (`Sonne`, `Zucker`, `lachen`, `Kind`), and in short function words (`an`, `mit`, `das`, `was`). A short list catches common words against the rule (`Erde`, `werden`, `Mond`, `Buch`, `nach`, `hoch`, `Obst`) |
| Vowel quality | Long `i e o ü ö` tense [i e o y ø], short ones lax [ɪ ɛ ɔ y œ]; `ä` [ɛ]. `a` is [ɑ] either way and `u` the back [u̝ ʊ̠] (`au` [ɑ̠ʊ̠], from the inventory's darker [ɑ̠] (F2 1188 Hz)): English's front [a] and fronted [u ʊ] were heard as ä and ü (F2, male: [a] 1452 Hz, [ɑ] 1337, German's about 1300; [u] 997, [u̝] 786, [ʊ̠] 765, German's about 750 and 950). The inventory has no [ʏ]: short `ü` (`Mütter`) is its [ø] (390/1551 Hz), where German's [ʏ] is |
| Diphthongs | `ei ai ey ay` [aɪ], `au` [aʊ], `eu äu` [ɔɪ] |
| Schwa | Unstressed `e` in an ending (`-e -en -el -em -es -et -est -er -ern -end`), in `be- ge-`, before an ending's vowel (`an-de-ren`) and closing a compound's first part (`Son-nen-schein`, `Le-bens-zeit`) is the weak e, an unrounded [ɛ] (the inventory's [ə] is calibrated rounded, with [œ]'s formants, and was heard as ö); `-er` and `ver- zer- er-` are [ɐ] |
| R | Before a vowel the uvular [ʁ], and after a short vowel before a consonant too, as it is sung (`Berg` [bɛʁk], `Wort` [vɔʁt]: vocalised, the [ɐ] off-glide made the e sound like ö). After a long vowel and at a word's end vocalised, a falling diphthong into [ɐ] (`der` [deɐ], `Uhr` [u̝ɐ]); a long a and its r are one long [ɑ] (`klar`). The diphthongs into [ɐ] are new in the planner; no other language writes them |
| Consonants | Final devoicing (`Tag` [taːk], `Hand` [hant], `Jagd` [jaːkt]), the word's last stop released with aspiration (`vot` 60 ms; the planner's unaspirated final stop sounded soft); `-ig` [ɪç]; `ch` [x] after `a o u au`, [ç] elsewhere, [k] at the start before `a o u l r` (`Chor`); `chs` [ks]; `sch` [ʃ]; `sp st` [ʃp ʃt] at the start of a word or a part (`ver-stehen`, `auf-stehen`); `s` before a vowel [z]; `ß ss` [s]; `z tz` a full [t] and [s] (the affricate [ts] sounded near [s]); a word's first `g` an unaspirated [k], German's voiceless lenis (the engine's voiced [g] is very quiet); `-tion` [tsi.on]; `pf`; `qu` [kv]; `v` [f] (between vowels [v]: `Klavier`); `w` [v]; `ng` [ŋ] (but not across parts: `an-ge-kommen`, `Ta-schen-geld`); `nk` [ŋk]; `x` [ks] |
| Glottal stop | A word starting with a vowel starts with [ʔ], and so does a vowel right after a prefix (`be-achten`) |
| Stress | The first syllable; after an unstressed prefix (`be- ge- ver- zer- ent- emp- er-`) the next one, when what is left has a vowel of its own (`ge-SICHT`, but `GE-ben`, `GES-tern`, `ER-de`); on the endings that take it (`-ieren`, `-ier`, `-ion`, `-ie`, `-tät`, `-rei`, `-ur`, `-ent`, `-ant`); a short list for the rest (`Mu-SIK`, `zu-RÜCK`, `viel-LEICHT`) |
| Speech | Long vowels 1.5× in Speak; a question rises, everything else falls (English's phrase planner) |

## Not yet

- No dictionary: loans, names and compounds the rules don't see read by the rules (`Madagaskar` is
  stressed on its first syllable, `Hochzeit` has a long o, `Gelegenheit`'s third e stays full).
- A calibrated [ʏ] and an unrounded schwa would fit better than [ø] and [ɛ].
- `ie` in `Familie`, `Ferien` is read as a long i, not [iə].
- No native speaker has listened yet, and there is no scramble-test material in German.
