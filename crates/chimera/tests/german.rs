//! German G2P: vowel length, qualities, schwa, vocalised r, consonants, stress, sung syllables,
//! numbers and phrases.
use chimera::anatomy::human::BodyMix;
use chimera::phonetics::german::{lyrics_to_syllables, to_phrases, word};
use chimera::phonetics::planner::is_vowel;
use chimera::phonetics::syllables::{Lang, lyrics_in};
use chimera::phonetics::{Segment, inventory::phoneme};

fn ipa(segs: &[Segment]) -> String {
    segs.iter().map(|s| s.ipa.as_str()).collect()
}

fn w(t: &str) -> String {
    ipa(&word(t))
}

fn texts(t: &str) -> Vec<String> {
    lyrics_to_syllables(t).into_iter().map(|s| s.text).collect()
}

#[test]
fn vowel_length_from_the_spelling() {
    // open syllable, doubled vowel, ie, silent h and ß: long
    assert_eq!(w("Name"), "nɑmɛ");
    assert_eq!(w("Boot"), "bot");
    assert_eq!(w("Liebe"), "libɛ");
    assert_eq!(w("Ruhe"), "ʁu̝ɛ");
    assert_eq!(w("Straße"), "ʃtʁɑsɛ");
    // doubled consonant, ck, tz and clusters: short
    assert_eq!(w("Sonne"), "zɔnɛ");
    assert_eq!(w("Zucker"), "tsʊ̠kɐ");
    assert_eq!(w("Katze"), "kɑtsɛ");
    assert_eq!(w("Kind"), "kɪ̈nt");
    // a stressed vowel before one final consonant is long, in a function word short
    assert_eq!(w("Tag"), "tɑk");
    assert_eq!(w("gut"), "ku̝t");
    assert_eq!(w("mit"), "mɪ̈t");
    assert_eq!(w("das"), "dɑs");
    // listed against the rule
    assert_eq!(w("Mond"), "mont");
    assert_eq!(w("Buch"), "bu̝x");
    assert_eq!(w("Nacht"), "nɑxt");
    // long vowels last longer in speech
    let name = word("Name");
    assert_eq!(name[1].length, Some(1.5));
    assert_eq!(name[1].stress, Some(1));
    assert_eq!(word("Sonne")[1].length, None);
}

#[test]
fn umlauts_and_diphthongs() {
    assert_eq!(w("schön"), "ʃøn");
    assert_eq!(w("können"), "kœnɛn");
    assert_eq!(w("Tür"), "tyɐ");
    // short ü between ü and ö: the inventory's [ø]
    assert_eq!(w("Mütter"), "møtɐ");
    assert_eq!(w("über"), "ʔybɐ");
    assert_eq!(w("Bäume"), "bɔɪmɛ");
    assert_eq!(w("Zeit"), "tsɑɪt");
    assert_eq!(w("Haus"), "hɑ̠ʊ̠s");
    assert_eq!(w("heute"), "hɔɪtɛ");
    // a decomposed umlaut reads like the precomposed one
    assert_eq!(texts("Bru\u{0308}cke"), texts("Brücke"));
}

#[test]
fn schwa_and_vocalised_r() {
    assert_eq!(w("Vater"), "fɑtɐ");
    assert_eq!(w("Lehrer"), "leʁɐ");
    assert_eq!(w("der"), "deɐ");
    // after a short vowel before a consonant, r is the consonant (sung so; vocalised it sounded rounded)
    assert_eq!(w("Wort"), "vɔʁt");
    assert_eq!(w("Berg"), "bɛʁk");
    assert_eq!(w("Uhr"), "ʔu̝ɐ");
    assert_eq!(w("hören"), "høʁɛn");
    assert_eq!(w("anderen"), "ʔɑndɛʁɛn");
    assert_eq!(w("vergessen"), "fɐgɛsɛn");
    assert_eq!(w("Sonnenschein"), "zɔnɛnʃɑɪn");
    // a compound's own root keeps its vowel
    assert_eq!(w("Unterwelt"), "ʔʊ̠ntɐvɛlt");
}

