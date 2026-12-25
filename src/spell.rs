//! Spell checking: dictionary loading, word tokenization, and document scans.
//!
//! Checking is delegated to [`spellbook`], a pure-Rust checker for Hunspell's
//! `.aff`/`.dic` dictionary pair — so Pure needs no C library and no system
//! spell checker. The American English dictionary is embedded in the binary
//! (see `dictionaries/`), and other languages come from the user's own
//! `~/.config/pure/dictionaries` directory (where [`crate::downloads`] puts them,
//! too), `$DICPATH`, or the system dictionary directories.
//!
//! This module knows nothing about the UI: it turns a [`Document`] into a list
//! of [`Misspelling`]s, replaces them, and offers suggestions for a word. The modal dialog that walks that list lives in
//! [`crate::spell_dialog`].

use std::collections::HashSet;
use std::env;
use std::fmt;
use std::fs;
use std::io::{self, Write as _};
use std::ops::Range;
use std::path::{Path, PathBuf};

use encoding_rs::{Encoding, UTF_8, WINDOWS_1252};
use rutle::tree_path::TreePath;
use rutle::tree_walk::{self, ParaKind};
use rutle::{BlockType, Editor, InlineContent, footnotes};
use spellbook::Dictionary;
use tdoc::Document;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::config::Config;
use crate::downloads::{Index, RemoteDictionary};
use crate::find;
use crate::recovery;

/// The dictionary compiled into the binary (default `bundled-dictionary`
/// feature): SCOWL-derived American English, see `dictionaries/README.md`.
#[cfg(feature = "bundled-dictionary")]
mod bundled {
    pub const LANGUAGE: &str = "en_US";
    pub const AFF: &str = include_str!("../dictionaries/en_US/en_US.aff");
    pub const DIC: &str = include_str!("../dictionaries/en_US/en_US.dic");
}

/// Suggestions offered for one misspelling. Hunspell's ngram phase can produce
/// long tails of increasingly unlikely words; the dialog only ever shows a
/// handful, so cap the list where it's cheap.
const MAX_SUGGESTIONS: usize = 8;

/// Words shorter than this are never reported: single letters are almost never
/// misspellings, and they'd flag list markers, initials, and units.
const MIN_WORD_LEN: usize = 2;

/// Why spell checking couldn't start.
#[derive(Debug, Clone)]
pub enum SpellError {
    /// No `<language>.aff`/`.dic` pair turned up in any search location.
    NoDictionary {
        language: String,
        /// Where the user can put one, when the config directory is resolvable.
        dictionary_dir: Option<PathBuf>,
    },
    /// A dictionary was found but could not be read.
    Unreadable { path: PathBuf, error: String },
    /// A dictionary was read but isn't a valid Hunspell pair.
    Invalid { source: String, error: String },
}

impl fmt::Display for SpellError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SpellError::NoDictionary {
                language,
                dictionary_dir,
            } => match dictionary_dir {
                Some(dir) => write!(
                    f,
                    "No {language} dictionary found — put {language}.aff and {language}.dic in {}",
                    dir.display()
                ),
                None => write!(f, "No {language} dictionary found"),
            },
            SpellError::Unreadable { path, error } => {
                write!(f, "Cannot read dictionary {}: {error}", path.display())
            }
            SpellError::Invalid { source, error } => {
                write!(f, "Invalid dictionary ({source}): {error}")
            }
        }
    }
}

/// A place in the document: the footnote it is in, by its index in
/// [`footnotes::all`], and where in the text or the footnote. Ordered like the
/// document, with the footnotes last.
pub type Place = (Option<usize>, find::Place);

/// One misspelled word in the document.
#[derive(Clone, Debug, PartialEq)]
pub struct Misspelling {
    /// The footnote it is in. `path` is a path in that footnote then.
    pub footnote: Option<usize>,
    pub path: TreePath,
    /// Row and column, in a table.
    pub cell: Option<(usize, usize)>,
    /// Index of the paragraph among all of them, for highlighting.
    pub block_index: usize,
    /// Byte range in the text of the paragraph or cell.
    pub start: usize,
    pub end: usize,
    pub word: String,
}

impl Misspelling {
    pub fn place(&self) -> Place {
        (self.footnote, (self.path.clone(), self.cell, self.start))
    }

    pub fn end_place(&self) -> Place {
        (self.footnote, (self.path.clone(), self.cell, self.end))
    }

