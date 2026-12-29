//! User-journey scenarios for writing and maintaining documents.
//!
//! Every test drives the real [`App`] through key, mouse, and paste events and
//! asserts the behavior a writer would expect.
//!
//! Tests marked `#[ignore]` describe known problems and fail today; the reason
//! names the issue where there is one. Drop the attribute with the fix. Run
//! them with `cargo test --lib scenario_tests -- --ignored`.

use std::io::Cursor;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Position;
use ratatui::style::{Color, Modifier};
use tdoc::{Document, ParagraphType, markdown};

use super::TestApp;
use crate::app::{
    App, DocumentFormat, LoadedDocument, load_document, load_document_with, serialize_document,
};
use crate::config::Config;
use crate::images;
use crate::menu_bar::MENU_BAR;
use crate::recovery::Recovery;

const CTRL_SHIFT: KeyModifiers = KeyModifiers::CONTROL.union(KeyModifiers::SHIFT);

// ----- helpers -------------------------------------------------------------

fn parse(source: &str) -> Document {
    markdown::parse(Cursor::new(source)).expect("parse markdown")
}

fn app(source: &str) -> TestApp {
    TestApp::new(72, 24, parse(source))
}

/// The document as Markdown, the way saving would write it.
fn text(app: &TestApp) -> String {
    let mut out = Vec::new();
    markdown::write(&mut out, app.app.document()).expect("write markdown");
    String::from_utf8(out).expect("utf-8")
}

fn types(app: &TestApp) -> Vec<ParagraphType> {
    let paragraphs = &app.app.document().paragraphs;
    paragraphs.iter().map(|p| p.paragraph_type()).collect()
}

fn status(app: &TestApp) -> String {
    app.buffer_lines().last().expect("status bar").clone()
}

fn screen_contains(app: &TestApp, needle: &str) -> bool {
    app.buffer_lines().iter().any(|line| line.contains(needle))
}

fn paste(app: &mut TestApp, content: &str) {
    app.event(Event::Paste(content.to_string()));
}

fn mouse(app: &mut TestApp, kind: MouseEventKind, column: u16, row: u16, modifiers: KeyModifiers) {
    app.event(Event::Mouse(MouseEvent {
        kind,
        column,
        row,
        modifiers,
    }));
}

/// A fresh path in the temp dir that no parallel test shares.
fn temp_file(extension: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let name = format!("pure_scenario_{}_{id}.{extension}", std::process::id());
    std::env::temp_dir().join(name)
}

fn open(path: &PathBuf) -> App {
    let loaded = load_document(path).expect("load");
    let mut app = App::new(
        loaded.document,
        Some(path.clone()),
        loaded.format,
        loaded.message,
    );
    app.set_source(loaded.source);
    app.set_file_content(loaded.content);
    app.set_interactive(false);
    app
}

/// Open a Markdown file holding `source`, save it untouched, return the result.
fn resave(source: &str) -> String {
    let path = temp_file("md");
    std::fs::write(&path, source).expect("write fixture");
    open(&path).save().expect("save");
    let saved = std::fs::read_to_string(&path).expect("read back");
    let _ = std::fs::remove_file(&path);
    saved
}

/// Opening and saving without an edit must leave the file alone.
#[track_caller]
fn assert_resave_keeps(source: &str) {
    assert_eq!(resave(source), source, "saving rewrote an untouched file");
}

/// Open a menu and click one of its items.
fn choose(app: &mut TestApp, menu: char, item: &str) {
    app.key_with(KeyCode::Char(menu), KeyModifiers::ALT);
    let (column, row) = find(app, item);
    app.click(column, row);
}

/// Copy the first word of the document's first paragraph, then move to the
/// start of the next block.
fn copy_first_word_and_enter_next_block(app: &mut TestApp) {
    app.key_with(KeyCode::Right, CTRL_SHIFT);
    app.ctrl('c');
    app.key(KeyCode::Down);
    app.key(KeyCode::Home);
}

// ----- not losing work -----------------------------------------------------

#[test]
fn quitting_a_clean_document_is_immediate() {
    let mut app = app("text\n");
    app.ctrl('q');
    assert!(app.app.should_quit());
}

#[test]
fn quitting_with_unsaved_changes_asks_first() {
    let mut app = app("text\n");
    app.type_text("x");
    app.ctrl('q');
    assert!(!app.app.should_quit(), "quit without asking");
    assert!(screen_contains(&app, "Save changes to"));

    app.key(KeyCode::Esc);
    assert!(!app.app.should_quit());
    assert_eq!(text(&app), "xtext\n");

    app.ctrl('q');
    app.key(KeyCode::Char('d'));
    assert!(app.app.should_quit());
}

#[test]
fn quitting_can_save_first() {
    let path = temp_file("md");
    let mut app = TestApp::with_path(72, 24, parse("text\n"), path.clone());
    app.type_text("x");
    app.ctrl('q');
    app.key(KeyCode::Enter);
    let saved = path.exists();
    let _ = std::fs::remove_file(&path);
    assert!(saved);
    assert!(app.app.should_quit());
}

#[test]
fn untitled_documents_are_markdown() {
    let new = LoadedDocument::untitled();
    let started = TestApp::with_app(
        72,
        24,
        App::new(new.document, None, new.format, new.message),
    );
    let mut replaced = app("text\n");
    replaced.ctrl('n');

    for mut app in [started, replaced] {
        app.type_text("x");
        app.key(KeyCode::F(4));
        app.type_text("Note");
        app.key(KeyCode::Enter);
        assert_eq!(text(&app), "x[^1]\n\n[^1]: Note\n");
    }
}

#[test]
fn quitting_an_untitled_document_asks_for_a_name() {
    let mut app = TestApp::untitled(72, 24, Document::new());
    app.type_text("x");
    app.ctrl('q');
    app.key(KeyCode::Char('s'));
    assert!(screen_contains(&app, "Save As"));
    app.key(KeyCode::Esc);
    assert!(!app.app.should_quit());

    let path = temp_file("md");
    app.ctrl('q');
    app.key(KeyCode::Char('s'));
    app.type_text(&path.display().to_string());
    app.key(KeyCode::Enter);
    let saved = path.exists();
    let _ = std::fs::remove_file(&path);
    assert!(saved);
    assert!(app.app.should_quit());
}

#[test]
fn a_failed_save_does_not_quit() {
    let path = PathBuf::from("/nonexistent-pure-dir/x.md");
    let mut app = TestApp::with_path(72, 24, parse("text\n"), path);
    app.type_text("x");
    app.ctrl('q');
    app.key(KeyCode::Char('s'));
    assert!(status(&app).contains("Save failed"));
    assert!(!app.app.should_quit());
}

#[test]
fn a_file_that_fails_to_parse_is_not_opened() {
    let source = "<h1>Broken<p>x</h2>";
    let path = temp_file("ftml");
    std::fs::write(&path, source).expect("write fixture");
    assert!(load_document(&path).is_err(), "opened a broken file");
    let after = std::fs::read_to_string(&path).expect("read back");
    let _ = std::fs::remove_file(&path);
    assert_eq!(after, source);
}

#[test]
fn saving_does_not_silently_overwrite_external_changes() {
    let path = temp_file("md");
    std::fs::write(&path, "original\n").expect("write fixture");
    let mut app = open(&path);
    std::fs::write(&path, "pulled from git, longer than before\n").expect("external edit");
    let _ = app.save();
    let after = std::fs::read_to_string(&path).expect("read back");
    assert_eq!(after, "pulled from git, longer than before\n");

    // Only an explicit answer overwrites the file; later saves don't ask again.
    let press = |app: &mut App, ch| {
        let key = KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE);
        app.handle_event(Event::Key(key)).expect("handle key");
    };
    press(&mut app, 'o');
    let after = std::fs::read_to_string(&path).expect("read back");
    assert_eq!(after, "original\n");
    press(&mut app, 'x');
    app.save().expect("save again");
    let after = std::fs::read_to_string(&path).expect("read back");
    let _ = std::fs::remove_file(&path);
    assert_eq!(after, "xoriginal\n");
}

#[test]
fn saving_a_new_document_does_not_replace_a_file_created_meanwhile() {
    let path = temp_file("md");
    let mut app = open(&path);
    std::fs::write(&path, "created meanwhile\n").expect("external edit");
    app.save().expect("save");
    let after = std::fs::read_to_string(&path).expect("read back");
    let _ = std::fs::remove_file(&path);
    assert_eq!(after, "created meanwhile\n");
}

#[test]
fn failed_save_as_keeps_the_previous_file() {
    let path = temp_file("md");
    let mut app = TestApp::with_path(120, 24, parse("text\n"), path.clone());
    app.key_with(KeyCode::Char('f'), KeyModifiers::ALT);
    for _ in 0..3 {
        app.key(KeyCode::Down);
    }
    app.key(KeyCode::Enter);
    assert!(screen_contains(&app, "Save As"));
    for _ in 0..path.display().to_string().chars().count() {
        app.key(KeyCode::Backspace);
    }
    app.type_text("/nonexistent-pure-dir/x.md");
    app.key(KeyCode::Enter);
    assert!(status(&app).contains("Save failed"));
    app.ctrl('s');
    let saved = path.exists();
    let _ = std::fs::remove_file(&path);
    assert!(saved, "Ctrl+S no longer reaches the original file");
}

/// The path of a fixture as terminals paste it when dropping the file.
fn dropped(fixture: &str) -> String {
    let path = std::fs::canonicalize(fixture).expect("fixture exists");
    path.display().to_string()
}

#[test]
fn dropping_a_file_opens_it() {
    let mut app = app("text\n");
    paste(&mut app, &dropped("tests/fixtures/beta.md"));
    assert!(screen_contains(&app, "Hello from the beta fixture"));
}

#[test]
fn pasting_a_relative_path_inserts_it() {
    let mut app = app("text\n");
    paste(&mut app, "tests/fixtures/beta.md");
    assert_eq!(text(&app), "tests/fixtures/beta.mdtext\n");
}

#[test]
fn dropping_a_file_can_save_first() {
    let path = temp_file("md");
    let mut app = TestApp::with_path(72, 24, parse("text\n"), path.clone());
    app.type_text("x");
    paste(&mut app, &dropped("tests/fixtures/beta.md"));
    assert!(screen_contains(&app, "beta.md?"));
    app.key(KeyCode::Char('s'));
    let saved = std::fs::read_to_string(&path).expect("read back");
    let _ = std::fs::remove_file(&path);
    assert_eq!(saved, "<p>xtext</p>\n");
    assert!(screen_contains(&app, "Hello from the beta fixture"));
}

#[test]
fn a_failed_save_keeps_the_document_when_dropping_a_file() {
    let path = PathBuf::from("/nonexistent-pure-dir/x.md");
    let mut app = TestApp::with_path(72, 24, parse("text\n"), path);
    app.type_text("x");
    paste(&mut app, &dropped("tests/fixtures/beta.md"));
    app.key(KeyCode::Char('s'));
    assert!(status(&app).contains("Save failed"));
    assert_eq!(text(&app), "xtext\n");
}

#[test]
fn starting_a_new_document_can_save_an_untitled_one_first() {
    let mut app = TestApp::untitled(72, 24, parse("text\n"));
    app.type_text("x");
    app.ctrl('n');
    app.key(KeyCode::Char('s'));
    assert!(screen_contains(&app, "Save As"));
    app.key(KeyCode::Esc);

    // Giving up on the name also gives up on the new document.
    let path = temp_file("md");
    app.ctrl('s');
    app.type_text(&path.display().to_string());
    app.key(KeyCode::Enter);
    assert_eq!(text(&app), "xtext\n");

    app.type_text("y");
    app.ctrl('n');
    app.key(KeyCode::Char('s'));
    let saved = std::fs::read_to_string(&path).expect("read back");
    let _ = std::fs::remove_file(&path);
    assert_eq!(saved, "xytext\n");
    assert!(app.app.file_path().is_none());
}

#[test]
fn undoing_every_edit_makes_the_document_clean() {
    let mut app = app("text\n");
    app.type_text("x");
    app.ctrl('z');
    assert_eq!(text(&app), "text\n");
    assert!(!app.app.is_dirty());
    app.ctrl('y');
    assert!(app.app.is_dirty());
}

#[test]
fn keys_without_effect_do_not_mark_the_document_dirty() {
    let mut app = app("text\n");
    app.key(KeyCode::Backspace);
    assert_eq!(text(&app), "text\n");
    assert!(!app.app.is_dirty());
}

// ----- Markdown survives open + save ---------------------------------------

#[test]
fn common_markdown_is_left_untouched() {
    for source in [
        "# Title\n\nBody with **bold**, _italic_, ~~strike~~ and `code`.\n",
        "- [x] done\n- [ ] open\n",
        "```\na\n\n  indented\n```\n",
        "[`foo()`](api.md#foo) and <https://example.com>\n",
        "``a ` b``\n",
        "## Setup {#setup}\n",
    ] {
        assert_resave_keeps(source);
    }
}

#[test]
fn code_block_language_survives() {
    assert_resave_keeps("```rust\nfn main() {}\n```\n");
}

#[test]
fn deep_headings_survive() {
    assert_resave_keeps("#### Options\n\n##### Flags\n");
}

#[test]
fn images_survive() {
    assert_resave_keeps("![Diagram](img/a.png)\n");
}

#[test]
fn linked_badges_survive_repeated_saves() {
    let once = resave("[![Build](b.svg)](https://ci.example)\n");
    assert_eq!(
        resave(&once),
        once,
        "the second save changed the file again"
    );
}

#[test]
fn fences_inside_code_blocks_survive() {
    let source = "````\n```\nx\n```\n````\n";
    assert_eq!(parse(&resave(source)), parse(source));
}

#[test]
fn escaped_pipes_in_tables_survive() {
    let source = "| A |\n|---|\n| a \\| b |\n";
    assert_eq!(parse(&resave(source)), parse(source));
}

#[test]
fn table_alignment_survives() {
    let saved = resave("| A | B |\n|:--|--:|\n| 1 | 2 |\n");
    assert!(saved.contains("-:|"), "{saved}");
}

#[test]
fn html_comments_survive() {
    assert_resave_keeps("Text\n\n<!-- markdownlint-disable -->\n\nMore\n");
}

#[test]
fn inline_html_survives() {
    assert_resave_keeps("Press <kbd>Ctrl</kbd> now.\n");
}

#[test]
fn footnotes_survive() {
    let saved = resave("Claim.[^1]\n\n[^1]: Source.\n");
    assert!(saved.contains("[^1]: Source."), "{saved}");
}

#[test]
fn github_alerts_survive() {
    let saved = resave("> [!NOTE]\n> Careful.\n");
    assert!(saved.starts_with("> [!NOTE]\n"), "{saved}");
    for source in [
        "> [!NOTE]\n> Careful.\n>\n> - a\n",
        "> [!NOTE]\n>\n> Careful.\n",
        "> [!NOTE]\n> - a\n",
        "> [!NOTE]\n",
        "- > [!TIP]\n  > a\n",
        "> [!question]\n> a\n",
        "> [!tip] A title\n> a\n",
    ] {
        assert_resave_keeps(source);
    }
}

#[test]
fn ordered_list_start_number_survives() {
    assert_resave_keeps("5. five\n6. six\n");
}

#[test]
fn link_titles_survive() {
    assert_resave_keeps("[a](https://example.com \"Title\")\n");
}

#[test]
fn line_breaks_inside_paragraphs_survive() {
    assert_resave_keeps("One sentence per line.\nKeeps diffs small.\n");
}

#[test]
fn identifiers_are_not_escaped() {
    assert_resave_keeps("Set snake_case_name to 2.\n");
}

// ----- pasting -------------------------------------------------------------

#[test]
fn pasting_into_a_code_block_keeps_indentation_and_blank_lines() {
    let mut app = app("```\nfoo\n```\n");
    app.key(KeyCode::End);
    paste(&mut app, "\n  x = 1\n\n\ty = 2");
    assert_eq!(text(&app), "```\nfoo\n  x = 1\n\n\ty = 2\n```\n");
}

#[test]
fn pasted_carriage_returns_become_line_breaks() {
    // xterm, VTE (GNOME Terminal), and tmux send CR for every line break.
    let mut app = app("start\n");
    app.key(KeyCode::End);
    paste(&mut app, "\rone\rtwo");
    assert_eq!(text(&app), "start\\\none\\\ntwo\n");
}

#[test]
fn pasted_windows_line_endings_become_single_line_breaks() {
    let mut app = app("```\nfoo\n```\n");
    app.key(KeyCode::End);
    paste(&mut app, "\r\none\r\n\r\ntwo");
    assert_eq!(text(&app), "```\nfoo\none\n\ntwo\n```\n");
}

#[test]
fn code_pasted_with_carriage_returns_shows_separate_lines() {
    let mut app = app("```\nfoo\n```\n");
    app.key(KeyCode::End);
    paste(&mut app, "\rbar\rbaz");
    let rows = app.buffer_lines();
    assert!(rows.iter().any(|row| row.trim() == "bar"), "{rows:?}");
}

#[test]
fn pasted_blank_lines_start_new_paragraphs() {
    let mut app = app("p\n");
    app.key(KeyCode::End);
    paste(&mut app, "\n\ntwo\n\nthree");
    assert_eq!(app.app.document().paragraphs.len(), 3, "{}", text(&app));

    app.ctrl('z');
    assert_eq!(text(&app), "p\n", "a paste is a single edit");
}

#[test]
fn single_line_breaks_stay_inside_the_pasted_paragraph() {
    let mut app = app("start end\n");
    app.key_with(KeyCode::Right, KeyModifiers::CONTROL);
    paste(&mut app, " a\nb\n \n\nc");
    assert_eq!(text(&app), "start a\\\nb\n\nc end\n");
}

#[test]
fn pasting_a_word_into_a_code_block_stays_in_the_block() {
    let mut app = app("name here\n\n```\ncode\n```\n");
    copy_first_word_and_enter_next_block(&mut app);
    app.ctrl('v');
    assert_eq!(text(&app), "name here\n\n```\nnamecode\n```\n");
}

#[test]
fn pasting_a_word_into_a_heading_stays_in_the_heading() {
    let mut app = app("name here\n\n# Head\n");
    copy_first_word_and_enter_next_block(&mut app);
    app.ctrl('v');
    assert_eq!(text(&app), "name here\n\n# nameHead\n");
}

#[test]
fn pasting_into_a_heading_keeps_formatting_and_further_paragraphs() {
    let mut app = app("**one**\n\ntwo\n\n# Head\n");
    app.key_with(KeyCode::Down, KeyModifiers::SHIFT);
    app.key_with(KeyCode::End, KeyModifiers::SHIFT);
    app.ctrl('c');
    app.key(KeyCode::Down);
    app.key(KeyCode::Home);
    app.key(KeyCode::Right);
    app.ctrl('v');
    assert_eq!(text(&app), "**one**\n\ntwo\n\n# H**one**\n\ntwoead\n");
}

