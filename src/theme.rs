use ratatui::style::{Color, Style};

/// Grays that are close to the background of the terminal. The ones among the basic
/// colors stand out too much.
const OBJECT_BG_DARK: Color = Color::Indexed(237);
const OBJECT_BG_LIGHT: Color = Color::Indexed(254);
const CODE_BG_DARK: Color = Color::Indexed(236);
const CODE_BG_LIGHT: Color = Color::Indexed(255);

/// Theme configuration for the editor
#[derive(Clone, Debug)]
pub struct Theme {
    /// Background color for the editor
    pub background: Color,

    /// Foreground (text) color for the status bar
    pub status_bar_fg: Color,

    /// Background color for the status bar
    pub status_bar_bg: Color,

    /// Color for the current file name in the status bar
    pub filename_color: Color,

    /// Cursor color (used when rendering the terminal cursor)
    pub cursor_color: Color,

    /// Foreground color for active selection
    pub selection_fg: Color,

    /// Background color for active selection
    pub selection_bg: Color,

    /// Foreground color for highlighted text (InlineStyle::Highlight)
    pub highlight_fg: Color,

    /// Background color for highlighted text (InlineStyle::Highlight)
    pub highlight_bg: Color,

    /// Color for links and images
    pub link_color: Color,

    /// Color for inline code
    pub inline_code_fg: Color,

    /// Background color for the table or image the cursor is on
    pub object_bg: Color,

    /// Background color for code blocks. Not set until the background of the
    /// terminal is known, as the text on it has the default color.
    pub code_bg: Color,

    /// Foreground color for reveal tags
    pub reveal_tag_fg: Color,

    /// Background color for reveal tags
    pub reveal_tag_bg: Color,

    /// Foreground color for the scrollbar knob
    pub scrollbar_knob_fg: Color,

    /// Background color for the scrollbar knob
    pub scrollbar_knob_bg: Color,

    /// Foreground color for the scrollbar track
    pub scrollbar_track_fg: Color,

    /// Background color for the scrollbar track
    pub scrollbar_track_bg: Color,

    /// Foreground color for menu items
    pub menu_fg: Color,

    /// Background color for menu
    pub menu_bg: Color,

    /// Foreground color for disabled menu items
    pub menu_disabled_fg: Color,

    /// Foreground color for selected menu entry
    pub menu_selected_fg: Color,

    /// Background color for selected menu entry
    pub menu_selected_bg: Color,

    /// Foreground color for disabled selected menu entry
    pub menu_selected_disabled_fg: Color,

    /// Foreground color for structural/decorative characters
    /// (checklist brackets, bullets, heading underlines, code separators, quote bars)
    pub structural_fg: Color,

    /// Whether structural/decorative characters are dimmed
    pub structural_dim: bool,

    /// Foreground color for checklist checkmark glyphs ("✓")
    pub checkmark_fg: Color,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            background: Color::Reset,
            status_bar_fg: Color::White,
            status_bar_bg: Color::Blue,
            filename_color: Color::LightYellow,
            cursor_color: Color::Reset,
            selection_fg: Color::White,
            selection_bg: Color::LightBlue,
            highlight_fg: Color::Black,
            highlight_bg: Color::LightYellow,
            link_color: Color::LightBlue,
            inline_code_fg: Color::LightMagenta,
            object_bg: OBJECT_BG_DARK,
            code_bg: Color::Reset,
            reveal_tag_fg: Color::Black,
            reveal_tag_bg: Color::Gray,
            scrollbar_knob_fg: Color::Gray,
            scrollbar_knob_bg: Color::Reset,
            scrollbar_track_fg: Color::Reset,
            scrollbar_track_bg: Color::Reset,
            menu_fg: Color::White,
            menu_bg: Color::Black,
            menu_disabled_fg: Color::DarkGray,
            menu_selected_fg: Color::White,
            menu_selected_bg: Color::LightBlue,
            menu_selected_disabled_fg: Color::DarkGray,
            structural_fg: Color::Gray,
            structural_dim: true,
            checkmark_fg: Color::Green,
        }
    }
}

impl Theme {
    /// Create a new theme with default colors
    pub fn new() -> Self {
        Self::default()
    }

