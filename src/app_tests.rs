//! Format routing tests for load/save: extension detection plus full
//! save → reload round-trips through each supported writer/parser.

use std::io::Cursor;

use super::*;

/// All span text in a document, concatenated, for content assertions that
/// don't care about exact structure or styling. Styled spans carry their text
/// in child spans, so this recurses.
fn doc_text(document: &Document) -> String {
    fn push_span(out: &mut String, span: &tdoc::Span) {
        out.push_str(&span.text);
        for child in &span.children {
            push_span(out, child);
        }
    }

    let mut out = String::new();
    for paragraph in &document.paragraphs {
        for span in paragraph.content() {
            push_span(&mut out, span);
        }
    }
    out
}

/// Save `document` under a temp file with `extension`, reload it, and return
/// the reloaded document together with the format `load_document` detected.
///
/// The file name carries a per-call counter: tests run in parallel, and two of
/// them round-tripping the same extension would otherwise race on one path.
fn save_then_load(extension: &str, document: Document) -> (Document, DocumentFormat) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);

    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("pure_roundtrip_test_{id}.{extension}"));
    let _ = fs::remove_file(&path);

    let format = DocumentFormat::from_path(&path).expect("known extension");
    let mut app = App::new(document, Some(path.clone()), format, None);
    app.set_interactive(false);
    app.save().expect("save document");

    let reloaded = load_document(&path).expect("reload document");
    let _ = fs::remove_file(&path);
    (reloaded.document, reloaded.format)
}

#[test]
fn from_path_detects_every_format() {
    let cases = [
        ("notes.md", DocumentFormat::Markdown),
        ("notes.markdown", DocumentFormat::Markdown),
        ("page.html", DocumentFormat::Html),
        ("page.htm", DocumentFormat::Html),
        ("PAGE.HTML", DocumentFormat::Html),
        ("capsule.gmi", DocumentFormat::Gemini),
        ("capsule.gemini", DocumentFormat::Gemini),
        ("doc.ftml", DocumentFormat::Ftml),
        ("DOC.FTML", DocumentFormat::Ftml),
    ];
    for (name, expected) in cases {
        assert_eq!(
            DocumentFormat::from_path(Path::new(name)).ok(),
            Some(expected),
            "extension mapping for {name}"
        );
    }
}

#[test]
fn from_path_rejects_unknown_or_missing_extensions() {
    for name in ["README", "notes.txt", "archive.tar.gz"] {
        assert!(
            DocumentFormat::from_path(Path::new(name)).is_err(),
            "{name} should not map to a format"
        );
    }
}

#[test]
fn html_round_trips_through_save_and_load() {
    let source =
        parse(Cursor::new("<h1>Title</h1><p>Hello <b>bold</b> world.</p>")).expect("parse source");

    let (reloaded, format) = save_then_load("html", source);

    assert_eq!(format, DocumentFormat::Html);
    let text = doc_text(&reloaded);
    assert!(text.contains("Title"), "heading survived: {text:?}");
    assert!(text.contains("Hello"), "body survived: {text:?}");
    assert!(text.contains("bold"), "inline run survived: {text:?}");

    // HTML can express inline styles, so bold should survive as a style.
    let has_bold = reloaded
        .paragraphs
        .iter()
        .flat_map(|paragraph| paragraph.content().iter())
        .any(|span| span.style == InlineStyle::Bold);
    assert!(has_bold, "bold styling survived the round-trip");
}

/// The document used for the rule/definition-list round-trips: a rule between
/// two paragraphs, and a two-item definition list.
fn rules_and_definitions_document() -> Document {
    tdoc::markdown::parse(Cursor::new(
        "Intro\n\n---\n\nCoffee\n: A black hot drink.\n\nTea\n: A leaf infusion.\n\nOutro\n",
    ))
    .expect("parse markdown")
}

/// All term and definition text of every definition list in the document.
fn definition_text(document: &Document) -> Vec<(Vec<String>, Vec<String>)> {
    document
        .paragraphs
        .iter()
        .flat_map(|p| p.definition_items())
        .map(|item| {
            let terms = item
                .terms
                .iter()
                .map(|spans| spans.iter().map(|s| s.text.clone()).collect())
                .collect();
            let definitions = item
                .definition
                .iter()
                .map(|p| p.content().iter().map(|s| s.text.clone()).collect())
                .collect();
            (terms, definitions)
        })
        .collect()
}

