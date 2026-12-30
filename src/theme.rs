//! Everything Pure draws with, for dark and light terminals, and without color.
//!
//! The colors can be configured: [`Colors`] is what they are, and [`DEFAULT_COLORS`]
//! what they are unless told otherwise. All code that draws asks a [`Theme`] for the
//! style of what it draws, and never names a color itself. This is what makes the mono
//! theme possible, which uses reverse video, bold, dimmed, and underlined text instead:
//!
//! ```text
//!                          in color             mono
//!   status and menu bar    a background         reverse video
//!   open menu              a background         a hole in the bar
//!   selected entry         a background         reverse video
//!   menus and dialogs      a background         a heavy frame
//!   selected text          a background         reverse video
//!   highlighted text       a background         reverse video; underlined if selected
//!   matches                a background         bold and underlined
//!   the current match      a background         the same, in reverse video
//!   table at the cursor    a background         bold
//!   disabled entries       gray                 dimmed
//! ```
//!
//! No color at all may get through in mono: with `NO_COLOR`, crossterm replaces every
//! change of color with an escape sequence that turns off reverse video, too.

use anyhow::{Context, Result, bail};
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, BorderType, Borders};
use serde::{Deserialize, Serialize};
use toml::{Table, Value};

/// The background of the terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Background {
    Dark,
    Light,
}

/// Everything that can be set in the `[colors]` section of the configuration.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Colors {
    /// On a dark terminal.
    pub dark: Scheme,
    /// On a light one.
    pub light: Scheme,
}

/// The colors for one of the two backgrounds.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scheme {
    /// The status bar and the menu bar.
    pub bar_fg: Color,
    pub bar_bg: Color,
    /// The name of the file, and the letters that open a menu.
    pub bar_accent: Color,
    /// The title of the open menu.
    pub bar_selection_fg: Color,
    pub bar_selection_bg: Color,
    pub bar_selection_accent: Color,
    /// Selected text.
    pub selection_fg: Color,
    pub selection_bg: Color,
    /// Highlighted text, which is a style like bold.
    pub highlight_fg: Color,
    pub highlight_bg: Color,
    /// What was found.
    pub match_fg: Color,
    pub match_bg: Color,
    pub current_match_fg: Color,
    pub current_match_bg: Color,
    /// Links and images.
    pub link: Color,
    /// Inline code.
    pub code: Color,
    /// Behind code blocks.
    pub code_bg: Color,
    /// Behind the table, image, or locked block the cursor is on.
    pub object_bg: Color,
    /// List markers, lines below headings, the bars of quotes, and so on. A dimmed gray
    /// if there is none.
    pub marks: Option<Color>,
    /// The ticks in checklists.
    pub checkmark: Color,
    /// The kinds of alerts.
    pub note: Color,
    pub tip: Color,
    pub important: Color,
    pub warning: Color,
    pub caution: Color,
    /// The tags of Reveal Codes.
    pub tag_fg: Color,
    pub tag_bg: Color,
    pub scrollbar: Color,
    /// Menus, dialogs, and the find bar.
    pub popup: Palette,
}

/// The colors of menus and dialogs, which have a background of their own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Palette {
    pub bg: Color,
    pub fg: Color,
    pub border: Color,
    pub title: Color,
    /// The lines between groups of entries.
    pub separator: Color,
    /// Entries that are not available, labels, and help.
    pub muted: Color,
    /// Misspelled words.
    pub error: Color,
    pub warning: Color,
    /// The selected entry or button, and the text field of some dialogs.
    pub selection_fg: Color,
    pub selection_bg: Color,
    /// The selected entry if it is not available.
    pub selection_muted: Color,
}

const DEFAULT_POPUP: Palette = Palette {
    bg: Color::Black,
    fg: Color::White,
    border: Color::Gray,
    title: Color::Gray,
    separator: Color::DarkGray,
    muted: Color::DarkGray,
    error: Color::LightRed,
    warning: Color::LightYellow,
    selection_fg: Color::White,
    selection_bg: Color::LightBlue,
    selection_muted: Color::DarkGray,
};

/// The colors of the terminal, so they follow the palette of the user, except for two
/// grays that are close to the background: the ones of the terminal stand out too much.
pub const DEFAULT_COLORS: Colors = Colors {
    dark: DEFAULT_DARK,
    light: Scheme {
        link: Color::Blue,
        code: Color::Magenta,
        code_bg: Color::Indexed(255),
        object_bg: Color::Indexed(254),
        // Dimming moves a color towards the background in many terminals, which leaves
        // too little contrast on a light one.
        marks: Some(Color::DarkGray),
        scrollbar: Color::DarkGray,
        ..DEFAULT_DARK
    },
};