    /// Adapt to the background of the terminal.
    pub fn set_light_background(&mut self, is_light: bool) {
        let (object_bg, code_bg, gray) = if is_light {
            (OBJECT_BG_LIGHT, CODE_BG_LIGHT, Color::DarkGray)
        } else {
            (OBJECT_BG_DARK, CODE_BG_DARK, Color::Gray)
        };
        self.object_bg = object_bg;
        self.code_bg = code_bg;
        self.structural_fg = gray;
        (self.link_color, self.inline_code_fg) = if is_light {
            (Color::Blue, Color::Magenta)
        } else {
            (Color::LightBlue, Color::LightMagenta)
        };
        // Dimming moves a color towards the background in many terminals, which
        // leaves too little contrast on a light one.
        self.structural_dim = !is_light;
        self.scrollbar_knob_fg = gray;
    }

    /// Get the style for the status bar
    pub fn status_bar_style(&self) -> Style {
        Style::default()
            .fg(self.status_bar_fg)
            .bg(self.status_bar_bg)
    }

    /// Get the style for the filename in the status bar
    pub fn filename_style(&self) -> Style {
        Style::default().fg(self.filename_color)
    }

    /// Get the style for selected text (uses reversed colors by default)
    pub fn selection_style(&self) -> Style {
        Style::default().fg(self.selection_fg).bg(self.selection_bg)
    }

    /// Get the style for highlighted text
    pub fn highlight_style(&self) -> Style {
        Style::default().fg(self.highlight_fg).bg(self.highlight_bg)
    }

    /// Get the style for links
    pub fn link_style(&self) -> Style {
        Style::default().fg(self.link_color)
    }

    /// Get the style for reveal tags
    pub fn reveal_tag_style(&self) -> Style {
        Style::default()
            .fg(self.reveal_tag_fg)
            .bg(self.reveal_tag_bg)
    }

    /// Get the style for the scrollbar knob
    pub fn scrollbar_knob_style(&self) -> Style {
        Style::default()
            .fg(self.scrollbar_knob_fg)
            .bg(self.scrollbar_knob_bg)
    }

    /// Get the style for the scrollbar track
    pub fn scrollbar_track_style(&self) -> Style {
        Style::default()
            .fg(self.scrollbar_track_fg)
            .bg(self.scrollbar_track_bg)
    }

    /// Get the style for the menu bar row
    pub fn menu_bar_style(&self) -> Style {
        Style::default()
            .fg(self.status_bar_fg)
            .bg(self.status_bar_bg)
    }

    /// Get the style for accelerator letters in the menu bar
    pub fn menu_bar_accel_style(&self) -> Style {
        use ratatui::style::Modifier;
        Style::default()
            .fg(self.filename_color)
            .bg(self.status_bar_bg)
            .add_modifier(Modifier::BOLD)
    }

    /// Get the style for the selected menu title in the menu bar
    pub fn menu_bar_selected_style(&self) -> Style {
        Style::default()
            .fg(self.menu_selected_fg)
            .bg(self.menu_selected_bg)
    }

    /// Get the style for the accelerator letter of the selected menu title
    pub fn menu_bar_selected_accel_style(&self) -> Style {
        use ratatui::style::Modifier;
        Style::default()
            .fg(self.filename_color)
            .bg(self.menu_selected_bg)
            .add_modifier(Modifier::BOLD)
    }

    /// Get the style for the menu/popup
    pub fn menu_style(&self) -> Style {
        Style::default().fg(self.menu_fg).bg(self.menu_bg)
    }

    /// Get the style for a disabled menu item
    pub fn menu_disabled_style(&self) -> Style {
        Style::default().fg(self.menu_disabled_fg)
    }

    /// Get the style for a selected menu entry
    pub fn menu_selected_style(&self) -> Style {
        Style::default()
            .fg(self.menu_selected_fg)
            .bg(self.menu_selected_bg)
    }

    /// Get the style for a disabled selected menu entry
    pub fn menu_selected_disabled_style(&self) -> Style {
        Style::default()
            .fg(self.menu_selected_disabled_fg)
            .bg(self.menu_selected_bg)
    }

    /// Get the style for structural/decorative characters
    pub fn structural_style(&self) -> Style {
        use ratatui::style::Modifier;
        let style = Style::default().fg(self.structural_fg);
        if self.structural_dim {
            style.add_modifier(Modifier::DIM)
        } else {
            style
        }
    }

    /// Get the style for checklist checkmarks
    pub fn checkmark_style(&self) -> Style {
        use ratatui::style::Modifier;
        Style::default()
            .fg(self.checkmark_fg)
            .add_modifier(Modifier::BOLD)
    }
}
