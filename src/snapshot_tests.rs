//! SVG snapshot tests for full-app interactions.
//!
//! Each test drives the real `App` through synthetic key/mouse events and
//! snapshots the rendered terminal as SVG (see [`crate::test_harness`]).
//! Review changed snapshots with `cargo insta review`; the `.snap.svg` files
//! under `src/snapshots/` open directly in a browser.

use crossterm::event::{Event, KeyCode, KeyModifiers};
use tdoc::{Document, ftml};

use super::TestApp;
use crate::app::{App, DocumentFormat};
use crate::config::Config;

const WIDTH: u16 = 72;
const HEIGHT: u16 = 18;

/// Emit one binary insta snapshot named `<name>.svg`.
fn assert_svg(name: &str, app: &mut TestApp) {
    let svg = app.svg();
    let mut settings = insta::Settings::clone_current();
    settings.set_prepend_module_to_snapshot(false);
    settings.set_omit_expression(true);
    settings.bind(|| {
        insta::assert_binary_snapshot!(format!("{name}.svg").as_str(), svg.into_bytes());
    });
}

fn sample_document() -> Document {
    ftml! {
        h1 { "Packing List" }
        p { "Pack the " b { "essentials" } " before the " i { "long" } " trip." }
        ul {
            li { p { "Passport" } }
            li { p { "Tickets" } }
        }
        quote {
            p { "Travel light." }
        }
    }
}

fn sample_app() -> TestApp {
    TestApp::new(WIDTH, HEIGHT, sample_document())
}

const MARKDOWN_TABLE: &str = "# Team\n\nIntro paragraph before the table.\n\n| Name | Role | Notes |\n| --- | --- | --- |\n| Alice | Developer | Works on the parser and the renderer |\n| Bob | Designer | UI |\n\nClosing paragraph after the table.\n";

fn table_document() -> Document {
    tdoc::markdown::parse(std::io::Cursor::new(MARKDOWN_TABLE)).expect("parse markdown")
}

#[test]
fn markdown_table_renders_with_box_drawing_borders() {
    let doc = table_document();
    let table_count = doc
        .paragraphs
        .iter()
        .filter(|p| p.paragraph_type() == tdoc::ParagraphType::Table)
        .count();
    assert_eq!(table_count, 1, "markdown should parse into one table");

    let mut app = TestApp::new(WIDTH, HEIGHT, doc);
    app.draw();
    let lines = app.buffer_lines();
    // The cell backend merges the engine's grid strokes into proper box-drawing
    // junctions: corners (┌┐└┘) and tees/crosses (┬┴├┤┼).
    assert!(
        lines.iter().any(|l| l.contains('─')),
        "expected a horizontal table border"
    );
    assert!(
        lines.iter().any(|l| l.contains('│')),
        "expected vertical table borders"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains('┌') && l.contains('┬') && l.contains('┐')),
        "expected a top border with corner and tee glyphs"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains('└') && l.contains('┴') && l.contains('┘')),
        "expected a bottom border with corner and tee glyphs"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains('├') && l.contains('┼') && l.contains('┤')),
        "expected an interior row separator with junction glyphs"
    );
}

#[test]
fn table_document_renders() {
    let mut app = TestApp::new(WIDTH, HEIGHT, table_document());
    assert_svg("table_document_renders", &mut app);
}

#[test]
fn table_at_cursor_is_highlighted() {
    let mut app = TestApp::new(WIDTH, HEIGHT, table_document());
    app.key(KeyCode::Down);
    app.key(KeyCode::Down);
    assert_svg("table_at_cursor_is_highlighted", &mut app);
}

#[test]
fn cursor_is_drawn_inside_the_table() {
    let mut app = TestApp::new(WIDTH, HEIGHT, table_document());
    app.draw();

    // The table's on-screen rows; recomputed each step since navigation can
    // scroll the view, which shifts every row's visual y.
    let table_rows = |app: &TestApp| -> Vec<usize> {
        app.buffer_lines()
            .iter()
            .enumerate()
            .filter(|(_, line)| {
                line.contains('│') || line.contains('┌') || line.contains('├') || line.contains('└')
            })
            .map(|(i, _)| i)
            .collect()
    };
    assert!(
        !table_rows(&app).is_empty(),
        "expected the table to be drawn"
    );

    // Walking down with the arrow keys should at some point place the visible
    // terminal cursor on one of the table's rows.
    let mut cursor_entered_table = false;
    for _ in 0..12 {
        app.key(KeyCode::Down);
        app.draw();
        if let Some(pos) = app.cursor_position()
            && table_rows(&app).contains(&(pos.y as usize))
        {
            cursor_entered_table = true;
            break;
        }
    }
    assert!(
        cursor_entered_table,
        "the terminal cursor should be drawn within the table while navigating through it"
    );
}

#[test]
fn initial_document() {
    let mut app = sample_app();
    assert_svg("initial_document", &mut app);
}

/// The page margin is responsive: flush-left on narrow terminals, a small gutter
/// at medium widths, and centered with a capped text measure when wide. This
/// mirrors classic Pure (see [`crate::app::page_margin`]).
#[test]
fn page_margin_is_responsive() {
    use crate::app::page_margin;
    // Narrow: single-cell gutter only.
    assert_eq!(page_margin(40), 1);
    assert_eq!(page_margin(59), 1);
    // Medium: a two-cell gutter.
    assert_eq!(page_margin(60), 2);
    assert_eq!(page_margin(99), 2);
    // Wide: center the content, capping the measure near 92 columns.
    assert_eq!(page_margin(100), 4);
    assert_eq!(page_margin(140), 24);
    assert_eq!(page_margin(200), 54);
    // The capped text measure stays roughly constant once centered.
    for w in [120, 160, 200, 300] {
        let measure = w - 2 * page_margin(w);
        assert!(
            (90..=100).contains(&measure),
            "width {w}: text measure {measure} should stay near ~92 columns"
        );
    }
}

/// Render the same document at several terminal widths and confirm the left
/// gutter actually grows (content is indented and, when wide, centered) rather
/// than always hugging the left edge.
#[test]
fn rendered_left_gutter_grows_with_width() {
    let leading_spaces = |app: &TestApp| -> usize {
        let lines = app.buffer_lines();
        let content = &lines[..lines.len().saturating_sub(1)]; // skip the status bar
        content
            .iter()
            .filter(|l| !l.trim().is_empty())
            .map(|l| l.len() - l.trim_start().len())
            .min()
            .unwrap_or(0)
    };

    let mut narrow = TestApp::new(50, 18, sample_document());
    narrow.draw();
    let mut wide = TestApp::new(140, 18, sample_document());
    wide.draw();

    assert!(
        leading_spaces(&wide) > leading_spaces(&narrow) + 10,
        "a wide terminal should center content with a much larger gutter \
         (narrow={}, wide={})",
        leading_spaces(&narrow),
        leading_spaces(&wide),
    );
}

/// Checklist markers render as the classic bracketed text (`[✓] ` / `[ ] `)
/// directly abutting the item text — not a wide-gap drawn box.
#[test]
fn checklist_renders_bracket_markers() {
    let doc = ftml! {
        checklist {
            done { "Write the parser" }
            todo { "Write the docs" }
        }
    };
    let mut app = TestApp::new(WIDTH, HEIGHT, doc);
    app.draw();
    let lines = app.buffer_lines();
    assert!(
        lines.iter().any(|l| l.contains("[✓] Write the parser")),
        "checked item should render `[✓] ` immediately before its text"
    );
    assert!(
        lines.iter().any(|l| l.contains("[ ] Write the docs")),
        "unchecked item should render `[ ] ` immediately before its text"
    );
}

/// A code block is only modestly inset, not pushed ~10 columns in (the old
/// pixel inset interpreted as cells).
#[test]
fn code_block_is_not_over_indented() {
    let doc = ftml! {
        p { "Intro." }
        code { "fn main() {}" }
    };
    let mut app = TestApp::new(WIDTH, HEIGHT, doc);
    app.draw();
    let code = app
        .buffer_lines()
        .into_iter()
        .find(|l| l.contains("fn main"))
        .expect("code line on screen");
    let indent = code.len() - code.trim_start().len();
    assert!(
        indent <= 4,
        "code should be modestly inset, got {indent} columns: {code:?}"
    );
}

/// Scrolling can't push the whole document off the top into empty space: after
/// wheeling far past the end of a short document, content is still visible.
#[test]
fn over_scroll_keeps_content_visible() {
    use crossterm::event::{MouseEvent, MouseEventKind};
    let doc = ftml! {
        h1 { "Doc" }
        p { "Alpha" } p { "Beta" } p { "Gamma" }
    };
    let mut app = TestApp::new(40, 12, doc);
    app.draw();
    for _ in 0..40 {
        app.event(Event::Mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 5,
            row: 5,
            modifiers: KeyModifiers::NONE,
        }));
    }
    let lines = app.buffer_lines();
    let content_rows = lines[..lines.len() - 1]
        .iter()
        .filter(|l| !l.trim().is_empty())
        .count();
    assert!(
        content_rows > 0,
        "over-scrolling must not leave a blank document"
    );
}

/// Without line drawing, H2/H3 headings get a rule (`===`/`---`) beneath them so heading levels stay
/// distinguishable in a terminal (which has no font sizes). H1 is centered and
/// gets no rule.
#[test]
fn headings_get_underline_rules() {
    let doc = ftml! {
        h1 { "Title" }
        h2 { "Section Two" }
        p { "Body." }
        h3 { "Sub Three" }
    };
    let mut app = TestApp::new(50, 20, doc);
    app.app.set_line_drawing(false);
    app.draw();
    let lines = app.buffer_lines();
    let row_of = |needle: &str| lines.iter().position(|l| l.contains(needle));
    let h2 = row_of("Section Two").expect("H2 visible");
    let h3 = row_of("Sub Three").expect("H3 visible");
    assert!(
        lines[h2 + 1].contains("==========="),
        "H2 should be underlined with '=': {:?}",
        lines[h2 + 1]
    );
    assert!(
        lines[h3 + 1].contains("---------"),
        "H3 should be underlined with '-': {:?}",
        lines[h3 + 1]
    );
}

/// Without line drawing, code blocks are fenced with a full-width `-` rule above and below (classic
/// Pure), and the code text itself is flush with the body (no indent).
#[test]
fn code_block_has_fence_rules() {
    let doc = ftml! {
        p { "Intro." }
        code { "fn main() {}" }
        p { "Outro." }
    };
    let mut app = TestApp::new(60, 20, doc);
    app.app.set_line_drawing(false);
    app.draw();
    let lines = app.buffer_lines();
    let code = lines
        .iter()
        .position(|l| l.contains("fn main"))
        .expect("code visible");
    let is_fence = |s: &str| {
        let t = s.trim();
        t.len() >= 4 && t.chars().all(|c| c == '-')
    };
    assert!(
        is_fence(&lines[code - 1]),
        "expected a `-` fence above the code: {:?}",
        lines[code - 1]
    );
    assert!(
        is_fence(&lines[code + 1]),
        "expected a `-` fence below the code: {:?}",
        lines[code + 1]
    );
}

/// Without line drawing, the quote bar is a literal ASCII `|`, the way classic Pure drew it — not a
/// box-drawing rule.
#[test]
fn quote_bar_is_ascii_pipe() {
    let doc = ftml! {
        quote { p { "Heed this." } }
    };
    let mut app = TestApp::new(50, 12, doc);
    app.app.set_line_drawing(false);
    app.draw();
    let bar = content_line_with(&app, "Heed this.");
    assert!(
        bar.starts_with('|'),
        "quote line should start with an ASCII pipe: {bar:?}"
    );
    assert!(
        !bar.contains('│'),
        "quote bar should not use a box-drawing glyph: {bar:?}"
    );
}

/// The bar of a quote spans the borders of tables at its start and end, too. (#128)
#[test]
fn quote_bar_spans_table_borders() {
    let table = "| A | B |\n> |---|---|\n> | c | d |";
    let nested = table.replace("\n> ", "\n> > ");
    let cases = [
        (format!("Text\n\n> {table}\n>\n> x\n"), 7),
        (format!("Text\n\n> x\n>\n> {table}\n\nText\n"), 7),
        (format!("Text\n\n> {table}\n\nText\n"), 5),
        (format!("Text\n\n> x\n>\n> > {nested}\n>\n> x\n"), 9),
    ];
    for (markdown, height) in cases {
        let doc = tdoc::markdown::parse(std::io::Cursor::new(&markdown)).unwrap();
        let mut app = TestApp::new(40, 20, doc);
        for (line_drawing, bar) in [(true, '▌'), (false, '|')] {
            app.app.set_line_drawing(line_drawing);
            app.draw();
            let lines = app.buffer_lines();
            let bars = |line: &String| line.chars().take(4).filter(|&c| c == bar).count();
            let rows = lines.iter().filter(|line| bars(line) > 0).count();
            assert_eq!(rows, height, "{markdown}\n{}", lines.join("\n"));
            // Every line of a table has the same bars.
            let is_table = |line: &&String| line.contains(['┌', '│', '├', '└']);
            let table: Vec<usize> = lines.iter().filter(is_table).map(bars).collect();
            let depth = if markdown.contains("> >") { 2 } else { 1 };
            assert_eq!(table, [depth; 5], "{markdown}\n{}", lines.join("\n"));
        }
    }
}

/// The bar is there even if only the bottom border of the table is in view.
#[test]
fn quote_bar_is_next_to_the_border_of_a_scrolled_table() {
    use crossterm::event::{Event, MouseEvent, MouseEventKind};
    let paragraphs = "\n\nText".repeat(20);
    let markdown = format!("Text\n\n> | A | B |\n> |---|---|\n> | c | d |{paragraphs}\n");
    let doc = tdoc::markdown::parse(std::io::Cursor::new(markdown)).unwrap();
    let mut app = TestApp::new(40, 12, doc);
    // Two steps of three lines leave only the last line of the table.
    for _ in 0..2 {
        app.event(Event::Mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 5,
            row: 5,
            modifiers: KeyModifiers::NONE,
        }));
    }
    app.draw();
    let lines = app.buffer_lines();
    assert!(!lines.iter().any(|line| line.contains('│')), "{lines:?}");
    let border = lines.iter().find(|line| line.contains('└')).unwrap();
    assert!(border.contains('▌'), "{border:?}");
}

