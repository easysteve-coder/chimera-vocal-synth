//! German through its lexicon (`public/data/german.txt.gz`, upstream PR #240): the lexicon reads a
//! word first, in this front end's sounds, with what it measurably gets wrong corrected; the rules
//! read what it can't, and everything until it is loaded (`tests/german.rs`).
use chimera::phonetics::german::{to_phrases_with, word, word_with};
use chimera::phonetics::german_lexicon::GermanLexicon;
use chimera::phonetics::mandarin::MandarinLexicon;
use chimera::phonetics::syllables::{Lang, lyrics_in, lyrics_in_with};
use chimera::phonetics::{Segment, Syllable};
use std::io::Read;
use std::sync::OnceLock;

fn lex() -> &'static GermanLexicon {
    static LEX: OnceLock<GermanLexicon> = OnceLock::new();
    LEX.get_or_init(|| {
        let path = format!("{}/../../public/data/german.txt.gz", env!("CARGO_MANIFEST_DIR"));
        let gz = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
        let mut text = String::new();
        flate2::read::GzDecoder::new(&gz[..]).read_to_string(&mut text).unwrap();
        let mut l = GermanLexicon::new();
        l.load(&text);
        l
    })
}

/// Segments as IPA: ˈ or ˌ before a stressed vowel, ː after a long one.
fn shown(segs: &[Segment]) -> String {
    segs.iter()
        .map(|s| format!("{}{}{}", match s.stress { Some(1) => "ˈ", Some(2) => "ˌ", _ => "" }, s.ipa, if s.length.is_some() { "ː" } else { "" }))
        .collect::<Vec<_>>()
        .join(" ")
}

fn w(typed: &str) -> String {
    shown(&word_with(typed, lex()))
}

fn sung(text: &str) -> Vec<Syllable> {
    lyrics_in_with(text, &|_: &str, _: bool| Vec::<Segment>::new(), &MandarinLexicon::new(), lex(), Lang::De)
}

#[test]
fn the_lexicon_reads_what_the_spelling_does_not_tell() {
    assert!(lex().is_loaded());
    // a compound's head takes a secondary stress, and its long vowel (the rules: short, unstressed)
    assert_eq!(w("Straßenbahn"), "ʃ t ʁ ˈɑː s ɛ n b ˌɑː n");
    assert_eq!(shown(&word("Straßenbahn")), "ʃ t ʁ ˈɑː s ɛ n b ɑː n");
    // loans the rules stress on the first syllable
    assert_eq!(w("Romanik"), "ʁ o m ˈɑː n ɪ̈ k");
    // its line for `Jeans` is [tʃiːns]: listed in LEXICON_FIXES
    assert_eq!(w("Jeans"), "dʒ ˈiː n s");
    // a word it lacks: the rules
    assert_eq!(w("brechen"), shown(&word("brechen")));
}

#[test]
fn its_stress_gives_way_where_the_rules_chose_theirs() {
    // a listed word, and a stressed ending, where the lexicon stresses a lax open syllable
    assert_eq!(w("zurück"), "t sː u̝ ʁ ˈø k");
    assert_eq!(w("Natur"), "n ɑ t ˈu̝ɐː");
    // the high vowel that takes the stress is the rules' long one (the lexicon: [ˈfʏ.zɪk])
    assert_eq!(w("Physik"), "f y z ˈiː k");
    // a native ending takes no stress (the lexicon: [bə.laɪ.ˈdɪçt]), nor the i of -ig-
    assert_eq!(w("beleidigt"), "b ɛ l ˈɑɪː d ɪ̈ ç t");
    assert_eq!(w("Königin"), "k ˈøː n ɪ̈ g ɪ̈ n");
    // a stressed lax vowel ending its syllable: the next heavy one (the lexicon: [ˈgɪ.ta.ʁə])
    assert_eq!(w("Gitarre"), "k i t ˈɑ ʁ ɛ");
    // the rules' be- is no prefix where the wortliste writes none (`bes-se-ren`)
    assert_eq!(w("besseren"), "b ˈɛ s ɛ ʁ ɛ n");
}

#[test]
fn its_vowels_are_corrected() {
    // long ä is [ɛː] (the lexicon: [ˈmeːt.çən])
    assert_eq!(w("Mädchen"), "m ˈɛː t ç ɛ n");
    // an unstressed lax vowel ending its syllable is tense; a long one before the stress short
    assert_eq!(w("Musik"), "m u̝ z ˈiː k");
    assert_eq!(w("Psychologie"), "p s y ç o l o g ˈiː");
    // an unstressed i before a vowel after the stress is [j] (the lexicon: [fa.ˈmiː.lɪ.ə])
    assert_eq!(w("Familie"), "f ɑ m ˈiː l j ɛ");
}

#[test]
fn its_consonants_are_corrected() {
    // [ʔ] after a native prefix, not after a loan prefix (`In-ter<es-se`), whose r opens the next
    // syllable
    assert_eq!(w("erinnern"), "ʔ ɐ ʔ ˈɪ̈ n ɐ n");
    assert_eq!(w("Verein"), "f ɐ ʔ ˈɑɪː n");
    assert_eq!(w("Interesse"), "ʔ ɪ̈ n t ɛ ʁ ˈɛ s ɛ");
    // [n] before a prefix's joint (the lexicon: [ˈʊŋ.gɛɐ̯n]); final devoicing before a suffix
    assert_eq!(w("ungern"), "ʔ ˈʊ̠ n g ɐ n");
    assert_eq!(w("Erlebnis"), "ʔ ɐ l ˈeː p n ɪ̈ s");
    // MFA has no [ʒ dʒ]: a g or j spells them
    assert_eq!(w("Garage"), "k ɑ ʁ ˈɑː ʒ ɛ");
    assert_eq!(w("managen"), "m ɛ n ˈɛ dʒ ɛ n");
}

#[test]
fn sung_syllables_follow_the_lexicon_with_the_wortliste_spelling() {
    let s = sung("Straßenbahn");
    let texts: Vec<&str> = s.iter().map(|x| x.text.as_str()).collect();
    assert_eq!(texts, ["Stra", "ßen", "bahn"]);
    assert_eq!((s[0].nucleus.stress, s[2].nucleus.stress), (Some(1), Some(2)));
    // the glide joins its vowel's note: three notes, the last one `lie`
    let texts: Vec<String> = sung("Familie").into_iter().map(|x| x.text).collect();
    assert_eq!(texts, ["Fa", "mi", "lie"]);
    // without the lexicon the rules divide the word
    let ruled: Vec<String> = lyrics_in("Familie", &|_: &str, _: bool| Vec::new(), &MandarinLexicon::new(), Lang::De).into_iter().map(|x| x.text).collect();
    assert_eq!(ruled.len(), 3);
}

#[test]
fn phrases_read_through_the_lexicon() {
    let p = to_phrases_with("Die Straßenbahn kommt.", lex());
    let segs: Vec<Segment> = p.into_iter().flat_map(|p| p.segments).collect();
    assert!(segs.iter().any(|s| s.stress == Some(2)), "the compound's head: {}", shown(&segs));
    assert_eq!(segs.iter().filter(|s| s.word_end == Some(true)).count(), 3);
}

#[test]
fn an_empty_lexicon_reads_as_the_rules() {
    let empty = GermanLexicon::new();
    for t in ["Musik", "zurück", "Straßenbahn", "Mädchen", "einundzwanzig"] {
        assert_eq!(word_with(t, &empty), word(t), "{t}");
    }
}
