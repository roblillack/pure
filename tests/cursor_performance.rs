//! Measures how long moving the cursor takes, from the key press to the drawn frame,
//! and checks that it does not depend on the length of the document.
//!
//! The same content is measured in a short and in a long document: only what is on the
//! screen should matter, so both should take about the same time. Comparing the two
//! works on slow machines and in debug builds, too, unlike a limit in milliseconds.
//!
//! ```sh
//! cargo test --release --test cursor_performance -- --ignored --nocapture
//! # Only measure one file:
//! PURE_PERF_FILE=README.md cargo test --release --test cursor_performance -- --ignored --nocapture
//! ```

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use pure_tui::app::{App, load_document};
use ratatui::{Terminal, backend::TestBackend};

const WIDTH: u16 = 120;
const HEIGHT: u16 = 40;

const SHORT: usize = 10;
const LONG: usize = 160;
/// How much longer a key may take in the long document, which has 16 times the length.
const MAX_RATIO: f64 = 3.0;

/// Measured key presses per action, after as many as `WARMUP` others.
const SAMPLES: usize = 60;
const WARMUP: usize = 5;

/// What to press, and what to press to get back. Alternating between the two keeps the
/// cursor in the same place.
const ACTIONS: [(&str, KeyCode, KeyCode); 4] = [
    ("Up/Down", KeyCode::Up, KeyCode::Down),
    ("Right/Left", KeyCode::Right, KeyCode::Left),
    ("End/Home", KeyCode::End, KeyCode::Home),
    ("PageUp/PageDown", KeyCode::PageUp, KeyCode::PageDown),
];

const BLOCKS: [&str; 2] = ["Text", "Code Block"];

struct Editor {
    app: App,
    terminal: Terminal<TestBackend>,
}

impl Editor {
    /// Opens a file and goes to its end, where searching from the start takes longest.
    fn open(path: &Path) -> Self {
        let path = path.to_path_buf();
        let loaded = load_document(&path).unwrap();
        let mut app = App::new(loaded.document, Some(path), loaded.format, None);
        app.set_source(loaded.source);
        app.set_file_content(loaded.content);
        app.set_interactive(false);
        let terminal = Terminal::new(TestBackend::new(WIDTH, HEIGHT)).unwrap();
        let mut editor = Self { app, terminal };
        editor.draw();
        editor.press(KeyCode::End, KeyModifiers::CONTROL);
        editor
    }

    fn draw(&mut self) {
        self.terminal.draw(|frame| self.app.draw(frame)).unwrap();
    }

    fn press(&mut self, code: KeyCode, modifiers: KeyModifiers) -> Duration {
        let start = Instant::now();
        let key = KeyEvent::new(code, modifiers);
        self.app.handle_event(Event::Key(key)).unwrap();
        self.draw();
        start.elapsed()
    }

    fn status_bar(&self) -> String {
        let buffer = self.terminal.backend().buffer();
        let cells = (0..WIDTH).map(|x| buffer[(x, HEIGHT - 1)].symbol());
        cells.collect()
    }

    /// Moves up until the status bar shows that the cursor is in such a block.
    fn go_up_to(&mut self, block: &str) {
        for _ in 0..200 {
            if self.status_bar().contains(&format!(" {block}")) {
                // Away from the edge of the block.
                self.press(KeyCode::Up, KeyModifiers::NONE);
                return;
            }
            self.press(KeyCode::Up, KeyModifiers::NONE);
        }
        panic!("there is no {block} near the end: {}", self.status_bar());
    }

    /// The median time per key.
    fn measure(&mut self, there: KeyCode, back: KeyCode) -> Duration {
        let keys = [there, back].into_iter().cycle();
        let times = keys
            .take(WARMUP + SAMPLES)
            .map(|key| self.press(key, KeyModifiers::NONE));
        let mut times: Vec<Duration> = times.skip(WARMUP).collect();
        times.sort_unstable();
        times[times.len() / 2]
    }
}

/// Writes a file with sections of text, a list, and code.
fn write_markdown(sections: usize) -> PathBuf {
    let mut text = String::new();
    for section in 0..sections {
        text += &format!("## Section {section}\n\n- First item\n- Second item\n\n");
        for _ in 0..3 {
            text += &"Some *words* with `code` and a [link](https://example.com). ".repeat(6);
            text += "\n\n";
        }
        text += "```rust\n";
        for line in 0..12 {
            text += &format!("let value_{line} = compute({section}, {line});\n");
        }
        text += "```\n\n";
    }
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("cursor-{sections}.md"));
    std::fs::write(&path, text).unwrap();
    path
}

#[test]
#[ignore = "measures time; run it on its own, see the top of the file"]
fn moving_the_cursor_does_not_depend_on_the_document_length() {
    if let Some(path) = std::env::var_os("PURE_PERF_FILE") {
        let mut editor = Editor::open(Path::new(&path));
        for block in BLOCKS {
            editor.go_up_to(block);
            for (name, there, back) in ACTIONS {
                let time = editor.measure(there, back);
                println!("{block:<11} {name:<16} {time:>10.1?}");
            }
        }
        return;
    }

    let mut short = Editor::open(&write_markdown(SHORT));
    let mut long = Editor::open(&write_markdown(LONG));
    let mut slow = Vec::new();
    println!("{:<28} {:>10} {:>10}  ratio", "", "short", "long");
    for block in BLOCKS.into_iter().rev() {
        short.go_up_to(block);
        long.go_up_to(block);
        for (name, there, back) in ACTIONS {
            let short_time = short.measure(there, back);
            let long_time = long.measure(there, back);
            let ratio = long_time.as_secs_f64() / short_time.as_secs_f64();
            println!("{block:<11} {name:<16} {short_time:>10.1?} {long_time:>10.1?}  {ratio:.1}");
            if ratio > MAX_RATIO {
                slow.push(format!("{name} in {block}: {ratio:.1}x"));
            }
        }
    }
    assert!(slow.is_empty(), "slower in a long document: {slow:#?}");
}
