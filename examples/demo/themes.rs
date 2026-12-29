//! The pictures in `docs/themes/`: a document and a menu, in the default theme, without
//! color, and in each of the built-in themes.

use std::path::{Path, PathBuf};
use std::{fs, thread};

use anyhow::{Context, Result, anyhow};
use crossterm::event::{KeyCode, KeyModifiers};
use pure_tui::app::{App, DocumentFormat};
use pure_tui::config::{Background, Config};
use pure_tui::test_harness::{TerminalColors, TestApp};

use crate::driver::backend::{METRICS, font_options, rasterize};

const COLUMNS: u16 = 76;
const ROWS: u16 = 24;

const DOCUMENT: &str = "\
## Packing List

Take the **essentials**, and <mark>nothing else</mark>. Run `pack --light` first, or
read [the guide](https://example.com).

> [!TIP]
> Roll your clothes.

- [x] Passport
- [ ] Tickets

```sh
pack --light
```

| Item  | Weight |
| ----- | ------ |
| Socks | 80 g   |
";

/// A theme on one of the two backgrounds, and the text and background color of the
/// terminal it is made for.
struct Variant(&'static str, Background, &'static str, &'static str);

const VARIANTS: [Variant; 16] = {
    use Background::{Dark, Light};
    [
        Variant("default", Dark, "#d8d8d8", "#101010"),
        Variant("default", Light, "#202020", "#ffffff"),
        Variant("mono", Dark, "#d8d8d8", "#101010"),
        Variant("mono", Light, "#202020", "#ffffff"),
        Variant("catppuccin", Dark, "#cdd6f4", "#1e1e2e"),
        Variant("catppuccin", Light, "#4c4f69", "#eff1f5"),
        Variant("dracula", Dark, "#f8f8f2", "#282a36"),
        Variant("dracula", Light, "#1f1f1f", "#fffbeb"),
        Variant("gruvbox", Dark, "#ebdbb2", "#282828"),
        Variant("gruvbox", Light, "#3c3836", "#fbf1c7"),
        Variant("nord", Dark, "#e5e9f0", "#2e3440"),
        Variant("nord", Light, "#2e3440", "#eceff4"),
        Variant("solarized", Dark, "#93a1a1", "#002b36"),
        Variant("solarized", Light, "#586e75", "#fdf6e3"),
        Variant("tokyo-night", Dark, "#c0caf5", "#1a1b26"),
        Variant("tokyo-night", Light, "#3354a8", "#e1e2e7"),
    ]
};

/// Save the pictures of all themes in `folder`.
pub fn record(folder: &Path) -> Result<()> {
    fs::create_dir_all(folder)?;
    thread::scope(|scope| {
        let threads: Vec<_> = VARIANTS
            .iter()
            .map(|variant| scope.spawn(|| variant.record(folder)))
            .collect();
        threads.into_iter().try_for_each(|thread| {
            thread
                .join()
                .unwrap_or_else(|_| Err(anyhow!("a recording has panicked")))
        })
    })
}

impl Variant {
    fn record(&self, folder: &Path) -> Result<()> {
        let &Self(theme, background, fg, bg) = self;
        let document =
            tdoc::markdown::parse(DOCUMENT.as_bytes()).map_err(|err| anyhow!("{err}"))?;
        let path = Some(PathBuf::from("trip.md"));
        let mut app = App::new(document, path, DocumentFormat::Markdown, None);
        app.set_config(Config {
            theme: theme.to_string(),
            background,
            ..Config::default()
        });
        let mut app = TestApp::with_app(COLUMNS, ROWS, app);
        let options = font_options();
        let save = |app: &mut TestApp, view: &str| -> Result<()> {
            let svg = app.svg_in(METRICS, TerminalColors { fg, bg });
            let background = match background {
                Background::Light => "light",
                _ => "dark",
            };
            let path = folder.join(format!("{theme}-{background}-{view}.png"));
            rasterize(&svg, &options, 1.0)
                .save_png(&path)
                .with_context(|| format!("failed to write {}", path.display()))
        };

        // "Take the" is selected.
        app.key(KeyCode::Down);
        for _ in 0..8 {
            app.key_with(KeyCode::Right, KeyModifiers::SHIFT);
        }
        save(&mut app, "document")?;
        app.key(KeyCode::Home);
        app.key(KeyCode::F(10));
        app.key(KeyCode::Right);
        for _ in 0..4 {
            app.key(KeyCode::Down);
        }
        save(&mut app, "menu")
    }
}
