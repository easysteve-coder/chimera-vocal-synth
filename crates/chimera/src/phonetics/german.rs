//! German text → phoneme segments and sung syllables (docs/german.md).
//!
//! Standard German spelling is read by rule, with no dictionary:
//! - **Vowel length** from the spelling: a doubled vowel (`Boot`), `ie` and a vowel before a
//!   silent `h` (`sehr`, `Ruhe`) or `ß` (`Straße`) are long; a vowel before a doubled consonant,
//!   `ck`, `tz` or a cluster is short (`Sonne`, `Zucker`, `Kind`); before one consonant and a vowel
//!   it is long (`Name`), and a stressed vowel before one final consonant is long (`Tag`, `gut`)
//!   unless the word is a short function word (`an`, `mit`, `das`). A short list of words long
//!   against the rule (`Erde`, `Mond`, `Buch`) overrides it.
//! - **Qualities:** long `i e o u ü ö` are tense [i e o u y ø], short ones lax [ɪ ɛ ɔ ʊ y œ];
//!   `ä` is [ɛ]; `ei ai` [aɪ], `au` [aʊ], `eu äu` [ɔɪ]. The inventory has no [ʏ], so short `ü`
//!   sings as [y].
//! - **Unstressed e** in an ending (`-e -en -el -er -em -es -et -est -ern`) and in the prefixes
//!   `be- ge-` is the weak e, sung and said as an unrounded [ɛ] (the inventory's [ə] is rounded);
//!   `-er`, `ver- zer- er-` are [ɐ].
//! - **R** before a vowel is the uvular [ʁ]; after a vowel it is vocalised, a falling diphthong
//!   into [ɐ] (`der` [deɐ], `Wort` [vɔɐt]).
//! - **Consonants:** final devoicing (`Tag` [taːk], `Hand` [hant], `lebt` [leːpt]), `-ig` [ɪç],
//!   `ch` [x] after `a o u au` and [ç] elsewhere, `sch` [ʃ], `sp st` at a word's start [ʃp ʃt],
//!   `s` before a vowel [z], `z tz` [ts], `pf`, `qu` [kv], `v` [f], `w` [v], `ng` [ŋ], `chs` [ks].
//! - **A word starting with a vowel** starts with a glottal stop, as German does.
//! - **Stress** on the first syllable, after an unstressed prefix (`be- ge- ver- zer- ent- emp-
//!   er-`), and on the endings that take it (`-ieren`, `-ion`, `-ie`, `-tät`, `-ur`, `-ent`,
//!   `-ant`).

use std::borrow::Cow;

use super::english::{Phrase, is_phrase_punct, split_keeping};
use super::german_lexicon::{GermanLexicon, Reading};
use super::mandarin::MandarinLexicon;
use super::syllables::{FrontEnd, Lang, lyrics_in};
use super::{Intonation, Segment, Syllable};

/// A long vowel lasts this many times what the duration rules give it in speech.
const LONG_VOWEL: f64 = 1.5;

/// Composes a decomposed umlaut (`u` + U+0308) into its letter, so a word never splits on the mark.
pub(crate) fn normalize_nfc(text: &str) -> Cow<'_, str> {
    if !text.contains('\u{0308}') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let combined = match (c, chars.peek().copied()) {
            ('a', Some('\u{0308}')) => Some('ä'),
            ('A', Some('\u{0308}')) => Some('Ä'),
            ('o', Some('\u{0308}')) => Some('ö'),
            ('O', Some('\u{0308}')) => Some('Ö'),
            ('u', Some('\u{0308}')) => Some('ü'),
            ('U', Some('\u{0308}')) => Some('Ü'),
            _ => None,
        };
        if let Some(comp) = combined {
            chars.next();
            out.push(comp);
        } else {
            out.push(c);
        }
    }
    Cow::Owned(out)
}

fn de_lower(c: char) -> char {
    match c {
        'ẞ' => 'ß',
        c => c.to_lowercase().next().unwrap_or(c),
    }
}

/// Accented letters of loans read as their base letter (`Café`).
fn fold(c: char) -> char {
    match c {
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'á' | 'à' | 'â' => 'a',
        'ó' | 'ò' | 'ô' => 'o',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ú' | 'ù' | 'û' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        c => c,
    }
}

fn is_letter(c: char) -> bool {
    let l = de_lower(c);
    l.is_ascii_lowercase() || "äöüßéèêëáàâóòôíìîïúùûçñ".contains(l)
}

fn is_vowel_letter(c: char) -> bool {
    "aeiouyäöü".contains(c)
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    /// one vowel letter, long or short by the spelling around it
    Mono(char),
    /// a long vowel written with two letters (`aa ee oo ie`)
    Long(char),
    /// `ei ai au eu äu`
    Diph(&'static str),
}

/// A vowel of the word: its letters `a..b`, and what the rules decide about it.
#[derive(Clone, Debug)]
struct Nuc {
    a: usize,
    b: usize,
    kind: Kind,
    /// a silent h after it makes it long
    h_long: bool,
    /// an r after it is vocalised into it
    r_vocal: bool,
}

fn nuclei(w: &[char]) -> Vec<Nuc> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < w.len() {
        let c = w[i];
        // the u of qu is the [v] of [kv]; a y before a vowel at the start is [j] (`Yacht`)
        let vowel = is_vowel_letter(c) && !(c == 'u' && i > 0 && w[i - 1] == 'q') && !(c == 'y' && i == 0 && w.get(1).is_some_and(|&n| is_vowel_letter(n)));
        if !vowel {
            i += 1;
            continue;
        }
        let (kind, len) = match (c, w.get(i + 1).copied()) {
            // from German's central a, like the single a: from the front [a] `au` was heard as äu
            ('e' | 'a', Some('i' | 'y')) => (Kind::Diph("ɑɪ"), 2),
            ('a', Some('u')) => (Kind::Diph("ɑ̠ʊ̠"), 2),
            ('e' | 'ä', Some('u')) => (Kind::Diph("ɔɪ"), 2),
            ('i', Some('e')) => (Kind::Long('i'), 2),
            ('a', Some('a')) | ('e', Some('e')) | ('o', Some('o')) => (Kind::Long(c), 2),
            _ => (Kind::Mono(c), 1),
        };
        out.push(Nuc { a: i, b: i + len, kind, h_long: false, r_vocal: false });
        i += len;
    }
    out
}

// ---------------------------------------------------------------- stress

/// Unstressed prefixes, longest first.
const PREFIXES: &[&str] = &["ver", "zer", "ent", "emp", "be", "ge", "er"];

/// Inflectional endings: what's left of a word after a prefix must have a vowel once one of these
/// is taken off, or the "prefix" is the root (`geben`, `Erde`, `gestern`, `Gegend`).
const ENDINGS: &[&str] = &["ern", "eln", "end", "est", "en", "er", "el", "em", "es", "et", "st", "e", "n", "t"];

/// Where an unstressed prefix ends (a letter index), if the word starts with one.
fn prefix_end(w: &[char], nucs: &[Nuc]) -> Option<usize> {
    let first = nucs.first()?;
    if nucs.len() < 2 || first.kind != Kind::Mono('e') {
        return None;
    }
    let word: String = w.iter().collect();
    for p in PREFIXES {
        if !word.starts_with(p) {
            continue;
        }
        let rest = &word[p.len()..];
        let stem = ENDINGS.iter().find_map(|e| rest.strip_suffix(e)).unwrap_or(rest);
        if stem.chars().any(is_vowel_letter) {
            return Some(p.chars().count());
        }
    }
    None
}

/// Stressed (separable) prefixes. After one, an unstressed prefix (`auf-ge-gangen`,
/// `an-ge-kommen`) and `sp st` (`auf-stehen`, `ein-steigen`) start a part of their own.
const SEPARABLE: &[&str] = &["zurück", "durch", "nach", "fort", "hin", "her", "weg", "vor", "auf", "aus", "ein", "mit", "an", "ab", "um", "zu"];

/// The parts of the word that start after a prefix (letter indices), and the letters of an
/// unstressed prefix after a separable one.
fn inner_parts(w: &[char]) -> (Vec<usize>, Option<(usize, usize)>) {
    let word: String = w.iter().collect();
    for sp in SEPARABLE {
        let Some(rest) = word.strip_prefix(sp) else { continue };
        let at = sp.chars().count();
        if rest.starts_with("st") || rest.starts_with("sp") {
            return (vec![at], None);
        }
        for ip in PREFIXES {
            let Some(after) = rest.strip_prefix(ip) else { continue };
            let stem = ENDINGS.iter().find_map(|e| after.strip_suffix(e)).unwrap_or(after);
            if stem.chars().any(is_vowel_letter) {
                let end = at + ip.chars().count();
                return (vec![at, end], Some((at, end)));
            }
        }
    }
    (Vec::new(), None)
}