const DEFAULT_DARK: Scheme = Scheme {
    bar_fg: Color::White,
    bar_bg: Color::Blue,
    bar_accent: Color::LightYellow,
    bar_selection_fg: Color::White,
    bar_selection_bg: Color::LightBlue,
    bar_selection_accent: Color::LightYellow,
    selection_fg: Color::White,
    selection_bg: Color::LightBlue,
    highlight_fg: Color::Black,
    highlight_bg: Color::LightYellow,
    // The same as in the pager of `tdoc`, like those of alerts.
    match_fg: Color::Black,
    match_bg: Color::LightCyan,
    current_match_fg: Color::Black,
    current_match_bg: Color::LightYellow,
    link: Color::LightBlue,
    code: Color::LightMagenta,
    code_bg: Color::Indexed(236),
    object_bg: Color::Indexed(237),
    marks: None,
    checkmark: Color::Green,
    note: Color::Blue,
    tip: Color::Green,
    important: Color::Magenta,
    warning: Color::Yellow,
    caution: Color::Red,
    tag_fg: Color::Black,
    tag_bg: Color::Gray,
    scrollbar: Color::Gray,
    popup: DEFAULT_POPUP,
};

impl Colors {
    /// These colors with what a `[colors]` section changes about them.
    pub fn with(&self, settings: &Table) -> Result<Self> {
        let mut colors = Table::try_from(self)?;
        merge(&mut colors, settings)?;
        Ok(colors.try_into()?)
    }
}

/// Put `settings` in the place of what `colors` has under the same names.
fn merge(colors: &mut Table, settings: &Table) -> Result<()> {
    for (name, setting) in settings {
        match (colors.get_mut(name), setting) {
            (Some(Value::Table(colors)), Value::Table(settings)) => merge(colors, settings),
            _ => {
                colors.insert(name.clone(), setting.clone());
                check(setting)
            }
        }
        .with_context(|| format!("in \"{name}\""))?;
    }
    Ok(())
}

/// The error for an invalid color doesn't say which one it is otherwise.
fn check(setting: &Value) -> Result<()> {
    match setting {
        Value::String(color) if color.parse::<Color>().is_err() => bail!(
            "\"{color}\" is not a color: expected a name like \"light-blue\", a number up \
             to \"255\", or \"#rrggbb\""
        ),
        Value::Integer(number) => bail!("the color {number} has to be in quotes"),
        // Others are reported for what is expected in their place.
        _ => Ok(()),
    }
}

/// What Pure draws with: one of the two color schemes, or no color.
#[derive(Clone, Debug)]
pub struct Theme {
    colors: Colors,
    /// Not set until it is known.
    background: Option<Background>,
    mono: bool,
}

impl Default for Theme {
    fn default() -> Self {
        Self::new(DEFAULT_COLORS)
    }
}

impl Theme {
    /// A theme with these colors, for a terminal whose background is not known.
    pub fn new(colors: Colors) -> Self {
        Self {
            colors,
            background: None,
            mono: false,
        }
    }

    /// The theme without any color.
    pub fn mono() -> Self {
        Self {
            mono: true,
            ..Self::default()
        }
    }

    pub fn is_mono(&self) -> bool {
        self.mono
    }

    /// Whether knowing the background of the terminal would make a difference.
    pub fn needs_background(&self) -> bool {
        !self.mono && self.background.is_none()
    }

    /// Adapt to the background of the terminal.
    pub fn set_background(&mut self, background: Background) {
        self.background = Some(background);
    }

    /// The colors to draw with, if there are to be any.
    fn scheme(&self) -> Option<&Scheme> {
        match self.background {
            _ if self.mono => None,
            Some(Background::Light) => Some(&self.colors.light),
            Some(Background::Dark) | None => Some(&self.colors.dark),
        }
    }

    /// A style that is `color` of the scheme, or otherwise made up of `modifiers`.
    fn style(&self, color: impl Fn(&Scheme) -> Style, modifiers: Modifier) -> Style {
        match self.scheme() {
            Some(scheme) => color(scheme),
            None => Style::new().add_modifier(modifiers),
        }
    }

    // ----- bars ------------------------------------------------------------

    /// The status bar.
    pub fn status_bar_style(&self) -> Style {
        self.style(|s| filled(s.bar_fg, s.bar_bg), Modifier::REVERSED)
    }

    /// The name of the file in the status bar.
    pub fn filename_style(&self) -> Style {
        self.style(|s| Style::new().fg(s.bar_accent), Modifier::BOLD)
    }

    pub fn menu_bar_style(&self) -> Style {
        self.status_bar_style()
    }