    /// Whether the place is in the same paragraph, or the same cell.
    pub fn shares_text_with(&self, place: &Place) -> bool {
        let (footnote, (path, cell, _)) = place;
        (self.footnote, &self.path, self.cell) == (*footnote, path, *cell)
    }

    /// The text of the paragraph or cell.
    fn text(&self, document: &Document) -> String {
        let footnote;
        let document = match self.footnote {
            None => document,
            Some(index) => {
                footnote = footnote_document(document, index);
                &footnote
            }
        };
        let Some(cell) = self.cell else {
            return tree_walk::leaf_plain_text(document, &self.path);
        };
        let leaves = tree_walk::enumerate_leaves(document);
        let leaf = leaves.iter().find(|leaf| leaf.path == self.path);
        match leaf.map(|leaf| tree_walk::leaf_block_type(document, leaf)) {
            Some(BlockType::Table { rows }) => rows
                .get(cell.0)
                .and_then(|row| row.cells.get(cell.1))
                .map(|cell| cell.to_plain_text())
                .unwrap_or_default(),
            _ => String::new(),
        }
    }
}

/// The content of a footnote as a document of its own.
fn footnote_document(document: &Document, index: usize) -> Document {
    let footnote = footnotes::all(document).get(index);
    let children = footnote.map(|footnote| footnote.children().to_vec());
    Document::new().with_paragraphs(children.unwrap_or_default())
}

/// Replaces misspellings, which have to be in the order of the document. The words
/// keep their formatting.
pub fn replace(editor: &mut Editor, words: &[Misspelling], text: &str) {
    let document = editor.document_mut();
    let count = footnotes::all(document).len();
    let first_footnote = document.paragraphs.len() - count;
    // From the end, so that the remaining ranges stay valid.
    for word in words.iter().rev() {
        let range = word.start..word.end;
        let Some(index) = word.footnote else {
            find::replace_text(document, &word.path, word.cell, &range, text);
            continue;
        };
        let Some(footnote) = document.paragraphs.get_mut(first_footnote + index) else {
            continue;
        };
        let children = std::mem::take(footnote.children_mut());
        let mut content = Document::new().with_paragraphs(children);
        find::replace_text(&mut content, &word.path, word.cell, &range, text);
        *footnote.children_mut() = content.paragraphs;
    }
    editor.after_external_change();
}

/// A one-line excerpt around a misspelling, with the word's byte range inside
/// the excerpt so the dialog can highlight it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContextWindow {
    pub text: String,
    pub word_start: usize,
    pub word_end: usize,
}

impl ContextWindow {
    /// The excerpt split into the part before the word, the word itself, and
    /// the part after it.
    pub fn parts(&self) -> (&str, &str, &str) {
        (
            &self.text[..self.word_start],
            &self.text[self.word_start..self.word_end],
            &self.text[self.word_end..],
        )
    }
}

/// A dictionary that can be loaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AvailableDictionary {
    /// The name of the file, usually a language tag such as `de_DE`.
    pub language: String,
    /// The `.dic` file, `None` for the bundled one.
    path: Option<PathBuf>,
}

impl AvailableDictionary {
    /// `German (de_DE)`
    pub fn label(&self) -> String {
        let name = match language_name(&self.language) {
            Some(name) => format!("{name} ({})", self.language),
            None => self.language.clone(),
        };
        if self.path.is_none() {
            format!("{name}, built in")
        } else {
            name
        }
    }
}

/// All dictionaries, one for each language. The user's own come first (so a
/// hand-installed dictionary always wins), then the bundled one, then those of the
/// system. Preferring the bundle over the system dictionaries keeps American English
/// identical on every machine.
pub fn available_dictionaries(config: &Config) -> Vec<AvailableDictionary> {
    let mut found: Vec<AvailableDictionary> = Vec::new();
    let mut add = |dictionary: AvailableDictionary| {
        let is_same =
            |other: &AvailableDictionary| tag_key(&other.language) == tag_key(&dictionary.language);
        if !found.iter().any(is_same) {
            found.push(dictionary);
        }
    };
    if let Some(dir) = config.dictionary_dir() {
        dictionaries_in(&dir).into_iter().for_each(&mut add);
    }
    #[cfg(feature = "bundled-dictionary")]
    add(AvailableDictionary {
        language: bundled::LANGUAGE.to_string(),
        path: None,
    });
    for dir in system_dictionary_dirs() {
        dictionaries_in(&dir).into_iter().for_each(&mut add);
    }
    found
}