/// Words whose stress the rules miss: (word, stressed vowel ordinal).
#[rustfmt::skip]
const STRESS: &[(&str, usize)] = &[
    ("musik", 1), ("physik", 1), ("kritik", 1), ("fabrik", 1), ("republik", 2), ("politik", 2),
    ("hotel", 1), ("büro", 1), ("kaffee", 0), ("café", 1), ("cafe", 1), ("lebendig", 1),
    ("vielleicht", 1), ("warum", 1), ("woher", 1), ("wohin", 1), ("hinaus", 1), ("heraus", 1),
    ("herein", 1), ("hinein", 1), ("herunter", 1), ("hinunter", 1), ("herauf", 1), ("hinauf", 1),
    ("vorbei", 1), ("zurück", 1), ("zusammen", 1), ("allein", 1), ("davon", 1), ("dabei", 1),
    ("darum", 1), ("damit", 1), ("dafür", 1), ("daran", 1), ("darauf", 1), ("danach", 1),
    ("überall", 2), ("jedoch", 1), ("sofort", 1), ("august", 1), ("januar", 0), ("februar", 0),
    ("april", 1), ("juli", 0), ("juni", 0), ("oktober", 1), ("november", 1), ("dezember", 1),
    ("september", 1), ("berlin", 1), ("forelle", 1), ("gegenwart", 0), ("hallo", 1), ("natur", 1),
    ("zuerst", 1), ("zuletzt", 1), ("zuvor", 1), ("zugleich", 1),
];

/// The stressed vowel's index among `nucs`, and whether a rule chose it (a listed word, a stressed
/// ending, a prefix) rather than the first-syllable default. Where the lexicon stresses another
/// syllable, a chosen one wins (`Natur`, `Chemie`, `zurück`).
fn stressed(w: &[char], nucs: &[Nuc], prefix: Option<usize>) -> (usize, Chosen) {
    let n = nucs.len();
    let word: String = w.iter().collect();
    if n > 1
        && let Some((_, k)) = STRESS.iter().find(|(x, _)| *x == word)
    {
        return ((*k).min(n - 1), Chosen::Listed);
    }
    match (stressed_vowel(w, nucs, prefix), prefix) {
        (Some(k), Some(p)) if nucs.get(k).is_some_and(|v| v.a >= p) && nucs.iter().position(|v| v.a >= p) == Some(k) => (k, Chosen::Prefix(p)),
        (Some(k), _) => (k, Chosen::Ending),
        (None, _) => (0, Chosen::Default),
    }
}

/// What chose a word's stress in the rules.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Chosen {
    /// the first syllable, by default
    Default,
    /// a stressed ending (`-ion`, `-ie`, `-ur` ...)
    Ending,
    /// the vowel after an unstressed prefix that ends at this letter
    Prefix(usize),
    /// the word is listed (`STRESS`)
    Listed,
}

fn stressed_vowel(w: &[char], nucs: &[Nuc], prefix: Option<usize>) -> Option<usize> {
    let n = nucs.len();
    if n <= 1 {
        return None;
    }
    let word: String = w.iter().collect();
    let ends = |s: &str| word.ends_with(s);
    // -ieren and its forms, and -ier (`Klavier`, `Papier`)
    for (k, v) in nucs.iter().enumerate().skip(1) {
        if v.kind == Kind::Long('i') && w.get(v.b) == Some(&'r') {
            let tail: String = w[v.b + 1..].iter().collect();
            if ["", "en", "e", "t", "st", "te", "ten", "tes", "ter", "test", "et", "s"].contains(&tail.as_str()) {
                return Some(k);
            }
        }
    }
    // a final stressed syllable: -ion (two vowels: the o), -ie after a consonant, -tät, -ur, -ent,
    // -ant, -ei after r (`Bäckerei`)
    let last = n - 1;
    let lastv = &nucs[last];
    let after_consonant = lastv.a > 0 && !is_vowel_letter(w[lastv.a - 1]);
    if ends("ion") || ends("ionen") && last >= 1 {
        let k = if ends("ion") { last } else { last - 1 };
        return Some(k);
    }
    if (ends("ie") && after_consonant && lastv.kind == Kind::Long('i')) || ends("tät") || ends("ität") {
        return Some(last);
    }
    if ends("rei") && n >= 3 {
        return Some(last);
    }
    if (ends("ur") || ends("ent") || ends("ant")) && n >= 2 && prefix.is_none() {
        return Some(last);
    }
    // after an unstressed prefix, the next vowel
    if let Some(p) = prefix {
        return Some(nucs.iter().position(|v| v.a >= p).unwrap_or(0));
    }
    None
}

// ---------------------------------------------------------------- length

/// Function words with a short vowel before one final consonant (a stressed one is long otherwise).
#[rustfmt::skip]
const SHORT_WORDS: &[&str] = &[
    "an", "am", "ab", "um", "im", "in", "es", "das", "was", "man", "hat", "bin", "bis", "mit", "ob",
    "von", "vom", "zum", "hin", "weg", "des", "bus", "plus", "un", "drin", "job", "hit", "fit", "top",
    "pop", "chat", "gin", "ok",
];

/// Spellings with a long vowel against the rules: (pattern, a letter that may not follow it,
/// whether it must start the word). The pattern's first vowel is the long one.
#[rustfmt::skip]
const LONG: &[(&str, &str, bool)] = &[
    ("erd", "", false), ("pferd", "", false), ("herd", "", false), ("wert", "", false),
    ("bart", "", false), ("zart", "", false), ("arzt", "", false), ("mond", "", false),
    ("obst", "", false), ("oster", "", true), ("kloster", "", false), ("trost", "", false),
    ("jagd", "", false), ("magd", "", false), ("papst", "", false), ("nächst", "", false),
    ("höchst", "", false), ("buch", "", false), ("büch", "", false), ("tuch", "", false),
    ("tüch", "", false), ("such", "", false), ("kuch", "", false), ("fluch", "", false),
    ("hoch", "z", false), ("höhe", "", false), ("nach", "t", false), ("sprach", "", false),
    ("spräch", "", false), ("brach", "t", false), ("fläch", "", false), ("krebs", "", false),
    ("vogt", "", false), ("burt", "", false), ("düster", "", false), ("wüst", "", false),
    ("hust", "", false), ("erst", "", true), ("art", "", true), ("geburt", "", false),
    ("schwert", "", false), ("städt", "", false), ("hörst", "", false), ("hört", "", false),
];

fn long_by_list(w: &[char], v: &Nuc) -> bool {
    let word: String = w.iter().collect();
    LONG.iter().any(|(pat, not_next, at_start)| {
        let pat: Vec<char> = pat.chars().collect();
        let Some(off) = pat.iter().position(|c| is_vowel_letter(*c)) else { return false };
        let Some(start) = v.a.checked_sub(off) else { return false };
        if *at_start && start != 0 {
            return false;
        }
        let end = start + pat.len();
        end <= w.len() && w[start..end] == pat[..] && !w.get(end).is_some_and(|c| not_next.contains(*c)) && !word.is_empty()
    })
}

/// Whether a single vowel letter is long.
fn is_long(w: &[char], v: &Nuc, next: Option<usize>, stressed: bool, capital: bool) -> bool {
    let Kind::Mono(_) = v.kind else { return true };
    if v.h_long || long_by_list(w, v) {
        return true;
    }
    let run = &w[v.b..next.unwrap_or(w.len())];
    let Some(&first) = run.first() else { return true };
    if run.len() >= 2 && run[0] == run[1] {
        return false;
    }
    let starts = |s: &str| s.chars().enumerate().all(|(k, c)| run.get(k) == Some(&c));
    // a verb's stem before -t -st keeps its long vowel (`lebt`, `sagt`, `fragst`), but `gibt`
    let word: String = w.iter().collect();
    let run_s: String = run.iter().collect();
    if next.is_none() && ["bt", "gt", "bst", "gst"].contains(&run_s.as_str()) && !word.starts_with("gib") {
        return true;
    }
    if starts("ck") || starts("tz") {
        return false;
    }
    if first == 'ß' {
        return true;
    }
    let unit = if starts("sch") { 3 } else if starts("ch") || starts("ph") || starts("th") { 2 } else { 1 };
    // ch, sch and x close the syllable (`lachen`, `Tisch`, `Hexe`)
    let closing = starts("ch") || starts("sch") || first == 'x';
    if run.len() != unit || closing {
        return false;
    }
    if next.is_some() {
        return true;
    }
    stressed && !(SHORT_WORDS.contains(&word.as_str()) && !(capital && word == "weg")) || long_head(w)
}

/// The last parts of compounds and the suffixes with a long vowel, unstressed in the word
/// (`Diens-tag`, `Nach-bar`, `Wachs-tum`, `Schick-sal`, `lang-sam`, `Bahn-hof`), after a consonant
/// (`Wachstum`, not `Datum`).
#[rustfmt::skip]
const LONG_HEADS: &[&str] = &[
    "tag", "bar", "tum", "sal", "sam", "mal", "hof", "rat", "rad", "tal", "tor", "zug", "weg", "los", "gut",
];

fn long_head(w: &[char]) -> bool {
    let word: String = w.iter().collect();
    LONG_HEADS.iter().any(|h| {
        let n = h.chars().count();
        word.ends_with(h) && w.len() > n + 1 && !is_vowel_letter(w[w.len() - n - 1])
    })
}

// ---------------------------------------------------------------- sounds

/// One sound of a word: its vowel (index into the word's vowels) if it is one, whether it is long,
/// and the letter it is written with.
#[derive(Clone, Debug)]
struct Phone {
    ipa: String,
    vowel: Option<usize>,
    long: bool,
    letter: usize,
}

/// German z: a full [t] then a full [s]. The inventory's [ts] affricate (140 ms, a light closure)
/// was heard as soft, near [s].
fn push_ts(out: &mut Vec<Phone>, letter: usize) {
    for ipa in ["t", "s"] {
        out.push(Phone { ipa: ipa.to_string(), vowel: None, long: false, letter });
    }
}

fn voiceless(ipa: &str) -> bool {
    matches!(ipa, "p" | "t" | "k" | "f" | "s" | "ʃ" | "ç" | "x" | "ts" | "pf" | "h")
}

