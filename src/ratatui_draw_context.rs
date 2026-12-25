//! A terminal/cell backend for `rutle`'s [`DrawContext`] (`rutle::RenderContext`).
//!
//! The shared layout engine in `rutle` is written against a pixel-oriented
//! [`DrawContext`] (FLTK is the reference backend). A terminal works in character
//! cells, not pixels, so this adapter collapses the pixel model onto a cell grid:
//!
//! - `text_width` returns the Unicode **display width** (columns) of the text,
//!   ignoring font/size — so the engine wraps in columns.
//! - `text_height` is always `1` (one row). Pair this with a [`Theme`] whose
//!   `line_height` is `1` (see [`terminal_theme`]) so vertical advance is one row
//!   per line.
//! - `draw_text` / `draw_rect_filled` write directly into a Ratatui [`Buffer`].
//!
//! This lets Pure render and drive the *shared* editor in a real terminal buffer,
//! which is what the integration test exercises.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use ratatui::buffer::{Buffer, Cell};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use rutle::render_context::{FontStyle, FontType, RenderContext as DrawContext};
use rutle::theme::Theme;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::images;

/// A [`Theme`] with terminal-cell metrics: one row per line and no oversized
/// pixel padding. Colors are inherited from [`Theme::default`].
///
/// `font_size` is forced to `0` on every font: the engine positions text at a
/// pixel baseline `font_size` below the line top (`draw_y = line_top +
/// font_size`), which is meaningless on a cell grid. With `font_size == 0` the
/// baseline coincides with the line's row, so each line lands on exactly one row.
pub fn terminal_theme() -> Theme {
    let mut t = Theme {
        line_height: 1,
        // The cursor behind the last character of a full line is shown in the page
        // margin, which is at least one column (see `app::page_margin`), so the
        // text doesn't have to leave room for it.
        wrap_width_reduction: 0,
        // Classic Pure dropped the inter-word space at a wrap rather than letting
        // it force an early break, so a word's trailing space never costs a column.
        wrap_defer_trailing_space: true,
        // Classic Pure kept exactly one line of context between the cursor and
        // the viewport edge before scrolling (the GUI's pixel margin is far too
        // large at one-cell line heights).
        cursor_scroll_margin: 1,
        // Selected text is white on an ANSI light-blue fill, the way classic
        // Pure drew it (see `TERMINAL_SELECTION`).
        selection_color: TERMINAL_SELECTION,
        // Quote bars share the gray of the other structural marks.
        quote_bar_color: TERMINAL_QUOTE_BAR,
        alert_colors: Some(TERMINAL_ALERTS),
        footnote_color: Some(TERMINAL_GRAY),
        // No page gutter: classic Pure had none, and a heading's top margin
        // (below) supplies the gap when the document opens with one.
        // `padding_horizontal` is a baseline; the app overrides it per-frame with
        // a responsive page margin (see `app::page_margin`).
        padding_vertical: 0,
        padding_horizontal: 1,
        quote_bar_width: 1,
        // Block spacing is driven entirely by `classic_block_spacing` (the gap
        // before a block is the max of the base gap and the adjacent margins),
        // so the per-block trailing-spacing fields are all zero — otherwise the
        // additive model would stack on top of the classic one.
        heading_top_margin: 0,
        heading_bottom_margin: 0,
        paragraph_spacing: 0,
        list_item_spacing: 0,
        quote_spacing: 0,
        horizontal_rule_spacing: 0,
        definition_term_spacing: 0,
        // One row of padding above/below code hosts the fence rules.
        code_block_padding: 1,
        quote_indent: 2,
        quote_bar_offset: 0,
        // A definition is set off from its term by a two-column indent, matching
        // the quote/list steps. (The bold `definition_term` font below does the
        // rest of the work — a term carries no marker of its own.)
        definition_indent: 2,
        // Fonts report `font_size == 0` on a cell grid, so give nested list items
        // a real per-level indent (two columns) instead of collapsing them flat.
        list_indent: 2,
        table_cell_padding_h: 1,
        table_cell_padding_v: 0,
        table_spacing: 0,
        // Underline/strikethrough become cell attributes, not separate lines.
        text_decoration_lines: false,
        // Classic Pure centered the document title (level-1 heading).
        center_level1_headings: true,
        // Classic Pure put code flush with the body text and set it apart with
        // fences, not an indent.
        code_block_indent: 0,
        // Render checkboxes as `[✓] `/`[ ] ` text, the way classic Pure did,
        // with the tick in green (the brackets stay structural-gray).
        checkbox_text: true,
        checkmark_color: TERMINAL_GREEN,
        // Links are themed ANSI blue and keep their own weight (bold links stay
        // bold), matching classic Pure.
        link_color: TERMINAL_BLUE,
        // HTML tags and the like are not part of the text.
        raw_color: TERMINAL_GRAY,
        link_uses_content_style: true,
        // A terminal has no font sizes, so mark H2/H3 with `===`/`---` rules and
        // fence code blocks with `---` rules; both are drawn in gray.
        heading_underline: true,
        code_block_fence: true,
        structural_color: TERMINAL_STRUCTURAL,
        // Collapse-by-max block margins with classic heading sizes.
        classic_block_spacing: true,
        // Classic Pure's quote bar was a literal `|`, not a box-drawing rule.
        quote_bar_as_text: true,
        // A cell grid cannot draw a sub-cell line, so a rule is the centered
        // `───── • ─────` ornament `tdoc`'s terminal formatter emits, in the
        // same structural gray as the other marks.
        horizontal_rule_as_text: true,
        horizontal_rule_color: TERMINAL_GRAY,
        // Reveal-codes tags: black text on an ANSI-gray fill (classic Pure's
        // `reveal_tag_style`). Only drawn while reveal codes is on. A cell grid
        // cannot draw rutle's pointed WordPerfect-style tag boxes, so keep the
        // bracketed `[Bold>` / `<Bold]` text form.
        reveal_tag_text: true,
        reveal_tag_fg: TERMINAL_REVEAL_FG,
        reveal_tag_bg: TERMINAL_REVEAL_BG,
        // Highlighted text is black on ANSI light-yellow, like classic Pure.
        highlight_color: TERMINAL_HIGHLIGHT,
        // The same colors as in `tdoc`'s pager.
        search_highlight_color: TERMINAL_MATCH,
        search_current_highlight_color: TERMINAL_CURRENT_MATCH,
        ..Theme::default()
    };
    for fs in [
        &mut t.header_level_1,
        &mut t.header_level_2,
        &mut t.header_level_3,
        &mut t.header_level_4,
        &mut t.header_level_5,
        &mut t.header_level_6,
        &mut t.plain_text,
        &mut t.quote_text,
        &mut t.code_text,
        &mut t.definition_term,
    ] {
        fs.font_size = 0;
    }
    // A term is bold (that is what marks it, since it has no bullet or number),
    // but it takes the default body color like every other paragraph.
    t.definition_term.font_color = t.plain_text.font_color;
    // Classic Pure drew quote text in the default body color (no dim italic quotes)
    // and left the quote's emphasis to inline spans.
    t.code_text.font_color = TERMINAL_CODE;
    t.quote_text.font_color = t.plain_text.font_color;
    t.quote_text.font_style = FontStyle::Regular;
    // A solid light header fill would hide the (terminal-default) header text;
    // drop it so table headers read as bold text on the terminal background.
    t.table_header_background = t.background_color;
    // Classic Pure drew the table grid in the default text color (not a distinct
    // border gray), so it renders as the terminal's default foreground.
    t.table_border_color = t.plain_text.font_color;
    t
}