/// Case and the kind of separator do not matter in language tags.
fn tag_key(tag: &str) -> String {
    tag.trim().replace('-', "_").to_lowercase()
}

/// Whether both are variants of the same language, such as `en_US` and `en`.
pub fn is_same_language(a: &str, b: &str) -> bool {
    let (a, b) = (tag_key(a), tag_key(b));
    a.split('_').next() == b.split('_').next()
}

/// The dictionary for a language, see [`find_language`].
pub fn find_dictionary<'a>(
    dictionaries: &'a [AvailableDictionary],
    language: &str,
) -> Option<&'a AvailableDictionary> {
    find_language(dictionaries, |dictionary| &dictionary.language, language)
}

/// The item for a language. Without the exact one, `de` also finds `de_DE`, and
/// `de_DE` finds `de` or `de_DE_frami`, but `en_GB` does not find `en_US`.
fn find_language<'a, T>(
    items: &'a [T],
    language_of: impl Fn(&T) -> &str,
    language: &str,
) -> Option<&'a T> {
    let wanted = tag_key(language);
    let variant = format!("{wanted}_");
    let usual = match wanted.as_str() {
        "en" => "en_us".to_string(),
        _ => format!("{wanted}_{wanted}"),
    };
    let find = |test: &dyn Fn(String) -> bool| {
        let mut items = items.iter();
        items.find(|item| test(tag_key(language_of(item))))
    };
    find(&|key| key == wanted)
        .or_else(|| find(&|key| key == usual))
        .or_else(|| find(&|key| key.starts_with(&variant)))
        .or_else(|| find(&|key| wanted.starts_with(&format!("{key}_"))))
}

/// The dictionary to download for a language, see [`find_language`].
pub fn find_download<'a>(index: &'a Index, language: &str) -> Option<&'a RemoteDictionary> {
    find_language(
        &index.dictionaries,
        |dictionary| &dictionary.language,
        language,
    )
}

/// The dictionaries that can be downloaded and are not there yet.
pub fn missing_dictionaries<'a>(
    index: &'a Index,
    available: &[AvailableDictionary],
) -> Vec<&'a RemoteDictionary> {
    let is_missing = |remote: &&RemoteDictionary| {
        let key = tag_key(&remote.language);
        !available
            .iter()
            .any(|other| tag_key(&other.language) == key)
    };
    index.dictionaries.iter().filter(is_missing).collect()
}

/// A loaded dictionary plus the words the user has added or ignored.
pub struct SpellChecker {
    dict: Dictionary,
    /// What was asked for, see [`SpellChecker::is_for`].
    requested: String,
    language: String,
    /// Where the dictionary came from, for status messages.
    source: String,
    /// File that "Add to Dictionary" appends to; `None` when the config
    /// directory can't be resolved (added words then last for the session).
    personal_path: Option<PathBuf>,
    /// Lowercased words ignored for the rest of the session ("Ignore All").
    ignored: HashSet<String>,
}

impl SpellChecker {
    /// Load the dictionary for a language, then layer the user's personal word list
    /// on top.
    pub fn load(config: &Config, language: &str) -> Result<Self, SpellError> {
        let is_configured = tag_key(language) == tag_key(&config.spell_language);
        let mut checker = match &config.spell_dictionary {
            Some(path) if is_configured => Self::from_dic_path(path, language)?,
            _ => Self::discover(config, language)?,
        };
        checker.requested = language.to_string();
        checker.personal_path = config.personal_dictionary_path();
        checker.load_personal_words();
        Ok(checker)
    }

    /// Whether this was loaded for the language.
    pub fn is_for(&self, language: &str) -> bool {
        self.requested == language
    }

    /// Ignore what another one, for another language, was told to.
    pub fn keep_ignoring(&mut self, other: SpellChecker) {
        self.ignored.extend(other.ignored);
    }

    /// Load an explicit `.dic` path, taking the `.aff` from beside it.
    pub fn from_dic_path(dic_path: &Path, language: &str) -> Result<Self, SpellError> {
        let aff = read_dictionary_file(&dic_path.with_extension("aff"))?;
        let dic = read_dictionary_file(dic_path)?;
        let source = dic_path.display().to_string();
        let encoding = encoding_of(&aff, &dic).ok_or_else(|| SpellError::Invalid {
            source: source.clone(),
            error: "unknown encoding".to_string(),
        })?;
        let (aff, dic) = (encoding.decode(&aff).0, encoding.decode(&dic).0);
        Self::from_str(&aff, &dic, language, &source)
    }