/// The consonant letters `w[a..b]` after the vowel `prev` (None: the word's start) and before a
/// vowel (`next_vowel`) or the word's end, as sounds. A silent h or a vocalised r marks `prev`.
fn consonants(w: &[char], a: usize, b: usize, mut prev: Option<&mut Nuc>, next_vowel: bool, bounds: &[usize], nth: usize, capital: bool) -> Vec<Phone> {
    let mut out: Vec<Phone> = Vec::new();
    let at = |k: usize, s: &str| s.chars().enumerate().all(|(o, c)| k + o < b && w[k + o] == c);
    let push = |out: &mut Vec<Phone>, ipa: &str, letter: usize| out.push(Phone { ipa: ipa.to_string(), vowel: None, long: false, letter });
    // a vowel follows the letter at k (it ends the run, and the run ends before a vowel)
    let before_vowel = |k: usize| k + 1 == b && next_vowel;
    let back = prev.as_ref().is_some_and(|v| matches!(v.kind, Kind::Mono('a' | 'o' | 'u') | Kind::Long('a' | 'o') | Kind::Diph("ɑ̠ʊ̠")));
    let after_i = prev.as_ref().is_some_and(|v| v.kind == Kind::Mono('i'));
    let has_prev = prev.is_some();
    let mut j = a;
    while j < b {
        let c = w[j];
        let morph_start = j == 0 || bounds.contains(&j);
        let umlaut_before = prev.as_ref().is_some_and(|v| matches!(v.kind, Kind::Mono('ä' | 'ö' | 'ü') | Kind::Diph("ɔɪ")) && w[v.a] != 'e');
        if j == 0 && at(j, "dsch") {
            push(&mut out, "dʒ", j);
            j += 4;
        } else if at(j, "sch") && j == a && umlaut_before && capital && j + 5 == w.len() && w[j + 3..] == ['e', 'n'] {
            // a diminutive's s and -chen (`Häus-chen`, `Rös-chen`), not sch
            push(&mut out, "s", j);
            push(&mut out, "ç", j + 1);
            j += 3;
        } else if at(j, "sch") {
            push(&mut out, "ʃ", j);
            j += 3;
        } else if at(j, "chs") {
            push(&mut out, "k", j);
            push(&mut out, "s", j);
            j += 3;
        } else if at(j, "ch") {
            let ipa = if j == 0 {
                // `Chor`, `Christ`, `Charakter`; `China`, `Chemie`
                if w.get(2).is_some_and(|c| "aoulr".contains(*c)) { "k" } else { "ç" }
            } else if j == a && back {
                "x"
            } else {
                "ç"
            };
            push(&mut out, ipa, j);
            j += 2;
        } else if at(j, "ck") {
            push(&mut out, "k", j);
            j += 2;
        } else if at(j, "tz") {
            push_ts(&mut out, j + 1);
            j += 2;
        } else if at(j, "dt") || at(j, "th") {
            push(&mut out, "t", j);
            j += 2;
        } else if at(j, "ph") {
            push(&mut out, "f", j);
            j += 2;
        } else if at(j, "pf") {
            push(&mut out, "pf", j);
            j += 2;
        } else if at(j, "qu") {
            push(&mut out, "k", j);
            push(&mut out, "v", j);
            j += 2;
        } else if at(j, "ng") && !split_ng(w, j, bounds, nth) {
            push(&mut out, "ŋ", j);
            j += 2;
        } else if at(j, "nk") {
            push(&mut out, "ŋ", j);
            j += 1;
        } else if morph_start && (at(j, "sp") || at(j, "st")) {
            push(&mut out, "ʃ", j);
            j += 1;
        } else if j + 1 < b && w[j + 1] == c && "bdfgklmnprstz".contains(c) {
            // one consonant, written with the letter that starts the next syllable (`Son-ne`)
            match c {
                'r' if !before_vowel(j + 1) && j == a && has_prev => {
                    if let Some(v) = prev.as_deref_mut() {
                        v.r_vocal = true;
                    }
                }
                'r' => push(&mut out, "ʁ", j + 1),
                's' => push(&mut out, "s", j + 1),
                'z' => push_ts(&mut out, j + 1),
                'b' | 'd' | 'g' if !before_vowel(j + 1) => push(&mut out, ["p", "t", "k"]["bdg".find(c).unwrap_or(0)], j + 1),
                _ => push(&mut out, &c.to_string(), j + 1),
            }
            j += 2;
        } else {
            match c {
                'ß' => push(&mut out, "s", j),
                'h' => {
                    let after_vowel = j == a && has_prev;
                    let syllable_h = before_vowel(j) && (at_word(w, j + 1, "eit") || at_word(w, j + 1, "aft"));
                    if after_vowel && !syllable_h {
                        if let Some(v) = prev.as_deref_mut() {
                            v.h_long = true;
                        }
                    } else {
                        push(&mut out, "h", j);
                    }
                }
                'r' => {
                    // after a vowel, unless a vowel follows in the same part of the word (`hören`)
                    let after_vowel = j == a || (j == a + 1 && w[a] == 'h' && prev.as_ref().is_some_and(|v| v.h_long));
                    if after_vowel && has_prev && (!before_vowel(j) || bounds.contains(&(j + 1))) {
                        if let Some(v) = prev.as_deref_mut() {
                            v.r_vocal = true;
                        }
                    } else {
                        push(&mut out, "ʁ", j);
                    }
                }
                's' => {
                    let ipa = if before_vowel(j) && !out.last().is_some_and(|p| voiceless(&p.ipa)) { "z" } else { "s" };
                    push(&mut out, ipa, j);
                }
                'b' | 'd' | 'g' => {
                    let end = j + 1 == b && !next_vowel;
                    // before a consonant the stop closes its syllable, except b d g + l r, which
                    // open the next (`Adler`, `neblig`, `Augen-blick`, `zer-brechen`), but not
                    // before the suffixes `-lich -ling -lein -los` or after `ab-` (`end-lich`,
                    // `ab-legen`)
                    let suffix = ["lich", "ling", "lein", "los"].iter().any(|s| at_word(w, j + 1, s));
                    let separable = SEPARABLE.iter().any(|sp| sp.chars().count() == j + 1 && w.len() > j + 2 && w.starts_with(&sp.chars().collect::<Vec<_>>()));
                    let closes = j + 1 < b && !(matches!(w[j + 1], 'l' | 'r') && !suffix && !separable);
                    let ipa = if end || closes {
                        if c == 'g' && after_i && j == a && nth > 0 { "ç" } else { ["p", "t", "k"]["bdg".find(c).unwrap_or(0)] }
                    } else {
                        ["b", "d", "g"]["bdg".find(c).unwrap_or(0)]
                    };
                    push(&mut out, ipa, j);
                }
                'c' => push(&mut out, if w.get(j + 1).is_some_and(|n| "eiäy".contains(*n)) { "ts" } else { "k" }, j),
                'v' => push(&mut out, if j == a && has_prev && before_vowel(j) { "v" } else { "f" }, j),
                'w' => push(&mut out, "v", j),
                'x' => {
                    push(&mut out, "k", j);
                    push(&mut out, "s", j);
                }
                'z' => push_ts(&mut out, j),
                'j' | 'y' => push(&mut out, "j", j),
                // -tion: [tsi̯oːn] (`Na-ti-on`)
                't' if at_word(w, j + 1, "ion") => push(&mut out, "ts", j),
                'p' | 't' | 'k' | 'f' | 'l' | 'm' | 'n' => push(&mut out, &c.to_string(), j),
                _ => {}
            }
            j += 1;
        }
    }
    out
}

/// `n` and `g` meeting across parts of a word are two sounds: after a prefix (`an-ge-kommen`) and
/// after an unstressed e before g + vowel, l or r, a compound's first part (`Ta-schen-geld`,
/// `Mor-gen-grau-en`; `En-gel` and `sin-gen` keep [ŋ]).
fn split_ng(w: &[char], j: usize, bounds: &[usize], nth: usize) -> bool {
    // after un- and ein- (`Un-glück`, `ein-geben`)
    let prefix = (j == 1 && w[0] == 'u') || (j == 2 && w[..2] == ['e', 'i']);
    prefix || bounds.contains(&(j + 1)) || (j > 0 && w[j - 1] == 'e' && nth > 0 && w.get(j + 2).is_some_and(|c| is_vowel_letter(*c) || matches!(c, 'l' | 'r')))
}

fn at_word(w: &[char], k: usize, s: &str) -> bool {
    s.chars().enumerate().all(|(o, c)| w.get(k + o) == Some(&c))
}

/// The vowel a single letter is, long or short.
fn mono_ipa(c: char, long: bool) -> &'static str {
    match (c, long) {
        // German a is central, nearer [ɑ]'s F2 (1337 Hz, male) than the front [a] (1452 Hz, heard as ä)
        ('a', _) => "ɑ",
        ('e', true) => "e",
        ('e', false) | ('ä', _) => "ɛ",
        ('i', true) => "i",
        ('i', false) => "ɪ̈",
        ('o', true) => "o",
        ('o', false) => "ɔ",
        // back u: English [u ʊ] (F2 997 and 1126 Hz, male) were heard as ü; the calibrated close
        // back [u̝] (786) and Mandarin's [ʊ̠] (765) sit where German's are (about 750 and 950)
        ('u', true) => "u̝",
        ('u', false) => "ʊ̠",
        ('ö', true) => "ø",
        ('ö', false) => "œ",
        // short ü is [ʏ], between ü and ö; the inventory has none, and its [ø] (390/1551 Hz, male)
        // is where German's [ʏ] is (about 400/1500): from [y] it was heard as a long ü
        ('ü' | 'y', false) => "ø",
        _ => "y",
    }
}

