use std::{
    env,
    ffi::OsString,
    io,
    path::PathBuf,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use crossterm::{
    cursor::SetCursorStyle,
    event::{
        self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
        Event, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
    },
    execute,
    style::Colored,
    terminal::{
        EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
        supports_keyboard_enhancement,
    },
};
use ratatui::{Terminal, backend::CrosstermBackend};

use pure_tui::app::{App, LoadedDocument, load_document_with};
use pure_tui::config::{self, Config};
use pure_tui::recovery::Recovery;
use pure_tui::spell::LanguageMemory;
use terminal_colorsaurus::{QueryOptions, background_color};

const HELP: &str = "\
A modern terminal-based word processor

Usage: pure [OPTIONS] [FILE]

Opens FILE, or a new document if it does not exist. The extension picks the
format: .ftml, .md, .adoc, .html, or .gmi. Without FILE, starts an untitled
Markdown document.

Options:
      --config <PATH>  Read this configuration file instead of
                       ~/.config/pure/config.toml
      --locked-blocks  Keep elements of HTML files with the attribute
                       contenteditable=\"false\" as they are
      --no-color       Use reverse video, bold, and plain ASCII instead of colors
                       and lines, like with the environment variable NO_COLOR
  -h, --help           Show this help
  -V, --version        Show the version
";

#[derive(Debug, PartialEq)]
enum Command {
    Edit {
        path: Option<PathBuf>,
        config: Option<PathBuf>,
        locked_blocks: bool,
        no_color: bool,
    },
    Help,
    Version,
}

fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<Command> {
    let mut path = None;
    let mut config = None;
    let mut options = true;
    let mut locked_blocks = false;
    let mut no_color = false;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--") if options => options = false,
            Some("-h" | "--help") if options => return Ok(Command::Help),
            Some("-V" | "--version") if options => return Ok(Command::Version),
            Some("--config") if options => {
                let value = args
                    .next()
                    .filter(|value| {
                        !value.is_empty() && !value.as_encoded_bytes().starts_with(b"-")
                    })
                    .context("--config needs the path of a configuration file")?;
                config = Some(PathBuf::from(value));
            }
            Some("--locked-blocks") if options => locked_blocks = true,
            Some("--no-color") if options => no_color = true,
            Some(option) if options && option.starts_with('-') => {
                bail!("unknown option {option} (see pure --help)")
            }
            _ if path.is_some() => bail!("only one file can be opened at a time"),
            _ => path = Some(PathBuf::from(arg)),
        }
    }
    Ok(Command::Edit {
        path,
        config,
        locked_blocks,
        no_color,
    })
}

fn main() -> Result<()> {
    match parse_args(env::args_os().skip(1))? {
        Command::Edit {
            path,
            config,
            locked_blocks,
            no_color,
        } => {
            let config = match config {
                Some(path) => Config::load_from(&path)?,
                None => Config::load(),
            };
            run(path, config, locked_blocks, no_color)
        }
        Command::Help => {
            print!("{HELP}");
            Ok(())
        }
        Command::Version => {
            println!("pure {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
    }
}

fn run(
    path: Option<PathBuf>,
    mut config: Config,
    locked_blocks: bool,
    no_color: bool,
) -> Result<()> {
    // Without a path, start with an untitled document; saving it asks for a name
    // through the Save As dialog.
    let loaded = match &path {
        Some(path) => load_document_with(path, locked_blocks)?,
        None => LoadedDocument::untitled(),
    };
    let mut app = App::new(loaded.document, path, loaded.format, loaded.message);
    app.set_locked_blocks(locked_blocks);
    app.set_source(loaded.source);
    app.set_file_content(loaded.content);
    // With `NO_COLOR`, crossterm leaves out all colors in any case.
    if no_color || Colored::ansi_color_disabled_memoized() {
        config.theme = config::MONO.to_string();
    }
    app.set_config(config);
    if let Some(directory) = Recovery::default_directory() {
        app.set_recovery(Recovery::new(directory));
    }
    if let Some(path) = LanguageMemory::default_path() {
        app.set_language_memory(LanguageMemory::new(path));
    }

    // Terminals that don't answer are taken for dark ones.
    if app.needs_background()
        && let Ok(color) = background_color(QueryOptions::default())
    {
        app.set_light_background(color.perceived_lightness() > 0.5);
    }

    enable_raw_mode().context("failed to enable raw mode")?;
    let mut stdout = io::stdout();
    execute!(
        stdout,
        EnterAlternateScreen,
        EnableMouseCapture,
        EnableBracketedPaste
    )
    .context("failed to initialize terminal")?;
    // Ask the terminal (when it supports the Kitty keyboard protocol) to disambiguate
    // modified keys, so Shift+Enter / Ctrl+Enter arrive as distinct events (an ordinary
    // terminal reports them all as plain Enter). Popped on exit.
    let keyboard_enhanced = matches!(supports_keyboard_enhancement(), Ok(true));
    if keyboard_enhanced {
        execute!(
            stdout,
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        )
        .ok();
    }
    app.set_keyboard_enhanced(keyboard_enhanced);
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend).context("failed to create terminal backend")?;
    terminal.clear().ok();

    let res = run_app(&mut terminal, &mut app).context("application error");
    app.finish();

    disable_raw_mode().ok();
    if keyboard_enhanced {
        execute!(terminal.backend_mut(), PopKeyboardEnhancementFlags).ok();
    }
    execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture,
        DisableBracketedPaste,
        SetCursorStyle::DefaultUserShape
    )
    .ok();
    terminal.show_cursor().ok();

    res
}