    /// Build a checker from dictionary contents already in memory.
    pub fn from_str(
        aff: &str,
        dic: &str,
        language: &str,
        source: &str,
    ) -> Result<Self, SpellError> {
        let dict = Dictionary::new(aff, dic).map_err(|error| SpellError::Invalid {
            source: source.to_string(),
            error: error.to_string(),
        })?;
        Ok(Self {
            dict,
            requested: language.to_string(),
            language: language.to_string(),
            source: source.to_string(),
            personal_path: None,
            ignored: HashSet::new(),
        })
    }

    /// Load the best of the available dictionaries.
    fn discover(config: &Config, language: &str) -> Result<Self, SpellError> {
        let available = available_dictionaries(config);
        match find_dictionary(&available, language) {
            Some(AvailableDictionary {
                language,
                path: Some(path),
            }) => Self::from_dic_path(path, language),
            #[cfg(feature = "bundled-dictionary")]
            Some(AvailableDictionary { path: None, .. }) => {
                Self::from_str(bundled::AFF, bundled::DIC, bundled::LANGUAGE, "bundled")
            }
            _ => Err(SpellError::NoDictionary {
                language: language.to_string(),
                dictionary_dir: config.dictionary_dir(),
            }),
        }
    }

    /// Add every word in the personal word list. Unreadable or malformed lines
    /// are skipped: a broken word list must not stop spell checking.
    fn load_personal_words(&mut self) {
        let Some(path) = self.personal_path.clone() else {
            return;
        };
        let Ok(contents) = fs::read_to_string(&path) else {
            return;
        };
        for line in contents.lines() {
            let word = line.trim();
            if word.is_empty() || word.starts_with('#') {
                continue;
            }
            let _ = self.dict.add(word);
        }
    }

    /// The language tag this checker was loaded for.
    pub fn language(&self) -> &str {
        &self.language
    }

