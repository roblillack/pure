//! User configuration, loaded from a TOML file.
//!
//! Settings live in `~/.config/pure/config.toml` on every platform (honoring
//! `XDG_CONFIG_HOME` when set). We deliberately use the XDG location even on
//! macOS and Windows rather than `~/Library/Application Support` / `%APPDATA%`:
//! this is a file the user hand-edits, and terminal tools overwhelmingly keep
//! such config under `~/.config`, where it's visible and consistent. The file
//! is optional: a missing or unreadable file, or any unknown/invalid keys, fall
//! back to the defaults, so Pure always starts. What is wrong with it is shown in
//! the status bar.

use std::path::{Path, PathBuf};
use std::{env, fs, io};

use anyhow::{Context, Result};
use serde::Deserialize;
use toml::Table;

use crate::theme::{self, DEFAULT_COLORS, Theme};
use crate::theme_files;

/// The name of the theme without color.
pub const MONO: &str = "mono";

/// What the configuration says about the background of the terminal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Background {
    /// Nothing, so ask the terminal.
    #[default]
    Auto,
    Dark,
    Light,
}

/// Editor settings. Every field has a default (see [`Config::default`]), and
/// `#[serde(default)]` lets a partial file override only the keys it names.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Whether the caret observes *affinity* at inline-style/link boundaries —
    /// an extra navigation stop that lets the caret sit just inside vs. just
    /// outside a run, controlling whether typed text joins the run. On by
    /// default. In a terminal the affinity *lean* can't be drawn (Pure drives
    /// the hardware caret), so the only visible effect is that one Left/Right
    /// press at such a boundary flips affinity in place rather than moving.
    pub caret_affinity: bool,

    /// Language of the documents that neither have one of their own nor one
    /// picked in the Tools menu, e.g. `en_US` or `de_DE`. Pure looks for
    /// `<tag>.aff` / `<tag>.dic` in [`Config::dictionary_dir`] first, then falls
    /// back to the bundled en_US dictionary and finally to `$DICPATH` and the
    /// system dictionary directories.
    pub spell_language: String,

    /// Explicit path to the Hunspell `.dic` file for `spell_language`, bypassing
    /// the dictionary search. The matching `.aff` file is expected beside it under the same
    /// stem (`/path/to/en_GB.dic` → `/path/to/en_GB.aff`).
    pub spell_dictionary: Option<PathBuf>,

    /// `default`, `mono` for no color at all, or the name of a theme, see
    /// [`theme_files`].
    pub theme: String,

    /// Which colors of the theme are used: `dark`, `light`, or `auto` to ask the
    /// terminal.
    pub background: Background,

    /// What to use instead of the colors of the theme, see [`theme::Colors`].
    pub colors: Table,

    /// What is wrong with the file, in which case all settings have their default.
    #[serde(skip)]
    pub problem: Option<String>,

    /// Where the config was loaded from, see [`Config::dir`]. `None` for the
    /// defaults, so that tests stay away from the files of the user.
    #[serde(skip)]
    pub directory: Option<PathBuf>,

    /// The folders to look for themes in. None for the defaults, like above.
    #[serde(skip)]
    pub theme_dirs: Vec<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            caret_affinity: true,
            spell_language: "en_US".to_string(),
            spell_dictionary: None,
            theme: "default".to_string(),
            background: Background::Auto,
            colors: Table::new(),
            problem: None,
            directory: None,
            theme_dirs: Vec::new(),
        }
    }
}

impl Config {
    /// Load the config, falling back to defaults when the file is absent,
    /// unreadable, or malformed. Best-effort by design: a broken config must
    /// never stop the editor from opening.
    pub fn load() -> Self {
        let config = match Self::path().map(fs::read_to_string) {
            Some(Ok(source)) => Self::parse(&source, "config.toml"),
            Some(Err(error)) if error.kind() != io::ErrorKind::NotFound => Self {
                problem: Some(format!("Can't read config.toml: {error}")),
                ..Self::default()
            },
            _ => Self::default(),
        };
        config.with_user_dirs()
    }