/// The status bar reports the cursor as a *content* line/column, the block-type
/// breadcrumb (`Header Lvl N`), and classic Pure's line + word counts. A leading
/// H1 carries a 3-line top margin that counts as content, so the title sits on
/// content line 4.
#[test]
fn status_bar_reports_classic_line_and_word_counts() {
    let doc = ftml! {
        h1 { "Title" }
        p { "two words" }
    };
    let mut app = TestApp::new(60, 20, doc);
    app.draw();
    let status = app
        .buffer_lines()
        .last()
        .cloned()
        .unwrap_or_default()
        .trim()
        .to_string();
    assert!(
        status.starts_with("4:1 "),
        "H1 with its 3-line top margin should put the cursor on content line 4: {status:?}"
    );
    assert!(
        status.contains("Header Lvl 1"),
        "block breadcrumb should read `Header Lvl 1`: {status:?}"
    );
    // Content lines = 3-line H1 top margin + title + 3-line gap + paragraph = 8
    // (margins that classic Pure counted, but not decorations); word count is
    // Title + "two words" = 3.
    assert!(
        status.contains(", 8 lines, 3 words"),
        "expected classic content-line + word counts: {status:?}"
    );
}

/// A single click on the scrollbar track jumps the scroll there (most terminals
/// don't deliver a drag stream, so click-to-jump is what makes it usable).
#[test]
fn scrollbar_click_jumps() {
    use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let doc = ftml! {
        h1 { "D" }
        p { "a" } p { "b" } p { "c" } p { "d" } p { "e" } p { "f" }
        p { "g" } p { "h" } p { "i" } p { "j" } p { "k" } p { "l" }
    };
    let mut app = TestApp::new(80, 14, doc);
    app.draw();
    let first_letter = |app: &TestApp| -> String {
        let lines = app.buffer_lines();
        lines[..lines.len() - 1]
            .iter()
            .find(|l| {
                let t = l.trim();
                t.len() == 1 && t.chars().next().unwrap().is_ascii_lowercase()
            })
            .map(|l| l.trim().to_string())
            .unwrap_or_default()
    };
    let before = first_letter(&app);
    let sb = 79u16;
    // A click (down+up, no drag) low on the scrollbar.
    app.event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: sb,
        row: 10,
        modifiers: KeyModifiers::NONE,
    }));
    app.event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Up(MouseButton::Left),
        column: sb,
        row: 10,
        modifiers: KeyModifiers::NONE,
    }));
    assert_ne!(
        before,
        first_letter(&app),
        "clicking down the scrollbar track should scroll the document"
    );
}

/// Vertical cursor movement walks through every line of a code block (the lines
/// carry cumulative byte offsets, so navigation doesn't stall on the first one).
#[test]
fn cursor_moves_through_code_block_lines() {
    let doc = ftml! {
        p { "before" }
        code { "line one\nline two\nline three" }
        p { "after" }
    };
    let mut app = TestApp::new(50, 16, doc);
    app.draw();
    let mut rows = vec![app.cursor_position().map(|p| p.y)];
    for _ in 0..4 {
        app.key(KeyCode::Down);
        rows.push(app.cursor_position().map(|p| p.y));
    }
    // The cursor visits four distinct rows (before + 3 code lines) before reaching
    // the trailing paragraph — i.e. it doesn't get stuck on the first code line.
    let distinct: std::collections::BTreeSet<_> = rows.iter().flatten().collect();
    assert!(
        distinct.len() >= 4,
        "cursor should descend through the code block, visited rows: {rows:?}"
    );
}

#[test]
fn typing_inserts_text() {
    let mut app = sample_app();
    app.type_text("Summer ");
    assert_svg("typing_inserts_text", &mut app);
}

#[test]
fn undo_reverts_typing_and_redo_restores_it() {
    let mut app = sample_app();
    app.type_text("Summer ");
    app.ctrl('z');
    assert_svg("undo_reverts_typing", &mut app);
    app.ctrl('y');
    assert_svg("redo_restores_typing", &mut app);
}

#[test]
fn nothing_to_undo_shows_status_message() {
    let mut app = sample_app();
    app.ctrl('z');
    assert_svg("nothing_to_undo", &mut app);
}

#[test]
fn undo_restores_paragraph_break() {
    let mut app = sample_app();
    for _ in 0..7 {
        app.key(KeyCode::Right);
    }
    app.key(KeyCode::Enter);
    assert_svg("paragraph_break", &mut app);
    app.ctrl('z');
    assert_svg("paragraph_break_undone", &mut app);
}

#[test]
fn selection_highlights_text() {
    let mut app = sample_app();
    for _ in 0..7 {
        app.key_with(KeyCode::Right, KeyModifiers::SHIFT);
    }
    assert_svg("selection_highlight", &mut app);
}

/// The single content line, with surrounding layout padding trimmed. Panics
/// if the needle is not visible.
fn content_line_with(app: &TestApp, needle: &str) -> String {
    app.buffer_lines()
        .into_iter()
        .find(|line| line.contains(needle))
        .map(|line| line.trim().to_string())
        .unwrap_or_else(|| panic!("{needle:?} not on screen"))
}

#[test]
fn find_highlights_all_matches_and_the_current_one() {
    let source = "# Tea\n\nTea, **tea** and tea, steam. A li**ttle te**a.\n\n- Größe: tea\n\n\
                  | Tea | Kind of tea |\n| --- | --- |\n| x | tea or tea |\n";
    let doc = tdoc::markdown::parse(std::io::Cursor::new(source)).expect("parse markdown");
    let mut app = TestApp::new(WIDTH, HEIGHT, doc);
    app.ctrl('f');
    app.type_text("tea");
    app.ctrl('n');
    app.ctrl('n');
    assert_svg("find_matches", &mut app);

    // The last match of the table.
    app.ctrl('p');
    app.ctrl('p');
    app.ctrl('p');
    assert_svg("find_match_in_table", &mut app);

    app.key(KeyCode::Esc);
    let svg = app.svg();
    assert!(!svg.contains("#29b8db"), "highlights stay: {svg}");
}

#[test]
fn backspace_deletes_the_active_selection() {
    let mut app = TestApp::new(WIDTH, HEIGHT, ftml! { p { "Hello World" } });
    // Select "Hello" (cursor anchored at the start, focus after the 'o').
    for _ in 0..5 {
        app.key_with(KeyCode::Right, KeyModifiers::SHIFT);
    }
    app.key(KeyCode::Backspace);
    // The whole selection is gone — not just the character before the cursor,
    // which would leave "Hell World".
    assert_eq!(content_line_with(&app, "World"), "World");
}

#[test]
fn delete_deletes_the_active_selection() {
    let mut app = TestApp::new(WIDTH, HEIGHT, ftml! { p { "Hello World" } });
    for _ in 0..5 {
        app.key_with(KeyCode::Right, KeyModifiers::SHIFT);
    }
    app.key(KeyCode::Delete);
    // The whole selection is gone — not just the character at the cursor,
    // which would leave "HelloWorld".
    assert_eq!(content_line_with(&app, "World"), "World");
}

#[test]
fn context_menu_opens() {
    let mut app = sample_app();
    app.key(KeyCode::Esc);
    assert_svg("context_menu", &mut app);
}

/// Esc then `>` opens the "Nest inside…" submenu of container types.
#[test]
fn nest_submenu_opens() {
    let mut app = sample_app();
    app.key(KeyCode::Esc);
    app.key(KeyCode::Char('>'));
    assert_svg("nest_submenu", &mut app);
}

/// Terminals disagree on whether a shifted punctuation key also reports SHIFT (Windows
/// does, most others do not), so `>` must open the submenu either way.
#[test]
fn nest_submenu_opens_with_shift_reported() {
    let mut app = sample_app();
    app.key(KeyCode::Esc);
    app.key_with(KeyCode::Char('>'), KeyModifiers::SHIFT);
    let menu = app.buffer_lines().join("\n");
    assert!(
        menu.contains("Nest inside…"),
        "Shift+`>` opens the same submenu as a bare `>`:\n{menu}"
    );
}

/// Indenting a bullet (`Tab`) nests it under the previous item and renders it visibly
/// indented in the terminal (nested-list indent step).
#[test]
fn indent_nests_bullet_item() {
    let doc = ftml! {
        ul {
            li { p { "alpha" } }
            li { p { "beta" } }
        }
    };
    let mut app = TestApp::new(WIDTH, HEIGHT, doc);
    app.key(KeyCode::Down);
    app.key(KeyCode::Tab);
    assert_svg("indent_nests_bullet_item", &mut app);
}

/// "Nest…" is always on offer — anything can go inside a container — while "Unnest"
/// shows only where there is a container to come out of. (A tall terminal so the whole
/// menu fits on screen.)
#[test]
fn unnest_is_offered_only_inside_a_container() {
    let doc = ftml! {
        p { "loose" }
        quote {
            p { "first" }
            p { "second" }
        }
    };
    let mut app = TestApp::new(WIDTH, 40, doc);
    app.key(KeyCode::Esc);
    let menu = app.buffer_lines().join("\n");
    assert!(menu.contains("Nest…"), "top level offers Nest…:\n{menu}");
    assert!(
        !menu.contains("Unnest"),
        "a top-level paragraph has nothing to unnest from:\n{menu}"
    );

    app.key(KeyCode::Esc); // close
    app.key(KeyCode::Down); // into the quote
    app.key(KeyCode::Esc);
    let menu = app.buffer_lines().join("\n");
    assert!(
        menu.contains("Unnest"),
        "a quoted paragraph offers Unnest:\n{menu}"
    );
    assert!(
        menu.contains("Nest…"),
        "nesting stays on offer inside a container too:\n{menu}"
    );
}

/// Unnest lifts the whole selection out by one level, so it is offered only while the
/// selection stays inside a single container — not when it straddles two.
#[test]
fn unnest_is_skipped_for_a_selection_spanning_two_containers() {
    let doc = ftml! {
        quote {
            p { "first" }
            p { "second" }
        }
        quote {
            p { "third" }
        }
    };
    let mut app = TestApp::new(WIDTH, 40, doc);
    app.key_with(KeyCode::Down, KeyModifiers::SHIFT); // "first" + "second"
    app.key(KeyCode::Esc);
    let menu = app.buffer_lines().join("\n");
    assert!(
        menu.contains("Unnest"),
        "two paragraphs of the same quote come out together:\n{menu}"
    );

    app.key(KeyCode::Esc); // close, keeping the selection
    app.key_with(KeyCode::Down, KeyModifiers::SHIFT); // extend into the second quote
    app.key(KeyCode::Esc);
    let menu = app.buffer_lines().join("\n");
    assert!(
        !menu.contains("Unnest"),
        "a selection straddling two quotes has no single level to leave:\n{menu}"
    );
}

/// The paragraphs of one container need not sit at the same depth to unnest together:
/// selecting everything inside a quote — here a bullet, a paragraph and a code block, the
/// shape of `test.md` — offers Unnest, and taking it dissolves the quote around them.
#[test]
fn unnest_dissolves_the_quote_around_a_full_selection() {
    let doc = tdoc::markdown::parse(std::io::Cursor::new(
        "> - Bullet\n>\n> Text\n>\n> ```\n> Code\n> ```\n",
    ))
    .expect("parse markdown");
    let mut app = TestApp::new(WIDTH, 40, doc);
    for _ in 0..6 {
        app.key_with(KeyCode::Down, KeyModifiers::SHIFT);
    }
    app.key_with(KeyCode::End, KeyModifiers::SHIFT);

    app.key(KeyCode::Esc);
    let menu = app.buffer_lines().join("\n");
    assert!(
        menu.contains("Unnest"),
        "the bullet sits a level deeper than the rest, but the quote encloses all of it:\n{menu}"
    );

    app.key(KeyCode::Char('<'));
    let lines = app.buffer_lines();
    let quoted: Vec<&String> = lines
        .iter()
        .filter(|l| l.trim_start().starts_with('▌'))
        .collect();
    assert!(
        quoted.is_empty(),
        "the quote bars are gone — the outer quote dissolved: {quoted:?}"
    );
    let body = lines.join("\n");
    for kept in ["• Bullet", "Text", "Code"] {
        assert!(body.contains(kept), "{kept:?} survived the move:\n{body}");
    }
}

/// Esc then `<` lifts the quoted paragraph out of the quote, one level.
#[test]
fn unnest_lifts_paragraph_out_of_quote() {
    let doc = ftml! {
        quote {
            p { "first" }
            p { "second" }
        }
    };
    let mut app = TestApp::new(WIDTH, HEIGHT, doc);
    app.key(KeyCode::Down); // onto "second"
    app.key(KeyCode::Esc);
    app.key(KeyCode::Char('<'));
    assert_svg("unnest_out_of_quote", &mut app);
}

/// Esc then `,` selects the paragraph, and then the quote around it. The status bar has it in
/// brackets.
#[test]
fn selected_quote_is_highlighted() {
    let doc = ftml! {
        p { "before" }
        quote {
            p { "first" }
            p { "second" }
        }
        p { "after" }
    };
    let mut app = TestApp::new(WIDTH, HEIGHT, doc);
    app.key_with(KeyCode::Down, KeyModifiers::CONTROL);
    for _ in 0..2 {
        app.key(KeyCode::Esc);
        app.key(KeyCode::Char(','));
    }
    assert_svg("selected_quote", &mut app);
}

/// Esc then `5` converts the H1 to a plain quote (pseudo-leaf convert). The status-bar
/// breadcrumb's rightmost crumb becomes "Quote".
#[test]
fn convert_heading_to_quote_renders_as_quote() {
    let mut app = sample_app();
    app.key(KeyCode::Esc);
    app.key(KeyCode::Char('5'));
    assert_svg("convert_heading_to_quote", &mut app);
}