    /// Where the dictionary came from, for status messages.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Teach the dictionary a word and append it to the personal word list.
    /// The word is always accepted in memory; the returned error only reports
    /// that persisting it failed.
    pub fn add_word(&mut self, word: &str) -> Result<(), String> {
        let word = normalize(word);
        let _ = self.dict.add(&word);
        let Some(path) = &self.personal_path else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|err| err.to_string())?;
        writeln!(file, "{word}").map_err(|err| err.to_string())
    }

    /// Take back [`SpellChecker::add_word`].
    pub fn remove_word(&mut self, word: &str) -> Result<(), String> {
        let word = normalize(word);
        self.dict.remove_stem(&word);
        let Some(path) = &self.personal_path else {
            return Ok(());
        };
        let contents = fs::read_to_string(path).map_err(|err| err.to_string())?;
        let mut lines: Vec<&str> = contents.lines().collect();
        if let Some(index) = lines.iter().rposition(|line| line.trim() == word) {
            lines.remove(index);
        }
        let contents: String = lines.iter().map(|line| format!("{line}\n")).collect();
        recovery::write_file(path, contents.as_bytes()).map_err(|err| err.to_string())
    }

    /// Skip a word for the rest of the session, without touching the
    /// dictionary on disk ("Ignore All").
    pub fn ignore_word(&mut self, word: &str) {
        self.ignored.insert(normalize(word).to_lowercase());
    }

    /// Take back [`SpellChecker::ignore_word`].
    pub fn stop_ignoring(&mut self, word: &str) {
        self.ignored.remove(&normalize(word).to_lowercase());
    }

    /// Whether `word` should be reported as a misspelling.
    pub fn is_misspelled(&self, word: &str) -> bool {
        let word = normalize(word);
        if word.chars().count() < MIN_WORD_LEN || self.ignored.contains(&word.to_lowercase()) {
            return false;
        }
        // A possessive of a word the dictionary knows: only nouns carry the `'s`
        // suffix flag, so "Pure's" or "FTML's" would otherwise be flagged even
        // though their stem is fine.
        let possessive = word.strip_suffix("'s").or_else(|| word.strip_suffix("'S"));
        // Acronyms are conventionally left alone, also several of them ("PDFs"): a
        // dictionary can't hold every FTML, HTML, or TUI a document mentions.
        let plural = word.strip_suffix('s').filter(|stem| stem.len() > 1);
        let is_acronym = |stem: &str| {
            // Some scripts have neither.
            stem.chars().any(char::is_uppercase) && !stem.chars().any(char::is_lowercase)
        };
        let mut stems = [Some(word.as_str()), possessive, plural]
            .into_iter()
            .flatten();
        if stems.any(is_acronym) {
            return false;
        }
        if self.dict.check(&word) || possessive.is_some_and(|stem| self.dict.check(stem)) {
            return false;
        }
        // English dictionaries have "cafe" and "naive" only.
        if is_same_language(&self.language, "en") {
            let plain: String = word.nfd().filter(|ch| !is_combining_mark(*ch)).collect();
            if plain != word && self.dict.check(&plain) {
                return false;
            }
        }
        // Only after the dictionary has had its say: a word with an interior
        // capital that isn't a known name (`camelCase`, `iPhone`) reads as an
        // identifier rather than a misspelling.
        !is_mixed_case(&word)
    }

    /// Corrections for a misspelled word, best first.
    pub fn suggest(&self, word: &str) -> Vec<String> {
        let mut out = Vec::new();
        self.dict.suggest(&normalize(word), &mut out);
        out.truncate(MAX_SUGGESTIONS);
        out
    }

    /// Every misspelling in a document that is being edited, in document order.
    ///
    /// Code and markup without an equivalent in the document model, such as HTML tags
    /// in Markdown, are skipped, as are URLs, e-mail addresses, file names, and
    /// identifiers (see [`is_prose_chunk`]).
    pub fn check_document(&self, document: &Document) -> Vec<Misspelling> {
        let mut found = Vec::new();
        self.check_leaves(document, None, &mut found);
        for index in 0..footnotes::all(document).len() {
            let content = footnote_document(document, index);
            self.check_leaves(&content, Some(index), &mut found);
        }
        found
    }

    fn check_leaves(
        &self,
        document: &Document,
        footnote: Option<usize>,
        found: &mut Vec<Misspelling>,
    ) {
        for (block_index, leaf) in tree_walk::enumerate_leaves(document).iter().enumerate() {
            let mut check = |text: &str, content: &[InlineContent], cell| {
                for (start, word) in self.check_text(text, content) {
                    found.push(Misspelling {
                        footnote,
                        path: leaf.path.clone(),
                        cell,
                        block_index,
                        start,
                        end: start + word.len(),
                        word,
                    });
                }
            };
            if matches!(leaf.kind, ParaKind::CodeBlock { .. }) {
                continue;
            }
            if !matches!(leaf.kind, ParaKind::Table) {
                let text = tree_walk::leaf_plain_text(document, &leaf.path);
                if !text.is_empty() {
                    check(&text, &tree_walk::leaf_inline(document, &leaf.path), None);
                }
            } else if let BlockType::Table { rows } = tree_walk::leaf_block_type(document, leaf) {
                for (y, row) in rows.iter().enumerate() {
                    for (x, cell) in row.cells.iter().enumerate() {
                        check(&cell.to_plain_text(), &cell.content, Some((y, x)));
                    }
                }
            }
        }
    }

    fn check_text(&self, text: &str, content: &[InlineContent]) -> Vec<(usize, String)> {
        let code = code_ranges(content);
        let raw = find::raw_ranges(content, 0);
        let mut masked = text.as_bytes().to_vec();
        for range in code.iter().chain(&raw) {
            if let Some(bytes) = masked.get_mut(range.clone()) {
                bytes.fill(b' ');
            }
        }
        let masked = String::from_utf8(masked).unwrap_or_default();
        words(&masked)
            .into_iter()
            .filter(|(start, word)| {
                // The rest of a word, such as the plural of a name in code.
                let end = start + word.len();
                let touches = |code: &Range<usize>| code.end == *start || code.start == end;
                !code.iter().any(touches) && self.is_misspelled(word)
            })
            .map(|(start, word)| (start, word.to_string()))
            .collect()
    }
}

fn read_dictionary_file(path: &Path) -> Result<Vec<u8>, SpellError> {
    fs::read(path).map_err(|error| SpellError::Unreadable {
        path: path.to_path_buf(),
        error: error.to_string(),
    })
}