#[test]
fn pasting_a_word_into_a_list_item_stays_in_the_item() {
    let mut app = app("name here\n\n- item\n");
    copy_first_word_and_enter_next_block(&mut app);
    app.ctrl('v');
    assert_eq!(text(&app), "name here\n\n- nameitem\n");
}

#[test]
fn duplicating_a_code_line_keeps_one_block() {
    let mut app = app("```\nl1\nl2\n```\n");
    app.key_with(KeyCode::Down, KeyModifiers::SHIFT);
    app.ctrl('c');
    app.key(KeyCode::End);
    app.ctrl('v');
    assert_eq!(types(&app), [ParagraphType::CodeBlock], "{}", text(&app));
}

// ----- code blocks and tables ----------------------------------------------

#[test]
fn ctrl_j_adds_a_line_to_a_code_block() {
    let mut app = app("```\nfoo\n```\n");
    app.key(KeyCode::End);
    app.ctrl('j');
    app.type_text("bar");
    assert_eq!(text(&app), "```\nfoo\nbar\n```\n");
}

#[test]
#[ignore = "Enter in the middle of code splits the block"]
fn enter_inside_a_code_block_adds_a_line() {
    let mut app = app("```\nabcd\n```\n");
    app.key(KeyCode::Right);
    app.key(KeyCode::Right);
    app.key(KeyCode::Enter);
    assert_eq!(text(&app), "```\nab\ncd\n```\n");
}

#[test]
#[ignore = "converting several lines to code creates one block per line"]
fn converting_a_selection_to_code_creates_one_block() {
    let mut app = app("a\n\nb\n\nc\n");
    for _ in 0..2 {
        app.key_with(KeyCode::Down, KeyModifiers::SHIFT);
    }
    app.key_with(KeyCode::End, KeyModifiers::SHIFT);
    app.key(KeyCode::Esc);
    app.key(KeyCode::Char('6'));
    assert_eq!(types(&app), [ParagraphType::CodeBlock], "{}", text(&app));
}

#[test]
fn typing_at_the_end_of_a_long_code_line_is_visible() {
    let mut app = app(&format!("```\n{}\n```\n", "x".repeat(100)));
    app.key(KeyCode::End);
    app.type_text("QQQ");
    assert!(screen_contains(&app, "QQQ"));
}

#[test]
fn long_code_lines_scroll_with_the_cursor() {
    let digits: String = (0..10).map(|n| n.to_string().repeat(10)).collect();
    let mut app = app(&format!("text\n\n```\n{digits}\nshort\n```\n"));
    let row = |app: &TestApp| {
        let y = app.buffer_lines().iter().position(|l| l.contains("222"));
        y.expect("code line") as u16
    };
    let y = row(&app);
    let line = |app: &TestApp| app.buffer_lines()[y as usize].trim().to_string();
    assert!(line(&app).starts_with("000"), "{}", line(&app));
    assert!(line(&app).ends_with('›'), "{}", line(&app));

    app.key(KeyCode::Down);
    app.key(KeyCode::End);
    assert!(line(&app).starts_with('‹'), "{}", line(&app));
    assert!(line(&app).ends_with("999"), "{}", line(&app));
    let cursor = app.cursor_position().expect("cursor");
    assert_eq!(cursor.y, y);

    // Clicks hit the character that is shown.
    app.click(cursor.x - 1, y);
    app.type_text("X");
    assert!(text(&app).contains("99X9\n"), "{}", text(&app));

    app.key(KeyCode::Home);
    assert!(line(&app).starts_with("000"), "{}", line(&app));
    app.key(KeyCode::End);
    app.key(KeyCode::Down);
    assert!(line(&app).starts_with("000"), "{}", line(&app));
}

#[test]
fn writing_can_continue_below_a_final_table() {
    let mut app = app("| A |\n|---|\n| 1 |\n");
    app.key(KeyCode::PageDown);
    app.key(KeyCode::Enter);
    app.type_text("after");
    assert!(text(&app).ends_with("|\n\nafter\n"), "{}", text(&app));
}

#[test]
fn ctrl_p_starts_a_paragraph_below_a_table() {
    let source = "| A   |\n|-----|\n| 1   |\n\ntext\n";
    let mut app = app(source);
    app.ctrl('p');
    app.type_text("new");
    let expected = source.replace("text", "new\n\ntext");
    assert_eq!(text(&app), expected);
    app.ctrl('z');
    app.ctrl('z');
    assert_eq!(text(&app), source);
}

#[test]
fn typing_in_a_table_says_how_to_edit_it() {
    let mut app = app("| A |\n|---|\n| 1 |\n\ntext\n");
    let before = text(&app);
    app.type_text("z");
    assert!(status(&app).contains("read-only here, press F2"));
    app.app.handle_event(Event::Paste("z".into())).unwrap();
    assert_eq!(text(&app), before);
    assert!(!app.app.is_dirty());
}

#[test]
fn tables_can_be_deleted() {
    let source = "above\n\n| A   |\n|-----|\n| 1   |\n\nbelow\n";
    for (downs, key) in [(1, KeyCode::Delete), (2, KeyCode::Backspace)] {
        let mut app = app(source);
        for _ in 0..downs {
            app.key(KeyCode::Down);
        }
        app.key(KeyCode::Home);
        app.key(key);
        assert_eq!(text(&app), "above\n\nbelow\n");
        app.ctrl('z');
        assert_eq!(text(&app), source);
    }
}

#[test]
fn tables_at_the_start_of_list_items_work() {
    let mut app = app("- | A |\n  |---|\n  | needle |\n- text\n");
    let lines = app.buffer_lines();
    assert!(
        lines.iter().any(|line| line.contains("• │ A")),
        "{lines:#?}"
    );
    app.ctrl('f');
    app.type_text("needle");
    assert!(screen_contains(&app, "1 of 1"));
    app.key(KeyCode::Esc);
    app.key(KeyCode::F(2));
    assert!(screen_contains(&app, "Edit Table"));
    app.key(KeyCode::Esc);
    app.key(KeyCode::Delete);
    assert_eq!(text(&app), "- text\n");
}

#[test]
fn backspace_on_a_table_deletes_the_text_above() {
    let source = "above\n\n| A   |\n|-----|\n| 1   |\n\nbelow\n";
    let mut app = app(source);
    app.key(KeyCode::Down);
    app.key(KeyCode::Backspace);
    assert_eq!(text(&app), source.replace("above", "abov"));
    for _ in "abov".chars() {
        app.key(KeyCode::Backspace);
    }
    // The empty paragraph is deleted from the table.
    app.key(KeyCode::Down);
    app.key(KeyCode::Backspace);
    assert_eq!(text(&app), source.replace("above\n\n", ""));
}

#[test]
fn cursor_is_at_the_corner_of_a_table() {
    let mut app = app("above\n\n| A |\n|---|\n| 1 |\n");
    app.key(KeyCode::Down);
    let position = app.cursor_position().unwrap();
    let line = &app.buffer_lines()[position.y as usize];
    assert_eq!(line.chars().nth(position.x as usize), Some('┌'));
}

#[test]
fn a_table_that_is_the_whole_document_can_be_deleted() {
    let mut app = app("| A |\n|---|\n| 1 |\n");
    app.key(KeyCode::Delete);
    app.type_text("new");
    assert_eq!(text(&app), "new\n");
}

#[test]
fn there_is_one_blank_line_around_tables() {
    let app = app("above\n\n| A |\n|---|\n| 1 |\n\nbelow\n");
    let lines = app.buffer_lines();
    let row = |needle| lines.iter().position(|line| line.contains(needle)).unwrap();
    assert_eq!(row("┌"), row("above") + 2);
    assert_eq!(row("below"), row("└") + 2);
}

#[test]
fn table_cells_can_be_edited() {
    let mut app = app("| A | B |\n|---|---|\n| 1 | 2 |\n\ntext\n");
    app.key(KeyCode::F(2));
    assert!(screen_contains(&app, "Edit Table"));
    app.key(KeyCode::Down);
    app.key(KeyCode::Tab);
    app.type_text(" **new**");
    app.key_with(KeyCode::Down, KeyModifiers::ALT);
    app.type_text("last");
    app.ctrl('s');
    assert_eq!(
        text(&app),
        "| A   | B         |\n|-----|-----------|\n| 1   | 2 **new** |\n|     | last      |\n\ntext\n"
    );
    app.ctrl('z');
    assert!(!app.app.is_dirty());
}

#[test]
fn editing_a_table_keeps_the_alignment() {
    let mut app = markdown_app("| A | B |\n|:--|--:|\n| 1 | 2 |\n");
    app.key(KeyCode::F(2));
    app.type_text("x");
    app.ctrl('s');
    assert_eq!(text(&app), "| Ax  | B   |\n|:----|----:|\n| 1   | 2   |\n");
}

#[test]
fn aligned_columns_are_shown_that_way() {
    let app = markdown_app(
        "| None | Left | Center | Right |\n|---|:--|:-:|--:|\n| 1 | 2 | 34 | **5** 6 |\n",
    );
    assert!(
        screen_contains(&app, "│ 1    │ 2    │   34   │   5 6 │"),
        "{:#?}",
        app.buffer_lines()
    );
}

#[test]
fn columns_can_be_aligned() {
    let source = "| Name | B |\n|------|---|\n| 1 | 2 |\n";
    for (presses, label, cell, rule) in [
        (1, "Column: left", "│ 1     │", "|:-----|-----|"),
        (2, "Column: center", "│   1   │", "|:----:|-----|"),
        (3, "Column: right", "│     1 │", "|-----:|-----|"),
    ] {
        let saved = edit_file("md", source, |app| {
            app.key(KeyCode::F(2));
            assert!(!screen_contains(app, "Column:"));
            for _ in 0..presses {
                app.ctrl('l');
            }
            assert!(screen_contains(app, label));
            assert!(screen_contains(app, cell), "{:#?}", app.buffer_lines());
            app.ctrl('s');
        });
        assert!(saved.contains(rule), "{saved}");
    }
}

#[test]
fn columns_are_only_aligned_in_markdown() {
    let mut app = app("| A |\n|---|\n| 1 |\n");
    app.key(KeyCode::F(2));
    app.ctrl('l');
    assert!(status(&app).contains("only be aligned in Markdown"));
    assert!(!screen_contains(&app, "Column:"));
}

#[test]
fn canceling_leaves_the_table_alone() {
    let mut app = app("| A |\n|---|\n| 1 |\n");
    app.key(KeyCode::F(2));
    app.type_text("x");
    app.ctrl('d');
    app.key(KeyCode::Esc);
    assert!(!app.app.is_dirty());
}

#[test]
fn tables_can_be_inserted() {
    let mut app = app("above\n\nbelow\n");
    app.key(KeyCode::End);
    choose(&mut app, 'i', "Table...");
    for cell in ["A", "B", "1", "2", "3", "4"] {
        app.type_text(cell);
        app.key(KeyCode::Tab);
    }
    app.ctrl('d');
    app.ctrl('s');
    assert_eq!(
        text(&app),
        "above\n\n| A   | B   |\n|-----|-----|\n| 1   | 2   |\n| 3   | 4   |\n\nbelow\n"
    );
}

#[test]
fn tables_are_inserted_at_the_cursor() {
    // The source, how far to go down and right, and the result.
    for (source, down, right, expected) in [
        ("one\n\ntwo\n", 1, 0, "one\n\nTABLE\n\ntwo\n"),
        ("one\n\ntwo\n", 0, 0, "TABLE\n\none\n\ntwo\n"),
        ("one\n\ntwo\n", 0, 1, "o\n\nTABLE\n\nne\n\ntwo\n"),
        ("one\n\ntwo\n", 0, 3, "one\n\nTABLE\n\ntwo\n"),
        // The cursor stops twice where the style changes.
        ("o**ne**\n", 0, 3, "o**n**\n\nTABLE\n\n**e**\n"),
        ("- one\n- two\n", 0, 0, "TABLE\n\n- one\n- two\n"),
        ("- one\n- two\n", 0, 1, "- one\n- two\n\nTABLE\n"),
        ("- one\n- two\n", 1, 0, "- one\n- two\n\nTABLE\n"),
    ] {
        let mut app = app(source);
        for _ in 0..down {
            app.key(KeyCode::Down);
        }
        app.key(KeyCode::Home);
        for _ in 0..right {
            app.key(KeyCode::Right);
        }
        let before = text(&app);
        app.key(KeyCode::F(2));
        app.type_text("A");
        app.ctrl('s');
        let result = text(&app);
        let table: Vec<_> = result
            .lines()
            .filter(|line| line.starts_with('|'))
            .collect();
        assert_eq!(result.replace(&table.join("\n"), "TABLE"), expected);
        assert!(status(&app).contains("Table"), "{}", status(&app));
        app.ctrl('z');
        assert_eq!(text(&app), before);
    }
}

#[test]
fn a_table_can_be_the_whole_document() {
    let mut app = app("");
    app.key(KeyCode::F(2));
    app.type_text("A");
    app.ctrl('s');
    assert!(text(&app).starts_with("| A "));
}

// ----- selecting, moving, formatting ---------------------------------------

#[test]
fn typing_over_a_multi_paragraph_selection_undoes_in_one_step() {
    let mut app = app("one\n\ntwo\n\nthree\n");
    for _ in 0..2 {
        app.key_with(KeyCode::Down, KeyModifiers::SHIFT);
    }
    app.type_text("X");
    assert_eq!(text(&app), "Xthree\n");
    app.ctrl('z');
    assert_eq!(text(&app), "one\n\ntwo\n\nthree\n");
}

#[test]
fn left_collapses_a_selection_to_its_start() {
    let mut app = app("one two\n");
    app.key_with(KeyCode::Right, CTRL_SHIFT);
    app.key(KeyCode::Left);
    app.type_text("X");
    assert_eq!(text(&app), "Xone two\n");
}

#[test]
fn right_collapses_a_selection_to_its_end() {
    let mut app = app("one two\n");
    app.key(KeyCode::End);
    app.key_with(KeyCode::Left, CTRL_SHIFT);
    app.key(KeyCode::Right);
    app.type_text("X");
    assert_eq!(text(&app), "one twoX\n");
}

#[test]
fn ctrl_end_jumps_to_the_end_of_the_document() {
    let mut app = app("one\n\ntwo\n");
    app.key_with(KeyCode::End, KeyModifiers::CONTROL);
    app.type_text("X");
    assert_eq!(text(&app), "one\n\ntwoX\n");
    app.key_with(KeyCode::Home, KeyModifiers::CONTROL);
    app.type_text("Y");
    assert_eq!(text(&app), "Yone\n\ntwoX\n");
}

#[test]
fn everything_can_be_selected() {
    let ctrl_a = |app: &mut TestApp| app.key_with(KeyCode::Char('a'), CTRL_SHIFT);
    let shift_end = |app: &mut TestApp| app.key_with(KeyCode::End, CTRL_SHIFT);
    let menu = |app: &mut TestApp| {
        choose(app, 'e', "Select All");
    };
    for select in [ctrl_a as fn(&mut TestApp), shift_end, menu] {
        let mut app = app("one\n\n- two\n");
        select(&mut app);
        app.type_text("X");
        assert_eq!(text(&app), "X\n");
    }
}

#[test]
fn ctrl_shift_z_redoes() {
    for key in ['z', 'Z'] {
        let mut app = app("text\n");
        app.type_text("x");
        app.ctrl('z');
        app.key_with(KeyCode::Char(key), CTRL_SHIFT);
        assert_eq!(text(&app), "xtext\n");
    }
}

#[test]
fn ctrl_bracket_indents_as_documented() {
    for key in [']', '5'] {
        let mut app = app("- a\n- b\n");
        app.key(KeyCode::Down);
        app.ctrl(key);
        assert_ne!(text(&app), "- a\n- b\n");
    }
}

#[test]
fn bold_can_be_switched_on_before_typing() {
    let mut app = app("text\n");
    app.key(KeyCode::End);
    app.type_text(" ");
    app.key(KeyCode::Esc);
    app.key(KeyCode::Char('b'));
    app.type_text("new");
    assert_eq!(text(&app), "text **new**\n");
}

#[test]
fn linking_across_paragraphs_does_not_merge_them() {
    let mut app = app("one two\n\nthree four\n");
    app.key_with(KeyCode::Down, KeyModifiers::SHIFT);
    app.key_with(KeyCode::End, KeyModifiers::SHIFT);
    app.ctrl('k');
    app.key(KeyCode::Tab);
    app.type_text("https://example.com");
    app.key(KeyCode::Enter);
    assert_eq!(app.app.document().paragraphs.len(), 2, "{}", text(&app));
    assert_eq!(
        text(&app),
        "[one two](https://example.com)\n\n[three four](https://example.com)\n"
    );
    app.ctrl('z');
    assert_eq!(text(&app), "one two\n\nthree four\n");
}

#[test]
fn changing_a_link_url_keeps_its_formatting() {
    let mut app = app("[**bold** plain](https://example.com)\n");
    app.key(KeyCode::Right);
    app.ctrl('k');
    app.key(KeyCode::Tab);
    app.type_text("/new");
    app.key(KeyCode::Enter);
    assert_eq!(text(&app), "[**bold** plain](https://example.com/new)\n");
}

// ----- mouse, menus, display -----------------------------------------------

#[test]
fn clicking_outside_an_open_menu_closes_it() {
    let mut app = app("first\n\nsecond\n");
    app.key(KeyCode::Esc);
    assert!(screen_contains(&app, "Paragraph type"));
    let cursor = app.app.cursor();
    app.click(2, 2);
    assert!(!screen_contains(&app, "Paragraph type"));
    assert_eq!(app.app.cursor(), cursor);
}

/// The position of the first cell of `needle` on the screen.
fn find(app: &TestApp, needle: &str) -> (u16, u16) {
    for (y, line) in app.buffer_lines().iter().enumerate() {
        if let Some(byte) = line.find(needle) {
            return (line[..byte].chars().count() as u16, y as u16);
        }
    }
    panic!("{needle:?} is not on the screen");
}

#[test]
fn context_menu_items_can_be_clicked() {
    let mut app = app("text\n");
    app.key(KeyCode::Esc);
    let (x, y) = find(&app, "Paragraph type");
    app.click(x, y);
    assert!(screen_contains(&app, "Paragraph type"), "titles do nothing");
    let (x, y) = find(&app, "Heading 2");
    app.click(x, y);
    assert_eq!(text(&app), "## text\n");
    assert!(!screen_contains(&app, "Paragraph type"));

    // The end of the list is only visible after scrolling.
    app.key(KeyCode::Esc);
    for _ in 0..30 {
        if screen_contains(&app, "Edit Link") {
            break;
        }
        mouse(
            &mut app,
            MouseEventKind::ScrollDown,
            2,
            2,
            KeyModifiers::NONE,
        );
    }
    let (x, y) = find(&app, "Edit Link");
    app.click(x, y);
    assert!(screen_contains(&app, "Insert Link"));
}