/// Sentinel `structural_color` / `quote_bar_color`: the cell backend renders it
/// in the style set with [`RatatuiDrawContext::with_structural_style`], an ANSI gray
/// that suits the background of the terminal, rather than a fixed RGB. The low
/// alpha byte keeps it from colliding with any real `0xRRGGBBFF` theme color.
pub const TERMINAL_GRAY: u32 = 0x80808001;

/// Like [`TERMINAL_GRAY`], but only for quote bars, to tell them from text.
pub const TERMINAL_QUOTE_BAR: u32 = 0x80808002;

/// Like [`TERMINAL_GRAY`], but only for the lines below headings, the fences of
/// code, and the markers of list items, to tell them from text.
pub const TERMINAL_STRUCTURAL: u32 = 0x80808003;

/// Sentinel `selection_color`: the cell backend fills selected cells with
/// ratatui's themed [`Color::LightBlue`] and forces their glyphs to
/// [`Color::White`], matching classic Pure (whose selection was white-on-light-
/// blue, `selection_fg`/`selection_bg`). The low alpha byte keeps it from
/// colliding with any real `0xRRGGBBFF` theme color.
pub const TERMINAL_SELECTION: u32 = 0xB4D5FE01;

/// Sentinel checkmark color: the cell backend renders it as ratatui's themed
/// [`Color::Green`] (an ANSI color), matching classic Pure's green check glyph.
pub const TERMINAL_GREEN: u32 = 0x00800001;

/// Sentinel link color: the cell backend renders it in the color set with
/// [`RatatuiDrawContext::with_link_color`], an ANSI blue that suits the background
/// of the terminal, rather than a fixed RGB.
pub const TERMINAL_BLUE: u32 = 0x0000FF01;

/// Sentinel color of code, both inline and in blocks: rendered in the color set with
/// [`RatatuiDrawContext::with_inline_code_color`], or the default one in blocks.
pub const TERMINAL_CODE: u32 = 0x0000FF02;

/// Sentinel reveal-tag foreground: rendered as ratatui's [`Color::Black`],
/// matching classic Pure's `reveal_tag_style` (black text). A plain black RGB
/// would otherwise collapse to the terminal default foreground, so use a
/// distinct sentinel that maps explicitly to ANSI black. The low alpha byte
/// keeps it clear of any real `0xRRGGBBFF` theme color.
pub const TERMINAL_REVEAL_FG: u32 = 0x00000001;

/// Sentinel reveal-tag background: rendered as ratatui's themed [`Color::Gray`]
/// (ANSI), matching classic Pure's `reveal_tag_style` (gray fill). Unlike
/// [`TERMINAL_GRAY`] it adds no DIM — the tag fill is solid.
pub const TERMINAL_REVEAL_BG: u32 = 0xE5E5E501;

/// Sentinel highlight background: the cell backend fills highlighted text with
/// ratatui's themed [`Color::LightYellow`] and forces its glyphs to
/// [`Color::Black`], matching classic Pure (black-on-yellow `<mark>`). The low
/// alpha byte keeps it clear of any real `0xRRGGBBFF` theme color.
pub const TERMINAL_HIGHLIGHT: u32 = 0xFFFF0001;

/// Sentinel background of the places that match the search term: rendered as
/// [`Color::LightCyan`] with [`Color::Black`] glyphs.
pub const TERMINAL_MATCH: u32 = 0x00FFFF01;

/// Sentinel background of the match that is selected while searching: rendered as
/// [`Color::LightYellow`] with bold [`Color::Black`] glyphs.
pub const TERMINAL_CURRENT_MATCH: u32 = 0xFFFF0002;