    /// Load the config from the file at `path` instead. As it was asked for, it has to be
    /// there; mistakes in it are treated like those in the usual one. Themes and
    /// dictionaries stay where they are.
    pub fn load_from(path: &Path) -> Result<Self> {
        let source = fs::read_to_string(path)
            .with_context(|| format!("can't read the configuration file {}", path.display()))?;
        let name = path.file_name().unwrap_or(path.as_os_str());
        Ok(Self::parse(&source, &name.to_string_lossy()).with_user_dirs())
    }

    fn with_user_dirs(self) -> Self {
        Self {
            theme_dirs: theme_files::folders(Self::dir().as_deref()),
            directory: Self::dir(),
            ..self
        }
    }

    /// `name` is what to call the file when something is wrong with it.
    fn parse(source: &str, name: &str) -> Self {
        toml::from_str(source).unwrap_or_else(|error: toml::de::Error| {
            let start = error.span().map_or(0, |span| span.start);
            let before = source.get(..start).unwrap_or_default();
            let line = before.matches('\n').count() + 1;
            let message = single_line(error.message());
            Self {
                problem: Some(format!("{name}, line {line}: {message}")),
                ..Self::default()
            }
        })
    }

    /// The configured theme. If something is wrong with it, the default one, and what is
    /// wrong.
    pub fn load_theme(&self) -> (Theme, Option<String>) {
        let (mut theme, problem) = match self.find_colors() {
            Ok(colors) => (Theme::new(colors), None),
            Err(error) => {
                let problem = single_line(&format!("Colors: {error:#}"));
                (Theme::default(), Some(problem))
            }
        };
        if self.theme == MONO {
            theme = Theme::mono();
        }
        match self.background {
            Background::Auto => {}
            Background::Dark => theme.set_background(theme::Background::Dark),
            Background::Light => theme.set_background(theme::Background::Light),
        }
        (theme, problem)
    }

    /// The default colors, below those of the theme, below those in the configuration.
    fn find_colors(&self) -> Result<theme::Colors> {
        let mut colors = DEFAULT_COLORS;
        if !matches!(&*self.theme, "default" | MONO) {
            let theme = theme_files::load(&self.theme, &self.theme_dirs)?;
            colors = colors
                .with(&theme)
                .with_context(|| format!("invalid theme \"{}\"", self.theme))?;
        }
        colors.with(&self.colors)
    }

    /// The config file's path, `~/.config/pure/config.toml`.
    pub fn path() -> Option<PathBuf> {
        Some(Self::dir()?.join("config.toml"))
    }

    /// Pure's configuration directory, `~/.config/pure`. Honors an absolute
    /// `XDG_CONFIG_HOME` (per the XDG spec, a relative value is ignored) and
    /// otherwise falls back to `~/.config` — on every platform, not just Linux,
    /// so macOS/Windows users get the same visible, hand-editable location.
    /// `None` when the home directory can't be determined (rare; then only
    /// defaults apply).
    pub fn dir() -> Option<PathBuf> {
        let base = env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .or_else(|| dirs::home_dir().map(|home| home.join(".config")))?;
        Some(base.join("pure"))
    }

    /// Where the user's own Hunspell dictionaries live,
    /// `~/.config/pure/dictionaries`.
    pub fn dictionary_dir(&self) -> Option<PathBuf> {
        Some(self.directory.as_ref()?.join("dictionaries"))
    }

    /// The personal word list that "Add to Dictionary" appends to,
    /// `~/.config/pure/dictionary.txt` — one word per line.
    pub fn personal_dictionary_path(&self) -> Option<PathBuf> {
        Some(self.directory.as_ref()?.join("dictionary.txt"))
    }
}

/// Errors can have several lines, but the status bar has just one.
fn single_line(message: &str) -> String {
    let lines: Vec<&str> = message.lines().map(str::trim).collect();
    lines.join(" ").trim().to_string()
}

#[cfg(test)]
mod tests {
    use std::{env, fs};

    use ratatui::style::Color;

    use super::Config;

    fn link_color(source: &str) -> (Option<Color>, Option<String>) {
        let config = Config::parse(source, "config.toml");
        assert_eq!(config.problem, None, "{source}");
        let (theme, problem) = config.load_theme();
        (theme.document_styles().link.fg, problem)
    }