#[test]
fn format_menu_shows_that_it_scrolls() {
    let mut small = app("text\n");
    small.key(KeyCode::Esc);
    assert!(screen_contains(&small, "▼ more"));
    assert!(!screen_contains(&small, "▲ more"));
    small.key(KeyCode::Up);
    assert!(screen_contains(&small, "Paste"));
    assert!(screen_contains(&small, "▲ more"));
    assert!(!screen_contains(&small, "▼ more"));

    let mut large = TestApp::new(72, 60, parse("text\n"));
    large.key(KeyCode::Esc);
    assert!(screen_contains(&large, "Paste"));
    assert!(!screen_contains(&large, "more"));
}

#[test]
fn menu_bar_items_can_be_clicked() {
    let mut app = app("text\n");
    app.type_text("x");
    app.key(KeyCode::F(10));
    let (x, y) = find(&app, "Edit");
    app.click(x, y);
    let (x, y) = find(&app, "Undo");
    app.click(x, y);
    assert_eq!(text(&app), "text\n");
    assert!(!screen_contains(&app, "Insert"));

    app.key(KeyCode::F(10));
    app.click(2, 10);
    assert!(!screen_contains(&app, "Insert"));
}

#[test]
fn pasting_with_an_open_menu_does_not_edit_the_document() {
    let mut app = app("text\n");
    app.key(KeyCode::Esc);
    paste(&mut app, "surprise");
    assert_eq!(text(&app), "text\n");
}

#[test]
fn shift_click_extends_the_selection() {
    let mut app = app("alpha beta gamma\n");
    let left = MouseButton::Left;
    app.click(2, 0);
    mouse(
        &mut app,
        MouseEventKind::Down(left),
        8,
        0,
        KeyModifiers::SHIFT,
    );
    mouse(
        &mut app,
        MouseEventKind::Up(left),
        8,
        0,
        KeyModifiers::SHIFT,
    );
    app.key(KeyCode::Delete);
    assert_eq!(text(&app), "beta gamma\n");
}

#[test]
fn dragging_past_the_bottom_scrolls() {
    let lines: Vec<String> = (0..60).map(|i| format!("line {i:02}\n")).collect();
    let mut app = app(&lines.join("\n"));
    let left = MouseButton::Left;
    mouse(
        &mut app,
        MouseEventKind::Down(left),
        2,
        0,
        KeyModifiers::NONE,
    );
    for _ in 0..10 {
        mouse(
            &mut app,
            MouseEventKind::Drag(left),
            2,
            23,
            KeyModifiers::NONE,
        );
    }
    assert!(!screen_contains(&app, "line 00"), "viewport did not move");

    // It goes on while the mouse is held still.
    for _ in 0..200 {
        app.app.on_tick();
    }
    app.draw();
    assert!(screen_contains(&app, "line 59"));
    mouse(
        &mut app,
        MouseEventKind::Up(left),
        2,
        23,
        KeyModifiers::NONE,
    );
    assert!(!app.app.on_tick(), "still scrolling");
    app.key(KeyCode::Delete);
    assert!(text(&app).starts_with('l') && text(&app).len() < 9);
}

#[test]
fn dragging_to_the_top_scrolls_back() {
    let lines: Vec<String> = (0..60).map(|i| format!("line {i:02}\n")).collect();
    let mut app = app(&lines.join("\n"));
    app.key_with(KeyCode::End, KeyModifiers::CONTROL);
    let left = MouseButton::Left;
    let none = KeyModifiers::NONE;
    mouse(&mut app, MouseEventKind::Down(left), 2, 10, none);
    mouse(&mut app, MouseEventKind::Drag(left), 2, 0, none);
    for _ in 0..200 {
        app.app.on_tick();
    }
    app.draw();
    assert!(screen_contains(&app, "line 00"));
    assert!(!app.app.on_tick(), "still scrolling at the top");
}

#[test]
fn partially_formatted_words_count_once() {
    let app = TestApp::new(100, 24, parse("bo**ld** word\n"));
    assert!(status(&app).contains("2 words"), "{}", status(&app));
}

#[test]
fn combining_accents_are_drawn() {
    let app = app("cafe\u{301}\n");
    assert!(screen_contains(&app, "cafe\u{301}"));
}

#[test]
fn joined_emoji_are_drawn_as_one() {
    let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}";
    let app = app(&format!("{family}|next\n"));
    // The emoji takes two cells, the second of which stays empty.
    assert!(screen_contains(&app, &format!("{family} |next")));
}

// ----- moving paragraphs ---------------------------------------------------

#[test]
fn alt_up_and_down_move_the_paragraph() {
    let mut app = app("one\n\ntwo\n\nthree\n");
    app.key(KeyCode::Right);
    app.key_with(KeyCode::Down, KeyModifiers::ALT);
    assert_eq!(text(&app), "two\n\none\n\nthree\n");

    // The cursor stays with the paragraph.
    app.type_text("X");
    assert_eq!(text(&app), "two\n\noXne\n\nthree\n");
    app.key_with(KeyCode::Up, KeyModifiers::ALT);
    assert_eq!(text(&app), "oXne\n\ntwo\n\nthree\n");

    app.ctrl('z');
    assert_eq!(text(&app), "two\n\noXne\n\nthree\n");
}

#[test]
fn selected_paragraphs_move_together() {
    let mut app = app("one\n\ntwo\n\nthree\n");
    app.key_with(KeyCode::Down, KeyModifiers::SHIFT);
    app.key_with(KeyCode::Down, KeyModifiers::ALT);
    assert_eq!(text(&app), "three\n\none\n\ntwo\n");
    app.key_with(KeyCode::Up, KeyModifiers::ALT);
    assert_eq!(text(&app), "one\n\ntwo\n\nthree\n");

    // There is nowhere left to go, so they have to stay in order.
    app.key_with(KeyCode::Up, KeyModifiers::ALT);
    assert_eq!(text(&app), "one\n\ntwo\n\nthree\n");
    assert!(!app.app.is_dirty());
}

// ----- link targets --------------------------------------------------------

/// A directory with a document and other files to link to.
fn linked_files(source: &str) -> (PathBuf, App) {
    let directory = temp_file("dir");
    std::fs::create_dir_all(directory.join("sub")).expect("create directory");
    std::fs::write(directory.join("other page.md"), "## Setup\n").expect("write");
    let path = directory.join("doc.md");
    std::fs::write(&path, source).expect("write");
    let app = open(&path);
    (directory, app)
}

#[test]
fn broken_links_are_listed() {
    let source = "# Intro\n\n[ok](#intro) [ok](other%20page.md#setup) [ok](sub) \
                  [ok](https://example.test)\n\n[bad](gone.md) [worse](#outro)\n\n\
                  [deep](other%20page.md#nope)\n";
    let (directory, app) = linked_files(source);
    let mut app = TestApp::with_app(72, 24, app);
    choose(&mut app, 'e', "Check Links");
    assert!(screen_contains(&app, "gone.md: no file gone.md"));
    assert!(screen_contains(&app, "#outro: no heading #outro"));
    assert!(screen_contains(&app, "no heading #nope in other page.md"));
    assert!(!screen_contains(&app, "#intro:"));

    // The link can be edited right away.
    app.type_text("outro");
    app.key(KeyCode::Enter);
    app.ctrl('k');
    app.key(KeyCode::Tab);
    app.ctrl('w');
    app.type_text("#i");
    assert!(screen_contains(&app, "#intro"));
    app.key(KeyCode::Tab);
    app.key(KeyCode::Enter);
    assert!(text(&app).contains("[worse](#intro)"), "{}", text(&app));
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn files_and_headings_are_completed_in_the_link_dialog() {
    let (directory, app) = linked_files("text\n");
    let mut app = TestApp::with_app(72, 24, app);
    app.ctrl('k');
    app.key(KeyCode::Tab);
    app.type_text("ot");
    app.key(KeyCode::Tab);
    app.type_text("#");
    app.key(KeyCode::Down);
    app.key(KeyCode::Enter);
    assert!(screen_contains(&app, "other%20page.md#setup"));
    app.key(KeyCode::Enter);
    assert!(text(&app).contains("(other%20page.md#setup)"));

    // A target that does not exist is saved, but not without a warning.
    app.ctrl('k');
    app.key(KeyCode::Tab);
    app.type_text("x");
    app.key(KeyCode::Enter);
    assert!(status(&app).contains("Broken link: no heading #setupx"));
    let _ = std::fs::remove_dir_all(directory);
}

// ----- document outline ----------------------------------------------------

#[test]
fn headings_can_be_listed_and_jumped_to() {
    let body = "text\n\n".repeat(20);
    let source = format!("# Manual\n\n{body}## Setup\n\n{body}### Linux\n\n{body}## Usage\n");
    let mut app = app(&source);
    app.ctrl('g');
    assert!(screen_contains(&app, "Manual"));
    assert!(
        screen_contains(&app, "    Linux"),
        "levels are not indented"
    );

    // The list starts at the current section.
    app.key(KeyCode::Down);
    app.key(KeyCode::Enter);
    app.type_text("X");
    assert!(text(&app).contains("## XSetup"));
    let (_, row) = find(&app, "XSetup");
    assert!(
        row < 6,
        "the section should be at the top, not in row {row}"
    );

    app.ctrl('g');
    app.type_text("usa");
    assert!(!screen_contains(&app, "Linux"));
    app.key(KeyCode::Enter);
    app.type_text("Y");
    assert!(text(&app).contains("## YUsage"));
}

#[test]
fn documents_without_headings_have_no_outline() {
    let mut app = app("text\n");
    app.ctrl('g');
    assert!(status(&app).contains("There are no headings"));
}

// ----- document properties -------------------------------------------------

/// Opens a file with `source`, runs `edit`, and returns what has been saved.
fn save_edited(extension: &str, source: &str, edit: impl FnOnce(&mut TestApp)) -> String {
    let path = temp_file(extension);
    std::fs::write(&path, source).expect("write");
    let mut app = TestApp::with_app(72, 24, open(&path));
    edit(&mut app);
    app.ctrl('s');
    let saved = std::fs::read_to_string(&path).expect("read back");
    let _ = std::fs::remove_file(&path);
    assert!(!app.app.is_dirty());
    saved
}

#[test]
fn document_properties_can_be_edited() {
    let source = "---\n# Keep this\ntitle:   Old\n---\n\nText\n";
    let saved = save_edited("md", source, |app| {
        choose(app, 'f', "Document Properties");
        assert!(screen_contains(app, "title"));
        app.type_text("er");
        app.key(KeyCode::Tab);
        app.type_text("draft");
        app.key(KeyCode::Tab);
        app.type_text("true");
        app.key(KeyCode::Enter);
        assert!(app.app.is_dirty());

        // It can be undone like any other edit.
        app.ctrl('z');
        assert!(!app.app.is_dirty());
        app.ctrl('y');
    });
    assert_eq!(
        saved,
        "---\n# Keep this\ntitle: Older\ndraft: true\n---\n\nText\n"
    );
}

#[test]
fn applying_unchanged_properties_is_no_edit() {
    let mut app = TestApp::with_app(72, 24, {
        let path = temp_file("md");
        std::fs::write(&path, "---\ntags:\n  - a\n---\n\nText\n").expect("write");
        let app = open(&path);
        let _ = std::fs::remove_file(&path);
        app
    });
    choose(&mut app, 'f', "Document Properties");
    assert!(screen_contains(&app, "[a]"));
    app.key(KeyCode::Enter);
    assert!(!app.app.is_dirty());
}

#[test]
fn problems_with_properties_are_shown_in_the_dialog() {
    let source = "---\n{a: 1, b: 2}\n---\n\nText\n";
    let saved = save_edited("md", source, |app| {
        choose(app, 'f', "Document Properties");
        app.type_text("2");
        app.key(KeyCode::Enter);
        assert!(screen_contains(app, "too complex"));
        app.key(KeyCode::Esc);
        assert!(!app.app.is_dirty());
    });
    assert_eq!(saved, source);
}

#[test]
fn properties_are_kept_when_saving_in_another_format() {
    let path = temp_file("md");
    let target = temp_file("html");
    std::fs::write(&path, "---\ntitle: A & B\n---\n\nText\n").expect("write");
    let mut app = TestApp::with_app(72, 24, open(&path));
    choose(&mut app, 'f', "Save As");
    for _ in 0..path.display().to_string().chars().count() {
        app.key(KeyCode::Backspace);
    }
    app.type_text(&target.display().to_string());
    app.key(KeyCode::Enter);
    let saved = std::fs::read_to_string(&target).expect("read back");
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&target);
    assert!(saved.contains("<title>A &amp; B</title>"), "{saved}");
}

#[test]
fn some_formats_have_no_properties() {
    let mut app = app("text\n");
    choose(&mut app, 'f', "Document Properties");
    assert!(status(&app).contains("Only .md, .adoc, and .html files"));
}

// ----- AsciiDoc ------------------------------------------------------------

#[test]
fn asciidoc_files_only_change_where_they_were_edited() {
    let source = "= Title\n:toc:\n\n// A comment\n[.lead]\nHello\n\n==== Deep\n\n* One\n* Two\n";
    assert_eq!(save_edited("adoc", source, |_| {}), source);
    let saved = save_edited("adoc", source, |app| {
        let (column, row) = find(app, "Hello");
        app.click(column, row);
        app.type_text("X");
        choose(app, 'f', "Document Properties");
        app.key(KeyCode::BackTab);
        app.key(KeyCode::Down);
        app.type_text("lang");
        app.key(KeyCode::Tab);
        app.type_text("en");
        app.key(KeyCode::Enter);
    });
    assert_eq!(
        saved,
        source
            .replace(":toc:\n", ":toc:\n:lang: en\n")
            .replace("Hello", "XHello")
    );
}

// ----- find and replace ----------------------------------------------------

#[test]
fn matches_can_be_found_and_replaced_one_by_one() {
    let mut app = app("# Cat\n\nA **cat** and a cat.\n\n- cat\n");
    app.ctrl('f');
    app.type_text("cat");
    assert!(screen_contains(&app, "1 of 4"));
    app.key(KeyCode::Up);
    assert!(screen_contains(&app, "4 of 4"));
    app.key(KeyCode::Enter);
    app.key(KeyCode::Enter);
    assert!(screen_contains(&app, "2 of 4"));

    app.key(KeyCode::Tab);
    app.type_text("dog");
    app.key(KeyCode::Enter);
    assert!(screen_contains(&app, "2 of 3"));
    app.key(KeyCode::Esc);
    assert_eq!(text(&app), "# Cat\n\nA **dog** and a cat.\n\n- cat\n");

    // The next match is still selected.
    app.type_text("cow");
    assert_eq!(text(&app), "# Cat\n\nA **dog** and a cow.\n\n- cat\n");
    app.key(KeyCode::F(3));
    app.type_text("X");
    assert_eq!(text(&app), "# Cat\n\nA **dog** and a cow.\n\n- X\n");
}

#[test]
fn matches_can_be_skipped_while_replacing() {
    let mut app = app("one one one\n");
    app.ctrl('f');
    app.type_text("one");
    app.ctrl('n');
    assert!(screen_contains(&app, "2 of 3"));
    app.ctrl('p');
    assert!(screen_contains(&app, "1 of 3"));
    app.key(KeyCode::Tab);
    app.type_text("two");
    app.ctrl('p');
    assert!(screen_contains(&app, "3 of 3"));
    app.ctrl('p');
    assert!(screen_contains(&app, "2 of 3"));
    app.key(KeyCode::Enter);
    app.ctrl('n');
    assert_eq!(text(&app), "one two one\n");
    assert!(screen_contains(&app, "1 of 2"));
}

#[test]
fn replacing_everything_is_a_single_undo_step() {
    let source = "one two one\n\n1. one\n\n| one |\n| --- |\n| x |\n";
    let mut app = app(source);
    let before = text(&app);
    app.ctrl('f');
    app.type_text("one");
    app.key(KeyCode::Tab);
    app.type_text("oneone");
    app.ctrl('r');
    assert!(text(&app).starts_with("oneone two oneone\n\n1. oneone\n\n| oneone |\n"));
    assert!(status(&app).contains("Replaced 4"));
    app.ctrl('z');
    assert_eq!(text(&app), before);
}

#[test]
fn table_cells_are_replaced_one_by_one() {
    let mut app = app("| a | a a |\n| --- | --- |\n| x | a |\n\na\n");
    app.ctrl('f');
    app.type_text("a");
    app.key(KeyCode::Tab);
    app.type_text("aa");
    app.key(KeyCode::Enter);
    app.ctrl('n');
    app.key(KeyCode::Enter);
    // Each replacement contains two new matches.
    assert!(screen_contains(&app, "6 of 7"));
    app.key(KeyCode::Enter);
    assert!(screen_contains(&app, "8 of 8"));
    app.key(KeyCode::Enter);
    let text = text(&app);
    let cells: Vec<_> = text
        .split_whitespace()
        .filter(|s| s.contains('a'))
        .collect();
    assert_eq!(cells, ["aa", "a", "aa", "aa", "aa"], "{text}");
}

#[test]
fn replacements_can_be_undone_while_replacing() {
    let mut app = app("one\n\none one\n");
    let before = text(&app);
    app.ctrl('f');
    app.type_text("one");
    app.ctrl('n');
    app.key(KeyCode::Tab);
    app.type_text("two");
    app.key(KeyCode::Enter);
    let first = text(&app);
    app.key(KeyCode::Enter);
    assert!(screen_contains(&app, "1 of 1"));
    let second = text(&app);
    assert_eq!(second, "one\n\ntwo two\n");

    app.ctrl('z');
    assert_eq!(text(&app), first);
    assert!(screen_contains(&app, "2 of 2"));
    app.ctrl('z');
    assert_eq!(text(&app), before);
    assert!(screen_contains(&app, "2 of 3"));
    app.ctrl('z');
    assert!(status(&app).contains("Nothing to undo"));
    assert!(screen_contains(&app, "2 of 3"));

    app.ctrl('y');
    assert_eq!(text(&app), first);
    let shift = KeyModifiers::CONTROL | KeyModifiers::SHIFT;
    app.key_with(KeyCode::Char('Z'), shift);
    assert_eq!(text(&app), second);
    assert!(screen_contains(&app, "1 of 1"));
}