/// Sentinel colors of the kinds of alerts: rendered as [`ALERT_COLORS`].
pub const TERMINAL_ALERTS: [u32; 5] = [0x0000FF03, 0x00FF0003, 0xFF00FF03, 0xFFFF0003, 0xFF000003];

/// The same colors as in `tdoc`.
const ALERT_COLORS: [Color; 5] = [
    Color::Blue,
    Color::Green,
    Color::Magenta,
    Color::Yellow,
    Color::Red,
];

fn is_structural(color: u32) -> bool {
    matches!(
        color,
        TERMINAL_GRAY | TERMINAL_QUOTE_BAR | TERMINAL_STRUCTURAL
    )
}

/// The language in the upper fence of code, like `-- rust -----`.
fn fence_language(fence: &str) -> Option<&str> {
    let language = fence.strip_prefix("-- ")?.trim_end_matches('-').trim_end();
    (!language.is_empty()).then_some(language)
}

fn to_color(rgba: u32) -> Color {
    let r = ((rgba >> 24) & 0xFF) as u8;
    let g = ((rgba >> 16) & 0xFF) as u8;
    let b = ((rgba >> 8) & 0xFF) as u8;
    Color::Rgb(r, g, b)
}

/// Renders the shared layout engine into a Ratatui [`Buffer`].
///
/// Coordinates coming from the engine are treated as cell coordinates relative to
/// the display origin; `area` places that origin inside the buffer.
pub struct RatatuiDrawContext<'a> {
    buf: &'a mut Buffer,
    area: Rect,
    /// Active draw color (set via `set_color`, consumed by the next draw call).
    color: u32,
    /// Active text modifier derived from `set_font` (bold/italic).
    modifier: Modifier,
    /// Active decoration modifier from `set_underline`/`set_strikethrough`.
    deco: Modifier,
    /// The theme's "page" background — rendered as the terminal's default
    /// background (i.e. not painted) rather than a solid color, so the editor
    /// blends into the user's terminal instead of drawing a bright page.
    page_bg: u32,
    /// The theme's default text color — rendered as the terminal's default
    /// foreground ([`Color::Reset`]); accent colors (links, headings, …) are
    /// still drawn explicitly.
    default_fg: u32,
    /// Clip regions (engine coordinates); effective clip is their intersection.
    clip: Vec<(i32, i32, i32, i32)>,
    focus: bool,
    /// Whether to draw the background of selected text.
    selection_shown: bool,
    /// Set as soon as a part of the current match is drawn.
    pub current_match_drawn: bool,
    /// A row whose content is shifted to the left, and by how many cells.
    row_scroll: Option<(i32, i32)>,
    /// The rows with text beyond the right edge.
    overflowing_rows: Vec<i32>,
    /// The tables that were drawn: their left, top, right, and bottom borders.
    tables: Vec<[i32; 4]>,
    /// Whether to report caret-affinity support to the engine (see
    /// [`DrawContext::supports_caret_affinity`]). Driven by the user's config;
    /// defaults to on.
    caret_affinity: bool,
    images: ImagesInView,
    /// Whether an image is being drawn, and how many have been so far.
    in_image: bool,
    image_count: usize,
    /// The background of the current image.
    image_bg: Color,
    /// The style of everything drawn in [`TERMINAL_GRAY`].
    structural_style: Style,
    /// Whether to show images with tags instead of an icon.
    reveal_codes: bool,
    /// Whether to use line characters instead of `-`, `=`, and `|`.
    line_drawing: bool,
    /// Whether the active font is the one for code.
    code_font: bool,
    /// The color of links and images.
    link_fg: Color,
    /// The color of inline code.
    inline_code_fg: Color,
    /// The cells with text in [`TERMINAL_CODE`].
    code_cells: Vec<Position>,
    /// Where text in the font for code starts, by row.
    code_rows: BTreeMap<i32, i32>,
    /// The fences of code that are still to be drawn as lines, by row.
    fences: BTreeMap<i32, (i32, String)>,
}

/// A code block to draw lines above and below, in engine coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CodeFrame {
    /// The rows of the first and last line of code.
    pub first: i32,
    pub last: i32,
    /// The last column.
    pub right: i32,
}

/// What to know about the images that are drawn. Text is drawn in order, and
/// invisible characters tell where images start and end.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ImagesInView {
    /// Whether the first line is in the middle of an image.
    pub starts_inside: bool,
    /// The image the cursor is in: 0 for the one the first line is in, 1 for the
    /// first one that starts in view, and so on.
    pub current: Option<usize>,
}

impl<'a> RatatuiDrawContext<'a> {
    pub fn new(buf: &'a mut Buffer, area: Rect) -> Self {
        let theme = Theme::default();
        Self {
            buf,
            area,
            color: 0x000000FF,
            modifier: Modifier::empty(),
            deco: Modifier::empty(),
            page_bg: theme.background_color,
            default_fg: theme.plain_text.font_color,
            clip: Vec::new(),
            focus: true,
            selection_shown: true,
            current_match_drawn: false,
            row_scroll: None,
            overflowing_rows: Vec::new(),
            tables: Vec::new(),
            caret_affinity: true,
            images: ImagesInView::default(),
            in_image: false,
            image_count: 0,
            image_bg: Color::Reset,
            structural_style: crate::theme::Theme::default().structural_style(),
            reveal_codes: false,
            line_drawing: false,
            code_font: false,
            link_fg: crate::theme::Theme::default().link_color,
            inline_code_fg: Color::Reset,
            code_cells: Vec::new(),
            code_rows: BTreeMap::new(),
            fences: BTreeMap::new(),
        }
    }

