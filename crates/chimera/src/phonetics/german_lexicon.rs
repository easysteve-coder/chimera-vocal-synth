//! The German pronunciation lexicon (`public/data/german.txt.gz`, built by
//! `tools/build-german-dict.ts`, then reduced by `tools/prune-german-dict.ts`): sounds from the
//! Montreal Forced Aligner's german_mfa dictionary (CC BY 4.0), syllables and morphology from the
//! Trennmuster wortliste (MIT), stress from that morphology and Féry (1998). The page fetches it
//! when German is chosen; until then, and for the words it doesn't list, the splitter below and
//! then the spelling rules in `german.rs` read German.
//!
//! Lines, tab-separated, each kind sorted by its key:
//! - `wort  ˈsyl.syl  Hyph-en<a=tion`: a word; the hyphenation is empty when the wortliste lacks it.
//! - `kompositum  (empty)  Kom-po=si-tum`: a compound composed from its constituents.
//! - `@kon-sti  ˈsyl  Kon-sti`: a constituent's sounds in compounds (where they differ from its
//!   word's, or where its word isn't listed).
//! - `<modifier  count  Hyph` and `>head  count  Hyph`: the splitter's constituents, counted over
//!   every compound the build knew, before the lexicon was reduced to what the splitter and the
//!   rules don't already read as well.
//! - `#longest_compound  n`: the longest of those compounds, in letters.
//!
//! A word is looked up by its letters, lowercase, `ß` as `ss` (as MFA writes its words); else split
//! into the constituents of the wortliste's compounds (modifiers, linking elements included, then
//! one head; the fewest parts, then the most frequent). A compound takes its first constituent's
//! stress as primary, the others' as secondary.
//!
//! The text is kept as it came, one block (the page sends it in pieces), with an index of line
//! offsets per kind searched by bisection: a map of strings per line took 67 MB in the page.
//!
//! The lexicon, its build and this loader are Thomas Graave's (ThomasFG), from upstream PR #240;
//! `german.rs` reads its lines into this fork's sounds and corrects what it measurably gets wrong
//! (docs/german.md, "The lexicon").

use crate::math;

/// A word as the lexicon reads it.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    /// syllables in IPA, `ˈ`/`ˌ` before a stressed one's onset
    pub syllables: Vec<String>,
    /// the spelling cut into those syllables (the wortliste's), when it has as many pieces
    pub pieces: Option<Vec<String>>,
    /// the wortliste's hyphenation with its marks (`be<ach-ten`, `Haus=tür`); empty when it lacks
    /// the word
    pub hyphenation: String,
}

/// The lexicon; empty until [`GermanLexicon::load`].
#[derive(Default)]
pub struct GermanLexicon {
    text: String,
    /// line offsets in `text`, each kind sorted by key: words and compounds, "@" constituents'
    /// sounds, the splitter's modifiers and heads
    entries: Vec<u32>,
    parts: Vec<u32>,
    modifiers: Vec<u32>,
    heads: Vec<u32>,
    /// the longest constituent and the longest compound, in letters: the splitter looks no further
    /// (a pasted run of 100,000 letters took minutes)
    longest_part: usize,
    longest_compound: usize,
}

/// The shortest constituent the splitter takes, in letters (`tools/lib/de-compound.ts`).
const MIN_PART: usize = 3;

const MARKS: &[char] = &['-', '·', '<', '>', '=', '.'];

/// The lookup key: letters only, lowercase, `ß` as `ss`.
pub fn key(word: &str) -> String {
    word.chars().filter(|c| !MARKS.contains(c)).flat_map(char::to_lowercase).collect::<String>().replace('ß', "ss")
}

/// A hyphenation's constituents ("Aal=fang==er<geb>nis" → Aal, fang, er<geb>nis).
fn constituents(h: &str) -> impl Iterator<Item = &str> {
    h.split('=').map(|p| p.trim_start_matches('>')).filter(|p| !p.is_empty())
}

/// A hyphenation's syllables, its marks dropped.
fn pieces(h: &str) -> Vec<String> {
    h.split(MARKS).filter(|p| !p.is_empty()).map(str::to_string).collect()
}

/// The line starting at `at` (without its newline).
fn line_at(text: &str, at: u32) -> &str {
    let rest = &text[at as usize..];
    &rest[..rest.find('\n').unwrap_or(rest.len())]
}

/// A line's three fields; a kind's mark ("@" "<" ">") is not part of the key.
fn fields(line: &str) -> (&str, &str, &str) {
    let line = line.strip_prefix(['@', '<', '>']).unwrap_or(line);
    let mut f = line.splitn(3, '\t');
    (f.next().unwrap_or(""), f.next().unwrap_or(""), f.next().unwrap_or(""))
}

fn key_at(text: &str, at: u32) -> &str {
    fields(line_at(text, at)).0
}