    /// The letters in the menu bar that open a menu.
    pub fn menu_bar_accel_style(&self) -> Style {
        self.style(
            |s| filled(s.bar_accent, s.bar_bg).add_modifier(Modifier::BOLD),
            Modifier::REVERSED | Modifier::BOLD | Modifier::UNDERLINED,
        )
    }

    /// The title of the open menu.
    pub fn menu_bar_selected_style(&self) -> Style {
        match self.scheme() {
            Some(s) => filled(s.bar_selection_fg, s.bar_selection_bg),
            None => NOT_REVERSED.add_modifier(Modifier::BOLD),
        }
    }

    /// The letter that opens the menu that is open.
    pub fn menu_bar_selected_accel_style(&self) -> Style {
        match self.scheme() {
            Some(s) => {
                filled(s.bar_selection_accent, s.bar_selection_bg).add_modifier(Modifier::BOLD)
            }
            None => NOT_REVERSED.add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        }
    }

    /// The find bar, which is part of the status bar without color, as there is no other
    /// way to tell it from the document.
    pub fn find_bar_style(&self) -> Style {
        match self.scheme() {
            Some(_) => self.menu_style().patch(self.menu_disabled_style()),
            None => self.status_bar_style(),
        }
    }

    /// The text fields in the find bar.
    pub fn find_field_style(&self) -> Style {
        match self.scheme() {
            Some(_) => self.menu_style(),
            None => NOT_REVERSED,
        }
    }

    pub fn scrollbar_knob_style(&self) -> Style {
        self.style(|s| Style::new().fg(s.scrollbar), Modifier::empty())
            .add_modifier(Modifier::REVERSED)
    }

    // ----- menus and dialogs -----------------------------------------------

    /// The frame of a menu or dialog, along with its background.
    pub fn popup_block(&self) -> Block<'static> {
        let block = Block::new().borders(Borders::ALL).style(self.menu_style());
        match self.scheme() {
            Some(s) => block
                .border_style(Style::new().fg(s.popup.border))
                .title_style(Style::new().fg(s.popup.title)),
            None => block
                .border_type(BorderType::Thick)
                .title_style(Style::new().add_modifier(Modifier::BOLD)),
        }
    }

    /// What is written on the frame of a menu, besides its title.
    pub fn popup_border_style(&self) -> Style {
        self.style(|s| Style::new().fg(s.popup.border), Modifier::empty())
    }

    /// The text of menus and dialogs.
    pub fn menu_style(&self) -> Style {
        self.style(|s| filled(s.popup.fg, s.popup.bg), Modifier::empty())
    }

    /// Entries that are not available, labels, and help.
    pub fn menu_disabled_style(&self) -> Style {
        self.style(|s| Style::new().fg(s.popup.muted), Modifier::DIM)
    }

    /// The selected entry or button.
    pub fn menu_selected_style(&self) -> Style {
        self.style(
            |s| filled(s.popup.selection_fg, s.popup.selection_bg),
            Modifier::REVERSED,
        )
    }

    /// The selected entry if it is not available.
    pub fn menu_selected_disabled_style(&self) -> Style {
        self.style(
            |s| filled(s.popup.selection_muted, s.popup.selection_bg),
            Modifier::REVERSED | Modifier::DIM,
        )
    }

    /// Lines within menus and dialogs.
    pub fn separator_style(&self) -> Style {
        self.style(|s| Style::new().fg(s.popup.separator), Modifier::DIM)
    }

    /// Something wrong, like a misspelled word.
    pub fn error_style(&self) -> Style {
        self.style(|s| Style::new().fg(s.popup.error), Modifier::BOLD)
    }

    pub fn warning_style(&self) -> Style {
        self.style(|s| Style::new().fg(s.popup.warning), Modifier::BOLD)
    }

    // ----- the document ----------------------------------------------------

    /// The styles of everything in the document.
    pub fn document_styles(&self) -> DocumentStyles {
        let Some(s) = self.scheme() else {
            return MONO_DOCUMENT;
        };
        let fg = |color| Style::new().fg(color);
        let selection = filled(s.selection_fg, s.selection_bg);
        DocumentStyles {
            mono: false,
            marks: match s.marks {
                Some(color) => fg(color),
                None => fg(Color::Gray).add_modifier(Modifier::DIM),
            },
            link: fg(s.link),
            code: fg(s.code),
            // The text of code blocks has the default color, so what is behind it has to
            // suit the background of the terminal.
            code_block: match self.background {
                Some(_) => Style::new().bg(s.code_bg),
                None => Style::new(),
            },
            object: Style::new().bg(s.object_bg),
            checkmark: fg(s.checkmark),
            alerts: [s.note, s.tip, s.important, s.warning, s.caution].map(fg),
            tag: filled(s.tag_fg, s.tag_bg),
            highlight: filled(s.highlight_fg, s.highlight_bg),
            found: filled(s.match_fg, s.match_bg),
            current_match: filled(s.current_match_fg, s.current_match_bg)
                .add_modifier(Modifier::BOLD),
            selection,
            selected_mark: selection,
        }
    }
}