    /// Set whether to use line characters instead of `-`, `=`, and `|`. The frames
    /// of code have to be drawn with [`Self::draw_code_frames`] then.
    pub fn with_line_drawing(mut self, enabled: bool) -> Self {
        self.line_drawing = enabled;
        self
    }

    /// Set the color of links and images.
    pub fn with_link_color(mut self, color: Color) -> Self {
        self.link_fg = color;
        self
    }

    /// Set the color of inline code. Code blocks get it, too, until
    /// [`Self::draw_code_frames`] is called.
    pub fn with_inline_code_color(mut self, color: Color) -> Self {
        self.inline_code_fg = color;
        self
    }

    /// The rows that may contain a line of a code block.
    pub fn possible_code_rows(&self) -> Vec<i32> {
        let next_to_fences = self.fences.keys().flat_map(|y| [y - 1, y + 1]);
        let mut rows: Vec<i32> = self.code_rows.keys().copied().collect();
        rows.extend(next_to_fences);
        rows.sort_unstable();
        rows.dedup();
        rows
    }

    /// Draw lines above and below code blocks, and fill them. Call after drawing the document.
    pub fn draw_code_frames(&mut self, frames: &[CodeFrame], area: Rect, background: Color) {
        let mut fences = std::mem::take(&mut self.fences);
        for &CodeFrame { first, last, right } in frames {
            let (top, bottom) = (first - 1, last + 1);
            let upper = fences.remove(&top);
            let lower = fences.remove(&bottom);
            let text_start = self.code_rows.range(first..=last).next();
            let left = match (text_start, &upper, &lower) {
                (Some((_, &x)), _, _) => x,
                (None, Some((x, _)), _) | (None, None, Some((x, _))) => *x,
                (None, None, None) => continue,
            };
            self.reset_code_color(first, last);
            // The bars of quotes only reach from the first to the last line of code.
            for (from, to) in [(first, top), (last, bottom)] {
                for x in 0..left {
                    if let Some(bar) = self.cell_in(area, x, from).cloned()
                        && bar.symbol() == "▌"
                        && let Some(cell) = self.cell_in(area, x, to)
                        && cell.symbol() == " "
                    {
                        *cell = bar;
                    }
                }
            }
            let inner_width = (right - left - 1).max(0) as usize;
            let language = upper.as_ref().and_then(|(_, fence)| fence_language(fence));
            let title = language.map_or(String::new(), |name| format!("─ {name} "));

            for x in left..=right {
                self.put_frame(area, x, top, "─");
                self.put_frame(area, x, bottom, "─");
            }
            for y in top.max(area.top() as i32)..=bottom.min(area.bottom() as i32 - 1) {
                for x in left..=right {
                    if let Some(cell) = self.cell_in(area, x, y)
                        && cell.bg == Color::Reset
                    {
                        cell.set_bg(background);
                    }
                }
            }
            let mut x = left + 1;
            for grapheme in title.graphemes(true) {
                let width = grapheme.width() as i32;
                if x + width > left + 1 + inner_width as i32 {
                    break;
                }
                if width > 0 {
                    self.put_frame(area, x, top, grapheme);
                    x += width;
                }
            }
        }
        // Code in footnotes is not part of the document that is laid out.
        for (y, (x, fence)) in fences {
            let is_code = |y: &i32| self.code_rows.contains_key(y);
            let above = (1..).map(|n| y - n).take_while(is_code).count() as i32;
            let below = (1..).map(|n| y + n).take_while(is_code).count() as i32;
            self.reset_code_color(y - above, y + below);
            let line = fence.replace('-', "─");
            for (x, grapheme) in (x..).zip(line.graphemes(true)) {
                self.put_frame(area, x, y, grapheme);
            }
        }
    }

    /// Give the text of a code block the default color. Only inline code has its own.
    fn reset_code_color(&mut self, first: i32, last: i32) {
        let origin = self.area.y as i32;
        for position in &self.code_cells {
            if (first..=last).contains(&(position.y as i32 - origin))
                && let Some(cell) = self.buf.cell_mut(*position)
                && cell.fg == self.inline_code_fg
            {
                cell.set_fg(Color::Reset);
            }
        }
    }

    fn cell_in(&mut self, area: Rect, x: i32, y: i32) -> Option<&mut Cell> {
        let x = u16::try_from(self.area.x as i32 + x).ok()?;
        let y = u16::try_from(self.area.y as i32 + y).ok()?;
        let position = Position::new(x, y);
        area.contains(position)
            .then(|| self.buf.cell_mut(position))
            .flatten()
    }

    fn put_frame(&mut self, area: Rect, x: i32, y: i32, symbol: &str) {
        let style = self.structural_style;
        if let Some(cell) = self.cell_in(area, x, y) {
            cell.set_symbol(symbol).set_style(style);
        }
    }

    /// Set whether reveal codes are shown. Text has to be measured again if this
    /// changes.
    pub fn with_reveal_codes(mut self, enabled: bool) -> Self {
        self.reveal_codes = enabled;
        self
    }