/// The encoding of a dictionary, which the `.aff` file has the name of. `None` if it is
/// an unknown one.
fn encoding_of(aff: &[u8], dic: &[u8]) -> Option<&'static Encoding> {
    let name = String::from_utf8_lossy(aff).lines().find_map(|line| {
        let name = line.trim_start_matches('\u{feff}').strip_prefix("SET")?;
        name.starts_with(char::is_whitespace)
            .then(|| name.trim().to_lowercase())
    });
    let Some(name) = name else {
        let is_utf8 = [aff, dic].iter().all(|text| str::from_utf8(text).is_ok());
        // Without a name it is Latin-1 according to Hunspell.
        return Some(if is_utf8 { UTF_8 } else { WINDOWS_1252 });
    };
    // Hunspell has names of its own for these.
    let name = match name.as_str() {
        "tis620-2533" => "tis-620",
        name => name.strip_prefix("microsoft-").unwrap_or(name),
    };
    Encoding::for_label(name.as_bytes())
}

/// The complete dictionaries (`.dic` and `.aff`) in `dir`. Both the flat
/// (`dir/en_US.dic`) and per-language (`dir/en_US/en_US.dic`) layouts are recognized.
fn dictionaries_in(dir: &Path) -> Vec<AvailableDictionary> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                return Some(path.join(format!("{}.dic", entry.file_name().to_str()?)));
            }
            (path.extension()? == "dic").then_some(path)
        })
        .collect();
    paths.sort();
    paths
        .into_iter()
        .filter(|dic| dic.is_file() && dic.with_extension("aff").is_file())
        .filter_map(|dic| {
            let language = dic.file_stem()?.to_str()?.to_string();
            // Rules for hyphenation look the same.
            (!language.starts_with("hyph_")).then_some(AvailableDictionary {
                language,
                path: Some(dic),
            })
        })
        .collect()
}

/// The English name of the language, if it is a common one.
fn language_name(tag: &str) -> Option<&'static str> {
    const NAMES: [(&str, &str); 41] = [
        ("af", "Afrikaans"),
        ("ar", "Arabic"),
        ("bg", "Bulgarian"),
        ("br", "Breton"),
        ("ca", "Catalan"),
        ("cs", "Czech"),
        ("cy", "Welsh"),
        ("da", "Danish"),
        ("de", "German"),
        ("el", "Greek"),
        ("en", "English"),
        ("eo", "Esperanto"),
        ("es", "Spanish"),
        ("et", "Estonian"),
        ("eu", "Basque"),
        ("fa", "Persian"),
        ("fr", "French"),
        ("ga", "Irish"),
        ("gl", "Galician"),
        ("he", "Hebrew"),
        ("hr", "Croatian"),
        ("hu", "Hungarian"),
        ("id", "Indonesian"),
        ("is", "Icelandic"),
        ("it", "Italian"),
        ("ko", "Korean"),
        ("lt", "Lithuanian"),
        ("lv", "Latvian"),
        ("nb", "Norwegian Bokmål"),
        ("nl", "Dutch"),
        ("nn", "Norwegian Nynorsk"),
        ("pl", "Polish"),
        ("pt", "Portuguese"),
        ("ro", "Romanian"),
        ("ru", "Russian"),
        ("sk", "Slovak"),
        ("sl", "Slovenian"),
        ("sr", "Serbian"),
        ("sv", "Swedish"),
        ("tr", "Turkish"),
        ("uk", "Ukrainian"),
    ];
    let mut names = NAMES.iter();
    names
        .find(|(language, _)| is_same_language(language, tag))
        .map(|(_, name)| *name)
}

/// How many files to remember the language of.
const MAX_REMEMBERED: usize = 1000;

/// The languages picked for documents, in a file with a line for each: the language, a
/// space, and the path. The most recent one is last.
pub struct LanguageMemory {
    path: PathBuf,
}

impl LanguageMemory {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// `~/.local/state/pure/languages`, honoring `XDG_STATE_HOME`.
    pub fn default_path() -> Option<PathBuf> {
        Some(recovery::state_directory()?.join("languages"))
    }

    fn lines(&self) -> Vec<String> {
        let content = fs::read_to_string(&self.path).unwrap_or_default();
        content.lines().map(str::to_string).collect()
    }