/// Esc then `>` then `5` nests the H1 inside a quote, preserving the heading
/// (breadcrumb "Quote > Header Lvl 1").
#[test]
fn nest_heading_in_quote_preserves_heading() {
    let mut app = sample_app();
    app.key(KeyCode::Esc);
    app.key(KeyCode::Char('>'));
    app.key(KeyCode::Char('5'));
    assert_svg("nest_heading_in_quote", &mut app);
}

#[test]
fn click_positions_cursor() {
    let mut app = sample_app();
    app.click(12, 6);
    assert_svg("click_positions_cursor", &mut app);
}

#[test]
fn f10_activates_menu_bar() {
    let mut app = sample_app();
    app.key(KeyCode::F(10));
    assert_svg("menu_bar_activated", &mut app);
}

#[test]
fn alt_f_opens_file_menu() {
    let mut app = sample_app();
    app.key_with(KeyCode::Char('f'), KeyModifiers::ALT);
    assert_svg("menu_bar_file_menu", &mut app);
}

#[test]
fn properties_dialog_lists_names_and_values() {
    let source = "---\ntitle: Packing List\ntags: [travel, summer]\ndraft: true\n\
                  summary: |\n  One\n  Two\n---\n\nText\n";
    let document = tdoc::markdown::parse(std::io::Cursor::new(source)).expect("parse");
    let inner = App::new(document, None, DocumentFormat::Markdown, None);
    let mut app = TestApp::with_app(72, 18, inner);
    app.key_with(KeyCode::Char('f'), KeyModifiers::ALT);
    for _ in 0..4 {
        app.key(KeyCode::Down);
    }
    app.key(KeyCode::Enter);
    assert_svg("properties_dialog", &mut app);
}

#[test]
fn cursor_keys_walk_through_menus() {
    let mut app = sample_app();
    app.key_with(KeyCode::Char('f'), KeyModifiers::ALT);
    app.key(KeyCode::Right);
    app.key(KeyCode::Down);
    assert_svg("menu_bar_edit_menu_second_item", &mut app);
}

#[test]
fn esc_closes_menu_bar() {
    let mut app = sample_app();
    app.key(KeyCode::F(10));
    app.key(KeyCode::Esc);
    assert_svg("menu_bar_closed", &mut app);
}

#[test]
fn menu_undo_reverts_typing() {
    let mut app = sample_app();
    app.type_text("Summer ");
    app.key_with(KeyCode::Char('e'), KeyModifiers::ALT);
    app.key(KeyCode::Enter);
    assert_svg("menu_undo_reverts_typing", &mut app);
}

#[test]
fn menu_view_toggles_reveal_codes() {
    let mut app = sample_app();
    app.key_with(KeyCode::Char('v'), KeyModifiers::ALT);
    app.key(KeyCode::Enter);
    assert_svg("menu_reveal_codes_enabled", &mut app);
    app.key_with(KeyCode::Char('v'), KeyModifiers::ALT);
    assert_svg("menu_reveal_codes_checkmark", &mut app);
}

#[test]
fn inline_style_keeps_cursor_and_backspace_after_reveal_tag_removes_style() {
    let document = ftml! {
        p { "Intro paragraph." }
        p { "Pure is a modern, terminal-based word processor." }
    };
    let mut app = TestApp::new(WIDTH, HEIGHT, document);

    // Select "terminal-based word processor" in the second paragraph.
    app.key(KeyCode::Down);
    for _ in 0..18 {
        app.key(KeyCode::Right);
    }
    for _ in 0..29 {
        app.key_with(KeyCode::Right, KeyModifiers::SHIFT);
    }

    // Apply italic via the context menu; the cursor must stay at the end of
    // the styled text instead of jumping to the start of the selection.
    app.key(KeyCode::Esc);
    app.key(KeyCode::Char('i'));
    app.key(KeyCode::Right);
    assert_svg("italic_keeps_cursor_at_selection_end", &mut app);

    // Enable reveal codes, move the cursor right behind the `[Italic>` tag
    // and press backspace: the style is removed, the paragraphs stay intact,
    // and the cursor stays at the position of the removed tag.
    app.key_with(KeyCode::Char('v'), KeyModifiers::ALT);
    app.key(KeyCode::Enter);
    for _ in 0..29 {
        app.key(KeyCode::Left);
    }
    app.key(KeyCode::Backspace);
    assert_svg("backspace_after_reveal_tag_removes_style", &mut app);
}

#[test]
fn stacked_inline_styles_render_combined_and_unstack_via_reveal_tag() {
    let document = ftml! {
        p { "Stacking styles gets messy." }
    };
    let mut app = TestApp::new(WIDTH, HEIGHT, document);

    // Embolden "styles gets messy" …
    for _ in 0..9 {
        app.key(KeyCode::Right);
    }
    for _ in 0..17 {
        app.key_with(KeyCode::Right, KeyModifiers::SHIFT);
    }
    app.key(KeyCode::Esc);
    app.key(KeyCode::Char('b'));
    app.key(KeyCode::Right);

    // … then highlight "gets messy" on top: both styles must render.
    for _ in 0..2 {
        app.key_with(KeyCode::Left, KeyModifiers::CONTROL | KeyModifiers::SHIFT);
    }
    app.key(KeyCode::Esc);
    app.key_with(KeyCode::Char('H'), KeyModifiers::SHIFT);
    app.key(KeyCode::Left);
    assert_svg("stacked_styles_render_combined", &mut app);

    // Reveal codes shows the highlight nested inside the bold span.
    app.key_with(KeyCode::Char('v'), KeyModifiers::ALT);
    app.key(KeyCode::Enter);
    assert_svg("stacked_styles_nest_in_reveal_codes", &mut app);

    // Deleting the `<Bold]` end tag unstacks: the whole bold range loses its
    // bold while the nested highlight survives.
    app.key(KeyCode::End);
    app.key(KeyCode::Left);
    app.key(KeyCode::Backspace);
    assert_svg("stacked_styles_unstack_via_reveal_tag", &mut app);
}

/// Parse the `line:col` the status bar prints at the start of its row.
fn status_col(app: &mut TestApp) -> usize {
    let lines = app.buffer_lines();
    let status = lines.last().cloned().unwrap_or_default();
    let token = status.split_whitespace().next().unwrap_or("");
    token
        .split(':')
        .nth(1)
        .unwrap_or("0")
        .trim()
        .parse()
        .unwrap_or(0)
}

#[test]
fn reveal_codes_lets_cursor_step_onto_tags() {
    let document = ftml! {
        p { "Pure is a modern, " i { "terminal-based word processor" } "." }
    };
    let mut app = TestApp::new(WIDTH, HEIGHT, document);
    app.key_with(KeyCode::Char('v'), KeyModifiers::ALT);
    app.key(KeyCode::Enter);

    // Move to the italic boundary (offset 18) — the caret sits before `[Italic>`.
    for _ in 0..18 {
        app.key(KeyCode::Right);
    }
    let col_before = status_col(&mut app);
    let x_before = app.cursor_position().expect("cursor").x;

    // One step lands the caret onto the `[Italic>` tag: the column is unchanged
    // (the tag is not a document character) but the caret jumps past its glyphs.
    app.key(KeyCode::Right);
    let col_on_tag = status_col(&mut app);
    let x_on_tag = app.cursor_position().expect("cursor").x;
    assert_eq!(
        col_before, col_on_tag,
        "column must not change when stepping onto a reveal tag"
    );
    assert!(
        x_on_tag > x_before + 1,
        "caret must advance across the tag glyphs (before={x_before}, on_tag={x_on_tag})"
    );

    // The next step leaves the tag and enters the styled text: column advances.
    app.key(KeyCode::Right);
    assert_eq!(
        status_col(&mut app),
        col_before + 1,
        "column advances by one entering the styled text"
    );

    // Stepping back left returns onto the tag (column unchanged again).
    app.key(KeyCode::Left);
    assert_eq!(status_col(&mut app), col_before);
    assert_eq!(app.cursor_position().expect("cursor").x, x_on_tag);
}

#[test]
fn reveal_codes_cursor_sits_before_leading_start_tag() {
    // A paragraph that *starts* with a styled run renders its `[Bold>` tag before
    // any text. The caret must be placeable before that tag (column 1), then step
    // onto it (column unchanged), then into the text (column 2).
    let document = ftml! {
        p { b { "bold" } " and more" }
    };
    let mut app = TestApp::new(WIDTH, HEIGHT, document);
    app.key_with(KeyCode::Char('v'), KeyModifiers::ALT);
    app.key(KeyCode::Enter);

    // Caret is at the very start: before `[Bold>`, column 1, at the left margin.
    let x_before = app.cursor_position().expect("cursor").x;
    assert_eq!(status_col(&mut app), 1);

    // Step onto the tag: column stays 1, caret jumps past the `[Bold>` glyphs.
    app.key(KeyCode::Right);
    let x_on_tag = app.cursor_position().expect("cursor").x;
    assert_eq!(
        status_col(&mut app),
        1,
        "column must stay 1 on the leading tag"
    );
    assert!(
        x_on_tag > x_before + 1,
        "caret must advance past the leading tag (before={x_before}, on_tag={x_on_tag})"
    );

    // Into the styled text: column advances to 2.
    app.key(KeyCode::Right);
    assert_eq!(status_col(&mut app), 2);

    // And back left returns onto the tag, then before it.
    app.key(KeyCode::Left);
    assert_eq!(status_col(&mut app), 1);
    assert_eq!(app.cursor_position().expect("cursor").x, x_on_tag);
    app.key(KeyCode::Left);
    assert_eq!(app.cursor_position().expect("cursor").x, x_before);
}

#[test]
fn reveal_codes_word_jump_stops_on_tags() {
    // Classic Pure treated each reveal tag as a word stop. Ctrl+Right should land
    // on the `[Bold>` tag (column unchanged) rather than skipping over it.
    let document = ftml! {
        p { "alpha " b { "beta" } " gamma" }
    };
    let mut app = TestApp::new(WIDTH, HEIGHT, document);
    app.key_with(KeyCode::Char('v'), KeyModifiers::ALT);
    app.key(KeyCode::Enter);

    // Two word-jumps reach the bold boundary, before `[Bold>` (offset 6).
    app.key_with(KeyCode::Right, KeyModifiers::CONTROL);
    app.key_with(KeyCode::Right, KeyModifiers::CONTROL);
    let col_before = status_col(&mut app);
    let x_before = app.cursor_position().expect("cursor").x;

    // The next word-jump stops *on* the tag: column unchanged, caret past the tag.
    app.key_with(KeyCode::Right, KeyModifiers::CONTROL);
    assert_eq!(
        status_col(&mut app),
        col_before,
        "word-jump onto a reveal tag must not change the column"
    );
    assert!(
        app.cursor_position().expect("cursor").x > x_before + 1,
        "word-jump must advance the caret past the tag glyphs"
    );

    // A further word-jump leaves the tag and enters the styled word: column grows.
    app.key_with(KeyCode::Right, KeyModifiers::CONTROL);
    assert!(status_col(&mut app) > col_before);
}

#[test]
fn reveal_codes_home_end_reach_boundary_tags() {
    // A paragraph that starts and ends with a styled run renders `[Bold>` at the
    // start and `<Bold]` at the end. Home must land on the leading tag; End must
    // land behind the trailing tag.
    let document = ftml! {
        p { b { "lead" } " mid " i { "tail" } }
    };
    let mut app = TestApp::new(WIDTH, HEIGHT, document);
    app.key_with(KeyCode::Char('v'), KeyModifiers::ALT);
    app.key(KeyCode::Enter);

    // End lands behind the trailing `<Italic]`: stepping left once moves the caret
    // back onto the tag (column unchanged), proving End was past it.
    app.key(KeyCode::End);
    let x_end = app.cursor_position().expect("cursor").x;
    let col_end = status_col(&mut app);
    app.key(KeyCode::Left);
    assert_eq!(
        status_col(&mut app),
        col_end,
        "stepping off the trailing tag keeps the column"
    );
    assert!(
        x_end > app.cursor_position().expect("cursor").x,
        "End must land behind the trailing tag, not before it"
    );

    // Home lands on the leading `[Bold>` (before it): column 1, at the left margin,
    // and stepping right keeps the column while advancing past the tag.
    app.key(KeyCode::Home);
    let x_home = app.cursor_position().expect("cursor").x;
    assert_eq!(status_col(&mut app), 1);
    app.key(KeyCode::Right);
    assert_eq!(
        status_col(&mut app),
        1,
        "stepping onto the leading tag keeps column 1"
    );
    assert!(
        app.cursor_position().expect("cursor").x > x_home,
        "the leading tag sits at/after the Home position"
    );
}

#[test]
fn reveal_codes_backspace_on_link_tag_removes_link() {
    // link_document() = "Read the [manual](…) carefully." — the link covers
    // "manual" (offsets 9..15), shown as `[Link>manual<Link]` with reveal codes.
    let mut app = TestApp::new(WIDTH, HEIGHT, link_document());
    app.key_with(KeyCode::Char('v'), KeyModifiers::ALT);
    app.key(KeyCode::Enter);
    assert!(
        app.svg().contains("[Link&gt;"),
        "the link's reveal tag should be visible"
    );

    // Walk to the link start (9 chars) then one more step onto the `[Link>` tag,
    // and backspace: the link is unwrapped, leaving its text as plain content.
    for _ in 0..10 {
        app.key(KeyCode::Right);
    }
    app.key(KeyCode::Backspace);

    let svg = app.svg();
    assert!(
        !svg.contains("[Link&gt;") && !svg.contains("&lt;Link]"),
        "the link tags must be gone after deleting the link"
    );
    assert!(
        svg.contains("manual"),
        "the link's text must remain as plain text"
    );
}