/// What may follow an unstressed e in an ending (`-e -en -er -el -em -es -et -est -ern -eln -end`).
const REDUCING_TAILS: &[&str] = &["", "n", "m", "s", "t", "st", "r", "l", "rn", "ln", "rs", "ns", "nd", "rt", "rst"];

/// A word read: its letters (lower case, and as typed), its sounds and its stressed vowel.
struct Parsed {
    typed: Vec<char>,
    letters: Vec<char>,
    phones: Vec<Phone>,
    /// the spelling's vowels (empty when the lexicon read the word)
    vowels: Vec<Nuc>,
    stressed: usize,
    /// what chose the stress (see [`stressed`])
    chosen: Chosen,
    /// vowels with a secondary stress (a compound's later parts, from the lexicon)
    secondary: Vec<usize>,
    /// the lexicon's syllables: each one's first phone and its spelling
    syllables: Option<Vec<(usize, String)>>,
}

fn parse(typed: &str) -> Parsed {
    let mut letters: Vec<char> = Vec::with_capacity(typed.len());
    let mut kept: Vec<char> = Vec::with_capacity(typed.len());
    for c in typed.chars() {
        if is_letter(c) {
            letters.push(fold(de_lower(c)));
            kept.push(c);
        }
    }
    let capital = kept.first().is_some_and(|c| c.is_uppercase());
    let w = &letters;
    let mut nucs = nuclei(w);
    let prefix = prefix_end(w, &nucs);
    let (stress, chosen) = stressed(w, &nucs, prefix);
    let (mut bounds, inner) = inner_parts(w);
    bounds.extend(prefix);
    // consonants, run by run; each run may mark the vowel before it
    let mut runs: Vec<Vec<Phone>> = Vec::with_capacity(nucs.len() + 1);
    let mut start = 0;
    for k in 0..=nucs.len() {
        let end = nucs.get(k).map_or(w.len(), |v| v.a);
        let has_next = k < nucs.len();
        let prev = if k == 0 { None } else { Some(&mut nucs[k - 1]) };
        runs.push(consonants(w, start, end, prev, has_next, &bounds, k.saturating_sub(1), capital));
        start = nucs.get(k).map_or(w.len(), |v| v.b);
    }
    let mut phones: Vec<Phone> = Vec::with_capacity(w.len() + 2);
    if nucs.first().is_some_and(|v| v.a == 0) {
        phones.push(Phone { ipa: "ʔ".into(), vowel: None, long: false, letter: 0 });
    }
    for (k, run) in runs.into_iter().enumerate() {
        phones.extend(run);
        let Some(v) = nucs.get(k) else { break };
        // a vowel right after a prefix starts with a glottal stop too (`be-achten`)
        if k > 0 && bounds.contains(&v.a) {
            phones.push(Phone { ipa: "ʔ".into(), vowel: None, long: false, letter: v.a });
        }
        let next = nucs.get(k + 1).map(|n| n.a);
        let is_stressed = k == stress;
        // before the stress a single vowel in an open syllable is short (`Mu-sik`, `Ho-tel`, `Na-tion`)
        let pretonic = k < stress && matches!(v.kind, Kind::Mono(_)) && !v.h_long && !long_by_list(w, v);
        // a word's last vowel is long only stressed (`Chi-na`, `So-fa`; `zu`, `da`)
        let final_open = next.is_none() && v.b == w.len() && !is_stressed;
        // both keep the long vowel's tense quality (`Mu-sik` [u], `Ta-xi` [i])
        let tense = is_long(w, v, next, is_stressed, capital);
        let long = tense && !pretonic && !final_open;
        let in_prefix = prefix.is_some_and(|p| v.b <= p) || inner.is_some_and(|(a, b)| v.a >= a && v.b <= b);
        let tail: String = w[v.b..].iter().collect();
        let reduced = v.kind == Kind::Mono('e') && !is_stressed && !v.h_long && (in_prefix || (k > 0 && (REDUCING_TAILS.contains(&tail.as_str()) || (open_inside(w, v, next) && !root_after(w, v)) || closed_inside(w, v))));
        let long = !reduced && (long || matches!(v.kind, Kind::Long(_)));
        let tense = !reduced && (tense || matches!(v.kind, Kind::Long(_)));
        // after a short vowel and before a consonant, r is the consonant [ʁ], as it is sung (`Berg`
        // [bɛʁk], `Herz`, `Wort`): vocalised, its [ɐ] off-glide made the vowel sound rounded
        let r_at = v.r_vocal.then(|| (v.b..w.len()).find(|&i| w[i] == 'r')).flatten();
        let r_consonant = !reduced && !tense && matches!(v.kind, Kind::Mono(_)) && r_at.is_some_and(|i| {
            let after = (i..w.len()).find(|&j| w[j] != 'r');
            after.is_some_and(|j| !is_vowel_letter(w[j]))
        });
        let ipa = if reduced {
            // German's weak e is unrounded: the inventory's [ə] is calibrated with rounded, pushed-out
            // lips (its formants are [œ]'s, 503/1456 Hz against 517/1463) and was heard as ö
            if v.r_vocal { "ɐ".to_string() } else { WEAK_E.to_string() }
        } else {
            match v.kind {
                Kind::Diph(d) => d.to_string(),
                Kind::Long(c) | Kind::Mono(c) => {
                    let base = mono_ipa(c, tense);
                    // a long a and its r are one long a (`klar`, `war`)
                    if v.r_vocal && !r_consonant && base != "ɑ" { format!("{base}ɐ") } else { base.to_string() }
                }
            }
        };
        phones.push(Phone { ipa, vowel: Some(k), long, letter: v.a });
        if let (true, Some(i)) = (r_consonant, r_at) {
            phones.push(Phone { ipa: "ʁ".into(), vowel: None, long: false, letter: i });
        }
    }
    Parsed { typed: kept, letters, phones, vowels: nucs, stressed: stress, chosen, secondary: Vec::new(), syllables: None }
}

/// An unstressed e inside a word before one consonant and an ending's vowel (`an-de-ren`).
fn open_inside(w: &[char], v: &Nuc, next: Option<usize>) -> bool {
    let Some(n) = next else { return false };
    n == v.b + 1 && w.get(n) == Some(&'e') && !matches!(w.get(n + 1), Some('i' | 'u'))
}

/// The first vowel after a separable prefix is its root's (`zu-ge-ben`, `an-ge-ben`).
fn root_after(w: &[char], v: &Nuc) -> bool {
    let word: String = w.iter().collect();
    // `an-de-ren` is no prefix
    !word.starts_with("ander") && SEPARABLE.iter().any(|sp| word.starts_with(sp) && sp.chars().count() < w.len() && w[sp.chars().count()..v.a].iter().all(|c| !is_vowel_letter(*c)))
}

/// An unstressed e closed by n l r s m before another consonant, where a compound's first part or
/// an ending ends (`Son-nen-schein`, `Le-bens-zeit`, `Kin-der-welt`); not before a final `lt ld`,
/// a compound's own root (`Un-ter-welt`, `Ta-schen-geld`); a verb's `-elt` reduces (`wan-delt`).
fn closed_inside(w: &[char], v: &Nuc) -> bool {
    let rest: String = w[v.b..].iter().collect();
    let root = rest == "ld" || (rest == "lt" && v.a > 0 && matches!(w[v.a - 1], 'w' | 'z'));
    matches!(w.get(v.b), Some('n' | 'l' | 'r' | 's' | 'm')) && w.get(v.b + 1).is_some_and(|c| !is_vowel_letter(*c)) && !root
}

/// The weak e (schwa): an open e, unstressed, as German's unrounded schwa is nearest to.
const WEAK_E: &str = "ɛ";

/// z's [t]: a short burst of aspiration into the [s] (s).
const Z_T_VOT: f64 = 0.025;
/// z's [s]: this many times what the duration rules give it.
const Z_S_LENGTH: f64 = 1.6;
/// How long z's [s] lasts in a note (s).
const SUNG_Z_S: f64 = 0.12;

/// How long a sung [ç] or [x] lasts (s).
const SUNG_FRICATIVE: f64 = 0.17;

/// A word's last stop is released with aspiration, as German releases it (`Berg` [bɛʁkʰ], `Hand`
/// [hantʰ]); the planner's default holds a final stop unaspirated and it sounded soft.
const FINAL_VOT: f64 = 0.06;

impl Parsed {
    fn segment(&self, p: &Phone) -> Segment {
        let last = self.phones.last().is_some_and(|l| std::ptr::eq(l, p));
        let released = last && matches!(p.ipa.as_str(), "p" | "t" | "k");
        // a word's first g is German's lenis [g̊], voiceless and unaspirated: heard as g, and as
        // audible as a k. The engine's voiced [g] is very quiet
        let lenis = p.ipa == "g" && self.phones.first().is_some_and(|f| std::ptr::eq(f, p));
        // z: its [t] released with a burst, its [s] held (the planner shortens both in a cluster and
        // the z was heard as quiet)
        let at = self.phones.iter().position(|q| std::ptr::eq(q, p)).unwrap_or(0);
        let z_of = |i: usize, j: usize| self.phones.get(i).zip(self.phones.get(j)).is_some_and(|(t, s)| t.ipa == "t" && s.ipa == "s" && t.letter == s.letter);
        let z_t = z_of(at, at + 1);
        let z_s = at > 0 && z_of(at - 1, at);
        Segment {
            ipa: if lenis { "k".to_string() } else { p.ipa.clone() },
            aspirated: if lenis { Some(false) } else { (released || z_t).then_some(true) },
            length: if z_s { Some(Z_S_LENGTH) } else { p.long.then_some(LONG_VOWEL) },
            stress: Some(match p.vowel {
                Some(k) if k == self.stressed => 1,
                Some(k) if self.secondary.contains(&k) => 2,
                _ => 0,
            }),
            vot: if z_t { Some(Z_T_VOT) } else { released.then_some(FINAL_VOT) },
            ..Default::default()
        }
    }
}