#[test]
fn consonants() {
    assert_eq!(w("Hand"), "hɑnt");
    assert_eq!(w("König"), "kønɪ̈ç");
    assert_eq!(w("lebt"), "lept");
    assert_eq!(w("ich"), "ʔɪ̈ç");
    assert_eq!(w("ach"), "ʔɑx");
    assert_eq!(w("Milch"), "mɪ̈lç");
    assert_eq!(w("Sprache"), "ʃpʁɑxɛ");
    assert_eq!(w("Stein"), "ʃtɑɪn");
    assert_eq!(w("Fenster"), "fɛnstɐ");
    assert_eq!(w("Apfel"), "ʔɑpfɛl");
    assert_eq!(w("Quelle"), "kvɛlɛ");
    assert_eq!(w("Fuchs"), "fʊ̠ks");
    assert_eq!(w("singen"), "zɪ̈ŋɛn");
    assert_eq!(w("Engel"), "ʔɛŋɛl");
    assert_eq!(w("Freiheit"), "fʁɑɪhɑɪt");
    assert_eq!(w("Stadt"), "ʃtɑt");
    // a word's last stop is released, aspirated
    let berg = word("Berg");
    assert_eq!((berg[3].aspirated, berg[3].vot), (Some(true), Some(0.06)));
    assert_eq!(word("Bergen")[3].aspirated, None);
    assert_eq!(w("Chor"), "koɐ");
    // z is a [t] and an [s]; a word's first g an unaspirated [k] (German's voiceless lenis)
    let tanzen = word("tanzen");
    assert_eq!((tanzen[3].ipa.as_str(), tanzen[4].ipa.as_str()), ("t", "s"));
    assert_eq!((tanzen[3].aspirated, tanzen[4].length), (Some(true), Some(1.6)), "a released t, a held s");
    let sung = lyrics_to_syllables("Katze");
    assert_eq!(sung[1].onset.last().map(|s| (s.ipa.as_str(), s.dur)), Some(("s", Some(0.12))));
    let gut = word("gut");
    assert_eq!((gut[0].ipa.as_str(), gut[0].aspirated), ("k", Some(false)));
    assert_eq!(word("Berge")[3].ipa, "g");
    // parts of a word: no [ŋ] across them, sp st at a part's start
    assert_eq!(w("angekommen"), "ʔɑngɛkɔmɛn");
    assert_eq!(w("aufstehen"), "ʔɑ̠ʊ̠fʃteɛn");
    assert_eq!(w("Taschengeld"), "tɑʃɛngɛlt");
}

#[test]
fn stress() {
    let stressed = |t: &str| word(t).iter().filter(|s| s.stress == Some(1)).map(|s| s.ipa.clone()).collect::<Vec<_>>();
    assert_eq!(stressed("Leben"), ["e"]);
    assert_eq!(stressed("bekannt"), ["ɑ"]);
    assert_eq!(stressed("Gesicht"), ["ɪ̈"]);
    assert_eq!(stressed("gestern"), ["ɛ"]);
    assert_eq!(stressed("geben"), ["e"]);
    assert_eq!(stressed("spazieren"), ["i"]);
    assert_eq!(stressed("Melodie"), ["i"]);
    assert_eq!(stressed("Moment"), ["ɛ"]);
    assert_eq!(stressed("Musik"), ["i"]);
    assert_eq!(stressed("Nation"), ["o"]);
    // a vowel after a prefix starts with a glottal stop
    assert_eq!(w("beachten"), "bɛʔɑxtɛn");
}

#[test]
fn sung_syllables_split_as_written() {
    // ç and x held longer in a note than in speech: the engine's are quiet
    let traurig = lyrics_to_syllables("traurig");
    assert_eq!(traurig[1].coda[0].ipa, "ç");
    assert_eq!(traurig[1].coda[0].dur, Some(0.17));
    assert_eq!(traurig[0].nucleus.ipa, "ɑ̠ʊ̠");
    assert_eq!(texts("Der Mond ist aufgegangen"), ["Der", "Mond", "ist", "auf", "ge", "gang", "en"]);
    assert_eq!(texts("Sonne Mutter Fenster Ruhe"), ["Son", "ne", "Mut", "ter", "Fens", "ter", "Ru", "he"]);
    assert_eq!(texts("Über sieben Brücken"), ["Ü", "ber", "sie", "ben", "Brü", "cken"]);
    let syls = lyrics_to_syllables("Abend Straße");
    // a word-initial vowel's glottal stop is the note's onset; one consonant opens the next note
    assert_eq!(ipa(&syls[0].onset), "ʔ");
    assert_eq!(ipa(&syls[1].onset), "b");
    assert_eq!(syls[1].nucleus.ipa, "ɛ");
    assert_eq!(ipa(&syls[1].coda), "nt");
    assert_eq!(ipa(&syls[2].onset), "ʃtʁ");
    assert!(syls.iter().all(|s| s.nucleus.length.is_none()), "a note sets its own lengths");
    // hyphens split a word your way; a lone hyphen holds the vowel
    assert_eq!(texts("Him-mel -"), ["Him", "mel", "~"]);
}

#[test]
fn latin_script_is_german_only_when_chosen() {
    let text = |lang| lyrics_in("Sonne", &|w: &str, _| vec![Segment::new(w)], &Default::default(), lang).into_iter().map(|s| s.text).collect::<Vec<_>>();
    assert_eq!(text(Lang::De), ["Son", "ne"]);
    assert_ne!(text(Lang::En), ["Son", "ne"]);
    // other scripts keep their own front ends
    let ru = lyrics_in("кот Sonne", &|_: &str, _| Vec::new(), &Default::default(), Lang::De);
    assert_eq!(ru.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(), ["кот", "Son", "ne"]);
}