    pub fn get(&self, document: &Path) -> Option<String> {
        let document = recovery::identity(document);
        self.lines().iter().rev().find_map(|line| {
            let (language, path) = line.split_once(' ')?;
            (Path::new(path) == document).then(|| language.to_string())
        })
    }

    pub fn set(&self, document: &Path, language: &str) -> io::Result<()> {
        let document = recovery::identity(document);
        let Some(document) = document.to_str().filter(|path| !path.contains('\n')) else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        let mut lines = self.lines();
        lines.retain(|line| {
            line.split_once(' ')
                .is_some_and(|(_, path)| path != document)
        });
        lines.push(format!("{language} {document}"));
        lines.drain(..lines.len().saturating_sub(MAX_REMEMBERED));
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        recovery::write_file(&self.path, (lines.join("\n") + "\n").as_bytes())
    }
}

/// Directories searched for dictionaries after the user's own and the bundled
/// one: `$DICPATH` (as Hunspell reads it) plus the conventional system
/// locations on Linux, macOS, and Homebrew installs.
fn system_dictionary_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = env::var_os("DICPATH")
        .map(|paths| env::split_paths(&paths).collect())
        .unwrap_or_default();
    dirs.extend(
        [
            "/usr/share/hunspell",
            "/usr/local/share/hunspell",
            "/opt/homebrew/share/hunspell",
            "/usr/share/myspell",
            "/usr/share/myspell/dicts",
            "/Library/Spelling",
            "/System/Library/Spelling",
        ]
        .into_iter()
        .map(PathBuf::from),
    );
    if let Some(home) = dirs::home_dir() {
        dirs.push(home.join("Library").join("Spelling"));
        dirs.push(home.join(".local").join("share").join("hunspell"));
    }
    dirs
}

/// Byte ranges of inline code within the text.
fn code_ranges(content: &[InlineContent]) -> Vec<Range<usize>> {
    fn walk(content: &[InlineContent], mut offset: usize, found: &mut Vec<Range<usize>>) {
        for item in content {
            let end = offset + item.text_len();
            match item {
                InlineContent::Text(run) if run.style.code => found.push(offset..end),
                InlineContent::Link { content, .. } => walk(content, offset, found),
                _ => {}
            }
            offset = end;
        }
    }

    let mut found = Vec::new();
    walk(content, 0, &mut found);
    found
}

/// Every spell-checkable word in `text`, as `(byte offset, word)`.
fn words(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    for (chunk_start, chunk) in whitespace_chunks(text) {
        if !is_prose_chunk(chunk) {
            continue;
        }
        for (offset, word) in chunk_words(chunk) {
            out.push((chunk_start + offset, word));
        }
    }
    out
}

/// Split `text` on whitespace, keeping each chunk's byte offset.
fn whitespace_chunks(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = None;
    for (index, ch) in text.char_indices() {
        if ch.is_whitespace() {
            if let Some(from) = start.take() {
                out.push((from, &text[from..index]));
            }
        } else if start.is_none() {
            start = Some(index);
        }
    }
    if let Some(from) = start {
        out.push((from, &text[from..]));
    }
    out
}

/// Whether a whitespace-delimited chunk is prose worth checking, as opposed to
/// something no dictionary can vouch for: a URL, an e-mail address, a path, a
/// file name, a version number, a hashtag, or a `snake_case` identifier.
fn is_prose_chunk(chunk: &str) -> bool {
    if chunk.contains("://") || chunk.contains(['@', '_', '\\']) {
        return false;
    }
    let chunk = chunk.trim_start_matches(['(', '[', '{', '"', '\'', '“', '„', '‘', '«', '*']);
    // `get` rather than a slice: a chunk can start with a multi-byte character,
    // and slicing four bytes into one of those would panic.
    if chunk
        .get(..4)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("www."))
    {
        return false;
    }
    // "~/docs", "/etc", "./run", "src/bin/pure", but not "and/or".
    if chunk.starts_with(['~', '/', '#', '$'])
        || chunk.starts_with("./")
        || chunk.starts_with("../")
        || chunk.matches('/').count() > 1
    {
        return false;
    }
    // ".ftml" and "--help"
    let is_followed_by_letter = |prefix| matches!(chunk.strip_prefix(prefix), Some(rest) if rest.starts_with(char::is_alphanumeric));
    if is_followed_by_letter(".") || is_followed_by_letter("--") {
        return false;
    }
    // A dot *between* two alphanumerics marks a domain, file name, or version
    // ("example.com", "app.rs", "1.2") — unlike the dot that ends a sentence.
    let chars: Vec<char> = chunk.chars().collect();
    !chars.windows(3).any(|window| {
        window[1] == '.' && window[0].is_alphanumeric() && window[2].is_alphanumeric()
    })
}