/// One word, as typed, to segments with stress, by the spelling rules alone.
pub fn word(typed: &str) -> Vec<Segment> {
    word_with(typed, &GermanLexicon::new())
}

/// One word, as typed, to segments with stress: the lexicon's reading, else the rules'.
pub fn word_with(typed: &str, lex: &GermanLexicon) -> Vec<Segment> {
    let p = parse_with(typed, lex);
    p.phones.iter().map(|ph| p.segment(ph)).collect()
}

// ---------------------------------------------------------------- lexicon

/// Lexicon lines that are wrong in ways no correction below catches: (word, syllables).
#[rustfmt::skip]
const LEXICON_FIXES: &[(&str, &str)] = &[
    ("hamburg", "ˈham.bʊʁk"), ("manchmal", "ˈmanç.maːl"), ("orange", "o.ˈʁaŋ.ʒə"), ("etage", "e.ˈtaː.ʒə"),
    ("jeans", "ˈdʒiːns"), ("zigarette", "tsi.ga.ˈʁɛ.tə"), ("chemie", "çe.ˈmiː"),
];

/// A word read through the lexicon when it has the word, else by the rules.
fn parse_with(typed: &str, lex: &GermanLexicon) -> Parsed {
    let rules = parse(typed);
    if !lex.is_loaded() || rules.letters.is_empty() {
        return rules;
    }
    let spelled: String = typed.chars().filter(|c| is_letter(*c)).collect();
    let lower: String = rules.letters.iter().collect();
    let reading = match LEXICON_FIXES.iter().find(|(w, _)| *w == lower) {
        Some((_, ipa)) => Some(Reading { syllables: ipa.split('.').map(str::to_string).collect(), pieces: None, hyphenation: lex.read(&spelled).map(|r| r.hyphenation).unwrap_or_default() }),
        None => lex.read(&spelled),
    };
    reading.and_then(|r| from_lexicon(&r, &rules)).unwrap_or(rules)
}

/// One syllable of the lexicon's reading.
#[derive(Clone, Debug, Default)]
struct LexSyl {
    /// 0, 1 primary, 2 secondary
    stress: u8,
    onset: Vec<String>,
    /// `a e i o u y ø ɛ ɪ ʊ ɔ œ ʏ ə ɐ aɪ aʊ ɔʏ`
    vowel: String,
    long: bool,
    /// a vocalised r after the vowel: [ɐ̯], or [ʁ] closing the syllable
    r: bool,
    coda: Vec<String>,
    glottal: bool,
}

const LEX_VOWELS: &str = "aeiouyøɛɪʊɔœʏəɐ";

/// The lexicon's IPA for one syllable, or None for what this reader doesn't know (the rules read
/// the word then).
fn lex_syllable(ipa: &str) -> Option<LexSyl> {
    let mut s = LexSyl::default();
    let c: Vec<char> = ipa.chars().collect();
    let mut has_v = false;
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        let next = c.get(i + 1).copied();
        let nonsyllabic = next == Some('\u{32F}');
        let cons = |s: &mut LexSyl, x: String| if has_v { s.coda.push(x) } else { s.onset.push(x) };
        match ch {
            'ˈ' => s.stress = 1,
            'ˌ' => s.stress = if s.stress == 1 { 1 } else { 2 },
            'ː' if has_v => s.long = true,
            '\u{32F}' | '\u{329}' => {}
            'ɐ' if has_v => s.r = true,
            'ɪ' | 'ʏ' if nonsyllabic => cons(&mut s, "j".into()),
            'ʊ' if nonsyllabic => cons(&mut s, "w".into()),
            'n' | 'l' | 'm' if next == Some('\u{329}') && !has_v => {
                s.vowel = "ə".into();
                has_v = true;
                s.coda.push(ch.to_string());
            }
            'ʁ' if has_v && s.coda.is_empty() && !s.r => s.r = true,
            'ʒ' if !has_v && s.onset.last().is_some_and(|x| x == "d") => {
                s.onset.pop();
                s.onset.push("dʒ".into());
            }
            v if LEX_VOWELS.contains(v) => {
                if has_v {
                    return None;
                }
                let pair: String = [v].into_iter().chain(next).collect();
                if matches!(pair.as_str(), "aɪ" | "aʊ" | "ɔʏ") && c.get(i + 2) != Some(&'\u{32F}') {
                    s.vowel = pair;
                    s.long = true;
                    i += 1;
                } else {
                    s.vowel = v.to_string();
                }
                has_v = true;
            }
            'ʔ' => {}
            x if x.is_alphabetic() => cons(&mut s, x.to_string()),
            _ => return None,
        }
        i += 1;
    }
    has_v.then_some(s)
}

/// A hyphenation's syllables, each with the marks before it (`be<ach-ten` → `be`, `<ach`, `-ten`).
fn hyphen_pieces(h: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let (mut marks, mut text) = (String::new(), String::new());
    for c in h.chars() {
        if "-·<>=.".contains(c) {
            if !text.is_empty() {
                out.push((std::mem::take(&mut marks), std::mem::take(&mut text)));
            }
            marks.push(c);
        } else {
            text.push(c);
        }
    }
    if !text.is_empty() {
        out.push((marks, text));
    }
    out
}

/// The tense vowel of a lax one, where its letter writes it: an unstressed lax vowel that ends its
/// syllable (`Mu-sik`, `Mo-ment`, `zu-rück`, `Ba-by`) is the tense one, as German has no lax vowel
/// in an open syllable, but for the i of the suffixes `-ig -ik -lich -isch` (`Kö-ni-gin`,
/// `Me-cha-ni-ker`, `feind-li-chen`, `po-li-ti-sche`). `suffix`: the next syllable starts one.
fn tense_of(lax: &str, letter: char, suffix: bool) -> Option<&'static str> {
    match (lax, letter) {
        ("ɪ", 'i' | 'y') if !suffix => Some("i"),
        ("ʊ", 'u') => Some("u"),
        ("ɔ", 'o') => Some("o"),
        ("ʏ", 'ü' | 'y') => Some("y"),
        ("ɛ", 'e') => Some("e"),
        _ => None,
    }
}

/// Prefixes after which a vowel starts with [ʔ] (`be<ach-ten`, `er<in-nern`, `ver<ein`); not
/// `her- hin- dar- da-` (`he-raus`, `hi-nauf`, `da-rauf`) or loan prefixes (`In-ter<es-se`).
#[rustfmt::skip]
const GLOTTAL_AFTER: &[&str] = &[
    "be", "ge", "er", "ver", "zer", "ent", "emp", "miss", "un", "ur", "ab", "an", "auf", "aus", "bei", "ein",
    "mit", "nach", "vor", "weg", "zu", "um", "über", "unter", "durch", "wider", "wieder", "hinter", "voll",
    "fort", "los", "empor", "zurück", "zusammen", "ob",
];

/// Native endings that take no stress: where the lexicon stresses a last syllable spelled with one
/// (`pre-digt`, `nie-mals`), the rules' stress holds. `true`: only with a short vowel (`Me-di-zin`).
#[rustfmt::skip]
const UNSTRESSED_ENDINGS: &[(&str, bool)] = &[
    ("igt", true), ("igs", true), ("ig", true), ("lich", true), ("isch", true), ("ich", true), ("ung", true),
    ("nis", true), ("in", true), ("ling", true), ("chen", false), ("lein", false), ("sam", false),
    ("haft", false), ("heit", false), ("keit", false), ("schaft", false), ("mals", false),
];

/// The lexicon's vowel for a vowel the rules said (`ɪ̈` → `ɪ`; long `i` → `i` long).
fn lexicon_vowel(rule_ipa: &str) -> &str {
    match rule_ipa {
        "ɑ" => "a",
        "ɪ̈" => "ɪ",
        "u̝" => "u",
        "ʊ̠" => "ʊ",
        v => v,
    }
}