impl GermanLexicon {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_loaded(&self) -> bool {
        !self.entries.is_empty()
    }

    /// Room for `bytes` more of the lexicon's text, before it comes in pieces: grown piece by
    /// piece, the text was copied as it doubled, and the page's memory keeps its high-water mark.
    pub fn reserve(&mut self, bytes: usize) {
        self.text.reserve_exact(bytes + 1); // and the newline `load` may add
    }

    /// Add lines of the lexicon: all of it at once, or in pieces that end at a line's end.
    pub fn load(&mut self, text: &str) {
        let mut at = self.text.len();
        self.text.push_str(text);
        if !self.text.ends_with('\n') {
            self.text.push('\n');
        }
        let text = &self.text;
        while at < text.len() {
            let line = line_at(text, at as u32);
            let off = at as u32;
            at += line.len() + 1;
            match line.chars().next() {
                None => {}
                Some('@') => self.parts.push(off),
                Some(c @ ('<' | '>')) => {
                    self.longest_part = self.longest_part.max(fields(line).0.chars().count());
                    if c == '<' { &mut self.modifiers } else { &mut self.heads }.push(off);
                }
                Some('#') => {
                    if let Some(n) = line.strip_prefix("#longest_compound\t") {
                        self.longest_compound = n.trim().parse().unwrap_or(0);
                    }
                }
                Some(_) => self.entries.push(off),
            }
        }
        // the build writes each kind sorted; sort only what isn't
        for index in [&mut self.entries, &mut self.parts, &mut self.modifiers, &mut self.heads] {
            if !index.is_sorted_by_key(|&o| key_at(text, o)) {
                index.sort_by(|&a, &b| key_at(text, a).cmp(key_at(text, b)));
            }
        }
    }

    /// The line of `k` in one kind's index.
    fn find<'a>(&'a self, index: &[u32], k: &str) -> Option<(&'a str, &'a str)> {
        let i = index.binary_search_by(|&o| key_at(&self.text, o).cmp(k)).ok()?;
        let (_, b, c) = fields(line_at(&self.text, index[i]));
        Some((b, c))
    }

    /// A word (as typed: capitals, `ß`) → its reading, or None when the lexicon can't read it.
    pub fn read(&self, word: &str) -> Option<Reading> {
        let k = key(word);
        if k.is_empty() {
            return None;
        }
        match self.find(&self.entries, &k) {
            Some((syl, h)) if !syl.is_empty() => Some(reading(syl.split('.').map(str::to_string).collect(), h)),
            Some((_, h)) => Some(reading(self.compose(h)?, h)),
            None => self.read_split(&k),
        }
    }

    /// What [`read`](Self::read) gives a word once its own line is gone: the splitter's reading, or
    /// None (the rules'). The build drops the lines this reads as well (`tools/prune-german-dict.ts`).
    pub fn read_without_entry(&self, word: &str) -> Option<Reading> {
        let k = key(word);
        if k.is_empty() { None } else { self.read_split(&k) }
    }

    fn read_split(&self, k: &str) -> Option<Reading> {
        let h = self.split(k)?.join("=");
        Some(reading(self.compose(&h)?, &h))
    }

    /// A compound's syllables from its constituents: each one's "@" line, else its word.
    fn compose(&self, h: &str) -> Option<Vec<String>> {
        let mut out = Vec::new();
        for (i, part) in constituents(h).enumerate() {
            let k = key(part);
            let syl = match self.find(&self.parts, &k) {
                Some((syl, _)) => syl,
                None => self.find(&self.entries, &k).map(|(syl, _)| syl).filter(|s| !s.is_empty())?,
            };
            for s in syl.split('.') {
                out.push(if i == 0 { s.to_string() } else { s.replace('ˈ', "ˌ") });
            }
        }
        Some(out)
    }

    /// A constituent of the splitter: its hyphenation and count.
    fn constituent(&self, index: &[u32], k: &str) -> Option<(&str, u32)> {
        self.find(index, k).map(|(n, h)| (h, n.parse().unwrap_or(1)))
    }

    /// A word the lexicon lacks → the hyphenations of the constituents it is made of, or None
    /// (as `tools/lib/de-compound.ts`).
    fn split(&self, k: &str) -> Option<Vec<String>> {
        let w: Vec<char> = k.chars().collect();
        let n = w.len();
        if n < 2 * MIN_PART || n > self.longest_compound {
            return None;
        }
        let longest = self.longest_part;
        let sub = |a: usize, b: usize| w[a..b].iter().collect::<String>();
        // best[i]: the best split of w[i..] into modifiers then a head, as (parts, score)
        let mut best: Vec<Option<(Vec<&str>, f64)>> = vec![None; n + 1];
        for i in (0..=n - MIN_PART).rev() {
            let mut b: Option<(Vec<&str>, f64)> = None;
            if n - i <= longest
                && let Some((h, count)) = self.constituent(&self.heads, &sub(i, n))
            {
                b = Some((vec![h], math::ln(count as f64)));
            }
            for j in i + MIN_PART..=n.saturating_sub(MIN_PART).min(i + longest) {
                let (Some((m, count)), Some((rest, score))) = (self.constituent(&self.modifiers, &sub(i, j)), &best[j]) else { continue };
                let parts: Vec<&str> = std::iter::once(m).chain(rest.iter().copied()).collect();
                let score = math::ln(count as f64) + score;
                let better = match &b {
                    None => true,
                    Some((bp, bs)) => parts.len() < bp.len() || (parts.len() == bp.len() && score > *bs),
                };
                if better {
                    b = Some((parts, score));
                }
            }
            best[i] = b;
        }
        best[0].take().filter(|(p, _)| p.len() > 1).map(|(p, _)| p.into_iter().map(str::to_string).collect())
    }
}