/// Words inside one chunk: runs of letters, with apostrophes allowed between
/// them ("don't", "we’ll") but never leading or trailing ("dogs'" → "dogs").
/// Whatever has digits in it is not a word ("2nd", "16px", "mp3").
fn chunk_words(chunk: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut word_end = 0;
    let mut has_digits = false;
    // The space ends the last word.
    for (index, ch) in chunk.char_indices().chain([(chunk.len(), ' ')]) {
        let is_part = start.is_some() && (is_combining_mark(ch) || ch == SOFT_HYPHEN);
        if ch.is_alphanumeric() || is_part {
            has_digits |= ch.is_numeric();
            start.get_or_insert(index);
            word_end = index + ch.len_utf8();
        } else if is_apostrophe(ch) && start.is_some() {
            // Keep the word open: it only stays part of it if a letter follows,
            // which `word_end` decides.
        } else if let Some(from) = start.take()
            && !std::mem::take(&mut has_digits)
        {
            out.push((from, &chunk[from..word_end]));
        }
    }
    out
}

fn is_apostrophe(ch: char) -> bool {
    ch == '\'' || ch == '\u{2019}'
}

/// Only visible where a line is broken.
const SOFT_HYPHEN: char = '\u{ad}';

/// The way words are written in dictionaries: with ASCII apostrophes, without soft
/// hyphens, and with accents as part of the letters.
fn normalize(word: &str) -> String {
    word.nfc()
        .filter(|ch| *ch != SOFT_HYPHEN)
        .map(|ch| if is_apostrophe(ch) { '\'' } else { ch })
        .collect()
}

/// Whether a word has an interior capital (`camelCase`, `iPhone`) — the shape
/// of an identifier rather than a misspelled word.
fn is_mixed_case(word: &str) -> bool {
    word.chars()
        .zip(word.chars().skip(1))
        .any(|(prev, next)| prev.is_lowercase() && next.is_uppercase())
}

/// A single-line excerpt of the paragraph holding `misspelling`, at most `width`
/// columns wide, for showing the word in context.
pub fn document_context(
    document: &Document,
    misspelling: &Misspelling,
    width: usize,
) -> ContextWindow {
    let text = misspelling.text(document);
    context_window(&text, misspelling.start, misspelling.end, width)
}

/// A single-line excerpt of `text` around the word at `start..end`, at most
/// `width` columns wide, with `…` marking either trimmed end.
pub fn context_window(text: &str, start: usize, end: usize, width: usize) -> ContextWindow {
    let start = start.min(text.len());
    let end = end.clamp(start, text.len());
    let word_chars = text[start..end].chars().count();
    // Room for the word itself plus context on both sides, never less than the
    // word and an ellipsis on each side.
    let budget = width.max(word_chars + 2).saturating_sub(word_chars + 2);
    let before_budget = budget / 2;
    let after_budget = budget - before_budget;

    let mut left = start;
    for _ in 0..before_budget {
        match text[..left].chars().next_back() {
            Some(ch) => left -= ch.len_utf8(),
            None => break,
        }
    }
    let mut right = end;
    for _ in 0..after_budget {
        match text[right..].chars().next() {
            Some(ch) => right += ch.len_utf8(),
            None => break,
        }
    }

    let mut window = String::new();
    if left > 0 {
        window.push('…');
    }
    window.push_str(&one_line(&text[left..start]));
    let word_start = window.len();
    window.push_str(&one_line(&text[start..end]));
    let word_end = window.len();
    window.push_str(&one_line(&text[end..right]));
    if right < text.len() {
        window.push('…');
    }
    ContextWindow {
        text: window,
        word_start,
        word_end,
    }
}

/// Flatten hard breaks and tabs to spaces so an excerpt stays on one row. Every
/// replacement is one byte for one byte, so offsets into the result still line
/// up with the source.
fn one_line(text: &str) -> String {
    text.chars()
        .map(|ch| {
            if ch.is_control() || ch == '\t' {
                ' '
            } else {
                ch
            }
        })
        .collect()
}

#[cfg(test)]
#[path = "spell_tests.rs"]
mod spell_tests;