#[test]
fn there_are_other_keys_to_go_to_matches() {
    let mut app = app("one one one\n");
    app.ctrl('f');
    app.type_text("one");
    let shift = KeyModifiers::CONTROL | KeyModifiers::SHIFT;
    for _ in 0..2 {
        app.ctrl('g');
        assert!(screen_contains(&app, "2 of 3"));
        app.key(KeyCode::F(3));
        assert!(screen_contains(&app, "3 of 3"));
        app.key_with(KeyCode::Char('G'), shift);
        assert!(screen_contains(&app, "2 of 3"));
        app.key_with(KeyCode::Char('g'), shift);
        assert!(screen_contains(&app, "1 of 3"));
        app.key_with(KeyCode::F(3), KeyModifiers::SHIFT);
        assert!(screen_contains(&app, "3 of 3"));
        app.key(KeyCode::F(3));
        app.key(KeyCode::Tab);
    }
}

#[test]
fn searching_scrolls_to_matches_in_long_tables() {
    let rows = "| hay |\n".repeat(60);
    let mut app = app(&format!("| x |\n| --- |\n{rows}| needle |\n{rows}"));
    app.ctrl('f');
    app.type_text("needle");
    assert!(find(&app, "needle").1 < 21, "only visible in the find bar");
}

#[test]
fn searching_scrolls_to_the_match() {
    let mut app = app(&format!("{}needle\n", "hay\n\n".repeat(60)));
    app.ctrl('f');
    app.type_text("nothing");
    assert!(screen_contains(&app, "not found"));
    app.ctrl('w');
    app.type_text("needle");
    assert!(find(&app, "needle").1 < 21, "only visible in the find bar");
    app.key(KeyCode::Esc);
    app.key_with(KeyCode::Home, KeyModifiers::CONTROL);
    app.key_with(KeyCode::F(3), KeyModifiers::SHIFT);
    assert!(screen_contains(&app, "needle"));
    assert!(status(&app).contains("1 of 1"));
}

// ----- inline styles -------------------------------------------------------

#[test]
fn styles_can_be_switched_on_and_off_while_typing() {
    let mut app = app("x\n");
    app.key(KeyCode::End);
    app.type_text(" ");
    app.ctrl('b');
    assert!(status(&app).contains("Text > Bold,"), "{}", status(&app));
    app.type_text("bold");
    app.ctrl('i');
    app.type_text("both");
    app.ctrl('b');
    app.ctrl('i');
    app.type_text(" none");
    assert_eq!(text(&app), "x **bold*both*** none\n");
}

#[test]
fn a_style_is_forgotten_when_the_cursor_moves() {
    let mut app = app("one two\n");
    app.ctrl('b');
    app.key(KeyCode::Right);
    app.key(KeyCode::Left);
    app.type_text("x");
    assert_eq!(text(&app), "xone two\n");
}

#[test]
fn the_selection_is_kept_when_applying_styles() {
    let mut app = app("word\n");
    app.key_with(KeyCode::End, KeyModifiers::SHIFT);
    app.ctrl('b');
    app.ctrl('u');
    app.ctrl('u');
    app.ctrl('i');
    assert_eq!(text(&app), "**_word_**\n");
}

#[test]
fn code_blocks_cannot_be_formatted_while_typing() {
    let mut app = app("```\ncode\n```\n");
    app.ctrl('b');
    assert!(status(&app).contains("cannot be formatted"));
    app.type_text("x");
    assert_eq!(text(&app), "```\nxcode\n```\n");
}

#[test]
fn the_menu_offers_ctrl_i_only_where_it_differs_from_tab() {
    let mut app = app("word\n");
    app.key_with(KeyCode::Char('o'), KeyModifiers::ALT);
    assert!(screen_contains(&app, "Esc I"));
    assert!(!screen_contains(&app, "^I"));

    app.app.set_keyboard_enhanced(true);
    app.key(KeyCode::Down);
    assert!(screen_contains(&app, "^I"));
    assert!(!screen_contains(&app, "Esc I"));
}

// ----- crash recovery ------------------------------------------------------

/// Opens the file with recovery files next to it.
fn open_with_recovery(path: &PathBuf) -> App {
    let mut app = open(path);
    app.set_recovery(Recovery::new(path.with_extension("recovery")));
    app
}

fn press(app: &mut App, ch: char) {
    let key = KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE);
    app.handle_event(Event::Key(key)).expect("handle key");
}

fn recovery_files(path: &std::path::Path) -> usize {
    std::fs::read_dir(path.with_extension("recovery")).map_or(0, Iterator::count)
}

