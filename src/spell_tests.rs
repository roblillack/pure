//! Tests for dictionary loading, tokenization, and document scanning.
//!
//! They run against the bundled en_US dictionary (the default
//! `bundled-dictionary` feature), so results are the same on every machine.
//! Parsing it takes a moment, so the checker is built once and shared.

use std::sync::OnceLock;

use tdoc::ftml;

use super::*;

fn checker() -> &'static SpellChecker {
    static CHECKER: OnceLock<SpellChecker> = OnceLock::new();
    CHECKER.get_or_init(|| {
        SpellChecker::from_str(
            include_str!("../dictionaries/en_US/en_US.aff"),
            include_str!("../dictionaries/en_US/en_US.dic"),
            "en_US",
            "test en_US",
        )
        .expect("the bundled dictionary parses")
    })
}

/// The words a scan reports, in document order.
fn misspelled(document: &Document) -> Vec<String> {
    checker()
        .check_document(document)
        .into_iter()
        .map(|m| m.word)
        .collect()
}

#[test]
fn known_words_pass_and_typos_dont() {
    let checker = checker();
    assert!(!checker.is_misspelled("essentials"));
    assert!(!checker.is_misspelled("Essentials"), "capitalized is fine");
    assert!(
        !checker.is_misspelled("don't"),
        "apostrophes are word chars"
    );
    assert!(!checker.is_misspelled("don’t"), "typographic ones too");
    assert!(checker.is_misspelled("essentails"));
    assert!(checker.is_misspelled("packk"));
}

#[test]
fn acronyms_short_words_and_identifiers_are_left_alone() {
    let checker = checker();
    // Acronyms: no dictionary can hold every one a document mentions.
    assert!(!checker.is_misspelled("FTML"));
    assert!(!checker.is_misspelled("TUI"));
    // Single letters are never worth reporting.
    assert!(!checker.is_misspelled("q"));
    // An interior capital reads as an identifier, not a misspelling…
    assert!(!checker.is_misspelled("wrapWidth"));
    // …but a known name with one still passes on its own merits.
    assert!(!checker.is_misspelled("McDonald"));
}

#[test]
fn suggestions_offer_the_intended_word_first() {
    let suggestions = checker().suggest("essentails");
    assert_eq!(
        suggestions.first().map(String::as_str),
        Some("essentials"),
        "got {suggestions:?}"
    );
    assert!(
        suggestions.len() <= MAX_SUGGESTIONS,
        "the list is capped: {suggestions:?}"
    );
}

#[test]
fn added_and_ignored_words_stop_being_reported() {
    let mut checker = SpellChecker::from_str(
        include_str!("../dictionaries/en_US/en_US.aff"),
        include_str!("../dictionaries/en_US/en_US.dic"),
        "en_US",
        "test en_US",
    )
    .expect("the bundled dictionary parses");
    assert!(checker.is_misspelled("rutle"));

    checker.ignore_word("rutle");
    assert!(!checker.is_misspelled("rutle"));
    assert!(
        !checker.is_misspelled("Rutle"),
        "ignoring a word ignores its capitalized form too"
    );

    // With no personal word list configured, adding is session-only and can't fail.
    assert!(checker.is_misspelled("ftml"));
    checker.add_word("ftml").expect("session-only add");
    assert!(!checker.is_misspelled("ftml"));
}