    /// The tag to show instead of a part of an image.
    fn image_tag(&self, text: &str) -> Option<&'static str> {
        images::reveal_tag(text).filter(|_| self.reveal_codes)
    }

    /// Set the background of the image the cursor is in.
    pub fn with_image_background(mut self, color: Color) -> Self {
        self.image_bg = color;
        self
    }

    /// Set the style of structural marks, like the lines below headings.
    pub fn with_structural_style(mut self, style: Style) -> Self {
        self.structural_style = style;
        self
    }

    /// Call before drawing the document.
    pub fn set_images(&mut self, images: ImagesInView) {
        self.images = images;
        self.in_image = images.starts_inside;
        self.image_count = 0;
    }

    pub fn with_focus(mut self, focus: bool) -> Self {
        self.focus = focus;
        self
    }

    /// While searching, the selection is the current match, which has a color of
    /// its own that the selection would cover.
    pub fn with_selection_shown(mut self, shown: bool) -> Self {
        self.selection_shown = shown;
        self
    }

    /// Enable or disable reporting caret-affinity support to the engine (from
    /// the user's [`crate::config::Config::caret_affinity`]).
    pub fn with_caret_affinity(mut self, enabled: bool) -> Self {
        self.caret_affinity = enabled;
        self
    }

    /// Shift the content of a single row to the left, to show the end of a line
    /// that is too long.
    pub fn set_row_scroll(&mut self, row_scroll: Option<(i32, i32)>) {
        self.row_scroll = row_scroll;
    }

    /// Reset what has been drawn to `area`.
    pub fn clear(&mut self, area: Rect) {
        self.overflowing_rows.clear();
        self.tables.clear();
        self.code_rows.clear();
        self.code_cells.clear();
        self.fences.clear();
        for position in area.positions() {
            if let Some(cell) = self.buf.cell_mut(position) {
                cell.reset();
            }
        }
    }

    /// Give the table with its top border in the row `top` a background, except where
    /// it has one already.
    pub fn highlight_table(&mut self, top: i32, area: Rect, color: Color) {
        let Some(&[left, _, right, bottom]) = self.tables.iter().find(|table| table[1] == top)
        else {
            return;
        };
        for position in area.positions() {
            let x = position.x as i32 - self.area.x as i32;
            let y = position.y as i32 - self.area.y as i32;
            if (left..=right).contains(&x)
                && (top..=bottom).contains(&y)
                && let Some(cell) = self.buf.cell_mut(position)
                && cell.bg == Color::Reset
            {
                cell.set_bg(color);
            }
        }
    }

    /// Give `rows` a background from the column `left` to the end of the longest one,
    /// except where there is one already.
    pub fn highlight_rows(
        &mut self,
        rows: RangeInclusive<i32>,
        left: i32,
        area: Rect,
        color: Color,
    ) {
        let first = (*rows.start()).max(0);
        let last = (*rows.end()).min(self.area.height as i32 - 1);
        let width = self.area.width as i32;
        let mut has_text = |x: i32| {
            (first..=last).any(|y| {
                self.cell_in(area, x, y)
                    .is_some_and(|cell| !cell.symbol().trim().is_empty())
            })
        };
        let Some(right) = (left..width).rev().find(|&x| has_text(x)) else {
            return;
        };
        for y in first..=last {
            for x in left..=right {
                if let Some(cell) = self.cell_in(area, x, y)
                    && cell.bg == Color::Reset
                {
                    cell.set_bg(color);
                }
            }
        }
    }

    /// Mark the rows with text beyond the left or right edge of `area`.
    pub fn draw_overflow_markers(&mut self, area: Rect) {
        let left = self
            .row_scroll
            .take()
            .map(|(row, _)| (area.left(), row, "‹"));
        let right = std::mem::take(&mut self.overflowing_rows)
            .into_iter()
            .map(|row| (area.right().saturating_sub(1), row, "›"));
        self.modifier = Modifier::empty();
        self.deco = Modifier::empty();
        self.color = TERMINAL_GRAY;
        for (x, row, marker) in left.into_iter().chain(right) {
            self.put(x as i32, row, Some(marker), false);
        }
    }

    /// Set which colors map to the terminal's defaults — the page background
    /// (left unpainted) and the body-text foreground (drawn as `Color::Reset`).
    /// Pass the active theme's `background_color` and `plain_text.font_color`.
    pub fn with_palette(mut self, page_bg: u32, default_fg: u32) -> Self {
        self.page_bg = page_bg;
        self.default_fg = default_fg;
        self
    }

    /// Foreground color for the active draw color, mapping the theme default to
    /// the terminal's default foreground.
    fn fg(&self) -> Color {
        if is_structural(self.color) {
            self.structural_style.fg.unwrap_or(Color::Reset)
        } else if self.color == TERMINAL_GREEN {
            Color::Green
        } else if self.color == TERMINAL_CODE {
            self.inline_code_fg
        } else if self.color == TERMINAL_BLUE {
            self.link_fg
        } else if self.color == TERMINAL_REVEAL_FG {
            Color::Black
        } else if self.color == TERMINAL_REVEAL_BG {
            Color::Gray
        } else if self.color == self.default_fg {
            Color::Reset
        } else if let Some(kind) = TERMINAL_ALERTS.iter().position(|&c| c == self.color) {
            ALERT_COLORS[kind]
        } else {
            to_color(self.color)
        }
    }

    fn scroll_of_row(&self, y: i32) -> i32 {
        match self.row_scroll {
            Some((row, offset)) if row == y => offset,
            _ => 0,
        }
    }

    /// True if (x, y) in engine coordinates passes every active clip rect.
    fn in_clip(&self, x: i32, y: i32) -> bool {
        self.clip
            .iter()
            .all(|&(cx, cy, cw, ch)| x >= cx && x < cx + cw && y >= cy && y < cy + ch)
    }

    /// Write a single cell at engine coordinates (x, y), honoring clip + buffer
    /// bounds. `bg_only` leaves the existing glyph intact (for rectangle fills).
    fn put(&mut self, x: i32, y: i32, symbol: Option<&str>, bg_only: bool) {
        let x = x - self.scroll_of_row(y);
        if !self.in_clip(x, y) {
            return;
        }
        let col = self.area.x as i32 + x;
        let row = self.area.y as i32 + y;
        if col < self.area.x as i32
            || col >= (self.area.x + self.area.width) as i32
            || row < self.area.y as i32
            || row >= (self.area.y + self.area.height) as i32
        {
            return;
        }
        let mut modifier = self.modifier | self.deco;
        if is_structural(self.color) {
            modifier |= self.structural_style.add_modifier;
        }
        let is_page_bg = self.color == self.page_bg;
        let is_tag = matches!(self.color, TERMINAL_REVEAL_FG | TERMINAL_REVEAL_BG);
        let fg = if self.in_image && !is_tag {
            self.link_fg
        } else {
            self.fg()
        };
        let image_bg = (self.in_image && self.images.current == Some(self.image_count))
            .then_some(self.image_bg);
        if let Some(cell) = self.buf.cell_mut((col as u16, row as u16)) {
            if bg_only && self.color == TERMINAL_REVEAL_BG && cell.bg == Color::LightBlue {
                // Tags of images can be selected, unlike those of styles.
            } else if bg_only {
                // The page background is the terminal default — leave it unpainted
                // so the editor adopts the user's terminal colors. Other fills
                // (selection, highlight, table header) are drawn explicitly. The
                // selection fill uses the themed ANSI light blue, not a fixed RGB.
                cell.set_bg(if is_page_bg {
                    Color::Reset
                } else if self.color == TERMINAL_SELECTION {
                    Color::LightBlue
                } else if self.color == TERMINAL_REVEAL_BG {
                    Color::Gray
                } else if self.color == TERMINAL_HIGHLIGHT || self.color == TERMINAL_CURRENT_MATCH {
                    Color::LightYellow
                } else if self.color == TERMINAL_MATCH {
                    Color::LightCyan
                } else {
                    to_color(self.color)
                });
                // The glyph drawn over it keeps this.
                if self.color == TERMINAL_CURRENT_MATCH {
                    cell.modifier.insert(Modifier::BOLD);
                    self.current_match_drawn = true;
                }
            } else if let Some(sym) = symbol {
                if self.color == TERMINAL_CODE {
                    self.code_cells.push(Position::new(col as u16, row as u16));
                }
                if let Some(color) = image_bg.filter(|_| cell.bg == Color::Reset) {
                    cell.set_bg(color);
                }
                // Glyphs drawn over the selection fill (painted just before, in
                // the same run) are forced white, matching classic Pure's
                // white-on-light-blue selection; over a highlight or match
                // fill they're forced black (black-on-yellow `<mark>`).
                let fg = if cell.bg == Color::LightBlue {
                    Color::White
                } else if matches!(cell.bg, Color::LightYellow | Color::LightCyan) {
                    Color::Black
                } else {
                    fg
                };
                cell.set_symbol(sym);
                cell.set_style(Style::default().fg(fg).add_modifier(modifier));
            }
        }
    }

    /// The bars of quotes only reach from the first to the last line of text in a table,
    /// which is already drawn. Add the ones next to its top and bottom borders.
    fn extend_bar_to_table_borders(&mut self, bar: &str, x: i32, y: i32) {
        let borders: Vec<i32> = self
            .tables
            .iter()
            .filter(|&&[left, ..]| x < left)
            .flat_map(|&[_, top, _, bottom]| [(top + 1, top), (bottom - 1, bottom)])
            .filter_map(|(line, border)| (line == y).then_some(border))
            .collect();
        for border in borders {
            self.put(x, border, Some(bar), false);
        }
    }

    /// Draw a box-drawing segment at (x, y), merging with any box glyph already
    /// in the cell so perpendicular grid lines join into ┼/├/┬/corner glyphs.
    fn put_line(&mut self, x: i32, y: i32, add: u8) {
        if !self.in_clip(x, y) {
            return;
        }
        let col = self.area.x as i32 + x;
        let row = self.area.y as i32 + y;
        if col < self.area.x as i32
            || col >= (self.area.x + self.area.width) as i32
            || row < self.area.y as i32
            || row >= (self.area.y + self.area.height) as i32
        {
            return;
        }
        let fg = self.fg();
        let modifier = self.modifier;
        if let Some(cell) = self.buf.cell_mut((col as u16, row as u16)) {
            let combined = add | box_mask(cell.symbol());
            cell.set_symbol(box_glyph(combined));
            cell.set_style(Style::default().fg(fg).add_modifier(modifier));
        }
    }
}