    #[test]
    fn colors_come_from_the_configuration_then_the_theme() {
        let gruvbox = Color::Rgb(0x83, 0xa5, 0x98);
        for (source, expected) in [
            ("", Color::LightBlue),
            ("theme = \"default\"", Color::LightBlue),
            ("background = \"light\"", Color::Blue),
            ("theme = \"gruvbox\"", gruvbox),
            (
                "theme = \"gruvbox\"\n[colors.dark]\ncode = \"red\"",
                gruvbox,
            ),
            (
                "theme = \"gruvbox\"\n[colors.dark]\nlink = \"red\"",
                Color::Red,
            ),
        ] {
            assert_eq!(link_color(source), (Some(expected), None), "{source}");
        }
        let mono = "theme = \"mono\"\n[colors.dark]\nlink = \"red\"";
        assert_eq!(link_color(mono), (None, None));
    }

    #[test]
    fn invalid_colors_are_reported_and_leave_the_default_ones() {
        for (source, part) in [
            ("theme = \"nrod\"", "nrod"),
            ("[colors.dark]\nlink = \"blu\"", "\"blu\" is not a color"),
            ("[colors.dark]\nlnk = \"blue\"", "lnk"),
        ] {
            let (color, problem) = link_color(source);
            assert_eq!(color, Some(Color::LightBlue));
            let problem = problem.expect(source);
            assert!(
                problem.contains(part) && !problem.contains('\n'),
                "{problem}"
            );
        }
    }

    #[test]
    fn mistakes_in_the_file_are_reported_with_their_line() {
        for (source, part) in [
            ("\ncarrot_affinity = false", "line 2: unknown field"),
            ("background = \"black\"", "line 1: unknown variant"),
            ("theme = ", "line 1"),
        ] {
            let config = Config::parse(source, "config.toml");
            assert!(config.caret_affinity);
            let problem = config.problem.expect(source);
            assert!(problem.contains(part), "{problem}");
        }
    }

    #[test]
    fn another_file_can_be_loaded_but_has_to_exist() {
        let folder = env::temp_dir().join(format!("pure-config-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("work.toml");
        let error = Config::load_from(&path).unwrap_err();
        assert!(error.to_string().contains("work.toml"), "{error}");

        fs::write(&path, "theme = \"nord\"").unwrap();
        let config = Config::load_from(&path).unwrap();
        assert_eq!(config.theme, "nord");
        assert_eq!(config.directory, Config::dir());

        fs::write(&path, "theme = 1").unwrap();
        let problem = Config::load_from(&path).unwrap().problem.unwrap();
        assert!(problem.starts_with("work.toml, line 1: "), "{problem}");
        fs::remove_dir_all(&folder).ok();
    }

    #[test]
    fn caret_affinity_defaults_on() {
        assert!(Config::default().caret_affinity);
        // An empty file leaves every field at its default.
        let config: Config = toml::from_str("").unwrap();
        assert!(config.caret_affinity);
    }

    #[test]
    fn caret_affinity_can_be_disabled() {
        let config: Config = toml::from_str("caret_affinity = false").unwrap();
        assert!(!config.caret_affinity);
    }

    #[test]
    fn unknown_keys_are_rejected() {
        // A typo shouldn't be silently ignored; `load()` then falls back to
        // defaults rather than applying a half-parsed file.
        assert!(toml::from_str::<Config>("carrot_affinity = false").is_err());
    }

    #[test]
    fn path_uses_the_xdg_style_location() {
        let path = Config::path().expect("home dir resolvable in tests");
        // `ends_with` compares path components, so this holds on Windows too.
        assert!(
            path.ends_with("pure/config.toml"),
            "unexpected file name: {}",
            path.display()
        );
        // With no XDG override the file lives under `~/.config` on every
        // platform — not macOS's Library or Windows's AppData. (If the test
        // environment sets XDG_CONFIG_HOME we only check the filename above,
        // rather than mutating process env from a test.)
        if env::var_os("XDG_CONFIG_HOME").is_none() {
            assert!(
                path.components().any(|c| c.as_os_str() == ".config"),
                "config should live under .config, got {}",
                path.display()
            );
        }
    }
}