/// Within something that is reversed.
const NOT_REVERSED: Style = Style::new().remove_modifier(Modifier::REVERSED);

const fn filled(fg: Color, bg: Color) -> Style {
    Style::new().fg(fg).bg(bg)
}

/// The styles of everything in the document, see [`Theme::document_styles`].
#[derive(Clone, Copy, Debug)]
pub struct DocumentStyles {
    /// Whether to leave out all other colors.
    pub mono: bool,
    /// List markers, lines below headings, the bars of quotes, and so on.
    pub marks: Style,
    /// Links and images. Links are underlined in any case.
    pub link: Style,
    /// Inline code.
    pub code: Style,
    /// The background of code blocks.
    pub code_block: Style,
    /// Added to the table, image, or locked block the cursor is on.
    pub object: Style,
    pub checkmark: Style,
    /// The kinds of alerts, in the order of [`rutle::theme::Theme::alert_colors`].
    pub alerts: [Style; 5],
    /// The tags of Reveal Codes.
    pub tag: Style,
    pub highlight: Style,
    pub found: Style,
    pub current_match: Style,
    pub selection: Style,
    /// Selected text that is highlighted, and selected tags.
    pub selected_mark: Style,
}

const MONO_DOCUMENT: DocumentStyles = {
    const PLAIN: Style = Style::new();
    const MATCH: Modifier = Modifier::BOLD.union(Modifier::UNDERLINED);
    DocumentStyles {
        mono: true,
        marks: PLAIN.add_modifier(Modifier::DIM),
        link: PLAIN,
        code: PLAIN.add_modifier(Modifier::DIM),
        code_block: PLAIN,
        object: PLAIN.add_modifier(Modifier::BOLD),
        checkmark: PLAIN,
        alerts: [PLAIN; 5],
        tag: PLAIN.add_modifier(Modifier::REVERSED),
        highlight: PLAIN.add_modifier(Modifier::REVERSED),
        found: PLAIN.add_modifier(MATCH),
        current_match: PLAIN.add_modifier(MATCH.union(Modifier::REVERSED)),
        selection: PLAIN.add_modifier(Modifier::REVERSED),
        // It is reversed already, so this is what sets it apart from the text around it.
        selected_mark: PLAIN.add_modifier(Modifier::UNDERLINED),
    }
};

#[cfg(test)]
mod tests {
    use super::*;

    fn with(settings: &str) -> Result<Colors> {
        DEFAULT_COLORS.with(&settings.parse().unwrap())
    }

    #[test]
    fn what_is_not_set_keeps_its_color() {
        assert_eq!(with("").unwrap(), DEFAULT_COLORS);
        let colors =
            with("[dark]\nlink = \"#010203\"\nmarks = \"208\"\n[light.popup]\nbg = \"light-red\"")
                .unwrap();
        let mut expected = DEFAULT_COLORS;
        expected.dark.link = Color::Rgb(1, 2, 3);
        expected.dark.marks = Some(Color::Indexed(208));
        expected.light.popup.bg = Color::LightRed;
        assert_eq!(colors, expected);
    }

    #[test]
    fn mistakes_are_reported() {
        for (settings, part) in [
            ("[dark]\nlink = \"blu\"", "\"blu\" is not a color"),
            ("[dark]\nlink = \"blu\"", "in \"link\""),
            ("[dark]\nlnk = \"blue\"", "lnk"),
            ("[dark]\nlink = 7", "in quotes"),
            ("[drak]\nlink = \"blue\"", "drak"),
        ] {
            let error = format!("{:#}", with(settings).unwrap_err());
            assert!(error.contains(part), "{settings}: {error}");
        }
    }

    #[test]
    fn the_background_decides_on_the_colors() {
        let mut theme = Theme::default();
        assert!(theme.needs_background());
        assert_eq!(theme.document_styles().code_block, Style::new());
        for (background, link) in [
            (Background::Dark, Color::LightBlue),
            (Background::Light, Color::Blue),
        ] {
            theme.set_background(background);
            assert!(!theme.needs_background());
            assert_eq!(theme.document_styles().link.fg, Some(link));
        }
        // It makes no difference without color.
        let mut mono = Theme::mono();
        assert!(!mono.needs_background());
        mono.set_background(Background::Light);
        assert_eq!(mono.status_bar_style().bg, None);
    }
}