/// The lexicon's reading in this front end's sounds, with what it gets wrong corrected (`rules`:
/// the same word, read by rule; each correction measured in docs/german.md, "The lexicon"):
/// - **stress**: the rules' syllable, where both count the same syllables and the rules chose it (a
///   listed word; in a word that isn't a compound also a stressed ending or a prefix), where the
///   lexicon stresses a native ending (`-igt`, `-mals`), or a lax vowel that ends its syllable
///   (`Gi-tar-re` [ˈgɪ], which German doesn't have: then the next heavy syllable, if the rules
///   agree with the lexicon). A high vowel that takes the stress this way is the rules' long one
///   (`Physik` [ˈzɪk] → [ziːk]);
/// - **vowels**: long ä is [ɛː] where the letter is ä (the build read MFA's [eː]); an unstressed lax
///   vowel that ends its syllable is the tense one ([`tense_of`]); before the stress a long vowel
///   in an open syllable is short (`Psy-cho-lo-gie`); an r MFA dropped (`ver` [vɛ]) is vocalised;
/// - **consonants**: b d g z v at the end of a part (`Er<leb>nis`) are voiceless; [ŋ] for an n before
///   a prefix's or a compound's joint is [n] (`un<gern`, `Eich=hörn-chen`); [ʃ] spelled g or j is
///   [ʒ] (`Ga-ra-ge`); [ʔ] before a vowel after a native prefix or a compound's joint; an r before a
///   vowel opens its syllable (`In-te-res-se`); an unstressed i before a vowel after the stress is
///   [j] (`Fa-mi-lie`).
fn from_lexicon(r: &Reading, rules: &Parsed) -> Option<Parsed> {
    let mut syls: Vec<LexSyl> = r.syllables.iter().map(|x| lex_syllable(x)).collect::<Option<_>>()?;
    let n = syls.len();
    if n == 0 {
        return None;
    }
    let pieces = hyphen_pieces(&r.hyphenation);
    let spelled: String = pieces.iter().flat_map(|(_, t)| t.chars()).map(|c| fold(de_lower(c))).collect();
    let aligned = pieces.len() == n && spelled.chars().eq(rules.letters.iter().copied());
    let lower = |t: &str| -> Vec<char> { t.chars().map(|c| fold(de_lower(c))).collect() };
    let piece = |k: usize| -> Option<(&str, Vec<char>)> { (aligned && k < n).then(|| (pieces[k].0.as_str(), lower(&pieces[k].1))) };
    let joint = |k: usize| piece(k).is_some_and(|(m, _)| m.contains(['<', '>', '=']));
    // each syllable's vowel letters: from the hyphenation, else from the rules when they count the
    // same vowels
    let vowel_letters = |k: usize| -> Option<Vec<char>> {
        match piece(k) {
            Some((_, t)) => Some(t.into_iter().filter(|c| is_vowel_letter(*c)).collect()),
            None => (rules.vowels.len() == n).then(|| rules.letters[rules.vowels[k].a..rules.vowels[k].b].to_vec()),
        }
    };
    // ends with a vowel letter: the syllable is open in the spelling too (not `Mut-ter`)
    let open = |k: usize| piece(k).is_some_and(|(_, t)| t.last().is_some_and(|c| is_vowel_letter(*c)));
    // a stressed lax vowel in such a syllable, which German doesn't have, unless `ch sch ck x` close
    // it (`bre-chen`, `de-cken`)
    let lax_open = |x: &LexSyl, k: usize| {
        !x.long && x.coda.is_empty() && !x.r && matches!(x.vowel.as_str(), "ɪ" | "ʊ" | "ʏ" | "ɔ" | "ɛ" | "a") && open(k)
            && !piece(k + 1).is_some_and(|(_, t)| t.starts_with(&['c', 'h']) || t.starts_with(&['s', 'c', 'h']) || t.starts_with(&['c', 'k']) || t.first() == Some(&'x'))
    };
    // where the part that ends before syllable `b` starts (a joint, or the word's start), and whether
    // that part is a native prefix (`GLOTTAL_AFTER`) ending in `<`
    let part_start = |b: usize| (0..b).rev().find(|&j| j == 0 || joint(j)).unwrap_or(0);
    let native_prefix_at = |b: usize| {
        b > 0 && piece(b).is_some_and(|(m, _)| m.contains('<')) && {
            let p: String = (part_start(b)..b).flat_map(|j| lower(&pieces[j].1)).collect();
            GLOTTAL_AFTER.contains(&p.as_str())
        }
    };
    // a long vowel, a diphthong, an r, or a doubled consonant after it (`Gi-tar-re`, `Bal-lett`,
    // `Toi-let-te`; not `Ste-phan`)
    let heavy = |x: &LexSyl, k: usize| {
        let doubled = piece(k).is_some_and(|(_, t)| {
            let next = piece(k + 1).and_then(|(_, n)| n.first().copied());
            t.windows(2).last().is_some_and(|w| w[0] == w[1] && !is_vowel_letter(w[0])) || (t.last().is_some_and(|c| !is_vowel_letter(*c)) && t.last().copied() == next)
        });
        x.long || x.r || doubled
    };
    let schwa = |x: &LexSyl| matches!(x.vowel.as_str(), "ə" | "ɐ");

    // ---- stress
    let mut primary = syls.iter().position(|x| x.stress == 1).unwrap_or(0);
    syls[primary].stress = 1;
    let compound = r.hyphenation.contains('=');
    let word: String = rules.letters.iter().collect();
    let native_ending = primary + 1 == n
        && n > 1
        && UNSTRESSED_ENDINGS.iter().any(|(e, short)| word.ends_with(e) && !(*short && syls[primary].long));
    let same_count = rules.vowels.len() == n;
    // the rules' prefix, where the wortliste writes one there too (not `bes-se-ren`, `ge·o<me-trisch`)
    let prefix_confirmed = |p: usize| !aligned || (1..n).any(|j| piece(j).is_some_and(|(m, _)| m.contains('<')) && pieces[..j].iter().map(|(_, t)| t.chars().count()).sum::<usize>() == p);
    let rules_win = match rules.chosen {
        Chosen::Listed => true,
        Chosen::Prefix(p) => !compound && prefix_confirmed(p),
        Chosen::Ending => !compound && (lax_open(&syls[primary], primary) || native_ending),
        // or the i of `-ig-`, which is never stressed (`Kö-ni-gin`, `Nach-ti-gall`)
        Chosen::Default => !compound && (native_ending || (syls[primary].vowel == "ɪ" && lax_open(&syls[primary], primary) && piece(primary + 1).is_some_and(|(_, t)| t.first() == Some(&'g')))),
    };
    let to = if same_count && rules.stressed != primary && rules_win {
        Some((rules.stressed, true))
    } else if !compound && primary == 0 && lax_open(&syls[0], 0) {
        (1..n).find(|&k| !schwa(&syls[k]) && heavy(&syls[k], k)).map(|k| (k, false))
    } else {
        None
    };
    if let Some((k, by_rule)) = to {
        syls[primary].stress = 0;
        primary = k;
        syls[k].stress = 1;
        // MFA's high vowels are lax where they went unstressed; the rules' vowel takes the stress
        if by_rule
            && matches!(syls[k].vowel.as_str(), "ɪ" | "ʊ" | "ʏ")
            && let Some(v) = rules.phones.iter().find(|p| p.vowel == Some(k))
            && matches!(v.ipa.as_str(), "i" | "u̝" | "y")
        {
            syls[k].vowel = lexicon_vowel(&v.ipa).to_string();
            syls[k].long = v.long;
        }
    }

    // a stressed vowel that ends its syllable in the spelling is long, as German has it (`Ro-ma-nik`
    // [ˈma] → [ˈmaː]); not a first syllable (`Ka-me-ra`)
    if primary > 0 && lax_open(&syls[primary], primary)
        && let Some(l) = piece(primary).and_then(|(_, t)| t.last().copied())
    {
        let x = &mut syls[primary];
        let tense = match (x.vowel.as_str(), l) {
            ("ɛ", 'ä') => Some("ɛ"),
            ("a", _) => Some("a"),
            (v, l) => tense_of(v, l, false),
        };
        if let Some(t) = tense {
            x.vowel = t.into();
            x.long = true;
        }
    }

    // ---- sounds
    for k in 0..n {
        let letters = vowel_letters(k);
        let t = piece(k).map(|(_, t)| t);
        let next = piece(k + 1).map(|(_, t)| t);
        let last = k + 1 == n;
        // the i of a suffix: before g (`-ig-`), or before k ch sch and a schwa (`-ik-er`, `-isch-e`),
        // unless that syllable is the stressed one (`Fi-gur`)
        let suffix_next = k + 1 != primary
            && next.as_ref().is_some_and(|nx| {
                nx.first() == Some(&'g')
                    || ((nx.first() == Some(&'k') || nx.starts_with(&['c', 'h']) || nx.starts_with(&['s', 'c', 'h'])) && syls.get(k + 1).is_some_and(|y| matches!(y.vowel.as_str(), "ə" | "ɐ")))
            });
        let x = &mut syls[k];
        if x.vowel == "e" && x.long && letters.as_ref().is_some_and(|l| l.contains(&'ä') && !l.windows(2).any(|p| p == ['ä', 'u'])) {
            x.vowel = "ɛ".into();
        }
        if let Some(t) = &t {
            let next_r = next.as_ref().is_some_and(|n| n.first() == Some(&'r'));
            if t.last() == Some(&'r') && !next_r && !x.r && x.coda.is_empty() && x.vowel != "ɐ" && !x.vowel.ends_with(['ɪ', 'ʊ', 'ʏ']) {
                x.r = true;
            }
            // MFA has no [ʒ] or [dʒ]: its [ʃ] and [tʃ] for a g or j (`Garage`, `Jet`, `managen`)
            if !t.contains(&'s') && (t.contains(&'g') || t.contains(&'j')) {
                for part in [&mut x.onset, &mut x.coda] {
                    if let Some(i) = part.iter().position(|c| c == "ʃ") {
                        if i > 0 && part[i - 1] == "t" {
                            part.remove(i);
                            part[i - 1] = "dʒ".into();
                        } else {
                            part[i] = "ʒ".into();
                        }
                    }
                }
            }
        }
        // final devoicing at the end of a part, which MFA's alignments sometimes miss
        if last || joint(k + 1) {
            for c in &mut x.coda {
                if let Some(v) = match c.as_str() { "b" => Some("p"), "d" => Some("t"), "g" => Some("k"), "z" => Some("s"), "v" => Some("f"), _ => None } {
                    *c = v.into();
                }
            }
        }
        if let (Some(t), Some(c)) = (&t, x.coda.last_mut())
            && c == "ŋ"
            && t.ends_with(&['n'])
            && joint(k + 1)
        {
            *c = "n".into();
        }
        if x.stress == 0 && !x.long && x.coda.is_empty() && !x.r && open(k)
            && let Some(v) = t.as_ref().and_then(|t| t.last().copied()).and_then(|l| tense_of(&x.vowel, l, suffix_next))
        {
            x.vowel = v.into();
        }
        if k < primary && x.stress == 0 && x.long && x.coda.is_empty() && !x.r && x.vowel.chars().count() == 1 && !(k + 1..=primary).any(|b| native_prefix_at(b) && part_start(b) <= k) {
            x.long = false;
        }
        let after_prefix = piece(k).is_some_and(|(m, _)| m.contains('=')) || native_prefix_at(k);
        let x = &mut syls[k];
        x.glottal = x.onset.is_empty() && (k == 0 || (after_prefix && t.as_ref().and_then(|t| t.first()).is_some_and(|c| is_vowel_letter(*c))));
    }
    // a [ʒ] after a syllable's [t] is [dʒ] (`ma-na-gen` [mɛ.ˈnɛt.ʃən])
    for k in 1..n {
        if syls[k].onset.first().is_some_and(|c| c == "ʒ") && syls[k - 1].coda.last().is_some_and(|c| c == "t") {
            syls[k - 1].coda.pop();
            syls[k].onset[0] = "dʒ".into();
        }
    }
    // an r before a vowel in the same part opens the next syllable (`In-te-res-se`)
    for k in 0..n.saturating_sub(1) {
        if syls[k].r && syls[k].coda.is_empty() && syls[k + 1].onset.is_empty() && !syls[k + 1].glottal {
            syls[k].r = false;
            syls[k + 1].onset.push("ʁ".into());
        }
    }
    // the spelling of each syllable
    let mut texts: Option<Vec<String>> = aligned.then(|| {
        let mut at = 0;
        pieces.iter().map(|(_, t)| {
            let len = t.chars().count();
            let out: String = rules.typed[at..at + len].iter().collect();
            at += len;
            out
        }).collect()
    });
    // an unstressed i before a vowel, after the stress, is a glide (`Fa-mi-li-e` → `Fa-mi-lie`)
    let mut k = primary + 1;
    while k + 1 < syls.len() {
        let (x, y) = (&syls[k], &syls[k + 1]);
        if x.stress == 0 && matches!(x.vowel.as_str(), "ɪ" | "i") && !x.long && x.coda.is_empty() && !x.r && y.onset.is_empty() && !y.glottal {
            let mut onset = syls.remove(k).onset;
            onset.push("j".into());
            syls[k].onset = onset;
            if let Some(t) = texts.as_mut() {
                let a = t.remove(k);
                t[k].insert_str(0, &a);
            }
        } else {
            k += 1;
        }
    }

    let mut phones: Vec<Phone> = Vec::new();
    let mut starts: Vec<usize> = Vec::with_capacity(syls.len());
    let push = |phones: &mut Vec<Phone>, ipa: &str| {
        let letter = phones.len();
        phones.push(Phone { ipa: ipa.to_string(), vowel: None, long: false, letter });
    };
    for (k, x) in syls.iter().enumerate() {
        starts.push(phones.len());
        if x.glottal {
            push(&mut phones, "ʔ");
        }
        for c in &x.onset {
            push(&mut phones, c);
        }
        let next_consonant = !x.coda.is_empty() || syls.get(k + 1).is_some_and(|y| !y.onset.is_empty());
        let reduced = x.vowel == "ə" || (x.vowel == "ɛ" && !x.long && x.stress == 0 && x.r);
        let mut r_consonant = false;
        let (ipa, long) = if reduced {
            (if x.r { "ɐ".to_string() } else { WEAK_E.to_string() }, false)
        } else {
            match x.vowel.as_str() {
                "ɐ" => ("ɐ".to_string(), false),
                "aɪ" => ("ɑɪ".to_string(), true),
                "aʊ" => ("ɑ̠ʊ̠".to_string(), true),
                "ɔʏ" => ("ɔɪ".to_string(), true),
                v => {
                    let base = match v {
                        "a" => "ɑ",
                        "ɪ" => "ɪ̈",
                        "u" => "u̝",
                        "ʊ" => "ʊ̠",
                        // short ü, as the rules sing it (see `mono_ipa`)
                        "ʏ" => "ø",
                        v => v,
                    };
                    r_consonant = x.r && !x.long && next_consonant;
                    (if x.r && !r_consonant && base != "ɑ" { format!("{base}ɐ") } else { base.to_string() }, x.long)
                }
            }
        };
        let letter = phones.len();
        phones.push(Phone { ipa, vowel: Some(k), long, letter });
        if r_consonant {
            push(&mut phones, "ʁ");
        }
        for c in &x.coda {
            push(&mut phones, c);
        }
    }
    join_affricates(&mut phones, &mut starts, &rules.letters);
    let secondary = syls.iter().enumerate().filter(|(_, x)| x.stress == 2).map(|(k, _)| k).collect();
    let primary = syls.iter().position(|x| x.stress == 1).unwrap_or(0);
    Some(Parsed {
        typed: rules.typed.clone(),
        letters: rules.letters.clone(),
        phones,
        vowels: Vec::new(),
        stressed: primary,
        chosen: Chosen::Default,
        secondary,
        syllables: Some(starts.into_iter().enumerate().map(|(k, a)| (a, texts.as_ref().map(|t| t[k].clone()).unwrap_or_default())).collect()),
    })
}

