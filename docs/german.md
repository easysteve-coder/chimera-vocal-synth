# German

Speak and Sing read German once you choose it: **DE**, next to the other language chips in Speak
and next to the lyrics in Sing, in the web app and in the plugin. German is written in Latin
letters, so the lyrics router can't tell it from English by script
([language-front-ends.md](language-front-ends.md)); English stays the default. Toned pinyin,
Hangul, Cyrillic and Han characters in the same lyrics still go to their own front ends.

German is read through a pronunciation lexicon first, `public/data/german.txt.gz` (1.8 MB, from
upstream PR #240 by Thomas Graave; [The lexicon](#the-lexicon), below). The page fetches it once
German is chosen; the plugin carries its own copy and unpacks it the first time it reads German.
Until it has loaded, and for the words it doesn't list,
`crates/chimera/src/phonetics/german.rs` reads standard German spelling by rule
([What the rules do](#what-the-rules-do)). `chimera syllables "<Text>" de` prints what it reads,
`chimera render german <out> "<Text>"` says it.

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

## The lexicon

`crates/chimera/src/phonetics/german_lexicon.rs` (Thomas Graave's, PR #240) reads a word, in this
order: a word or compound it lists; a compound it can split into the constituents of the
wortliste's compounds (`Sonnenblumenfeldweg`); else nothing, and the rules read it. Its sounds come
from the Montreal Forced Aligner's German MFA dictionary v3.0.0 (CC BY 4.0), its syllables and
morphology (prefix `<`, suffix `>`, compound joint `=`) from the Trennmuster wortliste (MIT), its
stress from that morphology and Féry (1998) ([GERMAN-LICENSE.txt](../public/data/GERMAN-LICENSE.txt)).
The file is shipped as #240 built it; #240 kept only the lines its own spelling rules (#204's)
didn't read as well, so a word may be read by the lexicon or by this fork's rules.

`german.rs` turns a lexicon line into the same sounds the rules sing (central [ɑ], back
[u̝ ʊ̠], [ɪ̈], [ɑɪ ɑ̠ʊ̠ ɔɪ], the unrounded weak e, [ø] for short ü, the vocalised r as one nucleus
or as [ʁ] after a short vowel before a consonant, z's [t s] as one letter, `pf`), so a word from
the lexicon and one from the rules sound alike. In Sing a word gets the lexicon's syllables with
the wortliste's spelling on each note (`Stra-ßen-bahn`); a compound's later parts carry a
secondary stress.

**What it corrects.** Measured against a hand-checked set (below), the lexicon's own errors come in
classes, and `from_lexicon` corrects each one:

| | |
|---|---|
| Stress | Where both count the same syllables, the rules' syllable wins when a rule chose it: a listed word (`zurück`, `vorbei`), and in a word that isn't a compound a stressed ending (`-ur -ie -ier -ion -tät`: `Natur`, `Chemie`) where the lexicon stresses a lax vowel that ends its syllable (German has none), or a prefix the wortliste writes there too (not `bes-se-ren`, `ge·o<me-trisch`). A native ending takes no stress (`-ig -igt -lich -isch -ung -nis -in -ling -chen -lein -sam -haft -heit -keit -schaft -mals`: `beleidigt`, `niemals`), nor the i of `-ig-` (`Königin`). A first syllable stressed on a lax open vowel gives the stress to the next heavy one (`Gitarre`, `Toilette`, `Polizei`); a later one keeps it and is long (`Romanik` [ˈmaː]). A high vowel that takes the rules' stress is their long one (`Physik` [ˈziːk]) |
| Vowels | Long ä is [ɛː] where the letter is ä: the file has no [ɛː], 1,634 of its lines spelled with ä said [eː] (`Mädchen`). An unstressed lax vowel that ends its syllable is the tense one (`Musik`, `Moment`, `Universität`), but the i of `-ig -ik -lich -isch` (`Könige`, `Mechaniker`). A long vowel before the stress is short (`Psychologie`), not in a native prefix (`überall`). An unstressed i before a vowel after the stress is [j] (`Familie`, `Gymnasium`) |
| Consonants | [ʔ] before a vowel after a native prefix or a compound's joint (`erinnern`, `Verein`), not after a loan prefix (`Interesse`, whose r opens the next syllable); b d g z v voiceless at a part's end (`Erlebnis`); [n], not [ŋ], before a joint (`ungern`, `Eichhörnchen`); [ʒ dʒ] where MFA, which has neither, wrote [ʃ tʃ] for a g or j (`Garage`, `managen`); an r MFA dropped (`Universität`'s ver-) |
| Lines | Seven lines no class catches are replaced (`LEXICON_FIXES`: `Hamburg`, `manchmal`, `Orange`, `Etage`, `Jeans`, `Zigarette`, `Chemie`) |

**How close it is.** Words fully right (sounds and stress) against Duden's conventions, hand-checked
(no native speaker yet), scored as in the comparison of the fork with #204 and #240: the 590 words
of that comparison, and 191 new words written with their reference before any of the corrections
were made, to see what is fitted to the first set.

| | 590 words | 191 new words |
|---|---|---|
| this fork's rules alone, before | 78.1 % | 64.9 % |
| this fork's rules alone, now | 82.7 % | 67.0 % |
| #240 (#204's rules and the lexicon) | 84.2 % | 76.4 % |
| this fork's rules and the lexicon, corrected | 94.7 % | 90.1 % |

Over the lexicon's 37,599 words with syllables of their own, 1,019 change their stress through the
corrections; of 30 drawn at random, 27 were better by Duden.

**Size and load.** `german.txt.gz` is 1,783,541 bytes (6.0 MB unpacked, 179,526 lines). The page
fetches it only when German is chosen (or a `{de}` tag is in the lyrics) and sends it to the engine
in pieces of whole lines; the wasm keeps the text as one block with sorted offset indexes (6.0 MB
of text and 0.7 MB of offsets). Fetching, unpacking and loading it took 159 ms in bun on a desktop;
unpacking and indexing natively 42 ms. The reader's code adds 71 KB to the wasm (1,394,859 →
1,466,047 bytes). The plugin embeds the file (its binary grows by the 1.8 MB) and unpacks it the
first time a project reads German, off the audio thread.

## What the rules do

| | |
|---|---|
| Vowel length | Long: a doubled vowel (`Boot`), `ie`, a vowel before a silent `h` (`sehr`, `Ruhe`) or `ß` (`Straße`), a vowel before one consonant and a vowel (`Name`), a stressed vowel before one final consonant (`Tag`, `gut`), a verb stem before `-t -st` (`lebt`, `sagt`). Short: before a doubled consonant, `ck`, `tz`, `ch`, `sch`, `x` or a cluster (`Sonne`, `Zucker`, `lachen`, `Kind`), and in short function words (`an`, `mit`, `das`, `was`). A short list catches common words against the rule (`Erde`, `werden`, `Mond`, `Buch`, `nach`, `hoch`, `Obst`). An unstressed last vowel and a vowel before the stress are short, with the long one's tense quality (`China`, `Taxi`, `Musik`, `Hotel`); the last parts of compounds and the suffixes with a long vowel stay long unstressed after a consonant (`-tag -bar -tum -sal -sam -mal -hof -rat -rad -tal -tor -zug -weg -los -gut`: `Dienstag`, `Nachbar`, `Wachstum`; not `Datum`) |
| Vowel quality | Long `i e o ü ö` tense [i e o y ø], short ones lax [ɪ ɛ ɔ y œ]; `ä` [ɛ]. `a` is [ɑ] either way and `u` the back [u̝ ʊ̠] (`au` [ɑ̠ʊ̠], from the inventory's darker [ɑ̠] (F2 1188 Hz)): English's front [a] and fronted [u ʊ] were heard as ä and ü (F2, male: [a] 1452 Hz, [ɑ] 1337, German's about 1300; [u] 997, [u̝] 786, [ʊ̠] 765, German's about 750 and 950). The inventory has no [ʏ]: short `ü` (`Mütter`) is its [ø] (390/1551 Hz), where German's [ʏ] is |
| Diphthongs | `ei ai ey ay` [aɪ], `au` [aʊ], `eu äu` [ɔɪ] |
| Schwa | Unstressed `e` in an ending (`-e -en -el -em -es -et -est -er -ern -end`), in `be- ge-`, before an ending's vowel (`an-de-ren`) and closing a compound's first part (`Son-nen-schein`, `Le-bens-zeit`) is the weak e, an unrounded [ɛ] (the inventory's [ə] is calibrated rounded, with [œ]'s formants, and was heard as ö); `-er` and `ver- zer- er-` are [ɐ] |
| R | Before a vowel the uvular [ʁ], and after a short vowel before a consonant too, as it is sung (`Berg` [bɛʁk], `Wort` [vɔʁt]: vocalised, the [ɐ] off-glide made the e sound like ö). After a long vowel and at a word's end vocalised, a falling diphthong into [ɐ] (`der` [deɐ], `Uhr` [u̝ɐ]); a long a and its r are one long [ɑ] (`klar`). The diphthongs into [ɐ] are new in the planner; no other language writes them |
| Consonants | Final devoicing (`Tag` [taːk], `Hand` [hant], `Jagd` [jaːkt]), the word's last stop released with aspiration (`vot` 60 ms; the planner's unaspirated final stop sounded soft); `-ig` [ɪç]; `ch` [x] after `a o u au`, [ç] elsewhere, [k] at the start before `a o u l r` (`Chor`); `chs` [ks]; `sch` [ʃ]; `sp st` [ʃp ʃt] at the start of a word or a part (`ver-stehen`, `auf-stehen`); `s` before a vowel [z]; `ß ss` [s]; `z tz` a full [t] and [s] (the affricate [ts] sounded near [s]); a word's first `g` an unaspirated [k], German's voiceless lenis (the engine's voiced [g] is very quiet); `-tion` [tsi.on]; `dsch` at the start [dʒ] (`Dschungel`); a noun's `-schen` after an umlaut s + `-chen` (`Häuschen`, `Röschen`); `b d g` before `l r` voiced, after a consonant too (`Augenblick`, `zerbrechen`), but not before `-lich -ling -lein -los` or after `ab-` (`endlich`, `Liebling`); `pf`; `qu` [kv]; `v` [f] (between vowels [v]: `Klavier`); `w` [v]; `ng` [ŋ] (but not across parts: `an-ge-kommen`, `Ta-schen-geld`, `Un-glück`, `Ein-gang`); `nk` [ŋk]; `x` [ks] |
| Glottal stop | A word starting with a vowel starts with [ʔ], and so does a vowel right after a prefix (`be-achten`) |
| Stress | The first syllable; after an unstressed prefix (`be- ge- ver- zer- ent- emp- er-`) the next one, when what is left has a vowel of its own (`ge-SICHT`, but `GE-ben`, `GES-tern`, `ER-de`); on the endings that take it (`-ieren`, `-ier`, `-ion`, `-ie`, `-tät`, `-rei`, `-ur`, `-ent`, `-ant`); a short list for the rest (`Mu-SIK`, `zu-RÜCK`, `viel-LEICHT`) |
| Speech | Long vowels 1.5× in Speak; a question rises, everything else falls (English's phrase planner) |

## Not yet

- Words the lexicon lacks fall to the rules, which read loans, names and compounds they don't see
  as German simplex words (`Madagaskar` is stressed on its first syllable, `Hochzeit` has a long o).
- The lexicon was pruned against #204's rules, not this fork's: a line #240 dropped because #204
  read the word well enough may be one this fork's rules read worse, and the other way round.
  Pruning again against these rules needs #240's build tools and the Wiktionary extract it used.
- Where the lexicon stresses a later lax open vowel and the rules don't choose (Latin and Greek
  words), it keeps its stress and lengthens the vowel: right for `Romanik`, `akademisch`, wrong
  where its stress is wrong to begin with (`Monika`, `Polizei`).
- Loans from French and English the lexicon reads as MFA heard them (`Chance`, `Restaurant`,
  `Ingenieur`, `Journalist`, `Job`), `-tion` and `-io` with a full [i] by the rules (`Nation`,
  `Radio`), and a long ä before r (`Märchen`, `zärtlich`).
- A calibrated [ʏ] and an unrounded schwa would fit better than [ø] and [ɛ].
- `ie` in `Familie`, `Ferien` is read as a long i, not [iə], by the rules (the lexicon reads [jə]).
- No native speaker has listened yet, and there is no scramble-test material in German.