#[test]
fn rules_and_definition_lists_round_trip_through_markdown_and_html() {
    // Gemtext has neither an `<hr>` nor a `<dl>` equivalent, and FTML is covered
    // separately below — these are the two formats that express both in full.
    for extension in ["md", "html"] {
        let (reloaded, _) = save_then_load(extension, rules_and_definitions_document());

        let rules = reloaded
            .paragraphs
            .iter()
            .filter(|p| p.paragraph_type() == ParagraphType::HorizontalRule)
            .count();
        assert_eq!(rules, 1, "the rule survived .{extension}");

        assert_eq!(
            definition_text(&reloaded),
            vec![
                (
                    vec!["Coffee".to_string()],
                    vec!["A black hot drink.".to_string()]
                ),
                (
                    vec!["Tea".to_string()],
                    vec!["A leaf infusion.".to_string()]
                ),
            ],
            "terms and definitions survived .{extension}"
        );

        let text = doc_text(&reloaded);
        assert!(
            text.contains("Intro") && text.contains("Outro"),
            "the surrounding paragraphs survived .{extension}: {text:?}"
        );
    }
}

/// Strict FTML has no thematic-break element and no `<dl>`, so `tdoc`'s FTML
/// writer deliberately drops a rule and flattens a definition list into plain
/// paragraphs (see `tdoc`'s `ftml::writer::should_skip` /
/// `write_flattened_definition_list`). That is upstream behavior, not something
/// Pure can round-trip — this test pins down exactly how much is lost, so the
/// day FTML grows the elements the loss shows up here as a change.
#[test]
fn ftml_loses_rules_and_flattens_definition_lists() {
    let (reloaded, format) = save_then_load("ftml", rules_and_definitions_document());
    assert_eq!(format, DocumentFormat::Ftml);

    assert!(
        !reloaded
            .paragraphs
            .iter()
            .any(|p| p.paragraph_type() == ParagraphType::HorizontalRule),
        "FTML has no thematic break, so the rule is dropped"
    );
    assert!(
        definition_text(&reloaded).is_empty(),
        "FTML has no <dl>, so the list is flattened away"
    );

    // The *text* still survives: every term and definition comes back as an
    // ordinary paragraph, so saving as FTML costs structure, never content.
    let text = doc_text(&reloaded);
    for expected in [
        "Intro",
        "Coffee",
        "A black hot drink.",
        "Tea",
        "A leaf infusion.",
        "Outro",
    ] {
        assert!(text.contains(expected), "{expected:?} survived: {text:?}");
    }
}

#[test]
fn gemini_round_trips_through_save_and_load() {
    let source =
        parse(Cursor::new("<h1>Title</h1><p>A plain paragraph.</p>")).expect("parse source");

    let (reloaded, format) = save_then_load("gmi", source);

    assert_eq!(format, DocumentFormat::Gemini);
    let text = doc_text(&reloaded);
    assert!(text.contains("Title"), "heading survived: {text:?}");
    assert!(text.contains("plain paragraph"), "body survived: {text:?}");
}

/// A one-item definition list: "Coffee" / "A hot drink." — four words, wherever
/// it is placed.
fn sample_definition_list() -> tdoc::Paragraph {
    tdoc::paragraph::Paragraph::DefinitionList {
        items: vec![tdoc::paragraph::DefinitionItem {
            terms: vec![vec![tdoc::Span::new_text("Coffee")]],
            definition: vec![
                tdoc::paragraph::Paragraph::new_text()
                    .with_content(vec![tdoc::Span::new_text("A hot drink.")]),
            ],
        }],
    }
}

fn document_of(paragraphs: Vec<tdoc::Paragraph>) -> Document {
    Document {
        paragraphs,
        ..Document::new()
    }
}

/// The status bar's word count has to reach into a definition list explicitly —
/// its text is in neither `content()` nor `children()` — and has to keep doing so
/// wherever the list is nested.
#[test]
fn definition_list_words_are_counted_wherever_the_list_sits() {
    use tdoc::paragraph::{DefinitionItem, Paragraph};

    let cases: Vec<(&str, Document)> = vec![
        ("top level", document_of(vec![sample_definition_list()])),
        (
            "inside a quote",
            document_of(vec![
                Paragraph::new_quote().with_children(vec![sample_definition_list()]),
            ]),
        ),
        (
            "inside a list item",
            document_of(vec![
                Paragraph::new_unordered_list().with_entries(vec![vec![sample_definition_list()]]),
            ]),
        ),
    ];
    for (where_, doc) in cases {
        assert_eq!(
            count_words(&doc),
            4,
            "a term and its definition count {where_}"
        );
    }

    // A definition holds whole paragraphs, so a list can nest inside one.
    let nested = document_of(vec![Paragraph::DefinitionList {
        items: vec![DefinitionItem {
            terms: vec![vec![tdoc::Span::new_text("Outer")]],
            definition: vec![sample_definition_list()],
        }],
    }]);
    assert_eq!(count_words(&nested), 5, "the outer term counts too");
}