/// As the rules write them: `pf` one sound, a z's [t s] one letter (its [s] held, see
/// [`Parsed::segment`]), `-tion`'s [ts] one sound.
fn join_affricates(phones: &mut Vec<Phone>, starts: &mut [usize], letters: &[char]) {
    let count = |pat: &[char]| letters.windows(pat.len()).filter(|w| *w == pat).count();
    let (pf, z, tion) = (count(&['p', 'f']), letters.iter().filter(|c| **c == 'z').count(), count(&['t', 'i', 'o']));
    let pairs = |phones: &[Phone], a: &str, b: &str| phones.windows(2).filter(|w| w[0].ipa == a && w[1].ipa == b).count();
    let ts = pairs(phones, "t", "s");
    let mut i = 0;
    let (mut pf_left, mut tion_left) = (pf, tion);
    while i + 1 < phones.len() {
        let (a, b) = (phones[i].ipa.as_str(), phones[i + 1].ipa.as_str());
        let merge = match (a, b) {
            ("p", "f") if pf_left > 0 => {
                pf_left -= 1;
                Some("pf")
            }
            ("t", "s") if tion_left > 0 && phones.get(i + 2).is_some_and(|p| p.ipa == "j") => {
                tion_left -= 1;
                Some("ts")
            }
            _ => None,
        };
        if let Some(m) = merge {
            phones[i].ipa = m.to_string();
            phones.remove(i + 1);
            for s in starts.iter_mut() {
                if *s > i {
                    *s -= 1;
                }
            }
        } else if a == "t" && b == "s" && z > 0 && ts <= z {
            phones[i + 1].letter = phones[i].letter;
        }
        i += 1;
    }
}

/// Consonant clusters that can start a German syllable (IPA, joined).
#[rustfmt::skip]
const ONSETS: &[&str] = &[
    "pl", "pʁ", "bl", "bʁ", "tʁ", "dʁ", "kl", "kʁ", "kn", "gl", "gʁ", "gn", "fl", "fʁ", "vʁ", "ʃl",
    "ʃʁ", "ʃv", "ʃm", "ʃn", "ʃp", "ʃt", "ʃpʁ", "ʃtʁ", "ʃpl", "kv", "tsv", "pfl", "pfʁ", "ps",
];

fn is_onset(seq: &[Phone]) -> bool {
    match seq {
        [] => true,
        [one] => !matches!(one.ipa.as_str(), "ŋ"),
        _ => ONSETS.contains(&seq.iter().map(|p| p.ipa.as_str()).collect::<String>().as_str()),
    }
}