#[test]
fn reveal_codes_show_inline_styles_inside_a_link() {
    // link_document(): "Read the manual carefully." link on "manual" (9..15).
    let mut app = TestApp::new(WIDTH, HEIGHT, link_document());
    // Select "anu" inside the link and bold it (styling inside a link must work).
    for _ in 0..10 {
        app.key(KeyCode::Right);
    }
    for _ in 0..3 {
        app.key_with(KeyCode::Right, KeyModifiers::SHIFT);
    }
    app.key(KeyCode::Esc);
    app.key(KeyCode::Char('b'));
    assert!(
        app.svg().contains("font-weight=\"bold\""),
        "the style must actually apply inside the link"
    );

    // With reveal codes on, the bold tags appear *inside* the link tags:
    // `[Link> … [Bold>anu<Bold] … <Link]`.
    app.key_with(KeyCode::Char('v'), KeyModifiers::ALT);
    app.key(KeyCode::Enter);
    let svg = app.svg();
    let link_open = svg.find("[Link&gt;").expect("[Link> tag");
    let bold_open = svg.find("[Bold&gt;").expect("[Bold> tag inside the link");
    let bold_close = svg.find("&lt;Bold]").expect("<Bold] tag inside the link");
    let link_close = svg.find("&lt;Link]").expect("<Link] tag");
    assert!(
        link_open < bold_open && bold_open < bold_close && bold_close < link_close,
        "inner style tags must nest within the link tags"
    );
}

#[test]
fn highlight_inside_a_badge_link_renders() {
    // A README-style badge: an image inside a link `[![Build Status](img)](url)`.
    // tdoc has no image type, so this parses to a link-in-link; it must still be
    // stylable (and the style must render). Selecting "Status" and highlighting it
    // should paint the highlight (ANSI light-yellow) — previously nothing happened.
    let doc = tdoc::markdown::parse(std::io::Cursor::new(
        "[![Build Status](https://x/badge.svg)](https://x/actions)\n",
    ))
    .expect("parse markdown");
    let mut app = TestApp::new(WIDTH, HEIGHT, doc);

    // Flattened link text is "Build Status"; select "Status" (offset 6..12).
    for _ in 0..6 {
        app.key(KeyCode::Right);
    }
    for _ in 0..6 {
        app.key_with(KeyCode::Right, KeyModifiers::SHIFT);
    }
    app.key(KeyCode::Esc);
    app.key_with(KeyCode::Char('H'), KeyModifiers::SHIFT);

    assert!(
        app.svg().contains("#f5f543"),
        "highlighting text inside the link must render the highlight background"
    );
}

#[test]
fn reveal_codes_backspace_removes_style_inside_a_link() {
    // Bold "anu" inside link_document's "manual" link, then via reveal codes step
    // onto the inner `<Bold]` tag and delete it: the bold is removed but the link
    // (and its `[Link>`/`<Link]` tags) survive.
    let mut app = TestApp::new(WIDTH, HEIGHT, link_document());
    for _ in 0..10 {
        app.key(KeyCode::Right);
    }
    for _ in 0..3 {
        app.key_with(KeyCode::Right, KeyModifiers::SHIFT);
    }
    app.key(KeyCode::Esc);
    app.key(KeyCode::Char('b'));
    app.key(KeyCode::Right);

    app.key_with(KeyCode::Char('v'), KeyModifiers::ALT);
    app.key(KeyCode::Enter);
    assert!(
        app.svg().contains("[Bold&gt;"),
        "bold tag should show inside the link"
    );

    // The caret is at the end of the bold span (before `<Bold]`); step onto the
    // tag and backspace to remove the bold.
    app.key(KeyCode::Right);
    app.key(KeyCode::Backspace);
    let svg = app.svg();
    assert!(
        !svg.contains("[Bold&gt;") && !svg.contains("&lt;Bold]"),
        "the inner bold tag must be removed"
    );
    assert!(
        svg.contains("[Link&gt;") && svg.contains("&lt;Link]"),
        "the surrounding link must survive removing an inner style"
    );
}

#[test]
fn editing_keeps_reveal_codes_visible() {
    let document = ftml! {
        p { "Pure is a modern, " i { "terminal-based word processor" } "." }
    };
    let mut app = TestApp::new(WIDTH, HEIGHT, document);

    // Enable reveal codes via the View menu.
    app.key_with(KeyCode::Char('v'), KeyModifiers::ALT);
    app.key(KeyCode::Enter);
    assert!(
        app.svg().contains("[Italic&gt;"),
        "reveal tags should be visible after enabling reveal codes"
    );

    // Delete the space after "Pure" with backspace; the reveal tags later in
    // the line must stay visible.
    for _ in 0..5 {
        app.key(KeyCode::Right);
    }
    app.key(KeyCode::Backspace);
    assert!(
        app.svg().contains("[Italic&gt;"),
        "reveal tags must stay visible after deleting a character"
    );

    // Same when typing the space back in.
    app.key(KeyCode::Char(' '));
    assert!(
        app.svg().contains("[Italic&gt;"),
        "reveal tags must stay visible after inserting a character"
    );
    assert_svg("editing_keeps_reveal_codes_visible", &mut app);
}

#[test]
fn menu_format_opens_formatting_menu() {
    let mut app = sample_app();
    app.key(KeyCode::F(10));
    app.key_with(KeyCode::Char('o'), KeyModifiers::NONE);
    app.key(KeyCode::Enter);
    assert_svg("menu_format_opens_formatting_menu", &mut app);
}

#[test]
fn cut_removes_selection_and_paste_reinserts_it() {
    let mut app = sample_app();
    // Select "Packing" in the heading and cut it.
    for _ in 0..7 {
        app.key_with(KeyCode::Right, KeyModifiers::SHIFT);
    }
    app.ctrl('x');
    assert_svg("cut_removes_selection", &mut app);

    // Paste it back at the end of the heading line.
    app.key(KeyCode::End);
    app.ctrl('v');
    assert_svg("paste_reinserts_cut_text", &mut app);
}

#[test]
fn ctrl_c_copies_selection_and_is_ignored_without_one() {
    let mut app = sample_app();
    for _ in 0..7 {
        app.key_with(KeyCode::Right, KeyModifiers::SHIFT);
    }
    app.ctrl('c');
    assert!(
        !app.app.should_quit(),
        "Ctrl+C with a selection must copy, not quit"
    );
    assert_svg("ctrl_c_copies_selection", &mut app);

    // Collapse the selection; now Ctrl+C is simply ignored.
    app.key(KeyCode::Right);
    app.ctrl('c');
    assert!(
        !app.app.should_quit(),
        "Ctrl+C without a selection must do nothing"
    );
}

#[test]
fn bracketed_paste_inserts_text_and_paragraphs() {
    let mut app = sample_app();
    // Paste at the end of the "Pack the essentials..." paragraph.
    app.key(KeyCode::Down);
    app.key(KeyCode::End);
    app.event(Event::Paste(
        " Plus a pasted line break\nand a\n\npasted paragraph.".to_string(),
    ));
    assert_svg("bracketed_paste_inserts_text_and_paragraphs", &mut app);
}

#[test]
fn paste_replaces_selection_and_undoes_in_one_step() {
    let mut app = sample_app();
    // Select "Packing" and paste over it.
    for _ in 0..7 {
        app.key_with(KeyCode::Right, KeyModifiers::SHIFT);
    }
    app.event(Event::Paste("Shopping".to_string()));
    assert_svg("paste_replaces_selection", &mut app);

    // The paste itself is one undo step; a second undo restores the
    // cut-away selection.
    app.ctrl('z');
    app.ctrl('z');
    assert_svg("paste_undo_restores_selection_text", &mut app);
}

#[test]
fn paste_with_empty_clipboard_shows_hint() {
    let mut app = sample_app();
    app.ctrl('v');
    assert_svg("paste_with_empty_clipboard_shows_hint", &mut app);
}