/// A definition holds full paragraphs, so anything can sit inside one — and the
/// word count has to follow it there. Tables used to count zero words anywhere,
/// which a definition list made reachable in the middle of ordinary prose.
#[test]
fn words_inside_tables_and_nested_checklists_are_counted() {
    let table = tdoc::markdown::parse(Cursor::new(
        "| A | B |\n| --- | --- |\n| one two | three |\n",
    ))
    .expect("parse table");
    assert_eq!(count_words(&table), 5, "header and body cells both count");

    // Checklist items nest items rather than paragraphs, so the walk recurses on
    // the item type; before, only the first level of nesting was counted.
    let checklist = tdoc::markdown::parse(Cursor::new(
        "- [ ] one\n    - [ ] two\n        - [ ] three four\n",
    ))
    .expect("parse checklist");
    assert_eq!(count_words(&checklist), 4, "nesting counts at every depth");
}

/// A file that cannot be parsed must be refused. Opening it as an empty document
/// under its own path would let the next save wipe it.
#[test]
fn unparseable_file_is_refused_and_leaves_the_open_document_alone() {
    let path = std::env::temp_dir().join(format!("pure_unparseable_{}.md", std::process::id()));
    let source = "---\ntitle: a: b\n---\n\nPrecious text\n";
    fs::write(&path, source).expect("write fixture");

    let error = load_document(&path).expect_err("invalid front matter must be refused");
    assert!(error.to_string().contains("failed to parse"), "{error}");

    let open = document_of(vec![
        tdoc::Paragraph::new_text().with_content(vec![tdoc::Span::new_text("Already open")]),
    ]);
    let mut app = App::new(open, None, DocumentFormat::Ftml, None);
    app.set_interactive(false);
    app.open_file(path.clone());
    assert_eq!(app.file_path, None, "the failed file must not be adopted");
    assert_eq!(doc_text(app.display.editor().document()), "Already open");
    assert_eq!(fs::read_to_string(&path).expect("read back"), source);
    let _ = fs::remove_file(&path);
}

/// Write `source` to a temporary Markdown file and open it.
fn open_markdown(name: &str, source: &str) -> (App, PathBuf) {
    open_file(name, "md", source)
}

fn open_file(name: &str, extension: &str, source: &str) -> (App, PathBuf) {
    let path = std::env::temp_dir().join(format!("pure_{name}_{}.{extension}", std::process::id()));
    fs::write(&path, source).expect("write fixture");
    let loaded = load_document(&path).expect("load fixture");
    let mut app = App::new(loaded.document, Some(path.clone()), loaded.format, None);
    app.set_source(loaded.source);
    app.set_file_content(loaded.content);
    app.set_interactive(false);
    (app, path)
}

/// Put the cursor into the first leaf that contains `needle`, right in front of it.
fn move_to(app: &mut App, needle: &str) {
    let document = app.display.editor().document();
    let position = rutle::tree_walk::leaf_paths(document)
        .into_iter()
        .find_map(|path| {
            let offset = rutle::tree_walk::leaf_plain_text(document, &path).find(needle)?;
            Some(rutle::DocumentPosition::at(path, offset))
        })
        .unwrap_or_else(|| panic!("no paragraph contains {needle:?}"));
    app.display.editor_mut().set_cursor(position);
}

/// Open a Markdown file with content Pure knows nothing about, and type into some
/// of its paragraphs. The result is saved after every round, so each one builds on
/// what the previous one wrote.
#[test]
fn saving_markdown_keeps_everything_that_was_not_edited() {
    let source = "\
---
title:   X   # comment
---

Title
=====

<!-- toc -->

```rust
fn main() {}
```

First

<details>

* One
* Two

Second
";
    let (mut app, path) = open_markdown("splice", source);
    let read = || fs::read_to_string(&path).expect("read back");

    app.save().expect("save without edits");
    assert_eq!(read(), source);

    for text in ["First", "Second"] {
        move_to(&mut app, text);
        app.insert_char('X');
        app.save().expect("save edit");
    }
    let edited = source
        .replace("First", "XFirst")
        .replace("Second", "XSecond");
    assert_eq!(read(), edited);

    // Undoing all edits restores the document, and with it the file.
    while app.display.editor_mut().undo() {}
    app.save().expect("save after undo");
    assert_eq!(read(), source);

    // Another format starts from scratch, and so does the way back.
    let html = path.with_extension("html");
    app.save_as(html.clone());
    assert!(
        fs::read_to_string(&html)
            .expect("read HTML")
            .contains("<html")
    );
    app.save_as(path.clone());
    assert!(read().contains("# Title\n"), "{}", read());

    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(&html);
}