#[test]
fn numbers_and_phrases() {
    let p = to_phrases("Ich habe 21 Katzen, 3,5 Hunde und 1.000 Fische. Wie geht es dir?");
    assert_eq!(p.len(), 3);
    assert_eq!(p[0].words, ["ich", "habe", "ein", "und", "zwanzig", "katzen"]);
    assert_eq!(p[1].words, ["drei", "komma", "fünf", "hunde", "und", "ein", "tausend", "fische"]);
    assert_eq!(p[2].intonation, chimera::phonetics::Intonation::Question);
    assert_eq!(to_phrases("Es ist 1 Uhr")[0].words, ["es", "ist", "eins", "uhr"]);
    assert_eq!(to_phrases("2024")[0].words, ["zwei", "tausend", "vier", "und", "zwanzig"]);
}

#[test]
fn every_sound_is_one_the_voice_can_make() {
    let text = "Der Mond ist aufgegangen, die goldnen Sternlein prangen am Himmel hell und klar. \
        Fischers Fritz fischt frische Fische. Zwölf Boxkämpfer jagen Viktor quer über den großen Sylter Deich. \
        Hörst du, wie die Bäume rauschen? Wir lagen vor Madagaskar und hatten die Pest an Bord. 99 Luftballons!";
    for body in [BodyMix::MALE, BodyMix::from("female"), BodyMix::from("child")] {
        for phrase in to_phrases(text) {
            for s in &phrase.segments {
                assert!(is_vowel(&s.ipa, body) || phoneme(&s.ipa, body).is_some(), "unknown sound {:?}", s.ipa);
            }
        }
        for s in lyrics_to_syllables(text) {
            for seg in s.onset.iter().chain(std::iter::once(&s.nucleus)).chain(&s.coda) {
                assert!(is_vowel(&seg.ipa, body) || phoneme(&seg.ipa, body).is_some(), "unknown sound {:?} in {:?}", seg.ipa, s.text);
            }
        }
    }
}

#[test]
fn language_tags_switch_mid_text() {
    use chimera::phonetics::syllables::by_lang_tags;
    let parts = by_lang_tags("{de}Ich liebe {EN}open source", Lang::En);
    assert_eq!(parts, [(Lang::De, "Ich liebe ".to_string()), (Lang::En, "open source".to_string())]);
    // not a tag: stays text
    assert_eq!(by_lang_tags("a {x} b", Lang::De), [(Lang::De, "a {x} b".to_string())]);
    let syls = lyrics_in("{de}ich liebe {en}open source", &|w: &str, _| vec![Segment::new(w)], &Default::default(), Lang::En);
    let t: Vec<_> = syls.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(&t[..3], ["ich", "lie", "be"]);
    assert_eq!(syls[0].nucleus.ipa, "ɪ̈", "German reading");
    assert!(!syls[2].phrase_end, "the switch is no phrase end");
}

#[test]
fn the_short_i_is_planned_everywhere() {
    use chimera::phonetics::ipa::tokenize_ipa;
    use chimera::phonetics::planner::{PlanOptions, plan_utterance};
    // a vocalised r after it ("irr", "Wirt") is a nucleus the planner knows
    let irr: Vec<String> = word("irr").into_iter().map(|s| s.ipa).collect();
    let nucleus = irr.iter().find(|p| p.starts_with('ɪ')).expect("a short i");
    assert!(is_vowel(nucleus, BodyMix::MALE), "{irr:?}");
    // typed as IPA, it stays German's own vowel, not English [ɪ] with a mark dropped
    let typed: Vec<String> = tokenize_ipa("kɪ̈nt").into_iter().map(|s| s.ipa).collect();
    assert_eq!(typed, ["k", "ɪ̈", "n", "t"]);
    // and both plan to gestures
    for segs in [word("irr"), tokenize_ipa("kɪ̈nt")] {
        let plan = plan_utterance(&segs, &PlanOptions { body: BodyMix::MALE, ..Default::default() });
        assert!(!plan.gestures.is_empty() && plan.end > 0.1, "{segs:?}");
    }
}

#[test]
fn rules_for_what_the_lexicon_also_misses() {
    // dsch at the start is [dʒ]; a diminutive after an umlaut is s + -chen; across a compound d+sch
    assert_eq!(w("Dschungel"), "dʒʊ̠ŋɛl");
    assert_eq!(w("Häuschen"), "hɔɪsçɛn");
    assert_eq!(w("Handschuh"), "hɑntʃu̝");
    // b d g before l r open the next syllable after a consonant too, not before -lich or after ab-
    assert_eq!(w("Augenblick"), "ʔɑ̠ʊ̠gɛnblɪ̈k");
    assert_eq!(w("endlich"), "ʔɛntlɪ̈ç");
    // n and g are two sounds after un- and ein-
    assert_eq!(w("Unglück"), "ʔʊ̠ngløk");
    // an unstressed last vowel, and one before the stress, is short but tense
    let china = word("China");
    assert_eq!((china[3].ipa.as_str(), china[3].length), ("ɑ", None));
    let musik = word("Musik");
    assert_eq!((musik[1].ipa.as_str(), musik[1].length), ("u̝", None));
    // the last parts of compounds and suffixes with a long vowel
    let dienstag = word("Dienstag");
    assert_eq!((dienstag[5].ipa.as_str(), dienstag[5].length), ("ɑ", Some(1.5)));
}