#[test]
fn add_word_appends_to_the_personal_word_list() {
    let dir = std::env::temp_dir().join("pure_spell_personal_test");
    let path = dir.join("dictionary.txt");
    let _ = fs::remove_dir_all(&dir);

    let mut checker = SpellChecker::from_str(
        include_str!("../dictionaries/en_US/en_US.aff"),
        include_str!("../dictionaries/en_US/en_US.dic"),
        "en_US",
        "test en_US",
    )
    .expect("the bundled dictionary parses");
    checker.personal_path = Some(path.clone());
    checker.add_word("Vizzlo").expect("write the word list");
    assert_eq!(
        fs::read_to_string(&path).expect("word list written"),
        "Vizzlo\n"
    );

    // A fresh checker picks the word up again from the file.
    let mut reloaded = SpellChecker::from_str(
        include_str!("../dictionaries/en_US/en_US.aff"),
        include_str!("../dictionaries/en_US/en_US.dic"),
        "en_US",
        "test en_US",
    )
    .expect("the bundled dictionary parses");
    assert!(reloaded.is_misspelled("Vizzlo"));
    reloaded.personal_path = Some(path);
    reloaded.load_personal_words();
    assert!(!reloaded.is_misspelled("Vizzlo"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn scanning_reports_words_in_document_order_with_their_offsets() {
    let document = ftml! {
        h1 { "Packing Lst" }
        p { "Pack the " b { "essentails" } " before the trip." }
    };
    let found = checker().check_document(&document);
    assert_eq!(
        found.iter().map(|m| m.word.as_str()).collect::<Vec<_>>(),
        ["Lst", "essentails"]
    );
    // Offsets index the leaf's flattened plain text, styling included: the
    // heading's typo starts at "Packing ", the paragraph's inside the bold span.
    assert_eq!((found[0].start, found[0].end), (8, 11));
    assert_eq!((found[1].start, found[1].end), (9, 19));
    assert_ne!(found[0].path, found[1].path, "different paragraphs");
}

#[test]
fn code_is_not_prose() {
    let document = ftml! {
        p { "Run the " code { "wrapp_width" } " helper on teh document." }
        code { "let mispeled = 1;" }
    };
    // Only the prose typo is reported: the inline code span and the code block
    // are skipped whole.
    assert_eq!(misspelled(&document), ["teh"]);
}

#[test]
fn urls_paths_and_versions_are_skipped() {
    let document = ftml! {
        p { "See https://exampl.test/aa and rob@exampl.test or src/app.rs, v1.2 — teh end." }
    };
    assert_eq!(misspelled(&document), ["teh"]);
}

#[test]
fn nested_structure_is_scanned_too() {
    let document = ftml! {
        ul {
            li { p { "Passport annd tickets" } }
        }
        quote {
            p { "Travle light." }
        }
    };
    assert_eq!(misspelled(&document), ["annd", "Travle"]);
}

#[test]
fn words_keeps_offsets_and_trims_punctuation() {
    // Offsets are byte offsets, so the multi-byte dash and quotes shift them.
    let text = "Hello, world — don't “quote” dogs' F7 3D";
    assert_eq!(
        words(text),
        [
            (0, "Hello"),
            (7, "world"),
            // Apostrophes stay inside a word, but a trailing one is dropped.
            (17, "don't"),
            (26, "quote"),
            (35, "dogs"),
            // Nothing with digits in it is a word.
        ]
    );
}

#[test]
fn possessives_of_known_words_pass() {
    let checker = checker();
    // Only nouns carry the dictionary's `'s` flag, so these need the stem check.
    assert!(!checker.is_misspelled("Pure's"));
    assert!(
        !checker.is_misspelled("Pure’s"),
        "typographic apostrophe too"
    );
    // A typo stays a typo, possessive or not.
    assert!(checker.is_misspelled("essentails's"));
}

#[test]
fn prose_chunks_exclude_code_shaped_text() {
    assert!(is_prose_chunk("word"));
    assert!(is_prose_chunk("sentence."));
    assert!(is_prose_chunk("and/or"));
    assert!(!is_prose_chunk("https://example.test"));
    assert!(!is_prose_chunk("rob@example.test"));
    assert!(!is_prose_chunk("www.example.test"));
    assert!(!is_prose_chunk("src/app.rs"));
    assert!(!is_prose_chunk("wrap_width"));
    assert!(!is_prose_chunk("1.2.3"));
    // File extensions written on their own, as in "(.ftml, .md)".
    assert!(!is_prose_chunk(".ftml,"));
    assert!(!is_prose_chunk(".md"));
    // But an ellipsis or a leading dash is still prose.
    assert!(is_prose_chunk("word…"));
    // Chunks starting with multi-byte characters must not be sliced blindly
    // while looking for a `www.` prefix.
    assert!(is_prose_chunk("…é"));
    assert!(is_prose_chunk("„Wörter“"));
    assert!(!is_prose_chunk("WWW.example.test"));
}

#[test]
fn context_windows_center_the_word_and_mark_trimmed_ends() {
    let text = "Pack the essentails before the long trip across the continent.";
    let window = context_window(text, 9, 19, 30);
    let (before, word, after) = window.parts();
    assert_eq!(word, "essentails");
    assert!(
        window.text.starts_with("Pack") && before.starts_with("Pack"),
        "the start fits, so no leading ellipsis: {:?}",
        window.text
    );
    assert!(
        window.text.ends_with('…') && !after.is_empty(),
        "the end is trimmed: {:?}",
        window.text
    );
    assert!(
        window.text.chars().count() <= 30,
        "window stays within its width: {:?}",
        window.text
    );

    // A short paragraph is shown whole, hard breaks flattened to spaces.
    let window = context_window("a\nb typoo", 4, 9, 40);
    assert_eq!(window.text, "a b typoo");
    assert_eq!(window.parts().1, "typoo");
}

#[test]
fn a_missing_dictionary_explains_where_to_put_one() {
    let error = SpellError::NoDictionary {
        language: "de_DE".to_string(),
        dictionary_dir: Some(PathBuf::from("/home/rob/.config/pure/dictionaries")),
    };
    let message = error.to_string();
    assert!(message.contains("de_DE.aff"), "{message}");
    assert!(
        message.contains("/home/rob/.config/pure/dictionaries"),
        "{message}"
    );
}

fn markdown(source: &str) -> Editor {
    let document = tdoc::markdown::parse(std::io::Cursor::new(source)).expect("parse markdown");
    Editor::with_tdoc(document)
}

fn flagged(source: &str) -> Vec<String> {
    misspelled(markdown(source).document())
}

/// A directory for a test, which is empty.
fn test_directory(name: &str) -> PathBuf {
    let dir = env::temp_dir().join(format!("pure_spell_{name}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create directory");
    dir
}

#[test]
fn tables_and_footnotes_are_checked() {
    let mut editor = markdown(
        "Intro typoo.[^1] End\n\n| Name | Noote |\n| --- | --- |\n| Alice | **tabel** x |\n\n[^1]: A *footnot* here\n",
    );
    let found = checker().check_document(editor.document());
    let words: Vec<_> = found.iter().map(|m| m.word.as_str()).collect();
    assert_eq!(words, ["typoo", "Noote", "tabel", "footnot"]);
    assert!(found.is_sorted_by_key(Misspelling::place));
    let context = document_context(editor.document(), &found[3], 40);
    assert_eq!(context.text, "A footnot here");
    let context = document_context(editor.document(), &found[2], 40);
    assert_eq!(context.text, "tabel x");

    replace(&mut editor, &found, "good");
    let mut out = Vec::new();
    tdoc::markdown::write(&mut out, editor.document()).unwrap();
    let text = String::from_utf8(out).unwrap();
    for part in [
        "Intro good.[^1]",
        "Name",
        "| good",
        "**good** x",
        "A _good_ here",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
}

#[test]
fn markup_is_not_checked() {
    assert_eq!(
        flagged("Press <kbd>Ctrll</kbd> <span class=\"fooo\">teh</span>, wrod[^1]\n\n[^1]: x\n"),
        ["Ctrll", "teh", "wrod"]
    );
    assert!(flagged("Many `Vec`ed and `foo`ish things <!-- commment -->\n").is_empty());
}

#[test]
fn numbers_and_plurals_of_acronyms_are_fine() {
    let text = "The 2nd, 3rd, 4th, 16px, 5pm, mp3, h2o, PDFs, URLs, PDF's, IDs, URLs’\n";
    assert_eq!(flagged(text), Vec::<String>::new());
    assert_eq!(flagged("Teh thss Asss\n"), ["Teh", "thss", "Asss"]);
}

#[test]
fn paths_and_options_are_fine() {
    let text =
        "In ~/dosc/fiel (./srcc /etcc ../foob a/bbb/cccc/dddd) use --frobnicat #hashtagg $PATHH\n";
    assert_eq!(flagged(text), Vec::<String>::new());
    assert_eq!(flagged("teh/and –teh– (teh)\n"), ["teh", "teh", "teh"]);
}

#[test]
fn accents_can_be_separate_characters() {
    assert!(flagged("cafe\u{301} nai\u{308}ve café naïve co\u{ad}operation\n").is_empty());
    // The range covers what is in the document.
    let text = "xe\u{301}zq ok\n";
    let found = checker().check_document(markdown(text).document());
    assert_eq!((found[0].start, found[0].end), (0, "xe\u{301}zq".len()));
}

#[test]
fn scripts_without_case_are_checked() {
    let checker = SpellChecker::from_str("SET UTF-8\n", "1\nשלום\n", "he", "test").unwrap();
    assert!(!checker.is_misspelled("שלום"));
    assert!(checker.is_misspelled("שלוםם"));
}

#[test]
fn added_words_can_be_removed_again() {
    let path = test_directory("remove").join("dictionary.txt");
    fs::write(&path, "Vizzlo\n# comment\n").unwrap();
    let mut checker = SpellChecker::from_str("SET UTF-8\n", "1\nword\n", "en_US", "test").unwrap();
    checker.personal_path = Some(path.clone());
    checker.add_word("rutle").unwrap();
    assert!(!checker.is_misspelled("rutle"));
    checker.remove_word("rutle").unwrap();
    assert!(checker.is_misspelled("rutle"));
    assert_eq!(fs::read_to_string(&path).unwrap(), "Vizzlo\n# comment\n");
}

#[test]
fn dictionaries_are_read_in_their_encoding() {
    let dir = test_directory("encoding");
    let write = |name: &str, set: &str, word: &[u8]| {
        let dic = dir.join(format!("{name}.dic"));
        fs::write(dir.join(format!("{name}.aff")), set).unwrap();
        fs::write(&dic, [b"1\n", word, b"\n"].concat()).unwrap();
        SpellChecker::from_dic_path(&dic, name)
    };
    for (name, set, word, expected) in [
        (
            "latin1",
            "# x\nSET ISO8859-1\r\n",
            &b"sch\xf6n"[..],
            "schön",
        ),
        ("latin2", "SET ISO8859-2\n", b"\xbeena", "žena"),
        ("cyrillic", "SET microsoft-cp1251\n", b"\xe4\xe0", "да"),
        ("koi", "SET KOI8-R\n", b"\xc4\xc1", "да"),
        ("bom", "\u{feff}SET UTF-8\n", "schön".as_bytes(), "schön"),
        ("unnamed", "", b"sch\xf6n", "schön"),
        ("unnamed_utf8", "", "schön".as_bytes(), "schön"),
    ] {
        let checker = write(name, set, word).unwrap_or_else(|err| panic!("{name}: {err}"));
        assert!(!checker.is_misspelled(expected), "{name}");
        assert!(checker.is_misspelled("xyzzy"), "{name}");
    }
    let error = write("strange", "SET FOO-8\n", b"x").err().unwrap();
    assert!(error.to_string().contains("unknown encoding"), "{error}");
}

fn dictionaries(tags: &[&str]) -> Vec<AvailableDictionary> {
    let tags = tags.iter().map(|tag| AvailableDictionary {
        language: tag.to_string(),
        path: Some(PathBuf::from(tag)),
    });
    tags.collect()
}

#[test]
fn a_language_finds_the_dictionary_that_fits() {
    let find = |tags: &[&str], language| {
        find_dictionary(&dictionaries(tags), language).map(|found| found.language.clone())
    };
    let all = ["de_AT", "de_DE", "en_AU", "en_US", "pt", "sv_FI", "nl_NL_x"];
    for (language, expected) in [
        ("de-de", Some("de_DE")),
        ("de", Some("de_DE")),
        ("en", Some("en_US")),
        ("sv", Some("sv_FI")),
        ("pt_BR", Some("pt")),
        ("nl_NL", Some("nl_NL_x")),
        ("en_GB", None),
        ("d", None),
    ] {
        assert_eq!(find(&all, language).as_deref(), expected, "{language}");
    }
}

#[test]
fn dictionaries_of_the_user_come_first() {
    let dir = test_directory("available");
    let config = Config {
        directory: Some(dir.clone()),
        ..Config::default()
    };
    let nested = dir.join("dictionaries").join("de_DE");
    fs::create_dir_all(&nested).unwrap();
    for name in [
        "dictionaries/en-us",
        "dictionaries/hyph_de",
        "dictionaries/de_DE/de_DE",
    ] {
        fs::write(dir.join(format!("{name}.aff")), "SET UTF-8\n").unwrap();
        fs::write(dir.join(format!("{name}.dic")), "1\nwort\n").unwrap();
    }
    // Without its other half.
    fs::write(dir.join("dictionaries/fr.dic"), "0\n").unwrap();
    let found = available_dictionaries(&config);
    let labels: Vec<_> = found.iter().take(2).map(|found| found.label()).collect();
    assert_eq!(labels, ["German (de_DE)", "English (en-us)"]);
    let german = SpellChecker::load(&config, "de").unwrap();
    assert!(!german.is_misspelled("wort"));
    assert!(german.is_for("de") && german.language() == "de_DE");
}

#[cfg(feature = "bundled-dictionary")]
#[test]
fn the_bundled_dictionary_is_found_without_any_config() {
    let checker = SpellChecker::load(&Config::default(), "en-us").expect("en_US resolves");
    assert_eq!(checker.language(), "en_US");
    assert!(!checker.is_misspelled("essentials"));
}

#[test]
fn languages_are_remembered() {
    let dir = test_directory("memory");
    let memory = LanguageMemory::new(dir.join("state").join("languages"));
    let (a, b) = (dir.join("a b.md"), dir.join("b.md"));
    assert_eq!(memory.get(&a), None);
    memory.set(&a, "de_DE").unwrap();
    memory.set(&b, "fr_FR").unwrap();
    memory.set(&a, "en_US").unwrap();
    assert_eq!(memory.get(&a).as_deref(), Some("en_US"));
    assert_eq!(memory.get(&b).as_deref(), Some("fr_FR"));
    assert_eq!(memory.lines().len(), 2);
}