fn reading(syllables: Vec<String>, h: &str) -> Reading {
    let p = pieces(h);
    let pieces = (!p.is_empty() && p.len() == syllables.len()).then_some(p);
    Reading { syllables, pieces, hyphenation: h.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEX: &str = "haus\tˈhaʊs\tHaus\ntür\tˈtyːɐ̯\tTür\nhaustür\tˈhaʊs.ˌtyːɐ̯\tHaus=tür\n\
        strasse\tˈʃtʁaː.sə\tStra-ße\nbahn\tˈbaːn\tBahn\n\
        strassenbahn\t\tStra-ßen=bahn\n@strassen\tˈʃtʁaː.sən\tStra-ßen\nfeld\tˈfɛlt\tFeld\n\
        sonnen\tˈzɔ.nən\tson-nen\nblumen\tˈbluː.mən\tBlu-men\nsonnenblumenfeld\t\tSon-nen=blu-men=feld\n\
        <haus\t1\tHaus\n<strassen\t1\tStra-ßen\n<sonnen\t1\tSon-nen\n<blumen\t1\tblu-men\n\
        >tür\t1\ttür\n>bahn\t1\tbahn\n>feld\t1\tfeld\n#longest_compound\t16\n";

    fn lex() -> GermanLexicon {
        let mut l = GermanLexicon::new();
        l.load(LEX);
        l
    }

    #[test]
    fn a_word_reads_with_its_syllables_and_spelling() {
        let r = lex().read("Straße").unwrap();
        assert_eq!(r.syllables, ["ˈʃtʁaː", "sə"]);
        assert_eq!(r.pieces.unwrap(), ["Stra", "ße"]);
    }

    #[test]
    fn a_written_compound_composes_from_its_constituents() {
        // "@strassen" gives the modifier's sounds; the head's stress becomes secondary
        let r = lex().read("Straßenbahn").unwrap();
        assert_eq!(r.syllables, ["ˈʃtʁaː", "sən", "ˌbaːn"]);
        assert_eq!(r.pieces.unwrap(), ["Stra", "ßen", "bahn"]);
    }

    #[test]
    fn an_unknown_compound_splits_into_known_constituents() {
        // sonnen is a modifier and feld a head in the lexicon's compounds; haus is never a head
        let r = lex().read("Blumenhaus");
        assert!(r.is_none(), "{r:?}");
        let r = lex().read("Sonnenfeld").unwrap();
        assert_eq!(r.syllables, ["ˈzɔ", "nən", "ˌfɛlt"]);
    }

    #[test]
    fn it_loads_in_pieces_and_in_any_order() {
        // the page sends the text in pieces that end at a line's end; the index sorts what isn't
        let mut l = GermanLexicon::new();
        let lines: Vec<&str> = LEX.lines().collect();
        for chunk in lines.rchunks(3) {
            l.load(&chunk.join("\n"));
        }
        assert_eq!(l.read("Straßenbahn"), lex().read("Straßenbahn"));
        assert_eq!(l.read("Sonnenfeld"), lex().read("Sonnenfeld"));
        assert_eq!(l.read("Haus").unwrap().syllables, ["ˈhaʊs"]);
    }

    #[test]
    fn without_its_own_line_a_word_is_split_or_left_to_the_rules() {
        // what the build's pruning compares: a compound the splitter rebuilds needs no line
        assert_eq!(lex().read_without_entry("Haustür").unwrap().syllables, ["ˈhaʊs", "ˌtyːɐ̯"]);
        assert_eq!(lex().read_without_entry("Bahn"), None);
    }

    #[test]
    fn a_word_it_cannot_read_is_none() {
        assert_eq!(lex().read("Quatsch"), None);
        assert_eq!(lex().read(""), None);
    }
}