#[test]
fn paste_preserves_inline_styles() {
    let mut app = sample_app();
    // Select the whole "Pack the essentials before the long trip." line,
    // including its bold and italic spans.
    app.key(KeyCode::Down);
    app.key(KeyCode::Home);
    app.key_with(KeyCode::End, KeyModifiers::SHIFT);
    app.ctrl('c');

    // Collapse the selection and paste it back at the end of the same
    // (top-level) paragraph, duplicating the styled runs inline. (Pasting into
    // nested structure like a quote preserves styling in the model but its
    // terminal rendering is still being polished on the shared engine.)
    app.key(KeyCode::End);
    app.ctrl('v');

    let svg = app.svg();
    assert_eq!(
        svg.matches(r#"font-weight="bold">essentials"#).count(),
        2,
        "the pasted copy of \"essentials\" must still be bold"
    );
    assert_eq!(
        svg.matches(r#"font-style="italic">long"#).count(),
        2,
        "the pasted copy of \"long\" must still be italic"
    );
    assert_svg("paste_preserves_inline_styles", &mut app);
}

#[test]
fn ctrl_o_opens_file_dialog_and_lists_directory() {
    let mut app = sample_app();
    app.ctrl('o');
    app.type_text("tests/fixtures/");
    assert_svg("file_dialog_lists_directory", &mut app);
}

#[test]
fn file_dialog_tab_completes_path() {
    let mut app = sample_app();
    app.ctrl('o');
    app.type_text("tests/fixtures/al");
    app.key(KeyCode::Tab);
    assert_svg("file_dialog_tab_completed", &mut app);
}

#[test]
fn open_dialog_loads_selected_file() {
    let mut app = sample_app();
    app.ctrl('o');
    app.type_text("tests/fixtures/");
    // Highlight alpha.ftml (the entry after the sub/ directory).
    app.key(KeyCode::Down);
    app.key(KeyCode::Down);
    app.key(KeyCode::Enter);
    assert_svg("file_dialog_opened_file", &mut app);
}

#[test]
fn open_dialog_asks_before_discarding_unsaved_changes() {
    let mut app = sample_app();
    app.type_text("Summer ");
    app.ctrl('o');
    app.type_text("tests/fixtures/beta.md");
    app.key(KeyCode::Enter);
    assert_svg("file_dialog_unsaved_changes_warning", &mut app);
    app.key(KeyCode::Char('d'));
    assert_svg("file_dialog_discarded_and_opened", &mut app);
}

#[test]
fn esc_cancels_file_dialog() {
    let mut app = sample_app();
    app.ctrl('o');
    app.key(KeyCode::Esc);
    app.type_text("Summer ");
    assert_svg("file_dialog_cancelled", &mut app);
}

/// Open the Save As dialog through the File menu.
fn open_save_as_dialog(app: &mut TestApp) {
    app.key_with(KeyCode::Char('f'), KeyModifiers::ALT);
    app.key(KeyCode::Down); // Open...
    app.key(KeyCode::Down); // Save
    app.key(KeyCode::Down); // Save As...
    app.key(KeyCode::Enter);
}

#[test]
fn untitled_document_shows_untitled_in_status_bar() {
    let mut app = TestApp::untitled(WIDTH, HEIGHT, sample_document());
    assert_svg("untitled_status_bar", &mut app);
}

/// At 72 columns the status bar has no room for the `Esc:Format` hint and
/// drops it first; a wider terminal shows all four shortcut hints.
#[test]
fn wide_status_bar_shows_all_shortcut_hints() {
    let mut app = TestApp::untitled(90, HEIGHT, sample_document());
    assert_svg("wide_status_bar_shortcuts", &mut app);
}

#[test]
fn ctrl_n_replaces_document_with_untitled_one() {
    let mut app = sample_app();
    app.ctrl('n');
    assert_svg("new_document", &mut app);
}

#[test]
fn ctrl_q_asks_about_unsaved_changes() {
    let mut app = sample_app();
    app.type_text("Summer ");
    app.ctrl('q');
    assert_svg("quit_unsaved_warning", &mut app);
}

#[test]
fn ctrl_n_asks_before_discarding_unsaved_changes() {
    let mut app = sample_app();
    app.type_text("Summer ");
    app.ctrl('n');
    assert_svg("new_document_unsaved_warning", &mut app);
    app.key(KeyCode::Char('d'));
    assert_svg("new_document_after_confirm", &mut app);
}

#[test]
fn cancelling_the_save_prompt_keeps_the_document() {
    let mut app = sample_app();
    app.type_text("Summer ");
    app.ctrl('n');
    app.key(KeyCode::Esc);
    assert_svg("save_prompt_cancelled", &mut app);
}

#[test]
fn dropping_a_file_onto_modified_document_prompts() {
    let mut app = sample_app();
    app.type_text("Summer ");
    let path = std::fs::canonicalize("tests/fixtures/beta.md").expect("fixture exists");
    app.event(Event::Paste(path.display().to_string()));
    assert_svg("drop_unsaved_warning", &mut app);
}

#[test]
fn saving_untitled_document_opens_save_as_dialog() {
    let dir = std::env::temp_dir().join(format!("pure-untitled-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let target = dir.join("named.ftml");
    let _ = std::fs::remove_file(&target);

    let mut app = TestApp::untitled(WIDTH, HEIGHT, sample_document());
    app.ctrl('s');
    assert!(
        app.svg().contains("Save As"),
        "Ctrl+S on an untitled document must open the Save As dialog"
    );

    app.type_text(target.to_str().expect("utf-8 temp path"));
    app.key(KeyCode::Enter);
    let contents = std::fs::read_to_string(&target).expect("file saved under the typed name");
    assert!(
        contents.contains("Packing List"),
        "saved file must contain the document, got: {contents}"
    );

    // Now that the document has a name, Ctrl+S saves directly.
    app.type_text("More ");
    app.ctrl('s');
    assert!(
        !app.svg().contains("Save As"),
        "Ctrl+S on a named document must save without a dialog"
    );
    let contents = std::fs::read_to_string(&target).expect("file saved again");
    assert!(
        contents.contains("More"),
        "the second save must write the edited document, got: {contents}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn save_as_via_menu_writes_new_file() {
    let dir = std::env::temp_dir().join(format!("pure-save-as-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let target = dir.join("saved.ftml");
    let _ = std::fs::remove_file(&target);

    let mut app = sample_app();
    open_save_as_dialog(&mut app);
    // Replace the suggested "test.ftml" with the target path.
    app.ctrl('w');
    app.type_text(target.to_str().expect("utf-8 temp path"));
    app.key(KeyCode::Enter);

    let contents = std::fs::read_to_string(&target).expect("file saved under the new name");
    assert!(
        contents.contains("Packing List"),
        "saved file must contain the document, got: {contents}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn save_as_requires_confirmation_before_overwriting() {
    let dir = std::env::temp_dir().join(format!("pure-overwrite-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let target = dir.join("existing.md");
    std::fs::write(&target, "old contents").expect("seed existing file");

    let mut app = sample_app();
    open_save_as_dialog(&mut app);
    app.ctrl('w');
    app.type_text(target.to_str().expect("utf-8 temp path"));
    app.key(KeyCode::Enter);
    assert_eq!(
        std::fs::read_to_string(&target).expect("file readable"),
        "old contents",
        "the first Enter must only warn, not overwrite"
    );

    app.key(KeyCode::Enter);
    let contents = std::fs::read_to_string(&target).expect("file overwritten");
    assert!(
        contents.starts_with("# Packing List"),
        "saving as .md must write Markdown, got: {contents}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn paste_rebuilds_cut_list_items() {
    let mut app = sample_app();
    // Select both list items and cut them.
    app.key(KeyCode::Down);
    app.key(KeyCode::Down);
    app.key(KeyCode::Home);
    app.key_with(KeyCode::Down, KeyModifiers::SHIFT);
    app.key_with(KeyCode::End, KeyModifiers::SHIFT);
    app.ctrl('x');
    assert_svg("cut_removes_list_items", &mut app);

    // Pasting them right back restores the bullet list.
    app.ctrl('v');
    assert_svg("paste_rebuilds_cut_list_items", &mut app);
}

/// Unindenting a continuation paragraph out of the middle of a list splits
/// the list, which changes the number of root paragraphs. The cached layout
/// must be fully rebuilt: previously the incremental update left the screen
/// truncated and the cursor misplaced until the cursor was moved away and
/// back.
#[test]
fn unindent_split_renders_fully_with_cursor_in_place() {
    let document = ftml! {
        ul {
            li { p { "Alpha" } }
            li { p { "" } }
            li { p { "Beta" } }
        }
        p { "Tail" }
    };
    let mut app = TestApp::new(40, 14, document);
    app.key(KeyCode::Down); // onto the empty item
    app.ctrl('['); // unindent the empty item out of the list

    // The whole document must be on screen right away (no scroll clipping).
    let lines = app.buffer_lines();
    let row_of = |needle: &str| {
        lines
            .iter()
            .position(|line| line.contains(needle))
            .unwrap_or_else(|| panic!("{needle:?} not on screen: {lines:#?}"))
    };
    row_of("Alpha");
    row_of("Beta");
    row_of("Tail");

    // The cursor is shown, and moving away and back lands on the same spot.
    let cursor = app.cursor_position().expect("cursor shown");
    app.key(KeyCode::Down);
    app.key(KeyCode::Up);
    assert_eq!(app.cursor_position(), Some(cursor));
}

fn link_document() -> Document {
    ftml! {
        p { "Read the " link { "https://example.test" "manual" } " carefully." }
    }
}

#[test]
fn ctrl_k_opens_edit_dialog_on_existing_link() {
    let mut app = TestApp::new(WIDTH, HEIGHT, link_document());
    // Move the cursor into the link text ("Read the " is nine characters).
    for _ in 0..11 {
        app.key(KeyCode::Right);
    }
    app.ctrl('k');
    assert_svg("link_dialog_edit_existing", &mut app);
}

#[test]
fn link_dialog_creates_link_from_selection() {
    let mut app = sample_app();
    // Select "Packing" in the heading.
    for _ in 0..7 {
        app.key_with(KeyCode::Right, KeyModifiers::SHIFT);
    }
    app.ctrl('k');
    assert_svg("link_dialog_new_from_selection", &mut app);

    // Fill in the URL and apply; "Packing" becomes a rendered link.
    app.key(KeyCode::Tab);
    app.type_text("https://example.test");
    app.key(KeyCode::Enter);
    assert_svg("link_created_from_selection", &mut app);
}

#[test]
fn link_dialog_focuses_open_button() {
    let mut app = TestApp::new(WIDTH, HEIGHT, link_document());
    for _ in 0..11 {
        app.key(KeyCode::Right);
    }
    app.ctrl('k');
    // Tab past the Text and URL fields onto the Open button.
    app.key(KeyCode::Tab);
    app.key(KeyCode::Tab);
    assert_svg("link_dialog_open_focused", &mut app);
}

#[test]
fn clearing_link_target_removes_the_link() {
    let mut app = TestApp::new(WIDTH, HEIGHT, link_document());
    for _ in 0..11 {
        app.key(KeyCode::Right);
    }
    app.ctrl('k');
    // Focus the URL field, jump to its end, and erase it.
    app.key(KeyCode::Tab);
    app.ctrl('e');
    for _ in 0..30 {
        app.key(KeyCode::Backspace);
    }
    app.key(KeyCode::Enter);
    assert_svg("link_unlinked", &mut app);
}

#[test]
fn link_dialog_focuses_save_button() {
    let mut app = TestApp::new(WIDTH, HEIGHT, link_document());
    for _ in 0..11 {
        app.key(KeyCode::Right);
    }
    app.ctrl('k');
    // Tab to the Save button: Text -> URL -> Open -> Cancel -> Save.
    for _ in 0..4 {
        app.key(KeyCode::Tab);
    }
    assert_svg("link_dialog_save_focused", &mut app);
}

#[test]
fn caret_affinity_setting_controls_the_boundary_stop() {
    // The default (affinity on) pauses at the link boundary: after 11 Right
    // presses one press has flipped affinity in place, so the caret is at
    // column 11.
    let mut on = TestApp::new(WIDTH, HEIGHT, link_document());
    for _ in 0..11 {
        on.key(KeyCode::Right);
    }
    assert!(
        on.buffer_lines().iter().any(|line| line.contains("1:11")),
        "affinity-on caret should pause at the link boundary (column 11)"
    );

    // Disabling it collapses the two stops, so the same 11 presses step 11 plain
    // graphemes and reach column 12.
    let mut off = TestApp::with_config(
        WIDTH,
        HEIGHT,
        link_document(),
        Config {
            caret_affinity: false,
            ..Config::default()
        },
    );
    for _ in 0..11 {
        off.key(KeyCode::Right);
    }
    assert!(
        off.buffer_lines().iter().any(|line| line.contains("1:12")),
        "affinity-off caret should cross the boundary in one step (column 12)"
    );
}

#[test]
fn space_activates_the_cancel_button() {
    let mut app = TestApp::new(WIDTH, HEIGHT, link_document());
    for _ in 0..11 {
        app.key(KeyCode::Right);
    }
    app.ctrl('k');
    assert!(
        app.buffer_lines()
            .iter()
            .any(|line| line.contains("Edit Link"))
    );
    // Tab to Cancel: Text -> URL -> Open -> Cancel, then activate with Space.
    for _ in 0..3 {
        app.key(KeyCode::Tab);
    }
    app.key(KeyCode::Char(' '));
    assert!(
        !app.buffer_lines()
            .iter()
            .any(|line| line.contains("Edit Link")),
        "Space on Cancel should dismiss the dialog"
    );
}

#[test]
fn space_on_open_button_keeps_dialog_and_reports_opening() {
    let mut app = TestApp::new(WIDTH, HEIGHT, link_document());
    for _ in 0..11 {
        app.key(KeyCode::Right);
    }
    app.ctrl('k');
    // Tab to Open: Text -> URL -> Open, then activate with Space.
    app.key(KeyCode::Tab);
    app.key(KeyCode::Tab);
    app.key(KeyCode::Char(' '));
    let lines = app.buffer_lines();
    assert!(
        lines.iter().any(|line| line.contains("Edit Link")),
        "Open keeps the dialog open"
    );
    assert!(
        lines.iter().any(|line| line.contains("Opening")),
        "Open reports progress in the status line"
    );
}

/// Tab is dedicated to structure: on a plain paragraph with nothing to indent it does
/// nothing (no fallback whitespace insertion), so the cursor does not move.
#[test]
fn tab_on_plain_paragraph_does_not_insert_whitespace() {
    let doc = ftml! { p { "hello" } };
    let mut app = TestApp::new(WIDTH, HEIGHT, doc);
    app.key(KeyCode::End);
    app.draw();
    let before = app.cursor_position();
    app.key(KeyCode::Tab);
    app.draw();
    assert_eq!(
        before,
        app.cursor_position(),
        "Tab must not insert spaces on a plain paragraph"
    );
}

/// In an ordered list whose numbers reach two digits, a continuation paragraph aligns with
/// the item's text (past the widest `N. ` marker), not a bullet-width indent.
#[test]
fn ordered_list_continuation_aligns_with_item_text() {
    let doc = ftml! {
        ol {
            li { p { "one" } }
            li { p { "two" } p { "cont" } }
            li { p { "3" } } li { p { "4" } } li { p { "5" } }
            li { p { "6" } } li { p { "7" } } li { p { "8" } }
            li { p { "9" } } li { p { "ten" } }
        }
    };
    let mut app = TestApp::new(WIDTH, HEIGHT, doc);
    app.draw();
    let lines = app.buffer_lines();
    let col = |needle: &str| lines.iter().find_map(|l| l.find(needle));
    assert_eq!(
        col("two"),
        col("cont"),
        "the continuation paragraph aligns with its item's text"
    );
}

/// Selecting multiple top-level paragraphs and pressing Tab nests them into the adjacent
/// list (here, appended as new items after the list).
#[test]
fn tab_nests_selected_paragraphs_into_adjacent_list() {
    let doc = ftml! { ul { li { p { "a" } } } p { "p1" } p { "p2" } };
    let mut app = TestApp::new(WIDTH, HEIGHT, doc);
    app.key(KeyCode::Down); // to p1
    app.key_with(KeyCode::Down, KeyModifiers::SHIFT); // extend selection over p2
    app.key(KeyCode::Tab);
    let lines = app.buffer_lines();
    for needle in ["• a", "• p1", "• p2"] {
        assert!(
            lines.iter().any(|l| l.contains(needle)),
            "expected {needle:?} as a list item"
        );
    }
}

#[test]
fn tab_nests_selected_checklist_items_under_preceding_bullet() {
    // A bullet item followed by a checklist; selecting the checklist items and pressing Tab
    // nests them under the bullet item as a sub-checklist (checkboxes preserved).
    let doc = ftml! {
        ul { li { p { "My bullet item" } } }
        checklist {
            todo { "Check 1" }
            todo { "Check 2" }
            todo { "Check 3" }
        }
    };
    let mut app = TestApp::new(WIDTH, HEIGHT, doc);
    app.key(KeyCode::Down); // into the checklist (Check 1)
    app.key_with(KeyCode::Down, KeyModifiers::SHIFT); // extend to Check 2
    app.key_with(KeyCode::Down, KeyModifiers::SHIFT); // extend to Check 3
    app.key(KeyCode::Tab);
    let lines = app.buffer_lines();
    // The checkboxes survive and the items are indented past the bullet marker.
    for needle in ["[ ] Check 1", "[ ] Check 2", "[ ] Check 3"] {
        let line = lines
            .iter()
            .find(|l| l.contains(needle))
            .unwrap_or_else(|| panic!("expected {needle:?} to still render as a checklist item"));
        let bullet_col = lines
            .iter()
            .find(|l| l.contains("My bullet item"))
            .and_then(|l| l.find('•'))
            .expect("bullet marker present");
        let item_col = line.find('[').expect("checkbox present");
        assert!(
            item_col > bullet_col,
            "checklist item {needle:?} should be indented past the bullet marker"
        );
    }
}

#[test]
fn shift_tab_lifts_nested_checklist_items_back_out() {
    // Inverse of the above: after nesting checklist items under a bullet, Shift+Tab lifts
    // them back out as a checklist (checkboxes intact), not as text paragraphs.
    let doc = ftml! {
        ul { li { p { "My bullet item" } } }
        checklist {
            todo { "Check 1" }
            todo { "Check 2" }
            todo { "Check 3" }
        }
    };
    let mut app = TestApp::new(WIDTH, HEIGHT, doc);
    app.key(KeyCode::Down); // into the checklist (Check 1)
    app.key_with(KeyCode::Down, KeyModifiers::SHIFT); // extend to Check 2
    app.key_with(KeyCode::Down, KeyModifiers::SHIFT); // extend to Check 3
    app.key(KeyCode::Tab); // nest under the bullet
    app.key(KeyCode::BackTab); // lift back out
    let lines = app.buffer_lines();
    let bullet_col = lines
        .iter()
        .find(|l| l.contains("My bullet item"))
        .and_then(|l| l.find('•'))
        .expect("bullet marker present");
    for needle in ["[ ] Check 1", "[ ] Check 2", "[ ] Check 3"] {
        let line = lines
            .iter()
            .find(|l| l.contains(needle))
            .unwrap_or_else(|| panic!("expected {needle:?} to render as a checklist item again"));
        let item_col = line.find('[').expect("checkbox present");
        assert_eq!(
            item_col, bullet_col,
            "lifted checklist item {needle:?} should be back at the bullet's column, not text"
        );
    }
}

#[test]
fn selecting_middle_list_items_and_changing_type_splits_the_list() {
    // Select the middle two of four checklist items and convert to a numbered list (menu
    // shortcut `7`): only those items change type, splitting the checklist into three.
    let doc = ftml! {
        checklist {
            todo { "one" }
            todo { "two" }
            todo { "three" }
            todo { "four" }
        }
    };
    let mut app = TestApp::new(WIDTH, HEIGHT, doc);
    app.key(KeyCode::Down); // to "two"
    app.key_with(KeyCode::Down, KeyModifiers::SHIFT); // extend selection to "three"
    app.key(KeyCode::Esc); // open the context menu
    app.key(KeyCode::Char('7')); // Numbered List
    let lines = app.buffer_lines();
    let has = |needle: &str| lines.iter().any(|l| l.contains(needle));
    // The unselected first/last items stay checkboxes; the middle two become numbered.
    assert!(has("[ ] one"), "first item stays a checklist item");
    assert!(has("[ ] four"), "last item stays a checklist item");
    assert!(
        has("1. two"),
        "carved-out items become a numbered list starting at 1"
    );
    assert!(
        has("2. three"),
        "carved-out items are numbered contiguously"
    );
    assert!(
        !has("[ ] two") && !has("[ ] three"),
        "the carved-out items no longer render as checkboxes"
    );
}

// ----- horizontal rules ----------------------------------------------------------

/// Walk the Insert menu down to "Horizontal Rule" (the last entry, past a
/// separator `move_item` skips) and activate it.
fn insert_horizontal_rule_via_menu(app: &mut TestApp) {
    app.key_with(KeyCode::Char('i'), KeyModifiers::ALT);
    app.key(KeyCode::Down); // Sibling Paragraph
    app.key(KeyCode::Down); // Horizontal Rule
    app.key(KeyCode::Enter);
}

#[test]
fn insert_menu_adds_a_horizontal_rule() {
    let mut app = TestApp::new(
        WIDTH,
        HEIGHT,
        ftml! {
            p { "Above the break." }
            p { "Below the break." }
        },
    );
    app.key(KeyCode::End); // end of the first paragraph
    insert_horizontal_rule_via_menu(&mut app);

    let lines = app.buffer_lines();
    // A cell grid cannot draw a sub-cell line, so the rule is tdoc's terminal
    // ornament: box-drawing runs around a spaced bullet.
    let rule = lines
        .iter()
        .position(|l| l.contains('─') && l.contains('•'))
        .expect("a rule ornament was drawn");
    let above = lines
        .iter()
        .position(|l| l.contains("Above the break."))
        .expect("text above");
    let below = lines
        .iter()
        .position(|l| l.contains("Below the break."))
        .expect("text below");
    assert!(
        above < rule && rule < below,
        "the rule separates the two paragraphs:\n{lines:#?}"
    );

    // The caret continues below the rule, so typing lands in the second
    // paragraph rather than in the (uneditable) rule.
    app.type_text("Still ");
    assert!(
        app.buffer_lines()
            .iter()
            .any(|l| l.contains("Still Below the break.")),
        "typing after inserting a rule reaches the block below it"
    );

    assert_svg("insert_horizontal_rule", &mut app);
}

#[test]
fn a_horizontal_rule_reports_itself_in_the_status_bar() {
    let doc = tdoc::markdown::parse(std::io::Cursor::new("Intro\n\n---\n\nOutro\n"))
        .expect("parse markdown");
    let mut app = TestApp::new(WIDTH, HEIGHT, doc);
    app.key(KeyCode::Down); // onto the rule
    let lines = app.buffer_lines();
    let status = lines.last().expect("status bar");
    assert!(
        status.contains("Horizontal Rule"),
        "the status bar names the block under the cursor: {status:?}"
    );
}

// ----- definition lists ----------------------------------------------------------

/// Open the formatting menu and walk down to "Definition List". It deliberately
/// carries no number shortcut, so this is the only way in — which makes the walk
/// itself worth testing.
fn make_definition_list_via_menu(app: &mut TestApp) {
    app.key(KeyCode::Esc);
    // Items, in order: Text, Heading 1..6, Quote, Code, Numbered List,
    // Bullet List, Checklist, Definition List.
    for _ in 0..12 {
        app.key(KeyCode::Down);
    }
    app.key(KeyCode::Enter);
}

#[test]
fn formatting_menu_makes_a_definition_list() {
    let mut app = TestApp::new(
        WIDTH,
        HEIGHT,
        ftml! {
            p { "Coffee" }
            p { "Tea" }
        },
    );
    make_definition_list_via_menu(&mut app);

    let lines = app.buffer_lines();
    let status = lines.last().expect("status bar");
    assert!(
        status.contains("Definition List"),
        "the cursor lands on the new list's term: {status:?}"
    );

    // Enter at the end of a term whose item has no definition yet opens that
    // definition — otherwise a term-only item would have nowhere to type.
    app.key(KeyCode::End);
    app.key(KeyCode::Enter);
    app.type_text("A black hot drink.");

    let lines = app.buffer_lines();
    let term = lines
        .iter()
        .find(|l| l.contains("Coffee"))
        .expect("the term");
    let definition = lines
        .iter()
        .find(|l| l.contains("A black hot drink."))
        .expect("the definition");
    assert!(
        indent_of(definition) > indent_of(term),
        "a definition is indented past its term:\n{term:?}\n{definition:?}"
    );

    assert_svg("definition_list_from_menu", &mut app);
}

/// Column of the first non-blank character, i.e. how far a rendered line is indented.
fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

#[test]
fn a_parsed_definition_list_renders_indented_definitions() {
    let doc = tdoc::markdown::parse(std::io::Cursor::new(
        "Coffee\n: A black hot drink.\n\nTea\n: A leaf infusion.\n",
    ))
    .expect("parse markdown");
    let mut app = TestApp::new(WIDTH, HEIGHT, doc);
    let lines = app.buffer_lines();

    for (term, definition) in [
        ("Coffee", "A black hot drink."),
        ("Tea", "A leaf infusion."),
    ] {
        let t = lines.iter().find(|l| l.contains(term)).expect("term");
        let d = lines
            .iter()
            .find(|l| l.contains(definition))
            .expect("definition");
        assert_eq!(
            indent_of(d) - indent_of(t),
            2,
            "`definition_indent` is two columns:\n{t:?}\n{d:?}"
        );
    }

    // A definition list keeps its text in neither `content` nor `children`, so
    // the status bar's word count has to reach into the items explicitly.
    let status = lines.last().expect("status bar");
    assert!(
        status.contains("9 words"),
        "terms and definitions both count towards the word count: {status:?}"
    );

    assert_svg("definition_list", &mut app);
}

/// The authoring flow: Enter alternates term → definition → next term, and Enter on the
/// empty term that leaves you with ends the list.
#[test]
fn enter_walks_a_definition_list_term_by_term_and_then_leaves_it() {
    let mut app = TestApp::new(WIDTH, HEIGHT, ftml! { p { "Coffee" } });
    make_definition_list_via_menu(&mut app);

    app.key(KeyCode::End);
    app.key(KeyCode::Enter); // the term has no definition yet -> open it
    app.type_text("A black hot drink.");
    app.key(KeyCode::Enter); // a definition ends its item -> next term
    app.type_text("Tea");
    app.key(KeyCode::Enter); // -> that term's definition
    app.type_text("A leaf infusion.");
    app.key(KeyCode::Enter); // -> next term (empty)
    app.key(KeyCode::Enter); // -> out of the list
    app.type_text("After the list.");

    let lines = app.buffer_lines();
    let row = |needle: &str| {
        lines
            .iter()
            .position(|l| l.contains(needle))
            .unwrap_or_else(|| panic!("{needle:?} missing:\n{lines:#?}"))
    };
    for (term, definition) in [
        ("Coffee", "A black hot drink."),
        ("Tea", "A leaf infusion."),
    ] {
        assert!(
            indent_of(&lines[row(definition)]) > indent_of(&lines[row(term)]),
            "{definition:?} is indented under {term:?}"
        );
    }
    // The closing paragraph is back at the left margin — it left the list.
    assert_eq!(
        indent_of(&lines[row("After the list.")]),
        indent_of(&lines[row("Coffee")]),
        "the trailing paragraph is outside the list"
    );

    assert_svg("definition_list_authored_with_enter", &mut app);
}

/// Tab and Shift-Tab switch a line between the two halves of a definition list.
#[test]
fn tab_and_shift_tab_switch_a_line_between_term_and_definition() {
    let doc = tdoc::markdown::parse(std::io::Cursor::new(
        "Coffee\n: A black hot drink.\n\nTea\n: A leaf infusion.\n",
    ))
    .expect("parse markdown");
    let mut app = TestApp::new(WIDTH, HEIGHT, doc);

    let indent = |app: &TestApp, needle: &str| {
        indent_of(
            app.buffer_lines()
                .iter()
                .find(|l| l.contains(needle))
                .unwrap_or_else(|| panic!("{needle:?} missing")),
        )
    };
    let term_indent = indent(&app, "Coffee");
    let definition_indent = indent(&app, "A black hot drink.");
    assert!(definition_indent > term_indent);

    // Shift-Tab on the first definition makes it the next term.
    app.key(KeyCode::Down);
    app.key(KeyCode::BackTab);
    assert_eq!(
        indent(&app, "A black hot drink."),
        term_indent,
        "the definition became a term"
    );

    // Tab puts it back where it was.
    app.key(KeyCode::Tab);
    assert_eq!(
        indent(&app, "A black hot drink."),
        definition_indent,
        "Tab is the inverse of Shift-Tab"
    );

    // Tab on the *second item's* term folds it into the definition above.
    app.key(KeyCode::Down); // onto "Tea"
    app.key(KeyCode::Tab);
    assert_eq!(
        indent(&app, "Tea"),
        definition_indent,
        "the term joined the definition above it"
    );
    assert_eq!(
        indent(&app, "A leaf infusion."),
        definition_indent,
        "and its own definition came along"
    );

    assert_svg("definition_list_after_tab", &mut app);
}

/// Retyping a term takes its whole item out of the list: the term and its definition become
/// two paragraphs of the chosen type. Retyping a definition takes only that content out,
/// below the list, and leaves the term a term.
#[test]
fn retyping_a_definition_leaf_takes_it_out_of_the_list() {
    let source = "Coffee\n: A black hot drink.\n\nTea\n: A leaf infusion.\n";
    let parse = || tdoc::markdown::parse(std::io::Cursor::new(source)).expect("parse markdown");

    // Esc, 2 on the first term -> both halves become Heading 2, at the left margin.
    let mut app = TestApp::new(WIDTH, HEIGHT, parse());
    app.key(KeyCode::Esc);
    app.key(KeyCode::Char('2'));
    let lines = app.buffer_lines();
    let indent_of_line = |needle: &str| {
        indent_of(
            lines
                .iter()
                .find(|l| l.contains(needle))
                .unwrap_or_else(|| panic!("{needle:?} missing:\n{lines:#?}")),
        )
    };
    assert_eq!(
        indent_of_line("A black hot drink."),
        indent_of_line("Coffee"),
        "the definition came out alongside its term"
    );
    // The second item is untouched — still an indented definition under its term.
    assert!(indent_of_line("A leaf infusion.") > indent_of_line("Tea"));
    assert_svg("definition_term_retyped", &mut app);

    // Esc, 2 on the first definition -> the term stays, its content becomes a heading below.
    let mut app = TestApp::new(WIDTH, HEIGHT, parse());
    app.key(KeyCode::Down); // into the definition
    app.key(KeyCode::Esc);
    app.key(KeyCode::Char('2'));
    let lines = app.buffer_lines();
    let row = |needle: &str| {
        lines
            .iter()
            .position(|l| l.contains(needle))
            .unwrap_or_else(|| panic!("{needle:?} missing:\n{lines:#?}"))
    };
    assert!(
        row("Coffee") < row("A black hot drink."),
        "the retyped content sits below the term it left"
    );
    assert_eq!(
        indent_of(&lines[row("A black hot drink.")]),
        indent_of(&lines[row("Coffee")]),
        "it is out of the list now"
    );
    assert!(
        row("A black hot drink.") < row("Tea"),
        "the list split so the remaining item stays below it"
    );
    assert_svg("definition_body_retyped", &mut app);
}

// ----- markup without an equivalent ----------------------------------------------

#[test]
fn unknown_markup_is_shown_in_gray() {
    let doc = tdoc::markdown::parse(std::io::Cursor::new(
        "\
> [!NOTE]
> An alert with an ![image](a.png \"Title\") in it.

Press <kbd>Ctrl</kbd> to **see <br> it**.<!-- TODO --> Or[^1] not.

<table>
  <tr><td>A cell</td></tr>
</table>

[^1]: A *footnote*.
",
    ))
    .expect("parse markdown");
    let mut app = TestApp::new(WIDTH, HEIGHT, doc);
    // Behind the first tag.
    app.key(KeyCode::Down);
    app.key(KeyCode::Home);
    for _ in "Press ".chars() {
        app.key(KeyCode::Right);
    }
    app.key(KeyCode::Right);
    assert_svg("unknown_markup", &mut app);
}

#[test]
fn footnotes_are_edited_in_a_dialog() {
    let source = "One[^1] and two[^2].\n\n[^1]: First\n[^2]: See *there*, https://example.org\n";
    let document = tdoc::markdown::parse(std::io::Cursor::new(source)).unwrap();
    let mut app = TestApp::new(WIDTH, HEIGHT, document);
    app.app
        .set_format_for_tests(crate::app::DocumentFormat::Markdown);
    app.key(KeyCode::End);
    app.key(KeyCode::Left);
    app.key(KeyCode::F(4));
    assert_svg("footnote_dialog", &mut app);
}

#[test]
fn footnotes_are_shown_below_the_text() {
    let source = "# Title\n\nOne[^b] and **two**[^a][^b].\n\n| Cell[^a] | b |\n|---|---|\n\n[^a]: First, with a [link](u)\n\n    \
                  > quote\n[^b]: This one is long enough that it does not fit on a single line \
                  of the screen.\n[^c]: Unused, `code`\n\n## End\n\nLast\n";
    let document = tdoc::markdown::parse(std::io::Cursor::new(source)).unwrap();
    let mut app = TestApp::new(WIDTH, 36, document);
    assert_svg("footnotes", &mut app);
}

#[test]
fn list_items_can_start_with_quotes_and_alerts() {
    let source = "\
- > quote first
  >
  > second
- plain

  > quote after
- > [!TIP]
  > alert first
  >
  > - inner
  >   > deep
- # Heading

---

9. text
10. > [!NOTE]
    > ten
11. > > double
    >
    > - > in a list

    after
";
    let document = tdoc::markdown::parse(std::io::Cursor::new(source)).unwrap();
    let mut app = TestApp::new(WIDTH, 56, document);
    assert_svg("quotes_in_lists", &mut app);
}

#[test]
fn alerts_have_a_title_and_a_colored_bar() {
    let source = "\
Text above, which is long enough to reach the right edge of the page and wrap.

> [!NOTE]
> A note that is long enough to wrap, to see that its bar is on every line.
>
> - A list with `code`
> - and a [link](https://example.com)

> [!TIP]
> Tip.

> [!IMPORTANT]
> Important.

> [!WARNING]
> Warning.
>
> > A quote.

> [!CAUTION]
> ```
> code
> ```

- > [!TIP]
  > In a list.
";
    let document = tdoc::markdown::parse(std::io::Cursor::new(source)).unwrap();
    let mut app = TestApp::new(WIDTH, 48, document);
    app.key(KeyCode::Down);
    app.key(KeyCode::Down);
    assert_svg("alerts", &mut app);
}

#[test]
fn table_dialog() {
    let source = "| Name | *Notes* |\n|---|---|\n| Pure | A [word processor](https://example.com) for the terminal |\n| tdoc | |\n";
    let document = tdoc::markdown::parse(std::io::Cursor::new(source)).unwrap();
    let mut app = TestApp::new(WIDTH, HEIGHT, document);
    app.key(KeyCode::Esc);
    app.key(KeyCode::Enter);
    app.key(KeyCode::Down);
    app.key(KeyCode::Tab);
    assert_svg("table_dialog", &mut app);
}

// ----- spell checking (F7) -------------------------------------------------

/// The spell-check pass needs a dictionary, so these tests run against the
/// bundled en_US one (the default `bundled-dictionary` feature) — which also
/// keeps the suggestions, and therefore the snapshots, identical everywhere.
#[cfg(feature = "bundled-dictionary")]
mod spell_check {
    use super::*;

    /// Two paragraphs sharing one misspelling, so a pass has somewhere to walk to
    /// and "Replace All" has something to reach.
    fn typo_document() -> Document {
        ftml! {
            h1 { "Packing List" }
            p { "Pack the essentails before the long trip abroad." }
            p { "Check the essentails twice." }
        }
    }

    /// Lines of the rendered frame, for asserting on document text and the status
    /// bar once the dialog has closed.
    fn contains_line(app: &TestApp, needle: &str) -> bool {
        app.buffer_lines().iter().any(|line| line.contains(needle))
    }

    #[test]
    fn f7_opens_the_spell_dialog_on_the_first_misspelling() {
        let mut app = TestApp::new(WIDTH, HEIGHT, typo_document());
        app.key(KeyCode::F(7));
        // The word, its context, the preselected best suggestion, and the buttons —
        // with the word itself selected in the document behind the dialog.
        assert_svg("spell_dialog_first_misspelling", &mut app);
    }

    #[test]
    fn enter_replaces_the_word_and_walks_to_the_next_one() {
        let mut app = TestApp::new(WIDTH, HEIGHT, typo_document());
        app.key(KeyCode::F(7));
        // The best suggestion is preselected, so Enter fixes this occurrence and
        // the dialog moves on to the next one.
        app.key(KeyCode::Enter);
        assert_svg("spell_dialog_second_misspelling", &mut app);

        app.key(KeyCode::Enter);
        assert!(
            contains_line(&app, "Spell check complete — 2 replaced"),
            "the pass reports what it did: {:?}",
            app.buffer_lines()
        );
        assert!(contains_line(&app, "Pack the essentials"));
        assert!(contains_line(&app, "Check the essentials"));
        assert_svg("spell_check_complete", &mut app);
    }

    #[test]
    fn replace_all_fixes_every_later_occurrence() {
        let mut app = TestApp::new(WIDTH, HEIGHT, typo_document());
        app.key(KeyCode::F(7));
        // Tab from the replacement field onto Replace All.
        app.key(KeyCode::Tab);
        app.key(KeyCode::Tab);
        assert_svg("spell_dialog_replace_all_focused", &mut app);

        app.key(KeyCode::Enter);
        assert!(
            contains_line(&app, "Spell check complete — 2 replaced"),
            "both occurrences went in one step: {:?}",
            app.buffer_lines()
        );
        assert!(contains_line(&app, "Pack the essentials"));
        assert!(contains_line(&app, "Check the essentials"));
    }

    #[test]
    fn ignore_leaves_the_word_alone_and_moves_on() {
        let mut app = TestApp::new(WIDTH, HEIGHT, typo_document());
        app.key(KeyCode::F(7));
        // Tab onto Ignore: field, Replace, Replace All, Add, Ignore.
        for _ in 0..4 {
            app.key(KeyCode::Tab);
        }
        app.key(KeyCode::Enter);
        // The focus stays put, so a second Enter ignores the next occurrence too.
        app.key(KeyCode::Enter);
        assert!(
            contains_line(&app, "Spell check complete — 2 ignored"),
            "{:?}",
            app.buffer_lines()
        );
        assert!(
            contains_line(&app, "Pack the essentails"),
            "an ignored word is left as it was"
        );
    }

    #[test]
    fn ignore_all_skips_the_rest_of_the_documents_occurrences() {
        let mut app = TestApp::new(WIDTH, HEIGHT, typo_document());
        app.key(KeyCode::F(7));
        // Tab onto Ignore All: field, Replace, Replace All, Add, Ignore, Ignore All.
        for _ in 0..5 {
            app.key(KeyCode::Tab);
        }
        app.key(KeyCode::Enter);
        assert!(
            contains_line(&app, "Spell check complete — 2 ignored"),
            "one press covered both occurrences: {:?}",
            app.buffer_lines()
        );
        assert!(contains_line(&app, "Pack the essentails"));
    }

    #[test]
    fn a_typed_replacement_overrides_the_suggestions() {
        let mut app = TestApp::new(WIDTH, HEIGHT, typo_document());
        app.key(KeyCode::F(7));
        // Clear the preselected suggestion and write a different word.
        for _ in 0.."essentials".len() {
            app.key(KeyCode::Backspace);
        }
        app.type_text("necessities");
        assert_svg("spell_dialog_typed_replacement", &mut app);

        app.key(KeyCode::Enter);
        app.key(KeyCode::Esc);
        assert!(contains_line(&app, "Pack the necessities"));
        assert!(
            contains_line(&app, "Spell check stopped — 1 replaced"),
            "{:?}",
            app.buffer_lines()
        );
    }

    #[test]
    fn undo_reverts_a_spelling_replacement() {
        let mut app = TestApp::new(WIDTH, HEIGHT, typo_document());
        app.key(KeyCode::F(7));
        app.key(KeyCode::Enter);
        app.key(KeyCode::Esc);
        assert!(contains_line(&app, "Pack the essentials"));
        app.ctrl('z');
        assert!(
            contains_line(&app, "Pack the essentails"),
            "a replacement is one undo step"
        );
    }

    #[test]
    fn f7_on_a_clean_document_reports_that_there_is_nothing_to_fix() {
        let document = ftml! {
            p { "The quick brown fox jumps over the lazy dog." }
        };
        let mut app = TestApp::new(WIDTH, HEIGHT, document);
        app.key(KeyCode::F(7));
        assert!(
            contains_line(&app, "no misspellings found"),
            "{:?}",
            app.buffer_lines()
        );
    }

    #[test]
    fn the_tools_menu_starts_a_spell_check() {
        let mut app = TestApp::new(WIDTH, HEIGHT, typo_document());
        app.key_with(KeyCode::Char('t'), KeyModifiers::ALT);
        assert_svg("menu_bar_tools_menu", &mut app);
        app.key(KeyCode::Enter);
        assert!(contains_line(&app, "Check Spelling"));
    }

    #[test]
    fn replacing_a_styled_word_keeps_its_formatting() {
        let document = ftml! {
            p { "Pack the " b { "essentails" } " right now." }
            p { "Read the " link { "https://example.test" "manaul" } " first." }
            ul {
                li { p { "Bring a jaket" } }
            }
        };
        let mut app = TestApp::new(WIDTH, HEIGHT, document);
        app.key(KeyCode::F(7));
        // The bold word, the link's label, then the word in the list item.
        app.key(KeyCode::Enter);
        app.key(KeyCode::Enter);
        app.key(KeyCode::Enter);
        assert!(
            contains_line(&app, "Spell check complete — 3 replaced"),
            "{:?}",
            app.buffer_lines()
        );
        assert!(contains_line(&app, "Pack the essentials right now."));
        assert!(contains_line(&app, "Read the manual first."));
        assert!(contains_line(&app, "Bring a jacket"));
        // The snapshot carries what the assertions above can't: the replacements
        // are still bold and still a link. Replacing a word by selecting it and
        // typing over it would empty its run and lose the styling with it.
        assert_svg("spell_replacement_keeps_styling", &mut app);
    }

    #[test]
    fn the_dialog_shrinks_to_fit_a_small_terminal() {
        // A short terminal drops suggestion rows rather than overflowing, and a
        // tiny one skips the dialog altogether — in both cases the pass is still
        // running and drawing must not panic.
        for (width, height) in [(72, 18), (44, 12), (40, 9), (24, 6)] {
            let mut app = TestApp::new(width, height, typo_document());
            app.key(KeyCode::F(7));
            app.draw();
            // Enter still replaces the word, whether or not the dialog is drawn.
            app.key(KeyCode::Enter);
            app.key(KeyCode::Esc);
            // Check the status line rather than the document text: a 24-column
            // viewport scrolls the corrected line out of sight. It gets
            // truncated too, so only the part that always fits is matched here.
            let text = app.buffer_lines().join(" ");
            assert!(
                text.contains("Spell check stopp"),
                "{width}x{height}: the pass should have run, got {text:?}"
            );
            if width >= 44 {
                assert!(
                    text.contains("1 replaced"),
                    "{width}x{height}: Enter should have replaced the word, got {text:?}"
                );
            }
        }
    }
    fn markdown(source: &str) -> TestApp {
        let document = tdoc::markdown::parse(std::io::Cursor::new(source)).unwrap();
        TestApp::new(WIDTH, HEIGHT, document)
    }

    /// The document as Markdown.
    fn text(app: &TestApp) -> String {
        let mut out = Vec::new();
        tdoc::markdown::write(&mut out, app.app.document()).unwrap();
        String::from_utf8(out).unwrap()
    }

    /// Accept the suggestions, or type a replacement, for each of these words.
    fn review(app: &mut TestApp, words: &[(&str, &str)]) {
        for (word, replacement) in words {
            assert!(
                contains_line(app, &format!("Not in dictionary: {word} ")),
                "{word}: {:?}",
                app.buffer_lines()
            );
            for _ in 0..20 {
                app.key(KeyCode::Backspace);
            }
            app.type_text(replacement);
            app.key(KeyCode::Enter);
        }
    }

    #[test]
    fn html_tags_stay_as_they_are() {
        let source = "Press <kbd>Ctrll</kbd> <span class=\"fooo\">teh</span> end\n";
        let mut app = markdown(source);
        app.key(KeyCode::F(7));
        review(&mut app, &[("Ctrll", "Ctrl"), ("teh", "the")]);
        assert!(contains_line(&app, "complete — 2 replaced"));
        let expected = "Press <kbd>Ctrl</kbd> <span class=\"fooo\">the</span> end\n";
        assert_eq!(text(&app), expected);
    }

    #[test]
    fn pasting_goes_into_the_dialog() {
        let mut app = TestApp::new(WIDTH, HEIGHT, typo_document());
        app.key(KeyCode::F(7));
        app.ctrl('w');
        app.key(KeyCode::Tab);
        app.event(Event::Paste("basics\n".to_string()));
        app.key(KeyCode::Enter);
        app.key(KeyCode::Esc);
        assert!(text(&app).contains("Pack the basics before the long trip abroad."));
        assert!(text(&app).contains("Check the essentails twice."));
    }

    #[test]
    fn tables_and_footnotes_can_be_corrected() {
        let source =
            "Text[^1] first\n\n| Tabel | b |\n| --- | --- |\n| a | **wrod** |\n\n[^1]: A footnot\n";
        let mut app = markdown(source);
        app.key(KeyCode::F(7));
        app.key(KeyCode::Down);
        assert_svg("spell_dialog_table", &mut app);
        review(&mut app, &[("Tabel", "Table"), ("wrod", "word")]);
        assert!(contains_line(&app, "A footnot"), "the context is shown");
        assert_eq!(app.app.cursor().path, rutle::tree_path::TreePath::root(0));
        review(&mut app, &[("footnot", "footnote")]);
        let text = text(&app);
        for part in ["Table", "**word**", "[^1]: A footnote\n"] {
            assert!(text.contains(part), "{part}: {text}");
        }
        for before in ["[^1]: A footnot\n", "**wrod**", "Tabel"] {
            app.ctrl('z');
            assert!(self::text(&app).contains(before), "{before}");
        }
    }

    #[test]
    fn a_pass_starts_at_the_cursor_and_goes_on_from_the_top() {
        let mut app = markdown("frst\n\nsecnd thrd\n");
        app.key(KeyCode::Down);
        app.key(KeyCode::Down);
        app.key_with(KeyCode::Right, KeyModifiers::CONTROL);
        app.key(KeyCode::Right);
        app.key(KeyCode::Right);
        let cursor = app.app.cursor();
        app.key(KeyCode::F(7));
        assert!(contains_line(&app, "3 remaining"));
        review(
            &mut app,
            &[("thrd", "third"), ("frst", "first"), ("secnd", "second")],
        );
        assert_eq!(text(&app), "first\n\nsecond third\n");
        assert_eq!(app.app.cursor().path, cursor.path);
        assert!(contains_line(&app, "Spell check complete — 3 replaced"));
    }

    #[test]
    fn only_the_selection_is_checked() {
        let mut app = markdown("frst secnd thrd\n");
        app.key_with(KeyCode::Right, KeyModifiers::CONTROL);
        let extend = KeyModifiers::CONTROL.union(KeyModifiers::SHIFT);
        app.key_with(KeyCode::Right, extend);
        app.key(KeyCode::F(7));
        assert!(contains_line(&app, "1 remaining"));
        review(&mut app, &[("secnd", "second")]);
        assert!(contains_line(&app, "check of the selection complete"));
        assert_eq!(text(&app), "frst second thrd\n");
        assert!(app.app.has_selection());
    }

    #[test]
    fn decisions_can_be_undone_in_the_dialog() {
        let mut app = markdown("so frst scnd frst thrd\n");
        app.key(KeyCode::F(7));
        app.ctrl('z');
        assert!(contains_line(&app, "Nothing to undo"));
        review(&mut app, &[("frst", "first")]);
        for _ in 0..4 {
            app.key(KeyCode::Tab);
        }
        app.key(KeyCode::Enter); // Ignore
        app.key(KeyCode::Tab);
        app.key(KeyCode::Enter); // Ignore All
        app.key_with(KeyCode::BackTab, KeyModifiers::SHIFT);
        app.key_with(KeyCode::BackTab, KeyModifiers::SHIFT);
        assert!(contains_line(&app, "Not in dictionary: thrd "));
        for (word, document) in [
            ("frst", "so first scnd frst thrd\n"),
            ("scnd", "so first scnd frst thrd\n"),
            ("frst", "so frst scnd frst thrd\n"),
        ] {
            app.ctrl('z');
            assert!(
                contains_line(&app, &format!("dictionary: {word} ")),
                "{word}"
            );
            assert_eq!(text(&app), document);
        }
        assert!(contains_line(&app, "4 remaining"));
        app.key(KeyCode::Enter); // Add to Dictionary
        assert!(contains_line(&app, "Not in dictionary: scnd "));
        app.ctrl('z');
        assert!(contains_line(&app, "Not in dictionary: frst "));
        app.key(KeyCode::Esc);
        assert!(contains_line(&app, "Spell check stopped "));
    }

    /// Where the text is on the screen.
    fn locate(app: &TestApp, needle: &str) -> (u16, u16) {
        let lines = app.buffer_lines();
        let mut found = lines.iter().enumerate().filter_map(|(y, line)| {
            let at = line.find(needle)?;
            Some((line[..at].chars().count() as u16, y as u16))
        });
        found
            .next()
            .unwrap_or_else(|| panic!("{needle}: {lines:?}"))
    }

    #[test]
    fn the_dialog_can_be_used_with_the_mouse() {
        let mut app = TestApp::new(WIDTH, HEIGHT, typo_document());
        app.key(KeyCode::F(7));
        let (x, y) = locate(&app, "  entails ");
        app.click(x + 3, y);
        let (x, y) = locate(&app, "Change to: entails");
        app.click(x + 11, y);
        app.type_text("X");
        assert!(contains_line(&app, "Change to: Xentails"));
        // Clicks next to the dialog, or on nothing in it, don't get through.
        let cursor = app.app.cursor();
        app.click(0, 0);
        let (x, y) = locate(&app, "Not in dictionary");
        app.click(x, y);
        assert_eq!(app.app.cursor(), cursor);
        let (x, y) = locate(&app, "[ Replace ]");
        app.click(x + 4, y);
        assert!(text(&app).contains("Pack the Xentails"));
        let (x, y) = locate(&app, "[ Ignore ]");
        app.click(x, y);
        assert!(contains_line(&app, "complete — 1 replaced, 1 ignored"));
    }

    #[test]
    fn shortcuts_replace_and_go_to_other_words() {
        let mut app = TestApp::new(
            WIDTH,
            HEIGHT,
            ftml! {
                p { "First onee here." }
                p { "Then twoo here." }
                p { "Last threee and twoo here." }
            },
        );
        let is_at =
            |app: &TestApp, word: &str| contains_line(app, &format!("Not in dictionary: {word} "));
        // Start at the second one.
        app.key(KeyCode::Down);
        app.key(KeyCode::Home);
        let cursor = app.app.cursor();
        app.key(KeyCode::F(7));
        assert!(is_at(&app, "twoo"));
        app.ctrl('n');
        assert!(is_at(&app, "threee"));
        app.ctrl('p');
        assert!(is_at(&app, "twoo"));
        app.ctrl('p');
        assert!(is_at(&app, "onee"));
        assert!(contains_line(&app, "4 remaining"));
        app.ctrl('p');
        assert!(is_at(&app, "onee"));
        assert!(contains_line(&app, "This is the first misspelling"));
        // It takes back the last move that went somewhere.
        app.ctrl('z');
        assert!(is_at(&app, "twoo"));
        app.ctrl('p');

        // The buttons don't matter.
        app.key(KeyCode::Tab);
        app.key(KeyCode::Tab);
        app.ctrl('n');
        assert!(is_at(&app, "twoo"));
        app.ctrl('r');
        assert!(is_at(&app, "threee"));
        // Both are replaced.
        app.ctrl('p');
        assert!(is_at(&app, "onee"));
        app.ctrl('n');
        app.ctrl('n');
        // Every word counts once.
        let result = "Spell check complete — 2 replaced, 2 ignored";
        assert!(contains_line(&app, result), "{:?}", app.buffer_lines());
        assert!(!contains_line(&app, "twoo"));
        assert_eq!(app.app.cursor(), cursor);
    }

    #[test]
    fn the_language_is_remembered_for_each_document() {
        use crate::app::{App, DocumentFormat};
        use crate::spell::LanguageMemory;

        let dir = std::env::temp_dir().join(format!("pure_language_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dictionaries = dir.join("dictionaries");
        std::fs::create_dir_all(&dictionaries).unwrap();
        std::fs::write(dictionaries.join("de_DE.aff"), "SET ISO8859-1\n").unwrap();
        std::fs::write(dictionaries.join("de_DE.dic"), b"2\nsch\xf6n\nWort\n").unwrap();
        let open = |name: &str, source: &str| {
            let document = tdoc::markdown::parse(std::io::Cursor::new(source)).unwrap();
            let path = Some(dir.join(name));
            let mut app = App::new(document, path, DocumentFormat::Markdown, None);
            app.set_config(Config {
                directory: Some(dir.clone()),
                ..Config::default()
            });
            app.set_language_memory(LanguageMemory::new(dir.join("languages")));
            TestApp::with_app(WIDTH, HEIGHT, app)
        };
        let is_german = |app: &mut TestApp| {
            app.key(KeyCode::F(7));
            let is_german = contains_line(app, "no misspellings found");
            app.key(KeyCode::Esc);
            is_german
        };

        let mut app = open("a.md", "schön Wort\n");
        assert!(!is_german(&mut app));
        let mut app = open("a.md", "schön Wort\n");
        app.key_with(KeyCode::Char('t'), KeyModifiers::ALT);
        app.key(KeyCode::Down);
        app.key(KeyCode::Enter);
        assert!(contains_line(&app, "German (de_DE)"));
        assert!(contains_line(&app, "English (en_US), built in"));
        app.type_text("germ");
        app.key(KeyCode::Enter);
        assert!(contains_line(&app, "Language: de_DE"));
        assert!(is_german(&mut app));
        assert!(!app.app.is_dirty());

        assert!(is_german(&mut open("a.md", "schön Wort\n")), "remembered");
        assert!(
            !is_german(&mut open("b.md", "schön Wort\n")),
            "but only for a.md"
        );
        let source = "---\nlang: de\n---\n\nschön Wort\n";
        assert!(is_german(&mut open("c.md", source)), "from the metadata");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Open a German document whose dictionary can be downloaded from a server that only
    /// has these files.
    #[cfg(feature = "dictionary-downloads")]
    fn with_download(name: &str, files: [&'static str; 3]) -> (TestApp, std::path::PathBuf) {
        use crate::app::{App, DocumentFormat};
        use crate::downloads::{Index, RemoteDictionary, RemoteFile, extension_for, sha256};
        use std::io::{BufRead, BufReader, Write};

        const FILES: [(&str, &str); 3] = [
            ("license", "Free"),
            ("index.aff", "SET UTF-8\n"),
            ("index.dic", "2\nschön\nWort\n"),
        ];
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base_url = format!("http://{}", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in server.incoming() {
                let mut stream = stream.unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let request = lines.next().unwrap().unwrap();
                while lines.next().is_some_and(|line| !line.unwrap().is_empty()) {}
                let name = request.split(' ').nth(1).unwrap().replace("/de/", "");
                let index = FILES.iter().position(|file| file.0 == name).unwrap();
                let content = files[index];
                let head = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length:";
                write!(stream, "{head} {}\r\n\r\n{content}", content.len()).unwrap();
            }
        });

        let dir = std::env::temp_dir().join(format!("pure_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let source = "---\nlang: de\n---\n\nschön Wort\n";
        let document = tdoc::markdown::parse(std::io::Cursor::new(source)).unwrap();
        let mut app = App::new(document, None, DocumentFormat::Markdown, None);
        app.set_config(Config {
            directory: Some(dir.clone()),
            ..Config::default()
        });
        let files = FILES.map(|(name, content)| RemoteFile {
            name: name.to_string(),
            extension: extension_for(name).unwrap(),
            size: content.len() as u64,
            sha256: sha256(content.as_bytes()),
        });
        app.set_dictionary_index(Index {
            base_url,
            dictionaries: vec![RemoteDictionary {
                language: "de_XX".to_string(),
                name: "German (Test)".to_string(),
                license: "MIT".to_string(),
                directory: "de".to_string(),
                files: files.to_vec(),
            }],
        });
        (TestApp::with_app(WIDTH, HEIGHT, app), dir)
    }

    #[cfg(feature = "dictionary-downloads")]
    fn wait_for_download(app: &mut TestApp) {
        for _ in 0..500 {
            app.app.on_tick();
            app.draw();
            if !app.app.is_downloading() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the download doesn't end: {:?}", app.buffer_lines());
    }

    #[cfg(feature = "dictionary-downloads")]
    const GOOD: [&str; 3] = ["Free", "SET UTF-8\n", "2\nschön\nWort\n"];

    #[test]
    #[cfg(feature = "dictionary-downloads")]
    fn a_missing_dictionary_is_downloaded_on_request() {
        let (mut app, dir) = with_download("download", GOOD);
        app.key(KeyCode::F(7));
        assert!(contains_line(&app, "Download German (Test) from"));
        assert!(app.buffer_lines().join(" ").contains("license: MIT"));
        app.key(KeyCode::Esc);
        assert!(!dir.exists(), "not without asking");

        app.key(KeyCode::F(7));
        app.key(KeyCode::Enter);
        wait_for_download(&mut app);
        assert!(contains_line(&app, "Language: de_XX"));
        let license = dir.join("dictionaries").join("de_XX.license");
        assert_eq!(std::fs::read_to_string(license).unwrap(), "Free");
        app.key(KeyCode::F(7));
        assert!(contains_line(&app, "no misspellings found"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(feature = "dictionary-downloads")]
    fn the_language_picker_offers_downloads() {
        let (mut app, dir) = with_download("download_picker", GOOD);
        let open_picker = |app: &mut TestApp| {
            app.key_with(KeyCode::Char('t'), KeyModifiers::ALT);
            app.key(KeyCode::Down);
            app.key(KeyCode::Enter);
        };
        open_picker(&mut app);
        assert!(contains_line(&app, "English (en_US), built in"));
        assert!(contains_line(
            &app,
            "German (Test) (de_XX), download 0.1 MB"
        ));
        app.type_text("german");
        app.key(KeyCode::Enter);
        app.key(KeyCode::Char('d'));
        // Another document keeps its language.
        app.ctrl('n');
        wait_for_download(&mut app);
        assert!(contains_line(&app, "Downloaded German (Test)"));
        open_picker(&mut app);
        assert!(contains_line(&app, "German (de_XX)"));
        assert!(!contains_line(&app, "download"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(feature = "dictionary-downloads")]
    fn only_the_expected_dictionary_is_accepted() {
        let changed = "2\nschon\nWort\n";
        for (name, dic) in [
            ("changed", changed),
            ("cut", "2\n"),
            ("long", "2\nschön\nWort\n3"),
        ] {
            let (mut app, dir) = with_download(name, [GOOD[0], GOOD[1], dic]);
            app.key(KeyCode::F(7));
            app.key(KeyCode::Enter);
            wait_for_download(&mut app);
            assert!(
                contains_line(&app, "Cannot download German (Test)"),
                "{name}"
            );
            assert!(!dir.exists(), "nothing is written");
        }
    }
}

/// Everything has to be clear from reverse video, bold, and the like.
#[test]
fn mono() {
    let source = "# Packing List\n\n## Clothes\n\nPack `code`, **bold**, and \
                  <mark>marked</mark> [things](u).\n\n> Travel light.\n\n- [x] Socks\n\n\
                  ```sh\nls\n```\n";
    let app = |keys: &[(KeyCode, KeyModifiers)]| {
        let document = tdoc::markdown::parse(std::io::Cursor::new(source)).unwrap();
        let config = Config {
            theme: "mono".to_string(),
            ..Config::default()
        };
        let mut app = TestApp::with_config(WIDTH, 24, document, config);
        for (code, modifiers) in keys {
            app.key_with(*code, *modifiers);
        }
        app
    };
    let none = KeyModifiers::NONE;
    let down = (KeyCode::Down, none);
    let select = (KeyCode::Down, KeyModifiers::SHIFT);
    assert_svg("mono_selection", &mut app(&[down, down, select]));
    assert_svg("mono_reveal_codes", &mut app(&[(KeyCode::F(9), none)]));
    let edit_menu = [(KeyCode::F(10), none), (KeyCode::Right, none), down, down];
    assert_svg("mono_menu_bar", &mut app(&edit_menu));
    assert_svg("mono_format_menu", &mut app(&[(KeyCode::Esc, none), down]));
    let link = (KeyCode::Char('k'), KeyModifiers::CONTROL);
    let tab = (KeyCode::Tab, none);
    assert_svg("mono_link_dialog", &mut app(&[link, tab, tab, tab]));
    let mut finding = app(&[(KeyCode::Char('f'), KeyModifiers::CONTROL)]);
    finding.type_text("ing");
    assert_svg("mono_find", &mut finding);
}