/// Editing one list item, with all that Pure does to the document around it,
/// must not touch the others.
#[test]
fn saving_markdown_keeps_list_items_that_were_not_edited() {
    let source = "\
*   One *with* style
*   Two
    + Nested
    + Other

> 1) Quoted
>    lazy text
> 2) Last

- [X] Task
";
    let (mut app, path) = open_markdown("list_items", source);

    move_to(&mut app, "ested");
    app.insert_paragraph_break();
    app.save().expect("save split item");
    let split = source.replace("    + Nested\n", "    + N\n    + ested\n");
    assert_eq!(fs::read_to_string(&path).expect("read back"), split);

    move_to(&mut app, "Last");
    app.insert_paragraph_break();
    app.save().expect("save split item");
    let split = split.replace("> 2) Last", "> 2)\n> 3) Last");
    assert_eq!(fs::read_to_string(&path).expect("read back"), split);

    move_to(&mut app, "Task");
    app.insert_char('A');
    app.save().expect("save task");
    let split = split.replace("Task", "ATask");
    assert_eq!(fs::read_to_string(&path).expect("read back"), split);
    let _ = fs::remove_file(&path);
}

/// Markup that has no equivalent in Pure survives in paragraphs that are edited.
#[test]
fn saving_markdown_keeps_unknown_markup_in_edited_paragraphs() {
    let source = "\
> [!NOTE]
> An ![image](a.png \"Title\") and <kbd>Ctrl</kbd><!-- why? -->[^1].

<details>
<summary>More</summary>

Hidden

</details>

[^1]: Foot *note*.
";
    let (mut app, path) = open_markdown("unknown_markup", source);

    move_to(&mut app, " and");
    app.insert_char('s');
    move_to(&mut app, "Ctrl");
    app.insert_char('^');
    move_to(&mut app, "note");
    app.insert_char('k');
    app.save().expect("save edited paragraphs");
    let edited = source
        .replace("\") and", "\")s and")
        .replace("Ctrl", "^Ctrl")
        .replace("*note*", "k*note*");
    assert_eq!(fs::read_to_string(&path).expect("read back"), edited);

    // What is typed next to an HTML block does not become a part of it.
    move_to(&mut app, "<details>");
    app.insert_char('X');
    // A tag goes away as a whole.
    move_to(&mut app, "<kbd>");
    app.display.editor_mut().delete_forward().expect("delete");
    app.save().expect("save again");
    let edited = edited
        .replace("<details>", "X\n\n<details>")
        .replace("<kbd>", "");
    assert_eq!(fs::read_to_string(&path).expect("read back"), edited);
    let _ = fs::remove_file(&path);
}

/// Saving an HTML page must not touch anything but the text that was edited.
#[test]
fn saving_html_keeps_everything_that_was_not_edited() {
    let source = "\
<!DOCTYPE html>
<html lang=\"de\">
<head><title>Title</title><style>p { color: red }</style></head>
<body class=\"page\">
  <div id=\"main\">
    <h1 id=\"top\">Heading</h1>
    <p class=\"lead\">Text with an <img src=\"a.png\" alt=\"image\" width=\"3\"/>.</p>
    <ul class=\"todo\">
      <li><input type=\"checkbox\" checked> Done</li>
      <li><input type=\"checkbox\"> Open</li>
    </ul>
  </div>
  <script>if (a < b) { run(\"<p>\") }</script>
</body>
</html>
";
    let (mut app, path) = open_file("page", "html", source);
    app.save().expect("save unchanged page");
    assert_eq!(fs::read_to_string(&path).expect("read back"), source);

    move_to(&mut app, "with");
    app.insert_char('X');
    move_to(&mut app, "Open");
    app.insert_char('Y');
    app.save().expect("save edited page");
    let edited = source.replace("with", "Xwith").replace("Open", "YOpen");
    assert_eq!(fs::read_to_string(&path).expect("read back"), edited);

    // The next round builds on what was saved.
    move_to(&mut app, "ading");
    app.insert_paragraph_break();
    app.save().expect("save split heading");
    // The tag stays with the half that has more of the text.
    let split = edited.replace(
        "<h1 id=\"top\">Heading</h1>",
        "<h1>He</h1>\n    <h1 id=\"top\">ading</h1>",
    );
    assert_eq!(fs::read_to_string(&path).expect("read back"), split);
    let _ = fs::remove_file(&path);
}