/// One word's sung syllables: of the consonants between two vowels, the longest German onset
/// opens the next syllable (`Fens-ter`, `A-bend`, `Ge-schwis-ter`); a doubled consonant is one
/// sound, sung at the next syllable's start (`Son-ne`).
fn sung_syllables(typed: &str, lex: &GermanLexicon) -> Vec<Syllable> {
    let p = parse_with(typed, lex);
    let vowel_at: Vec<usize> = p.phones.iter().enumerate().filter(|(_, ph)| ph.vowel.is_some()).map(|(i, _)| i).collect();
    if vowel_at.is_empty() {
        return Vec::new();
    }
    if let Some(syls) = &p.syllables {
        // the lexicon's syllables; its spelling of them, else the rules' division when it counts as
        // many, else the whole word on the first note
        let mut texts: Vec<String> = syls.iter().map(|(_, t)| t.clone()).collect();
        if texts.iter().all(String::is_empty) {
            let ruled: Vec<String> = sung_syllables(typed, &GermanLexicon::new()).into_iter().map(|s| s.text).collect();
            texts = if ruled.len() == syls.len() { ruled } else { (0..syls.len()).map(|k| if k == 0 { p.typed.iter().collect() } else { String::new() }).collect() };
        }
        let firsts: Vec<usize> = syls.iter().map(|(a, _)| *a).collect();
        return sung_from(&p, &firsts, texts);
    }
    // the first phone of each syllable
    let mut first: Vec<usize> = vec![0];
    for pair in vowel_at.windows(2) {
        let between = &p.phones[pair[0] + 1..pair[1]];
        let k = (0..=between.len()).rev().find(|&len| is_onset(&between[between.len() - len..])).unwrap_or(0);
        first.push(pair[1] - k);
    }
    // where each syllable's text starts: its first phone's letter, or the silent h before a vowel
    // that starts it (`Ru-he`)
    let mut text_at: Vec<usize> = vec![0];
    for (s, &f) in first.iter().enumerate().skip(1) {
        let mut l = p.phones[f].letter;
        if p.phones[f].vowel.is_some() && l > 0 && p.letters[l - 1] == 'h' && p.vowels.get(s - 1).is_some_and(|v| v.b < l) {
            l -= 1;
        }
        text_at.push(l.max(text_at[s - 1] + 1).min(p.typed.len()));
    }
    let texts = (0..first.len()).map(|s| {
        let (ta, tb) = (text_at[s], text_at.get(s + 1).copied().unwrap_or(p.typed.len()));
        p.typed[ta..tb.max(ta)].iter().collect()
    }).collect();
    sung_from(&p, &first, texts)
}

/// A word's syllables from the first phone of each and its text.
fn sung_from(p: &Parsed, first: &[usize], texts: Vec<String>) -> Vec<Syllable> {
    let mut out = Vec::with_capacity(first.len());
    for (s, text) in texts.into_iter().enumerate().take(first.len()) {
        let (a, b) = (first[s], first.get(s + 1).copied().unwrap_or(p.phones.len()));
        let mut syl = Syllable { text, ..Default::default() };
        let mut voiced = false;
        for ph in &p.phones[a..b] {
            // a note sets its own lengths
            let full = p.segment(ph);
            let z_s = ph.ipa == "s" && full.length == Some(Z_S_LENGTH);
            let mut seg = Segment { length: None, ..full };
            // the engine's [ç x] are quiet (docs/language-front-ends.md, Japanese): held longer in
            // a note than the spoken length × 0.8, so `trau-rig`, `euch` and `ach` carry
            if matches!(ph.ipa.as_str(), "ç" | "x") {
                seg.dur = Some(SUNG_FRICATIVE);
            }
            if z_s {
                seg.dur = Some(SUNG_Z_S);
            }
            if ph.vowel.is_some() {
                syl.nucleus = seg;
                voiced = true;
            } else if voiced {
                syl.coda.push(seg);
            } else {
                syl.onset.push(seg);
            }
        }
        out.push(syl);
    }
    out
}

/// The German front end for the lyrics router ([`super::syllables::read_lyrics`]). German is
/// written in Latin letters, so the router can't tell it from English by script: the player
/// chooses it ([`Lang`]). Typed hyphens split a word your way, and an apostrophe stays in the word
/// (`geht's`).
pub struct German<'a>(pub &'a GermanLexicon);

impl FrontEnd for German<'_> {
    fn starts(&self, c: char) -> bool {
        is_letter(c)
    }
    fn continues(&self, c: char) -> bool {
        is_letter(c) || c == '-' || c == '\''
    }
    fn word(&self, tok: &str) -> Vec<Syllable> {
        let mut out = Vec::new();
        for part in tok.split('-').filter(|p| p.chars().any(is_letter)) {
            out.append(&mut sung_syllables(part, self.0));
        }
        out
    }
}

/// Lyrics → sung syllables with Latin script read as German ([`Lang::De`]); other scripts are
/// routed as usual, and no dictionary is needed.
pub fn lyrics_to_syllables(text: &str) -> Vec<Syllable> {
    lyrics_in(text, &|_: &str, _: bool| Vec::<Segment>::new(), &MandarinLexicon::new(), Lang::De)
}

/// German text → phrases of segments. Phrase punctuation breaks phrases; a question rises.
/// Numbers are read out ("21" → "einundzwanzig", "3,5" → "drei Komma fünf").
pub fn to_phrases(text: &str) -> Vec<Phrase> {
    to_phrases_with(text, &GermanLexicon::new())
}

/// [`to_phrases`], reading words through the lexicon first.
pub fn to_phrases_with(text: &str, lex: &GermanLexicon) -> Vec<Phrase> {
    let normalized = expand_numbers(&normalize_nfc(&text.replace('’', "'")));
    let mut phrases = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut flush = |delim: &str, words: &mut Vec<String>| {
        let mut segs: Vec<Segment> = Vec::new();
        let mut said: Vec<String> = Vec::new();
        for w in words.drain(..) {
            let mut ws = word_with(&w, lex);
            let Some(last) = ws.last_mut() else { continue };
            last.word_end = Some(true);
            segs.append(&mut ws);
            said.push(w.chars().filter(|c| is_letter(*c)).map(de_lower).collect());
        }
        if segs.is_empty() {
            return;
        }
        let pause = if delim.contains(['.', '!', '?']) {
            0.35
        } else if !delim.is_empty() {
            0.18
        } else {
            0.3
        };
        let intonation = if delim.contains('?') { Intonation::Question } else { Intonation::Statement };
        phrases.push(Phrase { segments: segs, intonation, pause, words: said });
    };
    for part in split_keeping(&normalized, is_phrase_punct) {
        if !part.is_empty() && part.chars().all(is_phrase_punct) {
            flush(&part, &mut words);
        } else {
            words.extend(part.split(|c: char| !is_letter(c)).filter(|w| !w.is_empty()).map(str::to_string));
        }
    }
    flush("", &mut words);
    phrases
}

// ---------------------------------------------------------------- numbers

const ONES: [&str; 10] = ["null", "eins", "zwei", "drei", "vier", "fünf", "sechs", "sieben", "acht", "neun"];
const TEENS: [&str; 10] = ["zehn", "elf", "zwölf", "dreizehn", "vierzehn", "fünfzehn", "sechzehn", "siebzehn", "achtzehn", "neunzehn"];
const TENS: [&str; 10] = ["", "", "zwanzig", "dreißig", "vierzig", "fünfzig", "sechzig", "siebzig", "achtzig", "neunzig"];

/// 1..=999 as words, each part its own word so each takes its own stress ("drei hundert ein und
/// zwanzig"). `last`: the number ends here, so a final 1 is "eins".
fn below_thousand(n: u64, last: bool, out: &mut Vec<&'static str>) {
    let (h, r) = ((n / 100) as usize, (n % 100) as usize);
    if h > 0 {
        out.push(if h == 1 { "ein" } else { ONES[h] });
        out.push("hundert");
    }
    match r {
        0 => {}
        1 => out.push(if last { "eins" } else { "ein" }),
        2..=9 => out.push(ONES[r]),
        10..=19 => out.push(TEENS[r - 10]),
        _ => {
            let (t, o) = (r / 10, r % 10);
            if o > 0 {
                out.push(if o == 1 { "ein" } else { ONES[o] });
                out.push("und");
            }
            out.push(TENS[t]);
        }
    }
}

/// Digits → German number words (digit by digit past the billions).
fn number_words(digits: &str) -> String {
    let d = digits.trim_start_matches('0');
    if d.is_empty() {
        return ONES[0].into();
    }
    let Some(mut n) = d.parse::<u64>().ok().filter(|n| *n < 1_000_000_000_000) else {
        return digits.bytes().map(|b| ONES[(b - b'0') as usize]).collect::<Vec<_>>().join(" ");
    };
    let mut out: Vec<&'static str> = Vec::new();
    for (scale, one, many) in [(1_000_000_000u64, "Milliarde", "Milliarden"), (1_000_000, "Million", "Millionen")] {
        let q = n / scale;
        if q == 1 {
            out.extend(["eine", one]);
        } else if q > 1 {
            below_thousand(q, true, &mut out);
            out.push(many);
        }
        n %= scale;
    }
    let q = n / 1000;
    if q > 0 {
        below_thousand(q, false, &mut out);
        out.push("tausend");
    }
    below_thousand(n % 1000, true, &mut out);
    out.join(" ")
}

/// Numbers in text → words. A dot before three digits groups thousands ("1.000"), a comma between
/// digits is the decimal comma, read digit by digit ("3,05" → "drei Komma null fünf").
fn expand_numbers(t: &str) -> String {
    let c: Vec<char> = t.chars().collect();
    let digit = |i: usize| c.get(i).is_some_and(char::is_ascii_digit);
    let mut out = String::with_capacity(t.len());
    let mut i = 0;
    while i < c.len() {
        if !digit(i) {
            out.push(c[i]);
            i += 1;
            continue;
        }
        let mut int = String::new();
        loop {
            while digit(i) {
                int.push(c[i]);
                i += 1;
            }
            if c.get(i) == Some(&'.') && digit(i + 1) && digit(i + 2) && digit(i + 3) && !digit(i + 4) {
                i += 1;
                continue;
            }
            break;
        }
        out.push(' ');
        out.push_str(&number_words(&int));
        if c.get(i) == Some(&',') && digit(i + 1) {
            i += 1;
            out.push_str(" Komma");
            while digit(i) {
                out.push(' ');
                out.push_str(ONES[(c[i] as u8 - b'0') as usize]);
                i += 1;
            }
        }
        out.push(' ');
    }
    out
}