#[test]
fn unsaved_changes_survive_a_crash() {
    let path = temp_file("md");
    let source = "---\na: 1\n---\n\n* one ![x](y.png)\n* two\n";
    std::fs::write(&path, source).expect("write fixture");
    let mut crashed = open_with_recovery(&path);
    press(&mut crashed, 'x');
    crashed.finish();
    drop(crashed);
    assert_eq!(recovery_files(&path), 2);

    // Deciding later keeps them.
    let mut later = open_with_recovery(&path);
    press(&mut later, 'l');
    assert_eq!(later.document(), open(&path).document());
    later.finish();
    drop(later);

    let mut app = open_with_recovery(&path);
    press(&mut app, 'r');
    assert!(app.is_dirty());
    app.save().expect("save");
    let saved = std::fs::read_to_string(&path).expect("read back");
    assert_eq!(saved, source.replace("one", "xone"));
    assert_eq!(recovery_files(&path), 0);
    drop(app);
    let _ = std::fs::remove_dir_all(path.with_extension("recovery"));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn recovery_keeps_the_markup_of_asciidoc_files() {
    let path = temp_file("adoc");
    let source = "= Title\n:toc:\n\nText.footnote:[Note]\n\n[.role]\nMore\n";
    std::fs::write(&path, source).expect("write fixture");
    let mut crashed = open_with_recovery(&path);
    press(&mut crashed, 'x');
    crashed.finish();
    drop(crashed);

    let mut app = open_with_recovery(&path);
    press(&mut app, 'r');
    app.save().expect("save");
    let saved = std::fs::read_to_string(&path).expect("read back");
    assert_eq!(saved, source.replace("Title", "xTitle"));
    drop(app);
    let _ = std::fs::remove_dir_all(path.with_extension("recovery"));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn recovering_does_not_overwrite_newer_changes_to_the_file() {
    let path = temp_file("md");
    std::fs::write(&path, "text\n").expect("write fixture");
    let mut crashed = open_with_recovery(&path);
    press(&mut crashed, 'x');
    crashed.finish();
    drop(crashed);
    std::fs::write(&path, "newer\n").expect("external edit");

    let mut app = open_with_recovery(&path);
    press(&mut app, 'r');
    app.save().expect("save");
    let after = std::fs::read_to_string(&path).expect("read back");
    assert_eq!(after, "newer\n");
    press(&mut app, 'o');
    let after = std::fs::read_to_string(&path).expect("read back");
    assert_eq!(after, "xtext\n");
    drop(app);
    let _ = std::fs::remove_dir_all(path.with_extension("recovery"));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn changes_that_are_discarded_are_not_offered_again() {
    let path = temp_file("ftml");
    let mut crashed = open_with_recovery(&path);
    press(&mut crashed, 'x');
    crashed.finish();
    drop(crashed);
    let mut app = open_with_recovery(&path);
    press(&mut app, 'd');
    assert_eq!(recovery_files(&path), 0);

    // The same goes for quitting without saving.
    press(&mut app, 'y');
    app.handle_event(Event::Key(KeyEvent::new(
        KeyCode::Char('q'),
        KeyModifiers::CONTROL,
    )))
    .expect("quit");
    press(&mut app, 'd');
    assert!(app.should_quit());
    app.finish();
    assert_eq!(recovery_files(&path), 0);
    drop(app);
    let _ = std::fs::remove_dir_all(path.with_extension("recovery"));
}

// ----- footnotes, alerts, and other markup ---------------------------------

/// Like [`app`], but the document is a Markdown file.
fn markdown_app(source: &str) -> TestApp {
    file_app("md", source)
}

/// Like [`app`], but the document is a file with this extension.
fn file_app(extension: &str, source: &str) -> TestApp {
    let path = temp_file(extension);
    std::fs::write(&path, source).expect("write fixture");
    let app = TestApp::with_app(80, 24, open(&path));
    let _ = std::fs::remove_file(&path);
    app
}

/// Opens a file with this source, and returns what is in the file after saving.
fn edit_file(extension: &str, source: &str, edit: impl FnOnce(&mut TestApp)) -> String {
    let path = temp_file(extension);
    std::fs::write(&path, source).expect("write fixture");
    let mut app = TestApp::with_app(80, 24, open(&path));
    edit(&mut app);
    app.ctrl('s');
    let saved = std::fs::read_to_string(&path).unwrap();
    // The next save builds on this one, and there is nothing left to change.
    app.type_text("x");
    app.key(KeyCode::Backspace);
    app.ctrl('s');
    assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);
    let _ = std::fs::remove_file(&path);
    saved
}

fn add_footnote(app: &mut TestApp, text: &str) {
    app.key(KeyCode::F(4));
    app.type_text(text);
    app.key(KeyCode::Enter);
}

fn shows(app: &TestApp, text: &str) -> bool {
    app.buffer_lines().iter().any(|line| line.contains(text))
}

#[test]
fn new_footnotes_go_before_the_next_heading() {
    let source = "__One__\n\ntwo\n\n# Title\n\nlast\n";
    let saved = edit_file("md", source, |app| {
        app.key(KeyCode::Down);
        app.key(KeyCode::End);
        add_footnote(app, "A *b*.");
        app.type_text(" x");
        add_footnote(app, "Second");
        assert!(shows(app, "two¹ x²"), "{:#?}", app.buffer_lines());
        assert!(shows(app, "1. A b.") && shows(app, "2. Second"));
        app.ctrl('z');
        app.ctrl('y');
        app.key_with(KeyCode::End, KeyModifiers::CONTROL);
        add_footnote(app, "Third");
    });
    assert_eq!(
        saved,
        "__One__\n\ntwo[^1] x[^2]\n\n[^1]: A _b_.\n[^2]: Second\n\n# Title\n\n\
         last[^3]\n\n[^3]: Third\n"
    );

    // More of them go to the ones that are there.
    let saved = edit_file("md", &saved, |app| {
        assert!(shows(app, "2. Second"));
        add_footnote(app, "Fourth");
        assert!(shows(app, "1. Fourth") && shows(app, "two² x³"));
    });
    assert_eq!(
        saved,
        "**[^1]One**\n\ntwo[^2] x[^3]\n\n[^1]: Fourth\n[^2]: A _b_.\n[^3]: Second\n\n\
         # Title\n\nlast[^4]\n\n[^4]: Third\n"
    );
}

#[test]
fn footnotes_are_numbered_in_the_places_they_have_in_the_file() {
    let source = "a[^x] b[^2]\n\n[^2]:  __Two__\n\n# Title\n\nc[^x]\n\n* d\n\n[^x]: X\n\n\
                  [^2]: again\n\n[^unused]: U\n";
    let saved = edit_file("md", source, |app| {
        assert!(shows(app, "a¹ b²") && shows(app, "4. U"));
        app.type_text("z");
    });
    assert_eq!(
        saved,
        "za[^1] b[^2]\n\n[^1]: X\n\n# Title\n\nc[^1]\n\n* d\n\n[^2]:  __Two__\n\n\
         [^3]: again\n\n[^4]: U\n"
    );

    // Also if everything around them changes.
    let saved = edit_file("md", "a[^1]\n\n[^1]:  __One__\n\nb\n", |app| {
        app.type_text("x");
        app.key_with(KeyCode::End, KeyModifiers::CONTROL);
        app.key(KeyCode::Enter);
        app.type_text("c");
    });
    assert_eq!(saved, "xa[^1]\n\n[^1]:  __One__\n\nb\n\nc\n");
    let saved = edit_file("md", "a[^1]\n\n[^1]: One\n", |app| {
        app.key(KeyCode::End);
        app.key(KeyCode::Enter);
        app.type_text("b");
    });
    assert_eq!(saved, "a[^1]\n\nb\n\n[^1]: One\n");
}

#[test]
fn footnotes_can_be_changed_and_removed() {
    let source = "a[^1] b[^1] c[^2]\n\n[^1]: One\n[^2]: Two\n\n    More\n\nd\n";
    let to_first = |app: &mut TestApp| {
        app.key(KeyCode::Home);
        app.key(KeyCode::Right);
        app.key(KeyCode::Right);
    };
    let saved = edit_file("md", source, |app| {
        to_first(app);
        assert!(!status(app).contains("Footnote"), "{}", status(app));
        app.key(KeyCode::Left);
        assert!(status(app).contains("Text > Footnote"), "{}", status(app));
        app.key(KeyCode::Right);
        app.key(KeyCode::F(4));
        assert!(shows(app, "│One"));
        app.type_text("!");
        app.key(KeyCode::Enter);
    });
    assert_eq!(saved, source.replace("One", "One!"));

    // The other reference still has the text.
    let saved = edit_file("md", source, |app| {
        to_first(app);
        app.key(KeyCode::Backspace);
    });
    assert_eq!(saved, source.replace("a[^1]", "a"));
    let saved = edit_file("md", source, |app| {
        app.key(KeyCode::End);
        app.key(KeyCode::Backspace);
    });
    assert_eq!(saved, "a[^1] b[^1] c\n\n[^1]: One\n\nd\n");

    // One with several paragraphs.
    let saved = edit_file("md", source, |app| {
        app.key(KeyCode::End);
        app.key(KeyCode::F(4));
        assert!(shows(app, "│Two") && shows(app, "│More") && shows(app, "Ctrl+S"));
        app.type_text("!");
        app.key(KeyCode::Enter);
        app.type_text("next");
        app.ctrl('s');
    });
    assert_eq!(saved, source.replace("Two\n", "Two! next\n"));

    // Nothing changes without an edit.
    let saved = edit_file("md", source, |app| {
        to_first(app);
        app.key(KeyCode::F(4));
        app.key(KeyCode::Enter);
        assert!(!app.app.is_dirty());
        app.key(KeyCode::F(4));
        app.type_text("x");
        app.key(KeyCode::Esc);
        assert!(!app.app.is_dirty());
    });
    assert_eq!(saved, source);
}

#[test]
fn footnotes_are_kept_in_other_formats() {
    let html = |app: &mut TestApp| app.app.serialized(crate::app::DocumentFormat::Html);
    let mut app = markdown_app("a[^1]\n\n# T\n\n[^1]: The *text*\n");
    assert!(
        html(&mut app).contains("The <i>text</i>"),
        "{}",
        html(&mut app)
    );
    let mut app = file_app("adoc", "a footnote:[The *text*]\n");
    assert!(shows(&app, "a ¹"));
    assert!(
        html(&mut app).contains("The <b>text</b>"),
        "{}",
        html(&mut app)
    );
}

#[test]
fn code_blocks_in_html_files_have_no_additional_lines() {
    let source = "<p>a</p>\n\n<pre>\nTest\n</pre>\n\n<p>b</p>\n";
    let saved = edit_file("html", source, |app| {
        let lines = app.buffer_lines();
        let at = lines.iter().position(|l| l.trim() == "Test").unwrap();
        assert!(lines[at - 1].contains("───"), "{lines:#?}");
        assert!(lines[at + 1].contains("───"), "{lines:#?}");
        app.key(KeyCode::Down);
        app.key(KeyCode::End);
        app.type_text("!");
        app.ctrl('s');
    });
    assert_eq!(saved, source.replace("Test", "Test!"));
}

#[test]
fn text_can_be_turned_into_an_alert() {
    let mut app = markdown_app("Careful.\n");
    choose(&mut app, 'o', "Alert...");
    app.key(KeyCode::Char('w'));
    assert_eq!(text(&app), "> [!WARNING]\n> Careful.\n");
    assert!(
        status(&app).contains(" Alert (Warning), "),
        "{}",
        status(&app)
    );
    app.key(KeyCode::Esc);
    app.key(KeyCode::Char('a'));
    app.key(KeyCode::Char('t'));
    assert_eq!(text(&app), "> [!TIP]\n> Careful.\n");
    app.key(KeyCode::Esc);
    app.key(KeyCode::Char('a'));
    assert!(!app.buffer_lines().iter().any(|l| l.contains("Quote")));
    app.key(KeyCode::Esc);
    app.key(KeyCode::Esc);
    app.key(KeyCode::Char('5'));
    assert_eq!(text(&app), "> Careful.\n");
    app.ctrl('z');
    app.ctrl('z');
    app.ctrl('z');
    assert!(!app.app.is_dirty());
}

#[test]
fn alerts_can_be_added_to_asciidoc_and_html_files() {
    for (extension, source, tip) in [
        (
            "adoc",
            "Careful.\n\n* a\n*  b\n",
            "[TIP]\n====\nCareful.\n====\n\n* a\n*  b\n",
        ),
        (
            "html",
            "<p>Careful.</p>\n<p>b\n</p>\n",
            "<div class=\"markdown-alert markdown-alert-tip\" \
             style=\"margin: 1em 0; padding: 0 1em; border-left: 0.25em solid #1a7f37\">\n  \
             <p class=\"markdown-alert-title\" \
             style=\"margin: 0; font-weight: 600; color: #1a7f37\">Tip</p>\n\n  \
             <p>Careful.</p>\n</div>\n<p>b\n</p>\n",
        ),
    ] {
        let path = temp_file(extension);
        std::fs::write(&path, source).expect("write fixture");
        let mut app = TestApp::with_app(80, 24, open(&path));
        for kind in ['w', 't'] {
            app.key(KeyCode::Esc);
            app.key(KeyCode::Char('a'));
            app.key(KeyCode::Char(kind));
        }
        app.ctrl('s');
        assert_eq!(std::fs::read_to_string(&path).unwrap(), tip);

        let reopened = TestApp::with_app(80, 24, open(&path));
        assert!(
            status(&reopened).contains(" Alert (Tip), "),
            "{}",
            status(&reopened)
        );
        app.ctrl('z');
        app.ctrl('z');
        app.ctrl('s');
        assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
        let _ = std::fs::remove_file(&path);
    }
}

#[test]
fn files_that_cannot_keep_alerts_get_none() {
    for (extension, source) in [("ftml", "<p>a</p>\n"), ("gmi", "a\n")] {
        let mut app = file_app(extension, source);
        choose(&mut app, 'o', "Alert...");
        assert!(
            status(&app).contains("Alerts are only possible in"),
            "{}",
            status(&app)
        );
        app.key(KeyCode::Char('w'));
        assert!(!text(&app).contains("Warning"), "{}", text(&app));
    }
}

#[test]
fn the_type_of_an_alert_is_not_text() {
    let mut app = markdown_app("a\n\n> [!NOTE]\n> b\n");
    app.key(KeyCode::Down);
    app.key(KeyCode::Home);
    assert!(status(&app).contains(" Alert (Note), "), "{}", status(&app));
    app.type_text("x");
    app.key(KeyCode::Up);
    app.type_text("y");
    assert_eq!(text(&app), "ya\n\n> [!NOTE]\n> xb\n");

    // The title is shown, but the cursor can't get there.
    let lines = app.buffer_lines();
    assert!(
        lines.iter().any(|line| line.trim() == "▌ Note"),
        "{lines:?}"
    );
    assert!(!lines.iter().any(|line| line.contains("NOTE")));

    let mut app = markdown_app("> [!NOTE]\n> b\n>\n> c\n");
    assert!(
        status(&app).contains(" Alert (Note) > Text, "),
        "{}",
        status(&app)
    );
    app.key(KeyCode::Backspace);
    app.key(KeyCode::Left);
    assert_eq!(text(&app), "> [!NOTE]\n> b\n> \n> c\n");
}

#[test]
fn the_source_of_markup_can_be_edited() {
    let mut app = markdown_app("a\n\n<b>One\n\n<div>\nTwo\n</div>\n");
    app.key_with(KeyCode::End, KeyModifiers::CONTROL);
    choose(&mut app, 'o', "Edit Markup...");
    app.key(KeyCode::Down);
    app.key(KeyCode::End);
    app.type_text("!");
    app.ctrl('s');
    assert_eq!(text(&app), "a\n\n<b>One\n\n<div>\nTwo!\n</div>\n");
    app.ctrl('z');
    assert!(!app.app.is_dirty());
}

#[test]
fn files_that_cannot_keep_footnotes_get_none() {
    let mut app = app("text\n");
    app.key(KeyCode::F(4));
    assert!(status(&app).contains("only possible in Markdown, AsciiDoc, and HTML files"));
    assert_eq!(text(&app), "text\n");
}

#[test]
fn asciidoc_footnotes_are_edited_in_a_dialog() {
    let source = "One two.\n\n__x__ footnote:[Old.]  __y__\n\nfootnote:n[Name] z footnote:n[]\n";
    let rest = &source["One two.".len()..];
    let to_last = |app: &mut TestApp| app.key_with(KeyCode::End, KeyModifiers::CONTROL);

    // Escape and no text leave everything as it is.
    let saved = edit_file("adoc", source, |app| {
        assert!(shows(app, "x ¹") && shows(app, "² z ²"));
        app.key(KeyCode::End);
        app.key(KeyCode::F(4));
        app.type_text("x");
        app.key(KeyCode::Esc);
        add_footnote(app, "");
        assert!(!app.app.is_dirty());
        add_footnote(app, "See [a].");
        app.type_text("!");
        assert!(shows(app, "One two.¹!"));
    });
    assert_eq!(saved, format!("One two.footnote:[See [a&#93;.]!{rest}"));
    let changed = edit_file("adoc", &saved, |app| {
        app.key(KeyCode::End);
        app.key(KeyCode::Left);
        add_footnote(app, " B");
    });
    assert_eq!(changed, format!("One two.footnote:[See [a&#93;. B]!{rest}"));

    // All references open the text, and the first one has it in the file.
    let saved = edit_file("adoc", source, |app| {
        to_last(app);
        add_footnote(app, "d");
    });
    assert_eq!(saved, source.replace("[Name]", "[Named]"));
    let saved = edit_file("adoc", source, |app| {
        to_last(app);
        app.key(KeyCode::Home);
        app.key(KeyCode::Delete);
    });
    assert_eq!(
        saved,
        source.replace(
            "footnote:n[Name] z footnote:n[]",
            "{empty} z footnote:n[Name]"
        )
    );

    // Text that would break the file is escaped.
    let saved = edit_file("adoc", "a\n", |app| {
        app.key(KeyCode::End);
        add_footnote(app, "* b] https://example.com[c] d\\");
        app.key(KeyCode::F(4));
        assert!(
            shows(app, "* b] https://example.com[c] d\\"),
            "{:#?}",
            app.buffer_lines()
        );
        app.key(KeyCode::Esc);
    });
    assert_eq!(
        saved,
        "afootnote:[* b&#93; https://example.com[c] d&#92;]\n"
    );
}

#[test]
fn asciidoc_paragraphs_with_footnotes_only_change_when_edited() {
    // The footnotes have other numbers after each save.
    let source = "One.\n\n__a__ footnote:[Same]  __b__\n\n__c__ footnote:[Same]  __d__\n";
    let path = temp_file("adoc");
    std::fs::write(&path, source).expect("write fixture");
    let mut app = TestApp::with_app(80, 24, open(&path));
    let save = |app: &mut TestApp| {
        app.ctrl('s');
        std::fs::read_to_string(&path).unwrap()
    };
    add_footnote(&mut app, "First");
    let saved = save(&mut app);
    assert_eq!(saved, format!("footnote:[First]{source}"));
    app.type_text("x");
    assert_eq!(save(&mut app), saved.replace("]One", "]xOne"));
    app.ctrl('z');
    app.ctrl('z');
    assert_eq!(save(&mut app), source);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn footnotes_can_contain_anything() {
    for source in [
        "a[^1]\n\n[^1]: b\n\n    - c\n    - d\n",
        "a[^1]\n\n[^1]:\n    > b\n",
        "a[^1]\n\n[^1]: b\n\n    | c |\n    |---|\n    | d |\n\ne\n",
        "a[^1]\n\n[^1]: - b\n",
    ] {
        let saved = edit_file("md", source, |app| {
            assert!(shows(app, "a¹"));
            app.type_text("x");
        });
        assert_eq!(saved, format!("x{source}"));
    }
    let source = "a[^1]\n\n[^1]: b[^2]\n\n    - c\n\n[^2]: d\n";
    let saved = edit_file("md", source, |app| {
        app.key(KeyCode::End);
        app.key(KeyCode::F(4));
        assert!(shows(app, "│b[^2]") && shows(app, "│- c"));
        app.key_with(KeyCode::End, KeyModifiers::CONTROL);
        app.key(KeyCode::Down);
        app.key(KeyCode::Down);
        app.key(KeyCode::End);
        app.type_text("!");
        app.ctrl('s');
    });
    assert_eq!(saved, source.replace("- c", "- c!"));

    // No footnotes in footnotes, and no half of a code block.
    let saved = edit_file("md", "a\n", |app| {
        app.key(KeyCode::F(4));
        app.type_text("[^9]: b");
        app.key(KeyCode::Enter);
        assert!(status(app).contains("not possible"), "{}", status(app));
        app.key(KeyCode::Home);
        app.type_text("x ");
        app.key(KeyCode::Enter);
    });
    assert_eq!(saved, "[^1]a\n\n[^1]: x \\[^9\\]: b\n");
}

#[test]
fn footnotes_in_lists_and_quotes_stay_there() {
    let source = "> a __b__[^1]\n>\n> [^1]: b\n\n* c[^2]\n\n  [^2]:  __d__\n* [^3]: e\n* f[^3]\n\n\
                  Term\n: g[^4]\n\n  [^4]: h\n";
    let saved = edit_file("md", source, |app| {
        app.key_with(KeyCode::End, KeyModifiers::CONTROL);
        app.key(KeyCode::Enter);
        app.key(KeyCode::Enter);
        app.type_text("end");
    });
    assert!(saved.starts_with(source), "{saved}");
    let saved = edit_file("md", source, |app| {
        app.type_text("x");
        app.key(KeyCode::Down);
        app.key(KeyCode::Home);
        app.type_text("y");
    });
    assert_eq!(
        saved,
        source.replace("a __b__", "xa **b**").replace("c[", "yc[")
    );
}

#[test]
fn footnotes_are_removed_with_the_last_reference() {
    let source = "a[^1]b[^2]\n\n[^1]: c\n\n[^2]: d\n\n[^x]: unused\n";
    let saved = edit_file("md", source, |app| {
        app.key(KeyCode::Delete);
        app.key(KeyCode::Delete);
    });
    assert_eq!(saved, "b[^1]\n\n[^1]: d\n\n[^2]: unused\n");

    // Cut and paste brings it back, and so does undo.
    let saved = edit_file("md", source, |app| {
        app.key_with(KeyCode::Right, KeyModifiers::SHIFT);
        app.key_with(KeyCode::Right, KeyModifiers::SHIFT);
        app.ctrl('x');
        app.key(KeyCode::End);
        app.ctrl('v');
    });
    assert_eq!(saved, "b[^1]a[^2]\n\n[^1]: d\n\n[^2]: c\n\n[^3]: unused\n");
    let mut app = markdown_app(source);
    app.key(KeyCode::Delete);
    app.key(KeyCode::Delete);
    app.ctrl('z');
    app.ctrl('z');
    assert!(!app.app.is_dirty());
}

#[test]
fn html_files_have_footnotes() {
    let source = "<p>One</p>\n<P>Two\n</P>\n<h2>Title</h2>\n";
    let saved = edit_file("html", source, |app| {
        app.key(KeyCode::End);
        add_footnote(app, "A *b*.");
    });
    assert!(saved.contains("<P>Two\n</P>"), "{saved}");
    let place = saved.find("<aside class=\"footnote\"").expect("a footnote");
    assert!(place > saved.find("Two").unwrap() && place < saved.find("Title").unwrap());
    assert!(saved.contains("<p>A <i>b</i>.</p>"), "{saved}");

    let changed = edit_file("html", &saved, |app| {
        assert!(shows(app, "One¹") && shows(app, "1. A b."));
        app.key(KeyCode::End);
        app.key(KeyCode::F(4));
        assert!(shows(app, "A _b_."), "{:#?}", app.buffer_lines());
        app.type_text("!");
        app.key(KeyCode::Enter);
    });
    assert_eq!(changed, saved.replace("</i>.", "</i>.!"));
}

#[test]
fn footnotes_are_shown_below_the_text() {
    let source = format!(
        "{}last[^1]\n\n[^1]: Some *text*\n\n    - item\n",
        "word\n\n".repeat(30)
    );
    let mut app = markdown_app(&source);
    assert!(!shows(&app, "Some text"));
    app.key_with(KeyCode::End, KeyModifiers::CONTROL);
    let lines = app.buffer_lines();
    let row = |text: &str| lines.iter().position(|line| line.contains(text));
    let last = row("last¹").expect("the last line of the text");
    assert!(row("1. Some text").expect("the footnote") > last);
    assert!(row("• item").is_some(), "{lines:#?}");

    // The cursor can't get there.
    let cursor = app.app.cursor();
    app.key(KeyCode::Down);
    app.key(KeyCode::Right);
    assert_eq!(app.app.cursor(), cursor);
    app.click(6, row("Some text").unwrap() as u16);
    app.type_text("!");
    let saved = text(&app);
    assert!(saved.contains("[^1]: Some _text_\n"), "{saved}");
    assert!(!app.buffer_lines().iter().any(|line| line.contains("te!xt")));
}

#[test]
fn the_footnote_at_the_cursor_is_edited() {
    let mut app = markdown_app("a[^1][^2]\n\n[^1]: One\n[^2]: Two\n");
    app.key(KeyCode::Right);
    for text in ["│One", "│Two", "│Two"] {
        app.key(KeyCode::F(4));
        assert!(shows(&app, text), "{:#?}", app.buffer_lines());
        app.key(KeyCode::Esc);
        app.key(KeyCode::Right);
    }
}

#[test]
fn footnotes_are_numbered_by_their_first_reference() {
    let source = "a[^note] b[^7]\n\n# T\n\nc[^note]\n\n[^7]: Seven\n[^note]: See[^z]\n[^z]: Z\n";
    // Only when something else changes.
    let path = temp_file("md");
    std::fs::write(&path, source).unwrap();
    let mut app = TestApp::with_app(80, 24, open(&path));
    app.ctrl('s');
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);

    app.type_text("x");
    app.ctrl('s');
    let read = || std::fs::read_to_string(&path).unwrap();
    let numbered = "xa[^1] b[^2]\n\n# T\n\nc[^1]\n\n[^1]: See[^3]\n[^2]: Seven\n[^3]: Z\n";
    assert_eq!(read(), numbered);

    // New ones go to the others, which are at the end here. Undo still works.
    add_footnote(&mut app, "New[^2]");
    app.ctrl('s');
    let with_new = "x[^1]a[^2] b[^3]\n\n# T\n\nc[^2]\n\n\
                    [^1]: New[^3]\n[^2]: See[^4]\n[^3]: Seven\n[^4]: Z\n";
    assert_eq!(read(), with_new);
    app.ctrl('z');
    app.ctrl('s');
    assert_eq!(read(), numbered);
    app.ctrl('z');
    app.ctrl('s');
    assert_eq!(read(), numbered.replacen('x', "", 1));
    app.ctrl('y');
    app.ctrl('y');
    app.ctrl('s');
    assert_eq!(read(), with_new);
    assert!(!app.app.is_dirty());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn references_in_footnotes_are_edited_as_the_numbers_that_are_shown() {
    let source = "a[^b] c[^d]\n\n[^b]: B[^d]\n[^d]: D\n";
    let saved = edit_file("md", source, |app| {
        app.key(KeyCode::Right);
        app.key(KeyCode::F(4));
        assert!(shows(app, "│B[^2]"), "{:#?}", app.buffer_lines());
        app.type_text(" and [^2]");
        app.key(KeyCode::Enter);
    });
    assert_eq!(saved, "a[^1] c[^2]\n\n[^1]: B[^2] and [^2]\n[^2]: D\n");
}

#[test]
fn footnotes_in_html_files_are_numbered() {
    let source = "<p>One</p>\n<p>Two</p>\n";
    let saved = edit_file("html", source, |app| {
        app.key(KeyCode::Down);
        app.key(KeyCode::End);
        add_footnote(app, "Second");
        app.key_with(KeyCode::Home, KeyModifiers::CONTROL);
        app.key(KeyCode::End);
        add_footnote(app, "First");
    });
    let at = |text: &str| {
        saved
            .find(text)
            .unwrap_or_else(|| panic!("{text}: {saved}"))
    };
    assert!(at("First") < at("Second"), "{saved}");
    let document = tdoc::html::parse(std::io::Cursor::new(&saved)).unwrap();
    let mut paragraphs = document.paragraphs;
    rutle::footnotes::gather(&mut paragraphs);
    assert_eq!(rutle::footnotes::references(&paragraphs), ["1", "2"]);
}

#[test]
fn recovered_footnotes_have_the_same_places() {
    let path = temp_file("md");
    let source = "a[^y] b[^x]\n\n[^x]: X\n\n# T\n\n[^y]: Y\n";
    std::fs::write(&path, source).unwrap();
    let mut app = open_with_recovery(&path);
    press(&mut app, 'z');
    let direct = {
        let mut app = open(&path);
        press(&mut app, 'z');
        app.serialized_for_tests()
    };
    app.finish();
    drop(app);
    let mut app = open_with_recovery(&path);
    press(&mut app, 'r');
    assert!(app.is_dirty());
    assert_eq!(app.serialized_for_tests(), direct);
    assert_eq!(direct, "za[^1] b[^2]\n\n[^1]: Y\n\n# T\n\n[^2]: X\n");
    let _ = std::fs::remove_dir_all(path.with_extension("recovery"));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn text_that_looks_like_a_reference_stays_text() {
    let source = "a[^x] b[^y]\n\nliteral [^2]\n\n[^x]: X\n[^y]: Y\n";
    let saved = edit_file("md", source, |app| app.type_text("z"));
    assert_eq!(
        saved,
        "za[^1] b[^2]\n\nliteral \\[^2\\]\n\n[^1]: X\n[^2]: Y\n"
    );
}

#[test]
fn footnotes_with_the_same_label_are_told_apart() {
    let source = "a[^x]\n\n[^x]: One\n[^x]: Two\n";
    let saved = edit_file("md", source, |app| {
        app.type_text("z");
        app.ctrl('z');
        assert!(!app.app.is_dirty());
        app.ctrl('s');
        let path = app.app.file_path_for_tests();
        assert_eq!(std::fs::read_to_string(path).unwrap(), source);
        app.type_text("y");
    });
    assert_eq!(saved, "ya[^1]\n\n[^1]: One\n[^2]: Two\n");
}

// ----- images --------------------------------------------------------------

/// The document as it would be saved.
fn saved(app: &mut TestApp) -> String {
    let path = app.app.file_path().expect("a file").to_path_buf();
    app.ctrl('s');
    let saved = std::fs::read_to_string(&path).expect("read back");
    let _ = std::fs::remove_file(&path);
    saved
}

#[test]
fn images_can_be_inserted() {
    let mut app = markdown_app("text\n");
    app.key(KeyCode::End);
    choose(&mut app, 'i', "Image...");
    app.type_text("A cat");
    app.key(KeyCode::Tab);
    app.type_text("https://example.test/cat.png");
    app.key(KeyCode::Enter);
    assert!(screen_contains(&app, "text▣ A cat"));
    // Behind the image.
    assert!(status(&app).contains("Text, 1 lines, 3 words"));
    app.type_text("!");
    assert_eq!(
        saved(&mut app),
        "text![A cat](https://example.test/cat.png)!\n"
    );
}

#[test]
fn images_can_be_edited() {
    let mut app = markdown_app("![Old](https://a.test/b.png \"Title\") text\n");
    app.ctrl('k');
    assert!(screen_contains(&app, "Edit Image"));
    app.ctrl('w');
    app.type_text("New");
    app.key(KeyCode::Enter);
    assert_eq!(
        saved(&mut app),
        "![New](https://a.test/b.png \"Title\") text\n"
    );
}

fn press_times(app: &mut TestApp, code: KeyCode, count: usize) {
    for _ in 0..count {
        app.key(code);
    }
}

/// The part of the screen that is highlighted because the cursor is in an image.
fn highlighted(app: &TestApp) -> String {
    let buffer = app.terminal.backend().buffer();
    let is_highlighted = |cell: &&ratatui::buffer::Cell| cell.bg == Color::Indexed(237);
    let cells = buffer.content.iter().filter(is_highlighted);
    cells.map(|cell| cell.symbol()).collect()
}

#[test]
fn the_text_of_an_image_is_edited_in_place() {
    let mut app = markdown_app("a ![cat](b.png \"Title\") c\n");
    press_times(&mut app, KeyCode::Right, 2);
    assert_eq!(highlighted(&app), "");
    // Over the icon and the space.
    press_times(&mut app, KeyCode::Right, 1);
    assert_eq!(highlighted(&app), "▣ cat");
    assert!(status(&app).contains("> Image") || status(&app).contains(" Image,"));
    app.type_text("Big ");
    press_times(&mut app, KeyCode::Right, 3);
    assert_eq!(highlighted(&app), "▣ Big cat");
    app.type_text("s");
    // To the outside.
    press_times(&mut app, KeyCode::Right, 1);
    assert_eq!(highlighted(&app), "");
    app.type_text("!");
    assert_eq!(saved(&mut app), "a ![Big cats](b.png \"Title\")! c\n");
}

#[test]
fn deleting_the_icon_deletes_the_image() {
    for (moves, key) in [(2, KeyCode::Delete), (3, KeyCode::Backspace)] {
        let mut app = markdown_app("a ![cat](b.png)c\n");
        press_times(&mut app, KeyCode::Right, moves);
        app.key(key);
        assert!(screen_contains(&app, "a c"));
        app.type_text("x");
        app.ctrl('z');
        app.ctrl('z');
        assert!(screen_contains(&app, "a ▣ catc"));
        app.ctrl('y');
        assert_eq!(saved(&mut app), "a c\n");
    }
}

#[test]
fn deleting_next_to_an_image_skips_its_invisible_end() {
    let mut app = markdown_app("![cat](b.png)xy\n");
    press_times(&mut app, KeyCode::Right, 5);
    app.key(KeyCode::Backspace);
    assert!(screen_contains(&app, "▣ caxy"));
    app.key(KeyCode::Delete);
    assert_eq!(saved(&mut app), "![ca](b.png)y\n");
}

#[test]
fn an_image_without_text_is_only_an_icon() {
    let mut app = markdown_app("![cat](b.png);\n");
    press_times(&mut app, KeyCode::Right, 4);
    press_times(&mut app, KeyCode::Backspace, 3);
    assert!(screen_contains(&app, "▣;"));
    app.ctrl('k');
    assert!(screen_contains(&app, "Edit Image"));
    app.type_text("dog");
    app.key(KeyCode::Enter);
    assert!(screen_contains(&app, "▣ dog;"));
    assert_eq!(saved(&mut app), "![dog](b.png);\n");
}

#[test]
fn words_of_an_image_can_be_deleted() {
    let mut app = markdown_app("a ![big cat](b.png)c\n");
    press_times(&mut app, KeyCode::Right, 11);
    app.ctrl('w');
    assert!(screen_contains(&app, "a ▣ big c"));
    app.ctrl('w');
    assert!(screen_contains(&app, "a ▣c"));
    app.ctrl('w');
    assert_eq!(saved(&mut app), "a c\n");
}

#[test]
fn text_is_copied_out_of_and_into_images() {
    let mut app = markdown_app("a ![cat](b.png) c\n");
    press_times(&mut app, KeyCode::Right, 3);
    for _ in 0..3 {
        app.key_with(KeyCode::Right, KeyModifiers::SHIFT);
    }
    app.ctrl('c');
    app.key(KeyCode::Home);
    app.ctrl('v');
    assert!(screen_contains(&app, "cata ▣ cat c"));
    // The whole image.
    press_times(&mut app, KeyCode::Right, 2);
    for _ in 0..5 {
        app.key_with(KeyCode::Right, KeyModifiers::SHIFT);
    }
    app.ctrl('c');
    app.key(KeyCode::Home);
    app.ctrl('v');
    // Only its text fits in an image.
    app.key(KeyCode::Left);
    app.ctrl('v');
    paste(&mut app, "\n1\n2");
    assert_eq!(
        saved(&mut app),
        "![catcat 1 2](b.png)cata ![cat](b.png) c\n"
    );
}

#[test]
fn replacing_text_keeps_the_image() {
    let mut app = markdown_app("![cat](b.png) cats\n");
    press_times(&mut app, KeyCode::Right, 1);
    for _ in 0..3 {
        app.key_with(KeyCode::Right, KeyModifiers::SHIFT);
    }
    app.type_text("dog");
    assert_eq!(saved(&mut app), "![dog](b.png) cats\n");
}

#[test]
fn enter_in_an_image_starts_a_paragraph_behind_it() {
    let mut app = markdown_app("![cat](b.png)c\n");
    press_times(&mut app, KeyCode::Right, 2);
    app.key(KeyCode::Enter);
    assert_eq!(saved(&mut app), "![cat](b.png)\n\nc\n");
}

#[test]
fn images_in_links_can_be_edited() {
    // The positions are: in front of the link, in the link, then in the image.
    for (source, moves, title) in [
        ("[![cat](b.png)](c)\n", 0, "Edit Link"),
        ("[![cat](b.png)](c)\n", 1, "Edit Link"),
        ("[![cat](b.png)](c)\n", 2, "Edit Image"),
        ("[![cat](b.png)](c)\n", 5, "Edit Image"),
        ("[![cat](b.png)](c)\n", 6, "Edit Link"),
        ("[![cat](b.png)](c)\n", 7, "Edit Link"),
        ("[![](b.png)](c)\n", 0, "Edit Link"),
        ("[![](b.png)](c)\n", 1, "Edit Image"),
        ("[![](b.png)](c)\n", 2, "Edit Link"),
        ("[![](b.png)](c)\n", 3, "Edit Link"),
        ("[x![](b.png)y](c)\n", 2, "Edit Image"),
        ("[x![](b.png)y](c)\n", 3, "Edit Link"),
        ("[x![cat](b.png)y](c)\n", 2, "Edit Link"),
        ("[x![cat](b.png)y](c)\n", 3, "Edit Image"),
        ("[xx![](b.png)y](c)\n", 2, "Edit Link"),
    ] {
        for reveal_codes in [false, true] {
            let mut app = markdown_app(source);
            if reveal_codes {
                app.key(KeyCode::F(9));
                assert!(screen_contains(&app, "[Link>"));
            }
            press_times(&mut app, KeyCode::Right, moves);
            app.ctrl('k');
            let case = format!("{source} {moves} {reveal_codes}");
            assert!(screen_contains(&app, title), "{case}");
        }
    }

    let mut app = markdown_app("[![cat](b.png)](c)\n");
    press_times(&mut app, KeyCode::Right, 5);
    app.type_text("s");
    assert_eq!(saved(&mut app), "[![cats](b.png)](c)\n");
    // In front of the link, at both ends in it, and behind it.
    for moves in [0, 1, 6, 7] {
        let mut app = markdown_app("[![cat](b.png)](c)\n");
        press_times(&mut app, KeyCode::Right, moves);
        app.ctrl('k');
        app.key(KeyCode::Tab);
        app.type_text("d");
        app.key(KeyCode::Enter);
        assert_eq!(saved(&mut app), "[![cat](b.png)](cd)\n", "{moves}");
    }
    // Next to another link. There is only one position between them, in the first one.
    for (moves, expected) in [
        (6, "[![cat](b.png)](cd)[![dog](e.png)](f)\n"),
        (11, "[![cat](b.png)](c)[![dog](e.png)](fd)\n"),
    ] {
        let mut app = markdown_app("[![cat](b.png)](c)[![dog](e.png)](f)\n");
        press_times(&mut app, KeyCode::Right, moves);
        app.ctrl('k');
        app.key(KeyCode::Tab);
        app.type_text("d");
        app.key(KeyCode::Enter);
        assert_eq!(saved(&mut app), expected, "{moves}");
    }
}

#[test]
fn text_can_be_typed_next_to_images_in_links() {
    for reveal_codes in [false, true] {
        for (alt, moves, expected) in [
            ("cat", 0, "xy[![cat](b.png)](c)\n"),
            ("cat", 1, "[xy![cat](b.png)](c)\n"),
            ("cat", 5, "[![catxy](b.png)](c)\n"),
            ("cat", 6, "[![cat](b.png)xy](c)\n"),
            ("cat", 7, "[![cat](b.png)](c)xy\n"),
            ("", 0, "xy[![](b.png)](c)\n"),
            ("", 1, "[xy![](b.png)](c)\n"),
            ("", 2, "[![](b.png)xy](c)\n"),
            ("", 3, "[![](b.png)](c)xy\n"),
        ] {
            let mut app = markdown_app(&format!("[![{alt}](b.png)](c)\n"));
            if reveal_codes {
                app.key(KeyCode::F(9));
            }
            press_times(&mut app, KeyCode::Right, moves);
            app.type_text("xy");
            assert_eq!(saved(&mut app), expected, "{moves} {reveal_codes}");

            let mut app = markdown_app(&format!("[![{alt}](b.png)](c)\n"));
            if reveal_codes {
                app.key(KeyCode::F(9));
            }
            press_times(&mut app, KeyCode::Right, moves);
            paste(&mut app, "xy");
            assert_eq!(saved(&mut app), expected, "pasted {moves} {reveal_codes}");
        }
    }
}

#[test]
fn the_status_shows_which_side_of_an_image_the_cursor_is_on() {
    let (link, image) = ("Text > Link", "Text > Link > Image");
    let cases = [
        (
            "[![cat](b.png)](c)\n",
            vec!["Text", link, image, image, image, image, link, "Text"],
        ),
        ("[![](b.png)](c)\n", vec!["Text", image, link, "Text"]),
        (
            "![a](b.png)\n",
            vec!["Text", "Text > Image", "Text > Image", "Text"],
        ),
        ("![](b.png)\n", vec!["Text > Image", "Text"]),
    ];
    let mut apps = Vec::new();
    for (source, expected) in &cases {
        for reveal_codes in [false, true] {
            let mut app = markdown_app(source);
            if reveal_codes {
                app.key(KeyCode::F(9));
            }
            apps.push((app, source, expected, reveal_codes));
        }
    }
    // The message about reveal codes hides the status for a while.
    std::thread::sleep(std::time::Duration::from_millis(4100));
    for (mut app, source, expected, reveal_codes) in apps {
        for (moves, expected) in expected.iter().enumerate() {
            app.key(KeyCode::Home);
            press_times(&mut app, KeyCode::Right, moves);
            let status = status(&app);
            let crumbs = status.split(',').next().unwrap();
            let crumbs = crumbs.split(".md ").last().unwrap().trim();
            assert_eq!(crumbs, *expected, "{source} {moves} {reveal_codes}");
        }
    }
}

#[test]
fn reveal_codes_show_tags_around_images() {
    let mut app = markdown_app("a ![cat](b.png)! ![](c.png) [![d](e.png)](f)\n");
    assert!(screen_contains(&app, "a ▣ cat! ▣ ▣ d"));
    app.key(KeyCode::F(9));
    let line = "a [Image>cat<Image]! [Image] [Link>[Image>d<Image]<Link]";
    assert!(screen_contains(&app, line));
    let (x, y) = find(&app, "[Image>cat");
    let cell = |app: &TestApp, x| app.terminal.backend().buffer()[(x, y)].clone();
    assert_eq!(
        (cell(&app, x).fg, cell(&app, x).bg),
        (Color::Black, Color::Gray)
    );
    press_times(&mut app, KeyCode::Right, 3);
    assert_eq!(highlighted(&app), "cat");
    app.type_text("x");
    assert!(screen_contains(&app, "a [Image>xcat<Image]!"));
    // The tags can be selected, but only the whole image.
    app.key(KeyCode::Home);
    for _ in 0..3 {
        app.key_with(KeyCode::Right, KeyModifiers::SHIFT);
    }
    assert_eq!(cell(&app, x).bg, Color::LightBlue);
    app.key(KeyCode::F(9));
    assert!(screen_contains(&app, "a ▣ xcat! ▣ ▣ d"));
    assert_eq!(
        saved(&mut app),
        "a ![xcat](b.png)! ![](c.png) [![d](e.png)](f)\n"
    );
}

#[test]
fn lines_ending_with_a_link_are_continued_behind_it() {
    let mut app = markdown_app("[![cat](b.png)](c)\n");
    app.key(KeyCode::End);
    app.type_text("x");
    assert_eq!(saved(&mut app), "[![cat](b.png)](c)x\n");

    let mut app = markdown_app("text\n");
    app.key(KeyCode::End);
    app.ctrl('k');
    app.type_text("a");
    app.key(KeyCode::Tab);
    app.type_text("b.md");
    app.key(KeyCode::Enter);
    app.type_text("x");
    assert_eq!(saved(&mut app), "text[a](b.md)x\n");
}

#[test]
fn the_cursor_stays_in_the_link_when_the_image_changes() {
    let mut app = markdown_app("[![a](b.png)](c)\n");
    press_times(&mut app, KeyCode::Right, 3);
    app.key(KeyCode::Backspace);
    // Without a text, the image is just an icon, and the cursor is behind it.
    app.key(KeyCode::Left);
    app.ctrl('k');
    assert!(screen_contains(&app, "Edit Image"));
    app.type_text("new");
    app.key(KeyCode::Enter);
    app.key_with(KeyCode::Char('b'), KeyModifiers::CONTROL);
    app.type_text("xy");
    assert_eq!(saved(&mut app), "[![new](b.png)**xy**](c)\n");
}

#[test]
fn only_the_image_with_the_cursor_is_highlighted() {
    let long = "word ".repeat(60);
    let source = format!("![one](1)![two](2)\n\n![{long}end](3)![four](4)\n");
    let mut app = markdown_app(&source);
    press_times(&mut app, KeyCode::Right, 6);
    assert_eq!(highlighted(&app), "▣ two");
    app.key(KeyCode::Down);
    app.key(KeyCode::End);
    assert!(highlighted(&app).starts_with("▣ word"));
    assert!(highlighted(&app).ends_with("end"));

    // The start of the image is out of view.
    app.terminal.backend_mut().resize(80, 4);
    app.key_with(KeyCode::End, KeyModifiers::CONTROL);
    press_times(&mut app, KeyCode::Left, 6);
    assert_eq!(highlighted(&app), "");
    press_times(&mut app, KeyCode::Left, 1);
    let text = highlighted(&app);
    assert!(text.starts_with("word") && text.ends_with("end"), "{text}");
    press_times(&mut app, KeyCode::Right, 2);
    assert_eq!(highlighted(&app), "▣ four");
}

#[test]
fn links_go_around_whole_images() {
    let mut app = markdown_app("ab ![cat](b.png)c\n");
    press_times(&mut app, KeyCode::Right, 1);
    for _ in 0..4 {
        app.key_with(KeyCode::Right, KeyModifiers::SHIFT);
    }
    app.ctrl('k');
    app.key(KeyCode::Tab);
    app.type_text("d");
    app.key(KeyCode::Enter);
    assert_eq!(saved(&mut app), "a[b ![cat](b.png)](d)c\n");
}

#[test]
fn images_in_html_files_are_edited_in_place() {
    let source = "<p>a <img src=\"b.png\" alt=\"cat\" width=\"3\"/> <img src=\"c.png\"/></p>\n";
    let path = temp_file("html");
    std::fs::write(&path, source).expect("write fixture");
    let mut app = TestApp::with_app(80, 24, open(&path));
    assert!(screen_contains(&app, "a ▣ cat ▣"));
    press_times(&mut app, KeyCode::Right, 6);
    app.type_text("s");
    assert_eq!(saved(&mut app), source.replace("cat", "cats"));
}

/// Whatever keys are pressed, no image falls apart.
#[test]
fn images_stay_complete() {
    let source =
        "a ![one two](1) b\n\n[![x](2)![](3)](4)**![y z](5)**\n\n- c ![d](6)\n- [e ![f](7) g](8)\n";
    let mut random = 1u64;
    let mut next = |count: u64| {
        random = random
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (random >> 33) % count
    };
    for round in 0..60 {
        let mut app = markdown_app(source);
        if round % 4 == 3 {
            app.key(KeyCode::F(9));
        }
        let mut keys = Vec::new();
        for _ in 0..60 {
            let (code, modifiers) = match next(24) {
                0..=3 => (KeyCode::Right, KeyModifiers::NONE),
                4..=5 => (KeyCode::Left, KeyModifiers::NONE),
                6..=8 => (KeyCode::Right, KeyModifiers::SHIFT),
                9 => (KeyCode::Left, KeyModifiers::SHIFT),
                10 => (KeyCode::Down, KeyModifiers::SHIFT),
                11 => (KeyCode::Up, KeyModifiers::NONE),
                12 => (KeyCode::Backspace, KeyModifiers::NONE),
                13 => (KeyCode::Delete, KeyModifiers::NONE),
                14 => (KeyCode::Char('w'), KeyModifiers::CONTROL),
                15 => (KeyCode::Delete, KeyModifiers::CONTROL),
                16 => (KeyCode::Enter, KeyModifiers::NONE),
                17 => (KeyCode::Char('c'), KeyModifiers::CONTROL),
                18 => (KeyCode::Char('x'), KeyModifiers::CONTROL),
                19 => (KeyCode::Char('v'), KeyModifiers::CONTROL),
                20 => (KeyCode::Char('b'), KeyModifiers::CONTROL),
                21 => (KeyCode::Char('z'), KeyModifiers::CONTROL),
                _ => (KeyCode::Char('n'), KeyModifiers::NONE),
            };
            keys.push((code, modifiers));
            app.key_with(code, modifiers);
            assert!(images::is_tidy(app.app.document()), "{round}: {keys:?}");
            let text = serialize(&app, "md");
            assert_eq!(text, images::visible_text(&text), "{round}: {keys:?}");
            assert!(!text.contains(images::MARK), "{round}: {text} {keys:?}");
        }
    }
}

#[test]
fn images_are_converted_between_formats() {
    let source = "An ![image](https://a.test/b.png).\n";
    let app = markdown_app(source);
    let html = serialize(&app, "html");
    assert!(
        html.contains("<img src=\"https://a.test/b.png\" alt=\"image\">"),
        "{html}"
    );
    let path = temp_file("html");
    std::fs::write(&path, &html).expect("write fixture");
    let app = TestApp::with_app(80, 24, open(&path));
    let _ = std::fs::remove_file(&path);
    assert_eq!(serialize(&app, "md"), source);
}

/// The content of the document in another format.
fn serialize(app: &TestApp, extension: &str) -> String {
    let format = DocumentFormat::from_path(&temp_file(extension)).expect("known extension");
    let content = serialize_document(format, app.app.document(), None).expect("serialize");
    String::from_utf8(content).expect("utf-8")
}

#[test]
fn footnotes_can_have_images() {
    let source = "a[^1] ![b](https://a.test/b.png)\n\n[^1]: ![c](https://a.test/c.png)\n";
    let mut app = markdown_app(source);
    let html = serialize(&app, "html");
    assert!(
        html.contains("<img src=\"https://a.test/c.png\" alt=\"c\">"),
        "{html}"
    );
    app.type_text("x");
    assert_eq!(saved(&mut app), format!("x{source}"));
}

#[test]
fn images_in_footnotes_are_edited_as_their_source() {
    let source = "a[^1]\n\n[^1]: ![c](https://a.test/c.png)\n";
    let saved = edit_file("md", source, |app| {
        assert!(shows(app, "1. ▣ c"), "{:#?}", app.buffer_lines());
        app.key(KeyCode::Right);
        app.key(KeyCode::F(4));
        assert!(shows(app, "│![c](https://a.test/c.png)"));
        app.type_text(" ![d](e)");
        app.key(KeyCode::Enter);
        assert!(shows(app, "1. ▣ c ▣ d"), "{:#?}", app.buffer_lines());
    });
    assert_eq!(saved, source.replace("c.png)", "c.png) ![d](e)"));
}

#[test]
fn files_with_images_and_footnotes_only_change_when_edited() {
    let source = "a[^x] ![b](c.png \"T\")\n\n![](d.png)\n\n| ![e](f) |\n| --- |\n\n\
                  [^x]: ![g](h)\n";
    let path = temp_file("md");
    std::fs::write(&path, source).unwrap();
    let mut app = TestApp::with_app(80, 24, open(&path));
    app.ctrl('s');
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
    for text in ["y", "z"] {
        app.type_text(text);
        app.ctrl('s');
    }
    let expected = format!("yz{}", source.replace("[^x]", "[^1]"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
    let _ = std::fs::remove_file(&path);
}

// ----- the language of code blocks -----------------------------------------

#[test]
fn the_language_of_code_is_shown_and_edited() {
    let source = "Text\n\n~~~ rust\ncode\n~~~\n\n*End*\n";
    let mut app = markdown_app(source);
    assert!(screen_contains(&app, "── rust ───"));

    app.key(KeyCode::Down);
    app.ctrl('k');
    app.ctrl('w');
    paste(&mut app, "python\n");
    assert!(screen_contains(&app, "Code Language"));
    app.key(KeyCode::Enter);
    assert!(screen_contains(&app, "── python ───"));
    app.ctrl('z');
    assert!(!app.app.is_dirty());
    assert!(screen_contains(&app, "── rust ───"));

    app.ctrl('y');
    let expected = "Text\n\n~~~python\ncode\n~~~\n\n*End*\n";
    assert_eq!(saved(&mut app), expected);
}

#[test]
fn the_language_of_code_can_be_added_and_removed() {
    let mut app = markdown_app("- ```\n  code\n  ```\n");
    app.key(KeyCode::Esc);
    app.key(KeyCode::Char('l'));
    app.type_text("sh");
    app.key(KeyCode::Enter);
    assert_eq!(text(&app), "- ```sh\n  code\n  ```\n");
    choose(&mut app, 'o', "Code Language...");
    app.key(KeyCode::Backspace);
    app.key(KeyCode::Backspace);
    app.key(KeyCode::Enter);
    assert_eq!(text(&app), "- ```\n  code\n  ```\n");
}

#[test]
fn canceling_the_language_changes_nothing() {
    let mut app = markdown_app("```rust\ncode\n```\n");
    app.ctrl('k');
    app.type_text("x");
    app.key(KeyCode::Esc);
    app.ctrl('k');
    app.key(KeyCode::Enter);
    assert!(!app.app.is_dirty());
}

#[test]
fn only_code_has_a_language() {
    let mut app = markdown_app("Text\n");
    choose(&mut app, 'o', "Code Language...");
    assert!(status(&app).contains("no code block at the cursor"));
}

// ----- heading levels ------------------------------------------------------

#[test]
fn deep_headings_can_be_chosen_and_edited() {
    let mut app = markdown_app("Text\n\n##### Deep\n");
    app.key(KeyCode::Esc);
    app.key(KeyCode::Char('4'));
    assert_eq!(text(&app), "#### Text\n\n##### Deep\n");
    assert!(status(&app).contains("Header Lvl 4"));

    app.key(KeyCode::Down);
    assert!(status(&app).contains("Header Lvl 5"));
    app.key(KeyCode::Home);
    app.type_text("Very ");
    assert_eq!(saved(&mut app), "#### Text\n\n##### Very Deep\n");
}

#[test]
fn deep_headings_are_part_of_the_outline() {
    let mut app = markdown_app("# One\n\ntext\n\n###### Six\n\nmore\n");
    app.ctrl('g');
    app.type_text("six");
    app.key(KeyCode::Enter);
    assert!(status(&app).contains("Header Lvl 6"));
}

#[test]
fn deep_headings_are_shown_in_order_of_their_lines() {
    let mut app = markdown_app("#### Four\n\n##### Five\n\n###### Six\n\nEnd\n");
    let lines = |app: &TestApp| {
        let position = status(app).split_whitespace().next().map(str::to_string);
        let line = position.and_then(|at| at.split(':').next().map(str::to_string));
        line.and_then(|line| line.parse::<usize>().ok())
    };
    // Every heading takes one line, with two blank ones in between.
    let row = |app: &TestApp, needle: &str| {
        let rows = app.buffer_lines();
        rows.iter().position(|line| line.contains(needle))
    };
    let first = row(&app, "Four").expect("the first heading");
    assert_eq!(row(&app, "Five"), Some(first + 3));
    assert_eq!(row(&app, "Six"), Some(first + 6));
    let start = lines(&app).expect("a line number");
    app.key(KeyCode::Down);
    assert_eq!(lines(&app), Some(start + 3));
}

#[test]
fn full_lines_show_the_cursor_in_the_margin() {
    // The text area is one column narrower than the window, for the scrollbar.
    for (width, margin) in [(41, 1), (71, 2)] {
        let columns = width - 1 - 2 * margin;
        let word = "x".repeat(columns as usize - 5);
        let document = tdoc::Document::new();
        let mut app = TestApp::new(width, 12, document);
        app.type_text(&format!("four {word}"));
        let row = app.cursor_position().expect("a cursor").y;
        let line = |app: &TestApp| app.buffer_lines()[row as usize].clone();
        assert!(line(&app).contains(&format!("four {word}")));
        assert_eq!(
            app.cursor_position(),
            Some(Position::new(margin + columns, row))
        );

        // Spaces neither scroll the line nor move the cursor off the text area.
        app.type_text("   ");
        assert!(line(&app).contains(&format!("four {word}")));
        assert_eq!(app.cursor_position(), Some(Position::new(width - 2, row)));

        // The next word starts a line, and End on the first one goes to its end.
        app.type_text("next");
        assert_eq!(
            app.cursor_position(),
            Some(Position::new(margin + 4, row + 1))
        );
        app.key(KeyCode::Up);
        app.key(KeyCode::End);
        assert!(line(&app).contains(&format!("four {word}")));
    }
}

#[test]
fn the_comma_after_a_link_stays_with_it() {
    let source = "My window manager [Canoe](https://example.com), but also others.\n";
    let document = markdown::parse(Cursor::new(source)).expect("parse fixture");
    for width in 20..80 {
        let mut app = TestApp::new(width, 12, document.clone());
        app.draw();
        assert!(screen_contains(&app, "Canoe,"), "at width {width}");
        // Every line can be reached.
        let lines = app.buffer_lines();
        let is_last = |line: &String| line.contains("others.");
        let last = lines.iter().position(is_last).expect("the last line");
        for row in 1..=last {
            app.key(KeyCode::Down);
            let position = app.cursor_position().expect("a cursor");
            assert_eq!(position.y as usize, row, "at width {width}");
        }
    }
}

#[test]
fn structural_marks_stand_out_from_the_background() {
    let source = format!(
        "## Title\n\n> quote\n\n```\ncode\n```\n{}",
        "\ntext\n".repeat(30)
    );
    let mut app = markdown_app(&source);
    for (is_light, gray, dim) in [
        (false, Color::Gray, Modifier::DIM),
        (true, Color::DarkGray, Modifier::empty()),
    ] {
        app.app.set_light_background(is_light);
        app.draw();
        let buffer = app.terminal.backend().buffer();
        for mark in ["═════", "────", "▌ quote"] {
            assert!(screen_contains(&app, mark), "{mark}");
            let cell = &buffer[find(&app, mark)];
            assert_eq!((cell.fg, cell.modifier), (gray, dim), "{mark} {is_light}");
        }
        let knob = buffer
            .content
            .iter()
            .find(|cell| cell.modifier.contains(Modifier::REVERSED) && cell.symbol() == " ");
        assert_eq!(knob.map(|cell| cell.fg), Some(gray));
    }
}

/// Whether there is a line with `prefix` in front of it both right above and right
/// below the row that contains `code`.
fn has_code_lines(app: &TestApp, prefix: &str, code: &str) -> [bool; 2] {
    let rows = app.buffer_lines();
    let row = rows
        .iter()
        .position(|row| row.contains(code))
        .expect("code");
    let is_line = |row: Option<&String>| {
        row.and_then(|row| row.trim_end().strip_prefix(prefix))
            .is_some_and(|line| !line.is_empty() && line.chars().all(|c| c == '─'))
    };
    [
        is_line(row.checked_sub(1).and_then(|row| rows.get(row))),
        is_line(rows.get(row + 1)),
    ]
}

/// The background of the cell where `needle` starts.
fn background_of(app: &TestApp, needle: &str) -> Color {
    app.terminal.backend().buffer()[find(app, needle)].bg
}

#[test]
fn headings_are_underlined_with_lines() {
    let app = markdown_app("## Two\n\n### Three\n\n- item\n\n--- text\n");
    assert!(screen_contains(&app, "═══"));
    assert!(screen_contains(&app, "─────"));
    assert!(screen_contains(&app, "--- text"));
}

#[test]
fn code_has_lines_and_a_background() {
    let mut app = markdown_app("```rust\none\n\ntwo\n```\n\ntext\n");
    // The background of the terminal is unknown.
    assert_eq!(background_of(&app, "one"), Color::Reset);
    for (is_light, color) in [(true, Color::Indexed(255)), (false, Color::Indexed(236))] {
        app.app.set_light_background(is_light);
        app.draw();
        assert_eq!(background_of(&app, "one"), color);
        assert_eq!(background_of(&app, "text"), Color::Reset);
        // The lines have the same background as the code, over the whole width.
        let (x, y) = find(&app, "── rust");
        let buffer = app.terminal.backend().buffer();
        let right = buffer.area.width - 1 - x - 1;
        for (row, expected) in [color, color, color, color, color].into_iter().enumerate() {
            for x in [x, right] {
                assert_eq!(buffer[(x, y + row as u16)].bg, expected, "{x} {row}");
            }
        }
    }
    let lines = app.buffer_lines();
    let top = lines
        .iter()
        .position(|line| line.contains("─ rust ─"))
        .unwrap();
    for (line, start, end) in [
        (0, "── rust ─", "──"),
        (1, "one", "one"),
        (2, "", ""),
        (3, "two", "two"),
        (4, "───", "──"),
    ] {
        let line = lines[top + line].trim();
        assert!(line.starts_with(start) && line.ends_with(end), "{line}");
    }
}

#[test]
fn code_in_lists_and_quotes_has_lines() {
    let app = markdown_app("> a\n>\n> ```\n> quoted\n> ```\n\n- b\n\n  ```\n  listed\n  ```\n");
    assert!(screen_contains(&app, "▌ quoted"));
    assert_eq!(has_code_lines(&app, "  ▌ ", "quoted"), [true, true]);
    assert_eq!(has_code_lines(&app, "    ", "listed"), [true, true]);
    let app = markdown_app("> ```\n> quoted\n> ```\n");
    assert_eq!(has_code_lines(&app, "  ▌ ", "quoted"), [true, true]);
    let app = markdown_app("> [!NOTE]\n> ```\n> alert\n> ```\n");
    assert!(screen_contains(&app, "▌ alert"));
    assert_eq!(has_code_lines(&app, "  ▌ ", "alert"), [true, true]);
}

#[test]
fn code_that_is_partly_visible_has_lines() {
    let code: Vec<String> = (0..100).map(|n| format!("line{n}")).collect();
    let source = format!("```\n{}\n```\n\nend\n", code.join("\n"));
    let mut app = markdown_app(&source);
    app.app.set_light_background(true);
    app.draw();
    let lines = |app: &TestApp| {
        let rows = app.buffer_lines();
        rows.iter().filter(|row| row.contains("───")).count()
    };
    assert_eq!(has_code_lines(&app, "  ", "line0 "), [true, false]);
    assert_eq!(lines(&app), 1);
    press_times(&mut app, KeyCode::Down, 50);
    assert_eq!(lines(&app), 0);
    assert!(screen_contains(&app, "  line50 "));
    assert_eq!(background_of(&app, "line50"), Color::Indexed(255));
    press_times(&mut app, KeyCode::Down, 50);
    assert_eq!(has_code_lines(&app, "  ", "line99"), [false, true]);
    assert_eq!(lines(&app), 1);
}

#[test]
fn empty_code_has_lines() {
    let mut app = markdown_app("text\n");
    app.key(KeyCode::End);
    app.key(KeyCode::Enter);
    app.key(KeyCode::Esc);
    app.key(KeyCode::Char('6'));
    let rows = app.buffer_lines();
    let lines: Vec<usize> = (0..rows.len())
        .filter(|&y| rows[y].contains("───"))
        .collect();
    assert!(
        matches!(lines[..], [top, bottom] if bottom == top + 2),
        "{rows:?}"
    );
}

#[test]
fn marks_are_plain_ascii_without_line_drawing() {
    let mut app = markdown_app("## Two\n\n> quote\n\n```rust\ncode\n```\n");
    app.app.set_line_drawing(false);
    app.draw();
    for mark in ["===", "| quote", "-- rust ---", "code"] {
        assert!(screen_contains(&app, mark), "{mark}");
    }
    assert!(!app.buffer_lines().concat().contains(['═', '▌', '─']));
}

#[test]
fn only_inline_code_is_magenta() {
    let long = "x".repeat(300);
    let source = format!(
        "a `inline` b [`link`](u) ![image](i.png)\n\n> [!NOTE]\n> ```\n> block {long}\n> ```\n\n| `cell` |\n| --- |\n"
    );
    let mut app = markdown_app(&source);
    let style_of = |app: &TestApp, needle: &str| {
        let cell = app.terminal.backend().buffer()[find(app, needle)].clone();
        (cell.fg, cell.modifier)
    };
    for (is_light, blue, magenta) in [
        (true, Color::Blue, Color::Magenta),
        (false, Color::LightBlue, Color::LightMagenta),
    ] {
        app.app.set_light_background(is_light);
        app.draw();
        for (text, color) in [
            ("inline", magenta),
            ("cell", magenta),
            ("block", Color::Reset),
            ("xxx", Color::Reset),
            ("x›", Color::Reset),
            ("▌ block", Color::Blue),
        ] {
            assert_eq!(style_of(&app, text).0, color, "{text} {is_light}");
        }
        assert_eq!(style_of(&app, "link"), (blue, Modifier::UNDERLINED));
        assert_eq!(style_of(&app, "image").0, blue);
    }
    let app_with_footnote =
        markdown_app("a[^1]\n\n[^1]: b `inline`\n\n    ```\n    block\n    ```\n");
    for (text, color) in [("inline", Color::LightMagenta), ("block", Color::Reset)] {
        assert_eq!(style_of(&app_with_footnote, text).0, color, "{text}");
    }
    // Selected code looks like other selected text.
    app.key(KeyCode::Home);
    app.key_with(KeyCode::End, KeyModifiers::SHIFT);
    assert_eq!(style_of(&app, "inline").0, Color::White);

    app.app.set_line_drawing(false);
    app.key(KeyCode::Home);
    for (text, color) in [("inline", Color::LightMagenta), ("block", Color::Reset)] {
        assert_eq!(style_of(&app, text).0, color, "{text}");
    }
}

// ----- selecting and restructuring blocks ------------------------------------------

/// An app with a tall terminal, so that menus are shown in full, and the cursor in the
/// paragraph with this text.
fn app_at(source: &str, needle: &str) -> TestApp {
    let mut app = TestApp::new(100, 50, parse(source));
    for _ in 0..50 {
        let line = app.cursor_position().expect("cursor").y as usize;
        if app.buffer_lines()[line].contains(needle) {
            return app;
        }
        app.key_with(KeyCode::Down, KeyModifiers::CONTROL);
    }
    panic!("no {needle}");
}

fn select_outer(app: &mut TestApp, times: usize) {
    for _ in 0..times {
        menu_keys(app, ",");
    }
}

fn menu_keys(app: &mut TestApp, keys: &str) {
    app.key(KeyCode::Esc);
    for key in keys.chars() {
        app.key(KeyCode::Char(key));
    }
}

#[test]
fn ctrl_up_and_down_move_by_paragraph() {
    let mut app = app("one\n\n- two\n- three\n");
    app.key_with(KeyCode::Down, KeyModifiers::CONTROL);
    app.type_text("A");
    app.key_with(KeyCode::Up, KeyModifiers::CONTROL);
    app.type_text("B");
    app.key_with(KeyCode::Up, KeyModifiers::CONTROL);
    app.key_with(KeyCode::Up, KeyModifiers::CONTROL);
    app.type_text("C");
    assert_eq!(text(&app), "Cone\n\n- BAtwo\n- three\n");
    app.key_with(KeyCode::Down, CTRL_SHIFT);
    app.key(KeyCode::Backspace);
    assert_eq!(text(&app), "CBAtwo\n\n- three\n");
}

#[test]
fn the_status_bar_shows_which_block_is_selected() {
    let mut app = app_at("> a\n>\n> - b\n> - c\n", "b");
    for expected in [
        "Quote > [Unordered List Item]",
        "Quote > [Unordered List]",
        "[Quote] > Unordered List",
    ] {
        select_outer(&mut app, 1);
        assert!(status(&app).contains(expected), "{}", status(&app));
    }
    app.key(KeyCode::Esc);
    assert!(!screen_contains(&app, "Select Outer"));
    assert!(screen_contains(&app, "Select Inner"));
    app.key(KeyCode::Esc);
    menu_keys(&mut app, ".");
    menu_keys(&mut app, ".");
    app.key_with(KeyCode::Down, KeyModifiers::CONTROL);
    assert!(
        status(&app).contains("[Unordered List Item]"),
        "the next item"
    );
    menu_keys(&mut app, ".");
    app.type_text("X");
    assert_eq!(text(&app), "> a\n> \n> - b\n> - Xc\n");
}

#[test]
fn the_only_paragraph_of_a_quote_is_told_from_the_quote() {
    let mut app = app_at("> a\n", "a");
    select_outer(&mut app, 1);
    assert!(status(&app).contains("Quote > [Text]"), "{}", status(&app));
    select_outer(&mut app, 1);
    assert!(status(&app).contains("[Quote]"), "{}", status(&app));
}

#[test]
fn nest_takes_only_the_item_at_the_cursor() {
    let mut app = app_at("- a\n- b\n- c\n", "b");
    menu_keys(&mut app, ">5");
    assert_eq!(text(&app), "- a\n\n> - b\n\n- c\n");
    app.key(KeyCode::BackTab);
    app.ctrl('z');
    app.ctrl('z');
    assert_eq!(text(&app), "- a\n- b\n- c\n");
}

#[test]
fn a_container_is_converted_unwrapped_and_moved_as_a_whole() {
    let mut app = app_at("x\n\n> a\n>\n> b\n>\n> c\n", "b");
    select_outer(&mut app, 2);
    menu_keys(&mut app, "8");
    assert_eq!(text(&app), "x\n\n- a\n- b\n- c\n");
    app.key_with(KeyCode::Up, KeyModifiers::ALT);
    assert_eq!(text(&app), "- a\n- b\n- c\n\nx\n");
    menu_keys(&mut app, "w");
    assert_eq!(text(&app), "a\n\nb\n\nc\n\nx\n");
}

#[test]
fn nothing_is_lost_when_nesting_in_a_checklist() {
    for source in [
        "| a | b |\n|---|---|\n| 1 | 2 |\n",
        "- [x] a\n- [ ] b\n",
        "# a\n",
    ] {
        let mut app = app(source);
        let before = text(&app);
        menu_keys(&mut app, ">9");
        assert_eq!(text(&app), before);
        menu_keys(&mut app, ">5");
        let quote = text(&app);
        assert!(quote.starts_with("> "), "{quote}");
    }
}

#[test]
fn a_selected_container_is_cut_and_pasted_as_a_whole() {
    let mut app = app_at("x\n\n> a\n>\n> - b\n\ny\n", "a");
    select_outer(&mut app, 2);
    app.ctrl('x');
    assert_eq!(text(&app), "x\n\ny\n");
    app.key(KeyCode::End);
    app.key(KeyCode::Enter);
    app.ctrl('v');
    assert!(text(&app).contains("> a\n> \n> - b\n"), "{}", text(&app));
}

#[test]
fn a_selected_block_with_an_image_is_deleted_as_a_whole() {
    for key in [KeyCode::Backspace, KeyCode::Delete] {
        let mut app = app_at("x\n\n> a ![alt](i.png)\n\ny\n", "alt");
        select_outer(&mut app, 2);
        app.key(key);
        assert_eq!(text(&app), "x\n\ny\n");
    }
}

#[test]
fn shift_tab_agrees_with_the_menu_about_selections() {
    let mut app = app_at("> a\n\n> b\n", "a");
    app.key_with(KeyCode::Down, CTRL_SHIFT);
    let before = text(&app);
    app.key(KeyCode::BackTab);
    assert_eq!(text(&app), before);
    assert!(status(&app).contains("not in the same container"));
}

#[test]
fn unwrap_is_only_offered_for_a_selected_container() {
    let mut app = app_at("> a\n>\n> b\n", "a");
    app.key(KeyCode::Esc);
    assert!(screen_contains(&app, "Unnest"));
    assert!(!screen_contains(&app, "Unwrap"));
    app.key(KeyCode::Esc);
    select_outer(&mut app, 2);
    app.key(KeyCode::Esc);
    assert!(screen_contains(&app, "Unwrap"));
    assert!(screen_contains(&app, "Container type"));
    assert!(!screen_contains(&app, "Unnest"), "it is in nothing itself");
}

// ----- empty documents ------------------------------------------------------

#[test]
fn the_paragraph_type_can_be_set_before_typing() {
    for (key, expected) in [
        ('0', "Title\n"),
        ('1', "# Title\n"),
        ('5', "> Title\n"),
        ('6', "```\nTitle\n```\n"),
        ('7', "1. Title\n"),
        ('8', "- Title\n"),
        ('9', "- [ ] Title\n"),
    ] {
        let mut app = TestApp::untitled(72, 24, Document::new());
        app.key(KeyCode::Esc);
        app.key(KeyCode::Char(key));
        app.type_text("Title");
        assert_eq!(text(&app), expected, "after Esc {key}");
    }
}

#[test]
fn the_paragraph_type_can_be_set_after_deleting_everything() {
    for source in ["Some text\n\nMore\n", "---\n", "| A |\n|---|\n| 1 |\n"] {
        let mut app = app(source);
        // Rules and tables are deleted as a whole.
        if source.starts_with("Some") {
            app.key_with(KeyCode::Char('A'), CTRL_SHIFT);
        }
        app.key(KeyCode::Delete);
        app.key(KeyCode::Esc);
        app.key(KeyCode::Char('1'));
        app.type_text("Title");
        assert_eq!(text(&app), "# Title\n", "after deleting {source:?}");
    }
}

#[test]
fn an_empty_document_is_not_modified_until_something_is_typed() {
    let mut app = TestApp::untitled(72, 24, Document::new());
    assert!(!app.app.is_dirty());
    app.ctrl('q');
    assert!(app.app.should_quit());
}

// ----- locked blocks -------------------------------------------------------

const LOCKED: &str = r#"<div data-part="signature" contenteditable="false"><table><tr><td><img src="cid:me" alt="Me"></td><td><b style="color:red">Rob</b><br>Example</td></tr></table></div>"#;

/// Open a page with a locked block, run `edit`, and return the app and what it saved.
fn edit_locked(is_enabled: bool, edit: impl FnOnce(&mut TestApp)) -> (TestApp, String) {
    let source = format!(
        "<body>\n<p>Reply</p>\n{LOCKED}\n<p>Wrote:</p>\n<blockquote type=\"cite\">\n\
         <p class=\"a\">One</p>\n<p class=\"b\">Two</p>\n</blockquote>\n</body>\n"
    );
    edit_page(&source, is_enabled, edit)
}

fn edit_page(source: &str, is_enabled: bool, edit: impl FnOnce(&mut TestApp)) -> (TestApp, String) {
    let path = temp_file("html");
    std::fs::write(&path, source).expect("write fixture");
    let loaded = load_document_with(&path, is_enabled).expect("load");
    let mut app = App::new(
        loaded.document,
        Some(path.clone()),
        loaded.format,
        loaded.message,
    );
    app.set_locked_blocks(is_enabled);
    app.set_source(loaded.source);
    app.set_file_content(loaded.content);
    let mut app = TestApp::with_app(72, 24, app);
    edit(&mut app);
    app.ctrl('s');
    let saved = std::fs::read_to_string(&path).expect("read back");
    let _ = std::fs::remove_file(&path);
    (app, saved)
}

#[test]
fn locked_blocks_survive_edits_around_them() {
    let (app, saved) = edit_locked(true, |app| {
        app.key(KeyCode::End);
        app.type_text(" new");
        app.key(KeyCode::Down);
        app.key(KeyCode::Home);
        app.type_text("Above");
    });
    let shown = app.buffer_lines().join("\n");
    assert!(
        shown.contains("Rob") && shown.contains("Example"),
        "{shown}"
    );
    assert!(!shown.contains("contenteditable"), "{shown}");
    let expected = format!("<p>Reply new</p>\n<p>Above</p>\n{LOCKED}\n");
    assert!(saved.contains(&expected), "{saved}");
    // They are still locked after saving.
    assert!(app.app.document().paragraphs[2].is_locked());
}

#[test]
fn the_locked_block_with_the_cursor_is_highlighted_as_a_whole() {
    let (app, _) = edit_locked(true, |app| {
        assert_eq!(highlighted(app), "");
        app.key(KeyCode::Down);
        assert_eq!(highlighted(app), "Me     Rob    Example");
        app.key(KeyCode::End);
        assert_eq!(highlighted(app), "Me     Rob    Example");
        app.key_with(KeyCode::Left, KeyModifiers::SHIFT);
        assert!(!highlighted(app).contains("Example"));
        app.key(KeyCode::Right);
        app.key(KeyCode::Down);
    });
    assert_eq!(highlighted(&app), "");
}

#[test]
fn there_is_room_above_a_locked_block() {
    for source in [
        format!("{LOCKED}\n<p>Wrote:</p>\n"),
        format!("<p></p>\n{LOCKED}\n"),
        "<p></p>\n<p>Wrote:</p>\n".to_string(),
    ] {
        let (app, saved) = edit_page(&source, true, |app| assert!(!app.app.is_dirty()));
        assert_eq!(saved, source);
        assert_eq!(
            app.app.document().paragraphs[0],
            tdoc::Paragraph::new_text()
        );

        let (_, saved) = edit_page(&source, true, |app| app.type_text("Hello"));
        let rest = source.strip_prefix("<p></p>\n").unwrap_or(&source);
        assert!(saved.ends_with(&format!("<p>Hello</p>\n{rest}")), "{saved}");
    }
}

#[test]
fn locked_blocks_are_not_changed_by_any_format() {
    let (app, saved) = edit_locked(true, |app| {
        app.key(KeyCode::Down);
        app.key(KeyCode::Esc);
        app.key(KeyCode::Char('1'));
        choose(app, 'e', "Select All");
        app.ctrl('b');
    });
    assert!(saved.contains(&format!("\n{LOCKED}\n")), "{saved}");
    assert!(saved.contains("<p><b>Reply</b></p>"), "{saved}");
    drop(app);
}

#[test]
fn edits_that_would_break_a_lock_are_explained() {
    let (app, saved) = edit_locked(true, |app| {
        app.key(KeyCode::Down);
        app.key(KeyCode::Esc);
        app.key(KeyCode::Char('9'));
        let shown = app.buffer_lines().join("\n");
        assert!(shown.contains("This block is locked"), "{shown}");
    });
    assert!(saved.contains(&format!("\n{LOCKED}\n")), "{saved}");
    drop(app);
}

#[test]
fn locked_blocks_are_deleted_as_a_whole() {
    let (_, saved) = edit_locked(true, |app| {
        app.key(KeyCode::Down);
        app.key(KeyCode::Home);
        app.key(KeyCode::Delete);
    });
    assert!(
        !saved.contains("signature") && !saved.contains("Rob"),
        "{saved}"
    );
}

#[test]
fn answering_within_a_quote_keeps_both_parts() {
    let (_, saved) = edit_locked(true, |app| {
        app.key_with(KeyCode::End, KeyModifiers::CONTROL);
        app.key(KeyCode::Up);
        app.key(KeyCode::End);
        app.key(KeyCode::Enter);
        app.key(KeyCode::Enter);
        app.type_text("Answer");
    });
    let expected = "<blockquote type=\"cite\">\n<p class=\"a\">One</p>\n</blockquote>\n\
                    <p>Answer</p>\n<blockquote type=\"cite\">\n<p class=\"b\">Two</p>\n</blockquote>";
    assert!(saved.contains(expected), "{saved}");
}

#[test]
fn blocks_are_only_locked_if_asked_to() {
    let (app, saved) = edit_locked(false, |app| {
        let paragraphs = &app.app.document().paragraphs;
        assert!(!paragraphs.iter().any(tdoc::Paragraph::is_locked));
        choose(app, 'e', "Select All");
        app.ctrl('b');
    });
    assert!(!saved.contains(LOCKED), "{saved}");
    drop(app);
}

// ----- without color ---------------------------------------------------------------

const EVERYTHING: &str = "# Title\n\n## Two\n\nplain **bold** `code` <mark>marked</mark> [link](u) \
![image](i.png)\n\n> [!WARNING]\n> alert\n\n- [x] done\n\n```rust\nblock\n```\n\n\
| a | b |\n| - | - |\n| c | d |\n\nteh end\n";

fn mono_app(source: &str) -> TestApp {
    let mut app = markdown_app(source);
    app.app.set_theme(crate::theme::Theme::mono());
    app.draw();
    app
}

fn modifier_of(app: &TestApp, needle: &str) -> Modifier {
    app.terminal.backend().buffer()[find(app, needle)].modifier
}

/// Any color would be more than just a flaw: with `NO_COLOR`, crossterm turns it into a
/// sequence that ends reverse video.
fn assert_colorless(app: &TestApp, what: &str) {
    for cell in &app.terminal.backend().buffer().content {
        let colors = (cell.fg, cell.bg);
        assert_eq!(colors, (Color::Reset, Color::Reset), "{what}: {cell:?}");
    }
}

#[test]
fn nothing_has_a_color_in_mono() {
    let mut app = mono_app(EVERYTHING);
    for reveal_codes in [false, true] {
        // The cursor is on everything once, and everything is selected once.
        for _ in 0..40 {
            assert_colorless(&app, "moving");
            app.key(KeyCode::Down);
        }
        app.key_with(KeyCode::Home, KeyModifiers::CONTROL);
        for _ in 0..80 {
            assert_colorless(&app, "selecting");
            app.key_with(KeyCode::Right, KeyModifiers::SHIFT);
        }
        app.key_with(KeyCode::Home, KeyModifiers::CONTROL);
        if !reveal_codes {
            app.key(KeyCode::F(9));
        }
    }
    app.key(KeyCode::F(9));

    // All menus, with every entry selected.
    app.key(KeyCode::F(10));
    for _ in 0..MENU_BAR.len() {
        app.key(KeyCode::Down);
        for _ in 0..15 {
            assert_colorless(&app, "menu bar");
            app.key(KeyCode::Down);
        }
        app.key(KeyCode::Right);
    }
    app.key(KeyCode::Esc);
    app.key(KeyCode::Esc);
    let mut app = mono_app(EVERYTHING);
    app.key(KeyCode::Esc);
    for _ in 0..40 {
        assert_colorless(&app, "format menu");
        app.key(KeyCode::Down);
    }

    // All dialogs that a key opens.
    for (key, what) in [
        ('f', "Find: "),
        ('g', "Filter: "),
        ('k', "URL:"),
        ('o', "Open File"),
        ('q', "Unsaved Changes"),
    ] {
        let mut app = mono_app(EVERYTHING);
        if key == 'q' {
            app.type_text("x");
        }
        app.ctrl(key);
        assert!(screen_contains(&app, what), "{what}");
        assert_colorless(&app, what);
        app.type_text("e");
        app.key(KeyCode::Tab);
        assert_colorless(&app, what);
    }
    let mut app = mono_app(EVERYTHING);
    app.key(KeyCode::F(7));
    assert!(screen_contains(&app, "Check Spelling"));
    assert_colorless(&app, "spelling");
}

#[test]
fn bars_and_menus_are_reversed_in_mono() {
    let mut app = mono_app("text\n");
    let reversed = |app: &TestApp, needle| modifier_of(app, needle).contains(Modifier::REVERSED);
    let buffer = app.terminal.backend().buffer();
    let bottom = buffer.area.height - 1;
    for x in 0..buffer.area.width {
        let cell = &buffer[(x, bottom)];
        assert!(cell.modifier.contains(Modifier::REVERSED), "status bar {x}");
    }
    assert!(!reversed(&app, "text"));

    // The open menu is a hole in the bar, and the selected entry a bar in the menu.
    app.key(KeyCode::F(10));
    app.key(KeyCode::Down);
    assert!(!reversed(&app, "File"));
    assert!(reversed(&app, "dit "));
    let rows = |app: &TestApp| -> Vec<bool> {
        let (x, y) = find(app, "Open");
        let buffer = app.terminal.backend().buffer();
        let is_reversed = |y| buffer[(x, y)].modifier.contains(Modifier::REVERSED);
        (y - 1..y + 4).map(is_reversed).collect()
    };
    let before = rows(&app);
    assert!(before.iter().filter(|&&reversed| reversed).count() <= 1);
    app.key(KeyCode::Down);
    let after = rows(&app);
    assert_ne!(before, after);
    assert_eq!(after.iter().filter(|&&reversed| reversed).count(), 1);
}

#[test]
fn selected_text_can_be_told_apart_in_mono() {
    let mut app = mono_app("one <mark>two</mark> three\n");
    let reversed = Modifier::REVERSED;
    assert_eq!(modifier_of(&app, "one"), Modifier::empty());
    assert_eq!(modifier_of(&app, "two"), reversed);
    app.key_with(KeyCode::End, KeyModifiers::SHIFT);
    assert_eq!(modifier_of(&app, "one"), reversed);
    assert_eq!(modifier_of(&app, "two"), Modifier::UNDERLINED);
    assert_eq!(modifier_of(&app, "three"), reversed);
    // Nothing is left of it.
    app.key(KeyCode::Home);
    assert_eq!(modifier_of(&app, "one"), Modifier::empty());
    assert_eq!(modifier_of(&app, "two"), reversed);
}

#[test]
fn matches_can_be_told_apart_in_mono() {
    let mut app = mono_app("one x\n\none y\n");
    app.ctrl('f');
    app.type_text("one");
    let found = Modifier::BOLD | Modifier::UNDERLINED;
    assert_eq!(modifier_of(&app, "one x"), found | Modifier::REVERSED);
    assert_eq!(modifier_of(&app, "one y"), found);
}

#[test]
fn code_and_the_object_at_the_cursor_can_be_told_apart_in_mono() {
    let mut app =
        mono_app("a `inline` ![pic](i.png)\n\n```\nblock\n```\n\n| h |\n| - |\n| cell |\n");
    assert_eq!(modifier_of(&app, "inline"), Modifier::DIM);
    assert_eq!(modifier_of(&app, "block"), Modifier::empty());
    assert_eq!(modifier_of(&app, "pic"), Modifier::empty());
    assert_eq!(modifier_of(&app, "cell"), Modifier::empty());
    press_times(&mut app, KeyCode::Right, 13);
    assert_eq!(modifier_of(&app, "pic"), Modifier::BOLD);
    press_times(&mut app, KeyCode::Down, 2);
    assert_eq!(modifier_of(&app, "cell"), Modifier::BOLD);
}

#[test]
fn problems_with_the_configuration_are_shown() {
    let config = Config {
        theme: "nrod".to_string(),
        ..Config::default()
    };
    let app = TestApp::with_config(72, 10, Document::new(), config);
    assert!(status(&app).contains("there is no theme \"nrod\""));
}

/// The colors for selected text can be the same as those for something else.
#[test]
fn fills_are_not_told_apart_by_their_color() {
    let colors = "[dark]\nselection_bg = \"red\"\nselection_fg = \"blue\"\n\
                  highlight_bg = \"red\"\nhighlight_fg = \"green\"";
    let colors = crate::theme::DEFAULT_COLORS.with(&colors.parse().unwrap());
    let mut app = markdown_app("one <mark>two</mark>\n");
    app.app.set_theme(crate::theme::Theme::new(colors.unwrap()));
    app.draw();
    let colors_of = |app: &TestApp, needle| {
        let cell = &app.terminal.backend().buffer()[find(app, needle)];
        (cell.fg, cell.bg)
    };
    assert_eq!(colors_of(&app, "one"), (Color::Reset, Color::Reset));
    assert_eq!(colors_of(&app, "two"), (Color::Green, Color::Red));
    app.key_with(KeyCode::End, KeyModifiers::SHIFT);
    assert_eq!(colors_of(&app, "one"), (Color::Blue, Color::Red));
    assert_eq!(colors_of(&app, "two"), (Color::Blue, Color::Red));
}