const BOX_UP: u8 = 1;
const BOX_DOWN: u8 = 2;
const BOX_LEFT: u8 = 4;
const BOX_RIGHT: u8 = 8;

/// Direction bitmask (up/down/left/right) for an existing box-drawing glyph.
///
/// The lone-direction stubs (`╵╷╴╶`) matter: a grid line's endpoint is painted
/// as a single inward direction so that, when the perpendicular line is drawn
/// over it, the two merge into the correct corner/junction. Reading the stub
/// back as its true single direction (rather than a full `│`/`─`) is what keeps
/// corners from collapsing into `┼`/`├`.
fn box_mask(sym: &str) -> u8 {
    match sym {
        "─" => BOX_LEFT | BOX_RIGHT,
        "│" => BOX_UP | BOX_DOWN,
        "╵" => BOX_UP,
        "╷" => BOX_DOWN,
        "╴" => BOX_LEFT,
        "╶" => BOX_RIGHT,
        "┌" => BOX_DOWN | BOX_RIGHT,
        "┐" => BOX_DOWN | BOX_LEFT,
        "└" => BOX_UP | BOX_RIGHT,
        "┘" => BOX_UP | BOX_LEFT,
        "├" => BOX_UP | BOX_DOWN | BOX_RIGHT,
        "┤" => BOX_UP | BOX_DOWN | BOX_LEFT,
        "┬" => BOX_DOWN | BOX_LEFT | BOX_RIGHT,
        "┴" => BOX_UP | BOX_LEFT | BOX_RIGHT,
        "┼" => BOX_UP | BOX_DOWN | BOX_LEFT | BOX_RIGHT,
        _ => 0,
    }
}