fn run_app<B: ratatui::backend::Backend>(terminal: &mut Terminal<B>, app: &mut App) -> Result<()> {
    let mut last_tick = Instant::now();
    let mut needs_redraw = true;

    while !app.should_quit() {
        // Only draw if needed
        if needs_redraw {
            terminal
                .draw(|frame| app.draw(frame))
                .context("failed to draw frame")?;
            needs_redraw = false;
        }

        let tick_rate = app.tick_rate();
        let timeout = tick_rate
            .checked_sub(last_tick.elapsed())
            .unwrap_or_else(|| Duration::from_secs(0));

        // Block waiting for events
        if event::poll(timeout).context("event poll failed")? {
            let evt = event::read().context("failed to read event")?;

            // Skip spurious Resize events that don't change size
            if let Event::Resize(_, _) = evt {
                // Always redraw on resize to handle terminal size changes
                needs_redraw = true;
                continue;
            }

            app.handle_event(evt)?;

            // Mark that we need to redraw after handling event
            needs_redraw = true;
        }

        // Handle tick for status message updates and scrolling
        if last_tick.elapsed() >= tick_rate {
            needs_redraw |= app.on_tick();
            last_tick = Instant::now();
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Command> {
        parse_args(args.iter().map(OsString::from))
    }

    #[test]
    fn arguments_select_what_to_do() {
        let edit = |path: &str| Command::Edit {
            path: Some(PathBuf::from(path)),
            config: None,
            locked_blocks: false,
            no_color: false,
        };
        let untitled = Command::Edit {
            path: None,
            config: None,
            locked_blocks: false,
            no_color: false,
        };
        assert_eq!(parse(&[]).unwrap(), untitled);
        assert_eq!(parse(&["a.md"]).unwrap(), edit("a.md"));
        assert_eq!(parse(&["--", "-a.md"]).unwrap(), edit("-a.md"));
        for help in ["-h", "--help"] {
            assert_eq!(parse(&[help]).unwrap(), Command::Help);
        }
        for version in ["-V", "--version"] {
            assert_eq!(parse(&["a.md", version]).unwrap(), Command::Version);
        }
    }

    #[test]
    fn blocks_are_only_locked_on_request() {
        let edit = |locked_blocks| Command::Edit {
            path: Some(PathBuf::from("a.html")),
            config: None,
            locked_blocks,
            no_color: false,
        };
        assert_eq!(parse(&["a.html"]).unwrap(), edit(false));
        for args in [["--locked-blocks", "a.html"], ["a.html", "--locked-blocks"]] {
            assert_eq!(parse(&args).unwrap(), edit(true));
        }
    }

    #[test]
    fn color_can_be_turned_off() {
        let expected = Command::Edit {
            path: None,
            config: None,
            locked_blocks: false,
            no_color: true,
        };
        assert_eq!(parse(&["--no-color"]).unwrap(), expected);
    }

    #[test]
    fn another_configuration_file_can_be_named() {
        let expected = Command::Edit {
            path: Some(PathBuf::from("a.md")),
            config: Some(PathBuf::from("work.toml")),
            locked_blocks: false,
            no_color: false,
        };
        for args in [
            ["--config", "work.toml", "a.md"],
            ["a.md", "--config", "work.toml"],
        ] {
            assert_eq!(parse(&args).unwrap(), expected);
        }
        assert!(parse(&["--config"]).is_err());
        assert!(parse(&["--config", ""]).is_err());
        assert!(parse(&["--config", "--no-color"]).is_err());
    }

    #[test]
    fn extra_files_and_unknown_options_are_rejected() {
        assert!(parse(&["a.md", "b.md"]).is_err());
        assert!(parse(&["--frobnicate"]).is_err());
    }
}