/// The box-drawing glyph for a direction bitmask.
fn box_glyph(mask: u8) -> &'static str {
    match mask {
        m if m == BOX_LEFT | BOX_RIGHT => "─",
        m if m == BOX_UP | BOX_DOWN => "│",
        m if m == BOX_DOWN | BOX_RIGHT => "┌",
        m if m == BOX_DOWN | BOX_LEFT => "┐",
        m if m == BOX_UP | BOX_RIGHT => "└",
        m if m == BOX_UP | BOX_LEFT => "┘",
        m if m == BOX_UP | BOX_DOWN | BOX_RIGHT => "├",
        m if m == BOX_UP | BOX_DOWN | BOX_LEFT => "┤",
        m if m == BOX_DOWN | BOX_LEFT | BOX_RIGHT => "┬",
        m if m == BOX_UP | BOX_LEFT | BOX_RIGHT => "┴",
        m if m == BOX_UP | BOX_DOWN | BOX_LEFT | BOX_RIGHT => "┼",
        // Lone-direction stubs: an endpoint that hasn't met its perpendicular
        // line yet (in a finished table grid these are always merged away).
        m if m == BOX_UP => "╵",
        m if m == BOX_DOWN => "╷",
        m if m == BOX_LEFT => "╴",
        m if m == BOX_RIGHT => "╶",
        _ => "│",
    }
}

impl DrawContext for RatatuiDrawContext<'_> {
    fn set_color(&mut self, color: u32) {
        self.color = color;
    }

    fn set_font(&mut self, font: FontType, style: FontStyle, _size: u8) {
        self.code_font = font == FontType::Code;
        // A terminal cell has one font, but bold/italic map to cell modifiers.
        self.modifier = match style {
            FontStyle::Regular => Modifier::empty(),
            FontStyle::Bold => Modifier::BOLD,
            FontStyle::Italic => Modifier::ITALIC,
            FontStyle::BoldItalic => Modifier::BOLD | Modifier::ITALIC,
        };
    }

    fn draw_text(&mut self, text: &str, x: i32, y: i32) {
        let mut line = String::new();
        let text = match self.color {
            _ if !self.line_drawing => text,
            TERMINAL_STRUCTURAL if self.code_font => {
                self.fences.insert(y, (x, text.to_string()));
                return;
            }
            TERMINAL_STRUCTURAL if text.chars().all(|c| c == '=' || c == '-') => {
                line.extend(text.chars().map(|c| if c == '=' { '═' } else { '─' }));
                &line
            }
            TERMINAL_QUOTE_BAR if text == "|" => "▌",
            _ => text,
        };
        if self.color == TERMINAL_QUOTE_BAR {
            self.extend_bar_to_table_borders(text, x, y);
        }
        // The font doesn't change for the bars of quotes and alerts.
        let is_bar = is_structural(self.color) || TERMINAL_ALERTS.contains(&self.color);
        if self.line_drawing && self.code_font && !is_bar {
            let start = self.code_rows.entry(y).or_insert(x);
            *start = x.min(*start);
        }
        if let Some(tag) = self.image_tag(text) {
            let (color, modifier, deco) = (self.color, self.modifier, self.deco);
            self.modifier = Modifier::empty();
            self.deco = Modifier::empty();
            self.color = TERMINAL_REVEAL_BG;
            self.draw_rect_filled(x, y, tag.width() as i32, 1);
            self.color = TERMINAL_REVEAL_FG;
            self.draw_text(tag, x, y);
            (self.color, self.modifier, self.deco) = (color, modifier, deco);
            // Keep track of where images start and end.
            if text.starts_with(images::START) {
                self.in_image = true;
                self.image_count += 1;
            } else if text.starts_with(images::END) {
                self.in_image = false;
            }
            return;
        }
        let mut col = x;
        // A cell holds everything that is shown as one character: letters with
        // combining accents, joined emoji, …
        for grapheme in text.graphemes(true) {
            if grapheme.starts_with(images::START) {
                self.in_image = true;
                self.image_count += 1;
            } else if grapheme.starts_with(images::END) {
                self.in_image = false;
            }
            let width = grapheme.width();
            if width == 0 {
                continue;
            }
            // Never send control characters to the terminal.
            let symbol = if grapheme.contains(char::is_control) {
                " "
            } else {
                grapheme
            };
            self.put(col, y, Some(symbol), false);
            col += width as i32;
        }

        let end = x + UnicodeWidthStr::width(text.trim_end()) as i32 - self.scroll_of_row(y);
        let edge = self.clip.iter().map(|&(cx, _, cw, _)| cx + cw).min();
        if let Some(edge) = edge
            && end > edge
            && self.in_clip(edge - 1, y)
            && !self.overflowing_rows.contains(&y)
        {
            self.overflowing_rows.push(y);
        }
    }

    fn draw_rect_filled(&mut self, x: i32, y: i32, w: i32, h: i32) {
        if self.color == TERMINAL_SELECTION && !self.selection_shown {
            return;
        }
        for dy in 0..h {
            for dx in 0..w {
                self.put(x + dx, y + dy, None, true);
            }
        }
    }

    fn draw_line(&mut self, x1: i32, y1: i32, x2: i32, y2: i32) {
        // Horizontal/vertical runs draw box-drawing glyphs, merging at crossings
        // into the right junction (┼ ├ ┬ ┌ …) so table grids look connected.
        //
        // The engine speaks in pixels, where a stroke's two endpoints are real
        // corners — table grids are drawn corner-to-corner and must paint *both*
        // endpoints (inclusive) so the junctions join. A quote bar, however, is a
        // *span*: the engine draws it from a line's top to its bottom edge
        // (`y..y + line.height`), where the bottom edge is the next row's top, not
        // a cell to paint. On the coarse cell grid a one-row-tall span (height 1)
        // would otherwise bleed into the row below, so treat a unit span as the
        // single cell it covers.
        if y1 == y2 {
            // Horizontal stroke. Each endpoint carries only its inward direction
            // so that, when merged with the verticals drawn first, grid corners
            // become ┌┐└┘ and edge crossings become ┬┴├┤ instead of all ┼.
            let (a, b) = (x1.min(x2), x1.max(x2));
            for x in a..=b {
                let mut mask = BOX_LEFT | BOX_RIGHT;
                if x == a {
                    mask &= !BOX_LEFT;
                }
                if x == b {
                    mask &= !BOX_RIGHT;
                }
                self.put_line(x, y1, mask);
            }
        } else if x1 == x2 {
            let (a, b) = (y1.min(y2), y1.max(y2));
            if b - a == 1 {
                // Unit-height span (quote bar): paint only the row it occupies.
                self.put_line(x1, a, BOX_UP | BOX_DOWN);
            } else {
                // Only tables have longer vertical lines, one for each column edge.
                match self.tables.last_mut() {
                    Some([left, top, right, _]) if *top == a => {
                        *left = x1.min(*left);
                        *right = x1.max(*right);
                    }
                    _ => self.tables.push([x1, a, x1, b]),
                }
                for y in a..=b {
                    let mut mask = BOX_UP | BOX_DOWN;
                    if y == a {
                        mask &= !BOX_UP;
                    }
                    if y == b {
                        mask &= !BOX_DOWN;
                    }
                    self.put_line(x1, y, mask);
                }
            }
        }
    }

    fn set_underline(&mut self, on: bool) {
        self.deco.set(Modifier::UNDERLINED, on);
    }

    fn set_strikethrough(&mut self, on: bool) {
        self.deco.set(Modifier::CROSSED_OUT, on);
    }

    fn supports_caret_affinity(&self) -> bool {
        // A terminal cell is indivisible and we drive the hardware caret via
        // `set_cursor_position`, so we can't render an affinity *lean*. But the
        // affinity *stop* still controls insertion at inline boundaries, which
        // is useful, so we expose it as a user setting (`caret_affinity`)
        // rather than force it off. When the config disables it, returning
        // `false` makes the engine collapse the two stops into one, keeping
        // Left/Right a plain grapheme step.
        self.caret_affinity
    }

    fn draw_checkbox(&mut self, x: i32, y: i32, _size: i32, checked: bool) {
        // A drawn square collapses to garbage in one cell; stamp a glyph instead.
        self.put(x, y, Some(if checked { "☑" } else { "☐" }), false);
    }

    fn text_width(&mut self, text: &str, _f: FontType, _s: FontStyle, _sz: u8) -> f64 {
        UnicodeWidthStr::width(self.image_tag(text).unwrap_or(text)) as f64
    }

    fn text_height(&self, _f: FontType, _s: FontStyle, _sz: u8) -> i32 {
        1
    }

    fn text_descent(&self, _f: FontType, _s: FontStyle, _sz: u8) -> i32 {
        0
    }

    fn push_clip(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.clip.push((x, y, w, h));
    }

    fn pop_clip(&mut self) {
        self.clip.pop();
    }

    fn color_average(&self, c1: u32, c2: u32, weight: f32) -> u32 {
        let w = weight.clamp(0.0, 1.0);
        let mix = |s1: u32, s2: u32| -> u32 {
            (s1 as f32 * w + s2 as f32 * (1.0 - w)).round() as u32 & 0xFF
        };
        let r = mix((c1 >> 24) & 0xFF, (c2 >> 24) & 0xFF);
        let g = mix((c1 >> 16) & 0xFF, (c2 >> 16) & 0xFF);
        let b = mix((c1 >> 8) & 0xFF, (c2 >> 8) & 0xFF);
        let a = mix(c1 & 0xFF, c2 & 0xFF);
        (r << 24) | (g << 16) | (b << 8) | a
    }

    fn color_contrast(&self, fg: u32, bg: u32) -> u32 {
        // Pick black or white text depending on background luminance.
        let r = ((bg >> 24) & 0xFF) as f32;
        let g = ((bg >> 16) & 0xFF) as f32;
        let b = ((bg >> 8) & 0xFF) as f32;
        let luma = 0.299 * r + 0.587 * g + 0.114 * b;
        if luma > 140.0 {
            0x000000FF
        } else if luma > 0.0 {
            0xFFFFFFFF
        } else {
            fg
        }
    }

    fn color_inactive(&self, c: u32) -> u32 {
        // Blend halfway toward mid-gray.
        self.color_average(c, 0x808080FF, 0.5)
    }

    fn has_focus(&self) -> bool {
        self.focus
    }

    fn is_active(&self) -> bool {
        true
    }
}
