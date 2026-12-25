//! The interactive editor application: state, drawing, and event handling.
//!
//! This lives in the library (rather than the `pure` binary) so that tests can
//! drive the full application — key and mouse events through real event
//! handling, rendered via `ratatui`'s `TestBackend` — without a terminal.
//!
//! Rendering and editing are delegated to the shared `rutle` crate
//! ([`rutle::Renderer`] + [`rutle::Editor`]); this module is the
//! terminal frontend: a [`RatatuiDrawContext`] backend, key/mouse mapping,
//! window chrome (status bar, scrollbar, menus, dialogs), and file I/O.

use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use crossterm::{
    clipboard::CopyToClipboard,
    cursor::SetCursorStyle,
    event::{
        Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
        MouseEventKind,
    },
    execute,
};
use ratatui::{
    Frame,
    buffer::Buffer,
    layout::{Constraint, Direction, Layout, Position, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap},
};
use rutle::editor::EditResult;
use rutle::render_context::RenderContext as DrawContext;
use rutle::renderer::SearchMatch;
use rutle::tree_edit::{self, ContainerKind};
use rutle::tree_path::{PathSegment, TreePath};
use rutle::tree_walk::ParaKind;
use rutle::{
    Affinity, BlockRange, BlockType, DocumentPosition, Editor, InlineContent,
    Renderer as StructuredRichDisplay, TextStyle, UndoKind, tree_walk,
};
use tdoc::ftml::{Writer, parse};

use tdoc::metadata::Metadata;
use tdoc::{
    AlertKind, Alignment, Document, InlineStyle, ParagraphType, SourceDocument, asciidoc, gemini,
    html, markdown,
};
use unicode_width::UnicodeWidthStr;

use crate::config::Config;
use crate::downloads::{self, Download, RemoteDictionary};
use crate::dropped_files;
use crate::file_dialog::{FileDialogKind, FileDialogResult, FileDialogState};
use crate::find::{self, FindBar, TextField};
use crate::footnotes::{self, Footnote, Labels};
use crate::images::{self, Image, Place, replace_image};
use crate::link_dialog::{LinkDialogState, LinkField};
use crate::links::{Anchors, LinkResolver, find_links};
use crate::markup::{self, Unit};
use crate::markup_dialog::MarkupDialog;
use crate::menu_bar::{
    AppAction, MENU_BAR, MenuBarEntry, MenuBarState, menu_at_column, menu_title_offset,
    menu_with_accel,
};
use crate::picker::{PickerItem, PickerState, PickerTarget};
use crate::prompt::{PromptAction, PromptState};
use crate::properties::{self, PropertiesDialog};
use crate::ratatui_draw_context::{CodeFrame, ImagesInView, RatatuiDrawContext, terminal_theme};
use crate::recovery::{self, Changes, Leftover, Recovery};
use crate::spell::{self, LanguageMemory, Misspelling, SpellChecker, SpellError};
use crate::spell_dialog::{SpellControl, SpellDialogState, SpellPass, SpellUndo};
use crate::table_dialog::{TableDialog, table_rows};
use crate::theme::Theme;

const STATUS_TIMEOUT: Duration = Duration::from_secs(4);
const TICK_RATE: Duration = Duration::from_millis(250);
const DRAG_SCROLL_RATE: Duration = Duration::from_millis(50);
const DOUBLE_CLICK_TIMEOUT: Duration = Duration::from_millis(400);
const MOUSE_SCROLL_LINES: i32 = 3;

/// Outer width of the spell-check dialog, in cells.
const SPELL_DIALOG_WIDTH: u16 = 60;
/// How many suggestions the spell-check dialog lists at most.
const SPELL_SUGGESTION_ROWS: u16 = 4;
/// Columns available to the dialog's context excerpt (the dialog's inner width
/// minus the two-column indent).
const SPELL_CONTEXT_WIDTH: usize = SPELL_DIALOG_WIDTH as usize - 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentFormat {
    Ftml,
    Markdown,
    Html,
    Gemini,
    AsciiDoc,
}

impl DocumentFormat {
    /// Picks the document format from a file's extension. Unknown or missing
    /// extensions are an error: there is no format to fall back to that would
    /// read and write an arbitrary file faithfully.
    pub(crate) fn from_path(path: &Path) -> Result<Self> {
        let ext = path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.to_ascii_lowercase());
        match ext.as_deref() {
            Some("md") | Some("markdown") | Some("mkd") | Some("mdown") | Some("mdtxt") => {
                Ok(DocumentFormat::Markdown)
            }
            Some("html") | Some("htm") | Some("xhtml") => Ok(DocumentFormat::Html),
            Some("gmi") | Some("gemini") => Ok(DocumentFormat::Gemini),
            Some("adoc") | Some("asciidoc") | Some("asc") => Ok(DocumentFormat::AsciiDoc),
            Some("ftml") => Ok(DocumentFormat::Ftml),
            Some(ext) => {
                anyhow::bail!(
                    "unsupported file extension .{ext} (use .ftml, .md, .adoc, .html, or .gmi)"
                )
            }
            None => anyhow::bail!(
                "{} has no file extension (use .ftml, .md, .adoc, .html, or .gmi)",
                path.display()
            ),
        }
    }
}

/// A document as [`load_document`] found it on disk.
#[derive(Debug)]
pub struct LoadedDocument {
    pub document: Document,
    pub format: DocumentFormat,
    /// The text of the file, for formats that can be saved without reformatting
    /// what wasn't edited. Pass it on to [`App::set_source`].
    pub source: Option<SourceDocument>,
    /// What is in the file, `None` if it does not exist yet. Pass it on to
    /// [`App::set_file_content`].
    pub content: Option<String>,
    /// Something to tell the user, if there is anything unusual.
    pub message: Option<String>,
}

/// The editor can only change the type of a paragraph that exists, so an empty document
/// gets one. Returns whether it was empty.
fn ensure_paragraph(document: &mut Document) -> bool {
    let is_empty = document.paragraphs.is_empty();
    if is_empty {
        document.add_paragraph(tdoc::Paragraph::new_text());
    }
    is_empty
}

pub fn load_document(path: &PathBuf) -> Result<LoadedDocument> {
    load_document_with(path, false)
}

/// Like [`load_document`]. With `locked_blocks`, elements of HTML files that have the
/// attribute `contenteditable="false"` can't be edited, see [`App::set_locked_blocks`].
pub fn load_document_with(path: &PathBuf, locked_blocks: bool) -> Result<LoadedDocument> {
    let format = DocumentFormat::from_path(path)?;
    if !path.exists() {
        return Ok(LoadedDocument {
            document: Document::new(),
            format,
            source: None,
            content: None,
            message: Some("New document".to_string()),
        });
    }

    let content =
        fs::read_to_string(path).with_context(|| format!("failed to read {}", path.display()))?;
    // Never fall back to an empty document here: it would keep the file's path,
    // so the next save would overwrite the file with nothing.
    let (mut document, source) = parse_document(format, content.clone(), locked_blocks)
        .map_err(|err| anyhow::anyhow!("failed to parse {}: {err}", path.display()))?;
    if locked_blocks && format == DocumentFormat::Html && needs_room(&document, &content) {
        document.paragraphs.insert(0, tdoc::Paragraph::new_text());
    }
    Ok(LoadedDocument {
        document,
        format,
        source,
        content: Some(content),
        message: None,
    })
}

impl LoadedDocument {
    /// A new document without a name. Until it gets one, it is a Markdown document.
    pub fn untitled() -> Self {
        Self {
            document: Document::new(),
            format: DocumentFormat::Markdown,
            source: None,
            content: None,
            message: Some("New document".to_string()),
        }
    }
}

fn parse_document(
    format: DocumentFormat,
    content: String,
    locked_blocks: bool,
) -> tdoc::Result<(Document, Option<SourceDocument>)> {
    let content = std::io::Cursor::new(content);
    let document = match format {
        DocumentFormat::Ftml => parse(content)?,
        DocumentFormat::Markdown => {
            let source = markdown::parse_with_source(content)?;
            let mut document = source.document().clone();
            images::add_marks(&mut document);
            return Ok((document, Some(source)));
        }
        DocumentFormat::AsciiDoc => {
            let source = asciidoc::parse_with_source(content)?;
            let mut document = source.document().clone();
            images::add_marks(&mut document);
            return Ok((document, Some(source)));
        }
        DocumentFormat::Html => {
            let source = if locked_blocks {
                html::parse_with_locked_blocks(content)?
            } else {
                html::parse_with_source(content)?
            };
            let mut document = source.document().clone();
            document.metadata = properties::read_html(source.source());
            images::add_marks(&mut document);
            return Ok((document, Some(source)));
        }
        DocumentFormat::Gemini => gemini::parse(content)?,
    };
    Ok((document, None))
}

/// Whether there is nowhere to write above the first block, because it is locked, or an
/// empty paragraph should be there, which is ignored when reading HTML.
fn needs_room(document: &Document, content: &str) -> bool {
    let starts_locked = document
        .paragraphs
        .first()
        .is_some_and(tdoc::Paragraph::is_locked);
    starts_locked || content.trim_start().starts_with("<p></p>")
}

fn has_locked_blocks(paragraphs: &[tdoc::Paragraph]) -> bool {
    paragraphs.iter().any(|paragraph| {
        paragraph.is_locked()
            || has_locked_blocks(paragraph.children())
            || (paragraph.entries().iter()).any(|entry| has_locked_blocks(entry))
    })
}

/// Turns `document` into the content of a file. With the `source` it was loaded
/// from, everything that wasn't edited is copied from there. The footnotes have the labels
/// from there, and are numbered if anything was edited.
pub(crate) fn serialize_document(
    format: DocumentFormat,
    document: &Document,
    source: Option<&SourceDocument>,
) -> tdoc::Result<Vec<u8>> {
    let mut document = document.clone();
    // The room above the first block is not a part of the page if nothing was written there.
    if format == DocumentFormat::Html
        && let [first, rest @ ..] = document.paragraphs.as_slice()
        && *first == tdoc::Paragraph::new_text()
        && (has_locked_blocks(rest)
            || source.is_some_and(|source| needs_room(source.document(), source.source())))
    {
        document.paragraphs.remove(0);
    }
    images::prepare_for_writing(&mut document, format);
    let document = &document;
    if format == DocumentFormat::AsciiDoc || rutle::footnotes::all(document).is_empty() {
        return serialize_with_footnotes(format, document, source, false);
    }
    if let Some(original) = source.map(SourceDocument::document)
        && footnotes::is_unchanged(document, original)
    {
        // Only the metadata can differ.
        let mut unchanged = original.clone();
        unchanged.metadata.clone_from(&document.metadata);
        return write_document(format, &unchanged, source);
    }
    let content = serialize_with_footnotes(format, document, source, true)?;
    // Text like `[^2]` that was copied from the source refers to a footnote if there is one
    // with this number now. It is escaped when it isn't copied.
    if let Ok(text) = std::str::from_utf8(&content)
        && let Ok((read, Some(source))) = parse_document(
            format,
            text.to_string(),
            has_locked_blocks(&document.paragraphs),
        )
        && footnotes::count_references(&read) != footnotes::count_references(document)
    {
        let labels = footnotes::numbers(document);
        let document = footnotes::with_file_labels(document, &labels);
        return serialize_with_footnotes(format, &document, Some(&source), true);
    }
    Ok(content)
}

fn serialize_with_footnotes(
    format: DocumentFormat,
    document: &Document,
    source: Option<&SourceDocument>,
    is_numbered: bool,
) -> tdoc::Result<Vec<u8>> {
    let original = source.map(SourceDocument::document);
    let document = match (format, original) {
        // Footnotes are in the text there, so their place in the document doesn't matter.
        (DocumentFormat::AsciiDoc, Some(original)) => {
            footnotes::with_original_labels(document, original)
        }
        (DocumentFormat::AsciiDoc, None) => document.clone(),
        _ => {
            let mut placed = footnotes::put_back(document, original);
            if is_numbered {
                footnotes::number(&mut placed, &footnotes::numbers(document));
            }
            placed
        }
    };
    write_document(format, &document, source)
}

fn write_document(
    format: DocumentFormat,
    document: &Document,
    source: Option<&SourceDocument>,
) -> tdoc::Result<Vec<u8>> {
    let mut out = Vec::new();
    match (format, source) {
        (DocumentFormat::Ftml, _) => out = Writer::new().write_to_string(document)?.into_bytes(),
        (DocumentFormat::Markdown, source) => {
            out = properties::write_markdown(document, source)?;
            out = footnotes::join_definitions(out, source.map(SourceDocument::source));
        }
        (DocumentFormat::AsciiDoc, Some(source)) => {
            asciidoc::write_spliced(&mut out, source, document)?;
        }
        (DocumentFormat::AsciiDoc, None) => asciidoc::write(&mut out, document)?,
        (DocumentFormat::Html, source) => out = properties::write_html(document, source)?,
        (DocumentFormat::Gemini, _) => gemini::write(&mut out, document)?,
    }
    Ok(out)
}

/// Responsive horizontal page margin (in cells) for a content area `width` cells
/// wide, mirroring classic Pure: flush-left when narrow, a small gutter at
/// medium widths, and centered with a capped ~92-column text measure when wide.
///
/// The shared layout engine applies `padding_horizontal` symmetrically and
/// subtracts `2 * padding` from the wrap width, so returning this value as the
/// engine's horizontal padding both indents and centers the content.
pub fn page_margin(width: i32) -> i32 {
    if width <= 0 {
        return 0;
    }
    if width < 60 {
        // Narrow terminals: use the full width (a single-cell gutter keeps text
        // off the very edge without wasting columns).
        return 1;
    }
    if width < 100 {
        return 2.min(width / 2);
    }
    // Wide terminals: center the content and cap the text measure near 92
    // columns so long lines stay readable instead of spanning the whole screen.
    let margin = (width - 100) / 2 + 4;
    margin.min((width - 1) / 2).max(0)
}

// ---------------------------------------------------------------------------
// Context menu (model-agnostic): types, entry builders, navigation.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum MenuAction {
    SetParagraphType(ParagraphType),
    ToggleChecklistItem,
    ApplyInlineStyle(InlineStyle),
    EditTable,
    EditCodeLanguage,
    SetAlert(&'static str),
    OpenAlertMenu,
    EditLink,
    /// Open the "Nest…" submenu (`>`) to pick the container kind to nest into.
    NestSubmenu,
    /// Nest the current paragraph/selection in a new container, preserving inner types.
    NestInContainer(ContainerKind),
    /// Lift the current paragraph/selection out of its container one level (`<`).
    Unnest,
    /// Remove the selected container, but keep what is in it (`w`).
    Unwrap,
    /// Select the block at the cursor, or the one around what is selected (`,`).
    SelectOuter,
    /// Go back to the block inside of the selected one (`.`).
    SelectInner,
    Cut,
    Copy,
    Paste,
}

#[derive(Clone, Copy)]
struct MenuShortcut {
    key: char,
    requires_shift: bool,
}

impl MenuShortcut {
    const fn new(key: char) -> Self {
        Self {
            key,
            requires_shift: false,
        }
    }

    const fn with_shift(key: char) -> Self {
        Self {
            key,
            requires_shift: true,
        }
    }

    fn matches(&self, code: KeyCode, modifiers: KeyModifiers) -> bool {
        let KeyCode::Char(ch) = code else {
            return false;
        };
        // Shift is the only modifier a menu shortcut ever carries; anything else is a
        // different key entirely.
        if ch != self.key || !modifiers.difference(KeyModifiers::SHIFT).is_empty() {
            return false;
        }
        let shift = modifiers.contains(KeyModifiers::SHIFT);
        if self.requires_shift {
            shift
        } else {
            // A punctuation shortcut already carries its shift state in the character
            // itself (`>` *is* Shift+`.`), and terminals disagree on whether they report
            // the modifier on top of it — Windows does, most others do not — so take both.
            !shift || !self.key.is_ascii_alphabetic()
        }
    }
}

#[derive(Clone, Copy)]
struct MenuItem {
    label: &'static str,
    action: Option<MenuAction>,
    shortcut: Option<MenuShortcut>,
}

impl MenuItem {
    fn enabled_with_shortcut(
        label: &'static str,
        action: MenuAction,
        shortcut: MenuShortcut,
    ) -> Self {
        Self {
            label,
            action: Some(action),
            shortcut: Some(shortcut),
        }
    }

    fn disabled_with_shortcut(label: &'static str, shortcut: MenuShortcut) -> Self {
        Self {
            label,
            action: None,
            shortcut: Some(shortcut),
        }
    }

    fn enabled(label: &'static str, action: MenuAction) -> Self {
        Self {
            label,
            action: Some(action),
            shortcut: None,
        }
    }

    fn is_enabled(&self) -> bool {
        self.action.is_some()
    }
}

enum MenuEntry {
    Section(&'static str),
    Separator,
    Item(MenuItem),
}

struct ContextMenuState {
    entries: Vec<MenuEntry>,
    selected_index: usize,
}

impl ContextMenuState {
    fn new(entries: Vec<MenuEntry>) -> Self {
        let selected_index = entries
            .iter()
            .enumerate()
            .find(|(_, entry)| matches!(entry, MenuEntry::Item(item) if item.is_enabled()))
            .map(|(idx, _)| idx)
            .unwrap_or(0);
        Self {
            entries,
            selected_index,
        }
    }

    fn move_selection(&mut self, delta: i32) {
        if self.entries.is_empty() {
            return;
        }
        let len = self.entries.len() as i32;
        let mut idx = self.selected_index as i32;
        for _ in 0..len {
            idx = (idx + delta).rem_euclid(len);
            if matches!(self.entries[idx as usize], MenuEntry::Item(_)) {
                self.selected_index = idx as usize;
                break;
            }
        }
    }

    /// Select an entry, unless it is a separator or a title.
    fn select(&mut self, index: usize) {
        if let Some(MenuEntry::Item(_)) = self.entries.get(index) {
            self.selected_index = index;
        }
    }

    fn current_item(&self) -> Option<&MenuItem> {
        match self.entries.get(self.selected_index) {
            Some(MenuEntry::Item(item)) => Some(item),
            _ => None,
        }
    }

    fn current_action(&self) -> Option<MenuAction> {
        self.current_item().and_then(|item| item.action)
    }

    fn entries(&self) -> &[MenuEntry] {
        &self.entries
    }

    fn selected_index(&self) -> usize {
        self.selected_index
    }

    fn shortcut_action(
        &mut self,
        code: KeyCode,
        modifiers: KeyModifiers,
    ) -> (bool, Option<MenuAction>) {
        for (idx, entry) in self.entries.iter().enumerate() {
            if let MenuEntry::Item(item) = entry
                && let Some(shortcut) = item.shortcut
                && shortcut.matches(code, modifiers)
            {
                self.selected_index = idx;
                return (true, item.action);
            }
        }
        (false, None)
    }
}

/// Where the entries of the open menu were drawn.
#[derive(Clone, Copy)]
struct MenuArea {
    /// The menu, including its border.
    popup: Rect,
    /// The first entry shown.
    offset: usize,
}

impl MenuArea {
    /// The entry at a position inside the border.
    fn entry_at(&self, position: Position) -> Option<usize> {
        let inner = Block::default().borders(Borders::ALL).inner(self.popup);
        inner
            .contains(position)
            .then(|| self.offset + (position.y - inner.y) as usize)
    }
}

/// Points out on the border of a menu that there are more entries than it shows.
fn draw_scroll_hints(frame: &mut Frame, menu: MenuArea, entries: usize) {
    let popup = menu.popup;
    let visible = popup.height.saturating_sub(2) as usize;
    let style = Style::default().fg(Color::Gray);
    let above = (menu.offset > 0).then_some(("▲ more", popup.top()));
    let below =
        (menu.offset + visible < entries).then_some(("▼ more", popup.bottom().saturating_sub(1)));
    for (hint, y) in above.into_iter().chain(below) {
        let width = hint.chars().count() as u16;
        let x = popup.right().saturating_sub(width + 1);
        let area = Rect::new(x, y, width, 1).intersection(popup);
        frame.render_widget(Paragraph::new(hint).style(style), area);
    }
}

/// What the "Nesting" section of the format menu offers.
struct NestingFlags {
    /// There is a container that what is selected can be put in.
    can_nest: bool,
    can_unnest: bool,
    /// A container is selected.
    can_unwrap: bool,
    /// There is a block at the cursor, or around the selected one.
    can_select_outer: bool,
    /// A block is selected.
    can_select_inner: bool,
}

fn build_context_menu_entries(
    checklist_state: Option<bool>,
    has_selection: bool,
    can_style: bool,
    nesting: NestingFlags,
    paragraph_types: Vec<MenuEntry>,
    can_paste: bool,
) -> Vec<MenuEntry> {
    let mut entries = Vec::new();

    if let Some(is_checked) = checklist_state {
        let label = if is_checked {
            "Uncheck Item"
        } else {
            "Check Item"
        };
        entries.push(MenuEntry::Item(MenuItem::enabled(
            label,
            MenuAction::ToggleChecklistItem,
        )));
        entries.push(MenuEntry::Separator);
    }

    entries.extend(paragraph_types);

    // Nesting sits directly below the paragraph types: both reshape the block under the
    // cursor — one by retyping it, the other by moving it a level in or out.
    entries.push(MenuEntry::Separator);
    entries.push(MenuEntry::Section("Nesting"));
    entries.push(MenuEntry::Item(if nesting.can_nest {
        MenuItem::enabled_with_shortcut("Nest…", MenuAction::NestSubmenu, MenuShortcut::new('>'))
    } else {
        MenuItem::disabled_with_shortcut("Nest…", MenuShortcut::new('>'))
    }));
    if nesting.can_unnest {
        entries.push(MenuEntry::Item(MenuItem::enabled_with_shortcut(
            "Unnest",
            MenuAction::Unnest,
            MenuShortcut::new('<'),
        )));
    }
    if nesting.can_unwrap {
        entries.push(MenuEntry::Item(MenuItem::enabled_with_shortcut(
            "Unwrap",
            MenuAction::Unwrap,
            MenuShortcut::new('w'),
        )));
    }
    if nesting.can_select_outer {
        entries.push(MenuEntry::Item(MenuItem::enabled_with_shortcut(
            "Select Outer",
            MenuAction::SelectOuter,
            MenuShortcut::new(','),
        )));
    }
    if nesting.can_select_inner {
        entries.push(MenuEntry::Item(MenuItem::enabled_with_shortcut(
            "Select Inner",
            MenuAction::SelectInner,
            MenuShortcut::new('.'),
        )));
    }

    entries.push(MenuEntry::Separator);
    entries.extend(inline_style_entries(can_style));
    entries.push(MenuEntry::Separator);
    entries.extend(clipboard_entries(has_selection, can_paste));
    entries
}

/// The four container kinds a paragraph can be nested in, with their menu labels and
/// number shortcuts (matching the paragraph-type numbers so muscle memory carries over).
const CONTAINER_KINDS: [(&str, ContainerKind, char); 4] = [
    ("Quote", ContainerKind::Quote, '5'),
    ("Numbered List", ContainerKind::Ordered, '7'),
    ("Bullet List", ContainerKind::Unordered, '8'),
    ("Checklist", ContainerKind::Checklist, '9'),
];

fn container_kind(pt: ParagraphType) -> Option<ContainerKind> {
    match pt {
        ParagraphType::Quote => Some(ContainerKind::Quote),
        ParagraphType::OrderedList => Some(ContainerKind::Ordered),
        ParagraphType::UnorderedList => Some(ContainerKind::Unordered),
        ParagraphType::Checklist => Some(ContainerKind::Checklist),
        _ => None,
    }
}

/// The "Nest…" submenu (opened via `>`): nest the block at the cursor, or what is selected,
/// in a new container of the chosen kind, preserving the inner paragraph types.
fn build_nest_menu_entries(can_nest: impl Fn(ContainerKind) -> bool) -> Vec<MenuEntry> {
    let mut entries = vec![MenuEntry::Section("Nest inside…")];
    for (label, kind, key) in CONTAINER_KINDS {
        let key = MenuShortcut::new(key);
        entries.push(MenuEntry::Item(if can_nest(kind) {
            MenuItem::enabled_with_shortcut(label, MenuAction::NestInContainer(kind), key)
        } else {
            MenuItem::disabled_with_shortcut(label, key)
        }));
    }
    entries
}

fn paragraph_type_item(
    label: &'static str,
    pt: ParagraphType,
    key: char,
    allow: bool,
) -> MenuEntry {
    MenuEntry::Item(if allow {
        MenuItem::enabled_with_shortcut(
            label,
            MenuAction::SetParagraphType(pt),
            MenuShortcut::new(key),
        )
    } else {
        MenuItem::disabled_with_shortcut(label, MenuShortcut::new(key))
    })
}

/// A paragraph-type entry with no number shortcut. The digits `0`–`9` are fully
/// spoken for by the types above, so a newcomer joins the list without one
/// rather than reshuffling everyone's muscle memory.
fn paragraph_type_item_no_shortcut(
    label: &'static str,
    pt: ParagraphType,
    allow: bool,
) -> MenuEntry {
    MenuEntry::Item(if allow {
        MenuItem::enabled(label, MenuAction::SetParagraphType(pt))
    } else {
        MenuItem {
            label,
            action: None,
            shortcut: None,
        }
    })
}

fn inline_style_item(
    label: &'static str,
    style: InlineStyle,
    shortcut: MenuShortcut,
    enabled: bool,
) -> MenuEntry {
    MenuEntry::Item(if enabled {
        MenuItem::enabled_with_shortcut(label, MenuAction::ApplyInlineStyle(style), shortcut)
    } else {
        MenuItem::disabled_with_shortcut(label, shortcut)
    })
}

fn paragraph_type_entries(allow_paragraph_change: bool) -> Vec<MenuEntry> {
    let a = allow_paragraph_change;
    vec![
        MenuEntry::Section("Paragraph type"),
        paragraph_type_item("Text", ParagraphType::Text, '0', a),
        paragraph_type_item("Heading 1", ParagraphType::Header1, '1', a),
        paragraph_type_item("Heading 2", ParagraphType::Header2, '2', a),
        paragraph_type_item("Heading 3", ParagraphType::Header3, '3', a),
        paragraph_type_item("Heading 4", ParagraphType::Header4, '4', a),
        paragraph_type_item_no_shortcut("Heading 5", ParagraphType::Header5, a),
        paragraph_type_item_no_shortcut("Heading 6", ParagraphType::Header6, a),
        paragraph_type_item("Quote", ParagraphType::Quote, '5', a),
        paragraph_type_item("Code", ParagraphType::CodeBlock, '6', a),
        paragraph_type_item("Numbered List", ParagraphType::OrderedList, '7', a),
        paragraph_type_item("Bullet List", ParagraphType::UnorderedList, '8', a),
        paragraph_type_item("Checklist", ParagraphType::Checklist, '9', a),
        paragraph_type_item_no_shortcut("Definition List", ParagraphType::DefinitionList, a),
        MenuEntry::Item(MenuItem::enabled_with_shortcut(
            "Alert...",
            MenuAction::OpenAlertMenu,
            MenuShortcut::new('a'),
        )),
    ]
}

/// What a selected container can be turned into, with the keys of the paragraph types.
fn container_type_entries(can_convert: impl Fn(ContainerKind) -> bool) -> Vec<MenuEntry> {
    let mut entries = vec![
        MenuEntry::Section("Container type"),
        paragraph_type_item(
            "Quote",
            ParagraphType::Quote,
            '5',
            can_convert(ContainerKind::Quote),
        ),
    ];
    for (label, pt, key) in [
        ("Numbered List", ParagraphType::OrderedList, '7'),
        ("Bullet List", ParagraphType::UnorderedList, '8'),
        ("Checklist", ParagraphType::Checklist, '9'),
    ] {
        let is_possible = container_kind(pt).is_some_and(&can_convert);
        entries.push(paragraph_type_item(label, pt, key, is_possible));
    }
    entries.push(MenuEntry::Item(MenuItem::enabled_with_shortcut(
        "Alert...",
        MenuAction::OpenAlertMenu,
        MenuShortcut::new('a'),
    )));
    entries
}

fn inline_style_entries(can_style: bool) -> Vec<MenuEntry> {
    vec![
        MenuEntry::Section("Inline style"),
        inline_style_item("Bold", InlineStyle::Bold, MenuShortcut::new('b'), can_style),
        inline_style_item(
            "Italic",
            InlineStyle::Italic,
            MenuShortcut::new('i'),
            can_style,
        ),
        inline_style_item(
            "Underline",
            InlineStyle::Underline,
            MenuShortcut::new('u'),
            can_style,
        ),
        inline_style_item(
            "Code",
            InlineStyle::Code,
            MenuShortcut::with_shift('C'),
            can_style,
        ),
        inline_style_item(
            "Highlight",
            InlineStyle::Highlight,
            MenuShortcut::with_shift('H'),
            can_style,
        ),
        inline_style_item(
            "Strikethrough",
            InlineStyle::Strike,
            MenuShortcut::with_shift('X'),
            can_style,
        ),
        MenuEntry::Item(MenuItem::enabled_with_shortcut(
            "Edit Link...",
            MenuAction::EditLink,
            MenuShortcut::new('k'),
        )),
        inline_style_item(
            "Clear Formatting",
            InlineStyle::None,
            MenuShortcut::new('\\'),
            can_style,
        ),
    ]
}

fn clipboard_entries(has_selection: bool, can_paste: bool) -> Vec<MenuEntry> {
    vec![
        MenuEntry::Section("Copy & paste"),
        MenuEntry::Item(if has_selection {
            MenuItem::enabled_with_shortcut("Cut", MenuAction::Cut, MenuShortcut::new('x'))
        } else {
            MenuItem::disabled_with_shortcut("Cut", MenuShortcut::new('x'))
        }),
        MenuEntry::Item(if has_selection {
            MenuItem::enabled_with_shortcut("Copy", MenuAction::Copy, MenuShortcut::new('c'))
        } else {
            MenuItem::disabled_with_shortcut("Copy", MenuShortcut::new('c'))
        }),
        MenuEntry::Item(if can_paste {
            MenuItem::enabled_with_shortcut("Paste", MenuAction::Paste, MenuShortcut::new('v'))
        } else {
            MenuItem::disabled_with_shortcut("Paste", MenuShortcut::new('v'))
        }),
    ]
}

fn is_context_menu_shortcut(code: KeyCode, modifiers: KeyModifiers) -> bool {
    match code {
        KeyCode::Esc => modifiers.is_empty(),
        KeyCode::Char(' ') => modifiers.contains(KeyModifiers::CONTROL),
        _ => false,
    }
}

/// The text of a cell, cut or padded to this width.
fn fit_cell(text: &str, width: usize, alignment: Option<Alignment>) -> String {
    let mut fitted = String::new();
    let mut used = 1;
    let too_long = Line::from(text).width() + 2 > width;
    for ch in text.chars() {
        let char_width = Span::raw(ch.encode_utf8(&mut [0; 4]) as &str).width();
        if used + char_width + 1 + usize::from(too_long) > width {
            break;
        }
        fitted.push(ch);
        used += char_width;
    }
    if too_long {
        fitted.push('…');
        used += 1;
    }
    // There is a space on both sides.
    let free = width.saturating_sub(used + 1);
    let left = match alignment {
        None | Some(Alignment::Left) => 0,
        Some(Alignment::Center) => free / 2,
        Some(Alignment::Right) => free,
    };
    format!(
        "{}{fitted}{}",
        " ".repeat(left + 1),
        " ".repeat(free - left + 1)
    )
}

/// Launch the platform's default browser for `url`, detached.
fn open_in_browser(url: &str) -> io::Result<()> {
    use std::process::{Command, Stdio};

    let mut command = if cfg!(target_os = "macos") {
        let mut command = Command::new("open");
        command.arg(url);
        command
    } else if cfg!(target_os = "windows") {
        let mut command = Command::new("cmd");
        command.args(["/C", "start", "", url]);
        command
    } else {
        let mut command = Command::new("xdg-open");
        command.arg(url);
        command
    };

    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_child| ())
}

/// The style of the run that ends (or, with right affinity, begins) at `offset`.
fn style_at(content: &[InlineContent], offset: usize, affinity: Affinity) -> TextStyle {
    let mut start = 0;
    for item in content {
        let end = start + item.text_len();
        let found = match affinity {
            Affinity::Left => start < offset && offset <= end,
            Affinity::Right => start <= offset && offset < end,
        };
        if found {
            return match item {
                InlineContent::Text(run) => run.style,
                InlineContent::Link { content, .. } => style_at(content, offset - start, affinity),
                InlineContent::HardBreak => TextStyle::plain(),
            };
        }
        start = end;
    }
    TextStyle::plain()
}

/// Gives the last `len` bytes in front of the cursor exactly this style.
fn style_inserted_text(editor: &mut Editor, len: usize, style: TextStyle) {
    let end = editor.cursor();
    let affinity = editor.cursor_affinity();
    let content = tree_walk::leaf_inline(editor.document(), &end.path);
    let current = style_at(&content, end.offset, Affinity::Left);
    let start = DocumentPosition::at(end.path.clone(), end.offset.saturating_sub(len));
    editor.set_selection(start, end.clone());
    type Toggle = fn(&mut Editor) -> EditResult;
    let toggles: [(bool, Toggle); 6] = [
        (current.bold != style.bold, Editor::toggle_bold),
        (current.italic != style.italic, Editor::toggle_italic),
        (
            current.underline != style.underline,
            Editor::toggle_underline,
        ),
        (current.code != style.code, Editor::toggle_code),
        (
            current.highlight != style.highlight,
            Editor::toggle_highlight,
        ),
        (
            current.strikethrough != style.strikethrough,
            Editor::toggle_strikethrough,
        ),
    ];
    for (_, toggle) in toggles.iter().filter(|(differs, _)| *differs) {
        let _ = toggle(editor);
    }
    editor.set_cursor_with_affinity(end, affinity);
}

/// The names of the styles, in the order the engine lists them.
fn style_labels(style: TextStyle) -> impl Iterator<Item = &'static str> {
    [
        (style.highlight, "Highlight"),
        (style.underline, "Underline"),
        (style.strikethrough, "Strikethrough"),
        (style.bold, "Bold"),
        (style.italic, "Italic"),
        (style.code, "Code"),
    ]
    .into_iter()
    .filter_map(|(set, label)| set.then_some(label))
}

/// Inserts a fragment into the heading at the cursor. `insert_document` always
/// splits headings, so let the first paragraph flow into the text here.
fn paste_into_heading(editor: &mut Editor, mut fragment: Document) -> EditResult {
    editor.adopt_footnotes(&mut fragment);
    let flows = match &fragment.paragraphs[..] {
        [] => return Ok(()),
        [only] => !matches!(
            only,
            tdoc::Paragraph::HorizontalRule | tdoc::Paragraph::Table { .. }
        ),
        [first, ..] => matches!(first, tdoc::Paragraph::Text { .. }),
    };
    if flows {
        for run in tree_walk::leaf_inline(&fragment, &TreePath::root(0)) {
            editor.insert_inline_at_cursor(run)?;
        }
        fragment.paragraphs.remove(0);
    }
    editor.insert_document(&fragment)
}

/// Decides how far to scroll the line at the cursor to keep the cursor in view,
/// moving by half a screen at a time.
fn find_line_scroll(
    display: &StructuredRichDisplay,
    ctx: &mut dyn DrawContext,
    current: Option<LineScroll>,
) -> Option<LineScroll> {
    let (x, row) = display.cursor_screen_position(ctx)?;
    let x = x - display.x();
    // The last column holds the marker for text beyond the edge.
    let limit = (display.w() - 1).max(1);
    if x < limit && current.is_none() {
        return None;
    }
    if x >= limit && line_fits_at_cursor(display, x, row, limit) {
        return None;
    }
    let line = display.content_line_metrics().cursor_line_ordinal?;
    // Stay where we are as long as the cursor is in view.
    if let Some(current) = current
        && current.line == line
        && (1..limit).contains(&(x - current.offset))
    {
        return Some(LineScroll { row, ..current });
    }
    if x < limit {
        return None;
    }
    let step = (display.w() / 2).max(1);
    let offset = ((x - limit) / step + 1) * step;
    Some(LineScroll { line, row, offset })
}

/// Finds the code blocks that have been drawn.
fn code_frames(display: &StructuredRichDisplay, ctx: &RatatuiDrawContext) -> Vec<CodeFrame> {
    let rows = ctx.possible_code_rows();
    if rows.is_empty() {
        return Vec::new();
    }
    let document = display.editor().document();
    let mut paths: Vec<TreePath> = rows
        .into_iter()
        .map(|row| display.xy_to_position(0, row - display.y()).path)
        .collect();
    paths.dedup();
    let leaves = paths
        .iter()
        .filter_map(|path| tree_walk::leaf_at(document, path));
    let code = leaves.filter(|leaf| matches!(leaf.kind, ParaKind::CodeBlock { .. }));
    let right = display.x() + display.w() - display.horizontal_padding() - 1;
    let frame_of = |path: TreePath| {
        let row_of = |offset| {
            let position = DocumentPosition::at(path.clone(), offset);
            let (y, _) = display.position_content_y(&position)?;
            Some(display.y() + y - display.scroll_offset())
        };
        // A line break at the end doesn't start another line.
        let text = tree_walk::leaf_plain_text(document, &path);
        let end = text.strip_suffix('\n').unwrap_or(&text).len();
        Some(CodeFrame {
            first: row_of(0)?,
            last: row_of(end)?,
            right,
        })
    };
    code.filter_map(|leaf| frame_of(leaf.path)).collect()
}

/// Draws the document to see whether the current match is on the screen.
fn shows_current_match(display: &mut StructuredRichDisplay, ctx: &mut RatatuiDrawContext) -> bool {
    ctx.current_match_drawn = false;
    display.draw(ctx);
    ctx.current_match_drawn
}

/// Whether the cursor is behind the text of its line, with only whitespace between
/// them, and the text ends within `limit` columns. The cursor is shown in the margin
/// then, and there is nothing to scroll to.
fn line_fits_at_cursor(display: &StructuredRichDisplay, x: i32, row: i32, limit: i32) -> bool {
    let cursor = display.editor().cursor();
    let end = display.xy_to_position(i32::MAX, row - display.y());
    if end.path != cursor.path || end.offset < cursor.offset {
        return false;
    }
    let text = tree_walk::leaf_plain_text(display.editor().document(), &cursor.path);
    let (Some(before), Some(after)) = (
        text.get(..cursor.offset),
        text.get(cursor.offset..end.offset),
    ) else {
        return false;
    };
    let spaces = &before[before.trim_end().len()..];
    after.trim().is_empty() && x - spaces.width() as i32 <= limit
}

/// Changes an existing link. Its text keeps its formatting unless it changed.
fn edit_link(
    editor: &mut Editor,
    path: TreePath,
    index: usize,
    target: &str,
    label: &str,
) -> EditResult {
    let mut content = tree_walk::leaf_inline(editor.document(), &path);
    if let Some(item) = content.get_mut(index)
        && images::visible_text(&item.to_plain_text()) == label
        && let InlineContent::Link { link, .. } = item
    {
        link.destination = target.to_string();
        tree_walk::set_leaf_inline(editor.document_mut(), &path, &content);
        editor.after_external_change();
        return Ok(());
    }
    editor.edit_link_at(path, index, target, label)
}

/// Turns the selection into a link: one for each paragraph, as links cannot span
/// several of them.
fn link_selection(editor: &mut Editor, target: &str) -> EditResult {
    let Some((a, b)) = editor.selection() else {
        return Ok(());
    };
    let (start, end) = if a <= b { (a, b) } else { (b, a) };
    for path in tree_walk::leaf_paths(editor.document()) {
        if path < start.path || path > end.path {
            continue;
        }
        let from = if path == start.path { start.offset } else { 0 };
        let to = if path == end.path {
            end.offset
        } else {
            tree_walk::leaf_text_len(editor.document(), &path)
        };
        if from < to {
            editor.set_selection(
                DocumentPosition::at(path.clone(), from),
                DocumentPosition::at(path, to),
            );
            editor.wrap_selection_in_link(target)?;
        }
    }
    editor.clear_selection();
    Ok(())
}

/// Splits plain text into paragraphs, which are separated by blank lines.
fn split_at_blank_lines(text: &str) -> Vec<&str> {
    let mut paragraphs = Vec::new();
    let mut start = 0;
    let mut pos = 0;
    while let Some(newline) = text[pos..].find('\n').map(|i| pos + i) {
        pos = newline + 1;
        // Skip all the blank lines that follow.
        let mut next = pos;
        while let Some(len) = text[next..].find('\n')
            && text[next..next + len].trim().is_empty()
        {
            next += len + 1;
        }
        if next > pos {
            paragraphs.push(&text[start..newline]);
            start = next;
            pos = next;
        }
    }
    paragraphs.push(&text[start..]);
    paragraphs
}

/// A command that closes the current document.
enum PendingCommand {
    Quit,
    New,
    Open(PathBuf),
}

impl PendingCommand {
    /// What the prompt about unsaved changes calls it.
    fn description(&self) -> String {
        match self {
            Self::Quit => "quitting".to_string(),
            Self::New => "starting a new document".to_string(),
            Self::Open(path) => {
                let name = path.file_name().unwrap_or(path.as_os_str());
                format!("opening {}", name.to_string_lossy())
            }
        }
    }
}

/// What a cut or copy leaves on the internal clipboard.
struct ClipboardContents {
    /// Plain-text rendering — offered to the system clipboard via OSC 52.
    text: String,
    /// The selection as a standalone document, so in-app paste restores
    /// structure/formatting. `None` falls paste back to `text`.
    fragment: Option<Document>,
}

/// Where an open link dialog writes its result.
enum LinkEdit {
    /// Replace the current selection with a link.
    Selection,
    /// Insert a new link at the cursor.
    Insert,
    /// Edit an existing link span.
    Existing { path: TreePath, index: usize },
    /// Edit an image, or insert one without a place.
    Image {
        place: Option<Box<Place>>,
        image: Image,
    },
}

/// How far the line at the cursor is scrolled to the left, because it is too long
/// to fit on the screen. Only code and words without a place to break get there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LineScroll {
    /// The number of the line in the layout.
    line: usize,
    /// The row it is drawn in.
    row: i32,
    offset: i32,
}

#[derive(Clone, Debug)]
struct ScrollbarGeometry {
    knob_start: usize,
    knob_size: usize,
}

#[derive(Clone, Debug)]
enum DragState {
    Text,
    Scrollbar { anchor_within_knob: usize },
}

pub struct App {
    display: StructuredRichDisplay,
    theme: Theme,
    file_path: Option<PathBuf>,
    document_format: DocumentFormat,
    /// What the file looked like when it was last loaded or saved, along with
    /// the format it is in. Saving copies everything that wasn't edited.
    source: Option<(DocumentFormat, SourceDocument)>,
    /// The content of the file when it was last loaded or saved, to notice when
    /// another program changes it.
    file_content: Option<Vec<u8>>,
    /// The document as it was last loaded or saved.
    saved_document: Document,
    should_quit: bool,
    /// Whether the document differs from `saved_document`.
    dirty: bool,
    status_message: Option<(String, Instant)>,
    clipboard: Option<ClipboardContents>,
    context_menu: Option<ContextMenuState>,
    menu_bar: Option<MenuBarState>,
    /// The context menu or drop-down on the screen.
    menu_area: Option<MenuArea>,
    file_dialog: Option<FileDialogState>,
    link_dialog: Option<LinkDialogState>,
    link_edit: Option<LinkEdit>,
    /// Checks and completes targets while the link dialog is open.
    link_resolver: Option<LinkResolver>,
    picker: Option<PickerState>,
    properties_dialog: Option<PropertiesDialog>,
    /// The language of the code block at the cursor, while it is being edited.
    language_dialog: Option<TextField>,
    table_dialog: Option<TableDialog>,
    /// What the markup dialog edits.
    markup_edit: Option<(TreePath, Unit)>,
    /// The footnote whose text is in the markup dialog. It is a new one without
    /// `markup_edit`.
    footnote_edit: Option<Footnote>,
    /// The footnotes that nothing referred to when the document was opened. They are
    /// kept, while others are removed along with the last reference.
    unused_footnotes: HashSet<String>,
    footnote_labels: Labels,
    markup_dialog: Option<MarkupDialog>,
    /// Keeps unsaved changes, if set.
    recovery: Option<Recovery>,
    /// Changes the prompt asks about.
    leftover: Option<Leftover>,
    find_bar: Option<FindBar>,
    /// What was last searched for, and what it was replaced with.
    last_find: (String, String),
    prompt: Option<PromptState>,
    /// What to do as soon as the unsaved changes are saved or discarded.
    pending_command: Option<PendingCommand>,
    /// The spelling dictionary, loaded the first time a spell check is started
    /// (parsing it costs a moment, and most sessions never ask for it).
    spell: Option<SpellChecker>,
    /// The modal spell-check dialog, while a pass is running.
    spell_dialog: Option<SpellDialogState>,
    /// What can be clicked in that dialog.
    spell_targets: Vec<(Rect, SpellTarget)>,
    /// The language picked for this document.
    spell_language: Option<String>,
    /// The languages picked for documents before.
    language_memory: Option<LanguageMemory>,
    /// The dictionaries that can be downloaded.
    dictionary_index: downloads::Index,
    /// The dictionary the user is asked about.
    offered_dictionary: Option<RemoteDictionary>,
    download: Option<Download>,
    /// Whether the viewport should keep the cursor visible (false after a
    /// manual scroll via wheel/Ctrl+arrows/scrollbar).
    follow_cursor: bool,
    line_scroll: Option<LineScroll>,
    last_click_instant: Option<Instant>,
    last_click_position: Option<(u16, u16)>,
    last_click_button: Option<MouseButton>,
    mouse_click_count: u8,
    drag_state: Option<DragState>,
    /// The style for text that is typed at this position.
    typing_style: Option<(DocumentPosition, TextStyle)>,
    /// Where the mouse was last seen while selecting text.
    drag_position: (u16, u16),
    last_text_area: Rect,
    last_viewport_height: usize,
    last_total_lines: usize,
    last_scrollbar_column: u16,
    /// Cursor position (1-based content line/column) recorded at the last draw,
    /// for the status bar.
    cursor_line: usize,
    cursor_col: usize,
    /// Total content lines (classic Pure's line count: wrapped text rows plus
    /// counted inter-block margins, excluding decorations), for the status bar.
    content_lines: usize,
    /// Memoized status-bar word count: `(edit_revision, words)`. Counting words
    /// is an O(document) tree walk, so we recompute it only when the editor's
    /// revision changes (i.e. after an edit), not on every cursor move/redraw.
    word_count_cache: Option<(u64, usize)>,
    interactive: bool,
    /// Whether the terminal can tell Ctrl+I from Tab.
    keyboard_enhanced: bool,
    /// User configuration (loaded from the TOML config file at startup;
    /// defaults until [`App::set_config`] is called).
    config: Config,
    /// Whether to draw structural marks with line characters and backgrounds.
    line_drawing: bool,
    /// Whether HTML files can have blocks that must not be edited.
    locked_blocks: bool,
}

impl App {
    pub fn new(
        mut document: Document,
        path: Option<PathBuf>,
        format: DocumentFormat,
        initial_status: Option<String>,
    ) -> Self {
        let mut display = StructuredRichDisplay::new(0, 0, 80, 24);
        display.set_theme(terminal_theme());
        // The terminal draws its own hardware caret; don't double-render.
        display.set_cursor_visible(false);
        // Before the editor remembers the document for undo.
        ensure_paragraph(&mut document);
        let footnote_labels = footnotes::labels_of(&mut document);
        display.editor_mut().set_document(document);
        let saved_document = display.editor().document().clone();
        let unused_footnotes = rutle::footnotes::unused(&saved_document);

        Self {
            display,
            theme: Theme::new(),
            file_path: path,
            document_format: format,
            source: None,
            file_content: None,
            saved_document,
            should_quit: false,
            dirty: false,
            status_message: initial_status.map(|msg| (msg, Instant::now())),
            clipboard: None,
            context_menu: None,
            menu_bar: None,
            menu_area: None,
            file_dialog: None,
            link_dialog: None,
            link_edit: None,
            link_resolver: None,
            picker: None,
            properties_dialog: None,
            language_dialog: None,
            table_dialog: None,
            markup_edit: None,
            footnote_edit: None,
            unused_footnotes,
            footnote_labels,
            markup_dialog: None,
            recovery: None,
            leftover: None,
            find_bar: None,
            last_find: Default::default(),
            prompt: None,
            pending_command: None,
            spell: None,
            spell_dialog: None,
            spell_targets: Vec::new(),
            spell_language: None,
            language_memory: None,
            dictionary_index: downloads::Index::shipped(),
            offered_dictionary: None,
            download: None,
            follow_cursor: true,
            line_scroll: None,
            last_click_instant: None,
            last_click_position: None,
            last_click_button: None,
            mouse_click_count: 0,
            drag_state: None,
            typing_style: None,
            drag_position: (0, 0),
            last_text_area: Rect::new(0, 0, 80, 24),
            last_viewport_height: 0,
            last_total_lines: 0,
            last_scrollbar_column: 0,
            cursor_line: 1,
            cursor_col: 1,
            content_lines: 1,
            word_count_cache: None,
            interactive: true,
            keyboard_enhanced: false,
            config: Config::default(),
            line_drawing: true,
            locked_blocks: false,
        }
    }

    /// Apply user configuration loaded from disk. Call once after [`App::new`],
    /// before the first draw; tests keep the defaults.
    pub fn set_config(&mut self, config: Config) {
        self.config = config;
    }

    /// Choose colors for the background of the terminal, which is taken to be dark
    /// by default.
    pub fn set_light_background(&mut self, is_light: bool) {
        self.theme.set_light_background(is_light);
    }

    /// Choose whether to draw the frames of code, the bars of quotes, and the lines
    /// below headings with line characters, which is the default, or in plain ASCII.
    pub fn set_line_drawing(&mut self, enabled: bool) {
        self.line_drawing = enabled;
    }

    /// Choose whether elements of HTML files that have the attribute
    /// `contenteditable="false"` can only be moved and deleted as a whole. Call before
    /// [`App::set_recovery`], and use [`load_document_with`] for the first document.
    pub fn set_locked_blocks(&mut self, enabled: bool) {
        self.locked_blocks = enabled;
    }

    /// Hand over the text the document was loaded from. Call once after
    /// [`App::new`]; without it, saving writes the whole document anew.
    pub fn set_source(&mut self, source: Option<SourceDocument>) {
        self.source = source.map(|source| (self.document_format, source));
    }

    /// Hand over the content of the file the document was loaded from. Call once
    /// after [`App::new`]; without it, saving asks before it replaces the file.
    pub fn set_file_content(&mut self, content: Option<String>) {
        self.file_content = content.map(String::into_bytes);
    }

    /// Status-bar word count, memoized on the editor's revision so the
    /// O(document) walk runs only after an edit, not on every redraw.
    fn word_count(&mut self) -> usize {
        let rev = self.display.edit_revision();
        match self.word_count_cache {
            Some((cached_rev, words)) if cached_rev == rev => words,
            _ => {
                let words = count_words(self.display.editor().document());
                self.word_count_cache = Some((rev, words));
                words
            }
        }
    }

    pub fn set_interactive(&mut self, interactive: bool) {
        self.interactive = interactive;
    }

    /// Set whether the terminal can tell Ctrl+I from Tab; without it, the menu
    /// does not offer Ctrl+I.
    pub fn set_keyboard_enhanced(&mut self, enhanced: bool) {
        self.keyboard_enhanced = enhanced;
    }

    pub fn should_quit(&self) -> bool {
        self.should_quit
    }

    /// The document as it would be saved right now, for test assertions.
    #[cfg(test)]
    pub(crate) fn document(&self) -> &Document {
        self.display.editor().document()
    }

    /// Call when the document matches what is in the file.
    fn mark_saved(&mut self) {
        self.saved_document = self.display.editor().document().clone();
        self.dirty = false;
        if let Some(recovery) = &mut self.recovery {
            recovery.clear();
        }
    }

    #[cfg(test)]
    pub(crate) fn cursor(&self) -> DocumentPosition {
        self.display.editor().cursor()
    }

    #[cfg(test)]
    pub(crate) fn file_path(&self) -> Option<&Path> {
        self.file_path.as_deref()
    }

    /// Whether the document counts as having unsaved changes.
    #[cfg(test)]
    pub(crate) fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn has_status_message(&self) -> bool {
        self.status_message.is_some()
    }

    /// How long to wait for events before calling [`App::on_tick`].
    pub fn tick_rate(&self) -> Duration {
        if self.drag_scroll_direction() == 0 {
            TICK_RATE
        } else {
            DRAG_SCROLL_RATE
        }
    }

    /// Call regularly. Returns whether the screen has to be drawn again.
    pub fn on_tick(&mut self) -> bool {
        self.update_recovery();
        let had_message = self.has_status_message();
        self.prune_status_message();
        let is_downloading = self.download.is_some();
        self.update_download();
        // The terminal reports nothing while the mouse is held still.
        let scrolling = self.drag_scroll_direction() != 0;
        if scrolling {
            self.drag_selection();
        }
        scrolling || is_downloading || had_message != self.has_status_message()
    }

    fn prune_status_message(&mut self) {
        if let Some((_, at)) = &self.status_message
            && at.elapsed() >= STATUS_TIMEOUT
        {
            self.status_message = None;
        }
    }

    fn status(&mut self, message: impl Into<String>) {
        self.status_message = Some((message.into(), Instant::now()));
    }

    /// Call after everything that may have changed the document.
    fn update_dirty(&mut self) {
        self.dirty = *self.display.editor().document() != self.saved_document;
    }

    pub(crate) fn has_selection(&self) -> bool {
        self.display.editor().selection().is_some()
    }

    /// Run a closure with a throwaway [`DrawContext`] sized to the last editor
    /// viewport — needed by the engine's layout-dependent operations (visual
    /// cursor movement, ensure-visible) when no frame is being drawn.
    fn with_ctx<R>(
        &mut self,
        f: impl FnOnce(&mut StructuredRichDisplay, &mut dyn DrawContext) -> R,
    ) -> R {
        let area = self.last_text_area;
        let (page_bg, default_fg) = self.palette();
        let mut buf = Buffer::empty(area);
        let mut ctx = RatatuiDrawContext::new(&mut buf, area)
            .with_palette(page_bg, default_fg)
            .with_reveal_codes(self.display.reveal_codes())
            .with_caret_affinity(self.config.caret_affinity);
        f(&mut self.display, &mut ctx)
    }

    /// The editor theme's page background and default text color, mapped to the
    /// terminal's defaults by [`RatatuiDrawContext`].
    fn palette(&self) -> (u32, u32) {
        let theme = self.display.theme();
        (theme.background_color, theme.plain_text.font_color)
    }

    fn after_edit(&mut self, kind: UndoKind) {
        if self.locked_blocks && self.display.editor_mut().revert_broken_locks() {
            self.status("This block is locked: it can only be moved or deleted as a whole");
        }
        images::tidy(self.display.editor_mut());
        let document = self.display.editor_mut().document_mut();
        footnotes::remove_unused(document, &self.unused_footnotes);
        if ensure_paragraph(document) {
            self.display.editor_mut().after_external_change();
        }
        self.display
            .editor_mut()
            .commit_undo_step(kind, Instant::now());
        self.update_dirty();
        self.follow_cursor = true;
    }

    // ----- editing actions -------------------------------------------------

    fn insert_char(&mut self, ch: char) {
        if self.explain_read_only() {
            return;
        }
        let style = self.pending_style();
        let editor = self.display.editor_mut();
        images::delete_selection(editor);
        let _ = editor.insert_text(ch.encode_utf8(&mut [0; 4]));
        if let Some(style) = style {
            style_inserted_text(editor, ch.len_utf8(), style);
        }
        self.after_edit(UndoKind::Typing);
    }

    fn insert_paragraph_break(&mut self) {
        images::prepare_insertion(self.display.editor_mut());
        if !self.insert_paragraph_below_atomic_block() {
            let _ = self.display.editor_mut().insert_newline();
        }
        self.after_edit(UndoKind::Other);
    }

    fn insert_line_break(&mut self) {
        images::prepare_insertion(self.display.editor_mut());
        let _ = self.display.editor_mut().insert_hard_break();
        self.after_edit(UndoKind::Other);
    }

    /// A continuation paragraph (Ctrl+P): another paragraph inside the current list item /
    /// quote, rather than a new list item the way Enter would.
    fn insert_continuation(&mut self) {
        images::prepare_insertion(self.display.editor_mut());
        if !self.insert_paragraph_below_atomic_block() {
            let _ = self.display.editor_mut().insert_continuation();
        }
        self.after_edit(UndoKind::Other);
    }

    /// Tables and rules cannot be split, so on one of them, start a paragraph
    /// below the whole top-level block instead. Returns whether it did.
    fn insert_paragraph_below_atomic_block(&mut self) -> bool {
        let editor = self.display.editor_mut();
        let atomic = matches!(
            editor.current_block_type(),
            BlockType::Table { .. } | BlockType::HorizontalRule
        );
        let cursor = editor.cursor();
        let Some(PathSegment::Paragraph(index)) = cursor.path.segments().first() else {
            return false;
        };
        if !atomic || editor.selection().is_some() {
            return false;
        }
        let below = index + 1;
        let paragraphs = &mut editor.document_mut().paragraphs;
        paragraphs.insert(below, tdoc::Paragraph::new_text());
        editor.after_external_change();
        editor.set_cursor(DocumentPosition::at(TreePath::root(below), 0));
        true
    }

    /// A thematic break. The engine always places it as a *top-level* block —
    /// splitting the paragraph around the caret when it sits mid-text — and
    /// leaves the caret in the block below the rule.
    fn insert_horizontal_rule(&mut self) {
        images::prepare_insertion(self.display.editor_mut());
        let _ = self.display.editor_mut().insert_horizontal_rule();
        self.after_edit(UndoKind::Other);
    }

    fn toggle_reveal_codes(&mut self) {
        let enabled = !self.display.reveal_codes();
        self.display.set_reveal_codes(enabled);
        // The icons of images are replaced by tags, which are wider.
        self.display.invalidate_measurements();
        self.status(if enabled {
            "Reveal codes enabled"
        } else {
            "Reveal codes disabled"
        });
    }

    fn backspace(&mut self) {
        images::delete_character(self.display.editor_mut(), false);
        self.after_edit(UndoKind::Deleting);
    }

    fn delete_forward(&mut self) {
        images::delete_character(self.display.editor_mut(), true);
        self.after_edit(UndoKind::Deleting);
    }

    fn delete_word_backward(&mut self) {
        images::delete_word(self.display.editor_mut(), false);
        self.after_edit(UndoKind::Deleting);
    }

    fn delete_word_forward(&mut self) {
        images::delete_word(self.display.editor_mut(), true);
        self.after_edit(UndoKind::Deleting);
    }

    /// Code blocks, tables, rules, and images have no styled text to type.
    fn can_style_typed_text(&self) -> bool {
        let editor = self.display.editor();
        !matches!(
            editor.current_block_type(),
            BlockType::CodeBlock { .. } | BlockType::Table { .. } | BlockType::HorizontalRule
        ) && images::image_around_cursor(editor).is_none()
    }

    /// The style that was switched on or off for the text typed next.
    fn pending_style(&self) -> Option<TextStyle> {
        let (position, style) = self.typing_style.as_ref()?;
        (!self.has_selection() && *position == self.display.editor().cursor()).then_some(*style)
    }

    /// Switch a style on or off for the text typed next.
    fn toggle_typing_style(&mut self, style: InlineStyle) {
        if !self.can_style_typed_text() {
            self.status("This text cannot be formatted");
            return;
        }
        let editor = self.display.editor();
        let cursor = editor.cursor();
        let mut typing = self.pending_style().unwrap_or_else(|| {
            let content = tree_walk::leaf_inline(editor.document(), &cursor.path);
            style_at(&content, cursor.offset, editor.cursor_affinity())
        });
        let flag = match style {
            InlineStyle::Bold => &mut typing.bold,
            InlineStyle::Italic => &mut typing.italic,
            InlineStyle::Underline => &mut typing.underline,
            InlineStyle::Code => &mut typing.code,
            InlineStyle::Highlight => &mut typing.highlight,
            InlineStyle::Strike => &mut typing.strikethrough,
            InlineStyle::None => {
                self.typing_style = Some((cursor, TextStyle::plain()));
                return;
            }
            InlineStyle::Link | InlineStyle::Footnote => return,
        };
        *flag = !*flag;
        self.typing_style = Some((cursor, typing));
    }

    fn apply_inline_style(&mut self, style: InlineStyle) {
        if !self.has_selection() {
            self.toggle_typing_style(style);
            return;
        }
        if images::image_around_cursor(self.display.editor()).is_some() {
            self.status("This text cannot be formatted");
            return;
        }
        let editor = self.display.editor_mut();
        let result = match style {
            InlineStyle::Bold => editor.toggle_bold(),
            InlineStyle::Italic => editor.toggle_italic(),
            InlineStyle::Underline => editor.toggle_underline(),
            InlineStyle::Code => editor.toggle_code(),
            InlineStyle::Highlight => editor.toggle_highlight(),
            InlineStyle::Strike => editor.toggle_strikethrough(),
            InlineStyle::None => editor.clear_formatting(),
            InlineStyle::Link | InlineStyle::Footnote => Ok(()),
        };
        if result.is_ok() {
            self.after_edit(UndoKind::Other);
        }
    }

    fn set_paragraph_type(&mut self, pt: ParagraphType) {
        if self.display.editor().selected_container().is_some() {
            if let Some(kind) = container_kind(pt)
                && self.display.editor_mut().convert_selected_container(kind)
            {
                self.after_edit(UndoKind::Other);
            }
            return;
        }
        let block = match pt {
            ParagraphType::Text => BlockType::Paragraph,
            ParagraphType::Header1 => BlockType::Heading { level: 1 },
            ParagraphType::Header2 => BlockType::Heading { level: 2 },
            ParagraphType::Header3 => BlockType::Heading { level: 3 },
            ParagraphType::Header4 => BlockType::Heading { level: 4 },
            ParagraphType::Header5 => BlockType::Heading { level: 5 },
            ParagraphType::Header6 => BlockType::Heading { level: 6 },
            ParagraphType::Quote => BlockType::BlockQuote,
            ParagraphType::Alert => BlockType::Alert {
                kind: AlertKind::Note,
            },
            ParagraphType::CodeBlock => BlockType::CodeBlock { language: None },
            ParagraphType::OrderedList => BlockType::ListItem {
                ordered: true,
                number: None,
                checkbox: None,
                depth: 0,
            },
            ParagraphType::UnorderedList => BlockType::ListItem {
                ordered: false,
                number: None,
                checkbox: None,
                depth: 0,
            },
            ParagraphType::Checklist => BlockType::ListItem {
                ordered: false,
                number: None,
                checkbox: Some(false),
                depth: 0,
            },
            // The cursor's paragraph becomes the first item's *term*; the engine
            // wraps the whole selected range into one `<dl>`.
            ParagraphType::DefinitionList => BlockType::DefinitionTerm { depth: 0 },
            // None of these is reachable as a paragraph *type*: a table has no inline
            // form to convert text into, a rule holds no text at all (it is inserted
            // as its own block from the Insert menu instead), and a footnote has a
            // dialog.
            ParagraphType::Table | ParagraphType::HorizontalRule | ParagraphType::Footnote => {
                return;
            }
        };
        if self.display.editor_mut().set_block_type(block).is_ok() {
            self.after_edit(UndoKind::Other);
        }
    }

    fn indent(&mut self) {
        if self.display.editor_mut().indent().is_ok() {
            self.after_edit(UndoKind::Other);
        }
    }

    fn unindent(&mut self) {
        if self.display.editor_mut().outdent().is_ok() {
            self.after_edit(UndoKind::Other);
        }
    }

    /// Move the paragraph at the cursor, or all the selected ones.
    fn move_paragraphs(&mut self, up: bool) {
        let editor = self.display.editor_mut();
        // The engine moves just the paragraph at the cursor if it can't move all
        // the selected ones, and drops the selection. Take that back.
        let selection = editor.selection().filter(|(a, b)| a.path != b.path);
        let before = selection.map(|selection| (selection, editor.document().clone()));
        let moved = if up {
            editor.move_blocks_up()
        } else {
            editor.move_blocks_down()
        };
        if !matches!(moved, Ok(true)) {
            return;
        }
        if let Some(((start, end), document)) = before
            && editor.selection().is_none()
        {
            *editor.document_mut() = document;
            editor.after_external_change();
            editor.set_cursor(start);
            editor.extend_selection_to(end);
            self.status("Cannot move the selected paragraphs");
            return;
        }
        self.after_edit(UndoKind::Other);
    }

    fn toggle_checklist_item(&mut self) {
        if self.display.editor_mut().toggle_current_checkmark().is_ok() {
            self.after_edit(UndoKind::Other);
        }
    }

    fn undo(&mut self) {
        if self.display.editor_mut().undo() {
            self.follow_cursor = true;
            self.update_dirty();
        } else {
            self.status("Nothing to undo");
        }
    }

    fn redo(&mut self) {
        if self.display.editor_mut().redo() {
            self.follow_cursor = true;
            self.update_dirty();
        } else {
            self.status("Nothing to redo");
        }
    }

    // ----- clipboard -------------------------------------------------------

    fn copy_to_system_clipboard(&mut self, text: &str) {
        if self.interactive {
            execute!(io::stdout(), CopyToClipboard::to_clipboard_from(text)).ok();
        }
    }

    fn copy_selection(&mut self) -> bool {
        if !self.has_selection() {
            self.status("Nothing selected");
            return false;
        }
        let text = images::visible_text(&self.display.editor().get_selection_text());
        let mut fragment = self.display.editor().get_selection_document();
        if let Some(fragment) = &mut fragment {
            images::tidy_fragment(fragment);
        }
        self.copy_to_system_clipboard(&text);
        self.clipboard = Some(ClipboardContents { text, fragment });
        self.status("Copied to clipboard");
        true
    }

    fn cut_selection(&mut self) -> bool {
        images::expand_selection(self.display.editor_mut());
        if !self.copy_selection() {
            return false;
        }
        images::delete_character(self.display.editor_mut(), false);
        self.after_edit(UndoKind::Other);
        self.status("Cut to clipboard");
        true
    }

    fn paste_from_clipboard(&mut self) {
        let Some(contents) = &self.clipboard else {
            self.status("Nothing to paste — use the terminal's paste shortcut instead");
            return;
        };
        let editor = self.display.editor_mut();
        if !images::delete_selection(editor) && editor.selection().is_some() {
            let _ = editor.delete_selection();
        }
        if images::image_around_cursor(editor).is_some() {
            let _ = editor.insert_text(&images::alt_text(&contents.text));
            self.after_edit(UndoKind::Other);
            return;
        }
        let _ = match (&contents.fragment, editor.current_block_type()) {
            // Code holds nothing but text.
            (None, _) | (_, BlockType::CodeBlock { .. }) => editor.insert_text(&contents.text),
            (Some(fragment), BlockType::Heading { .. }) => {
                paste_into_heading(editor, fragment.clone())
            }
            (Some(fragment), _) => editor.insert_document(fragment),
        };
        self.after_edit(UndoKind::Other);
    }

    /// Insert text pasted through the terminal.
    fn paste_text(&mut self, text: &str) {
        if self.explain_read_only() {
            return;
        }
        // Many terminals send a carriage return for every line break.
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let editor = self.display.editor_mut();
        if !images::delete_selection(editor) && editor.selection().is_some() {
            let _ = editor.delete_selection();
        }
        if images::image_around_cursor(editor).is_some() {
            let _ = editor.insert_text(&images::alt_text(&text));
        } else if matches!(editor.current_block_type(), BlockType::CodeBlock { .. }) {
            let _ = editor.insert_text(&text);
        } else {
            for (index, paragraph) in split_at_blank_lines(&text).into_iter().enumerate() {
                // An empty paragraph is as good as a new one.
                if index > 0
                    && tree_walk::leaf_text_len(editor.document(), &editor.cursor().path) > 0
                {
                    let _ = editor.insert_newline();
                }
                if !paragraph.is_empty() {
                    let _ = editor.insert_text(paragraph);
                }
            }
        }
        self.after_edit(UndoKind::Other);
    }

    // ----- cursor movement -------------------------------------------------

    fn move_horizontal(&mut self, right: bool, word: bool, extend: bool) {
        self.follow_cursor = true;
        let mut cursor = self.display.cursor_mut();
        if !word
            && !extend
            && let Some((a, b)) = cursor.selection()
            && a != b
        {
            cursor.set_cursor(if right { a.max(b) } else { a.min(b) });
            return;
        }
        match (right, word, extend) {
            (true, false, false) => cursor.move_cursor_right(),
            (true, false, true) => cursor.move_cursor_right_extend(),
            (false, false, false) => cursor.move_cursor_left(),
            (false, false, true) => cursor.move_cursor_left_extend(),
            (true, true, false) => cursor.move_word_right(),
            (true, true, true) => cursor.move_word_right_extend(),
            (false, true, false) => cursor.move_word_left(),
            (false, true, true) => cursor.move_word_left_extend(),
        }
    }

    fn move_vertical(&mut self, down: bool, extend: bool) {
        self.with_ctx(|d, ctx| {
            if down {
                d.move_cursor_visual_down(extend, ctx);
            } else {
                d.move_cursor_visual_up(extend, ctx);
            }
        });
        self.follow_cursor = true;
    }

    /// Move the cursor by paragraph, or select the previous or next block if one is selected.
    fn move_paragraph(&mut self, down: bool, extend: bool) {
        let mut cursor = self.display.cursor_mut();
        match (down, extend) {
            (_, false) if cursor.selected_blocks().is_some() => {
                cursor.select_sibling_block(down);
            }
            (true, false) => cursor.move_paragraph_down(),
            (true, true) => cursor.move_paragraph_down_extend(),
            (false, false) => cursor.move_paragraph_up(),
            (false, true) => cursor.move_paragraph_up_extend(),
        }
        self.follow_cursor = true;
    }

    /// Select the block at the cursor, or the one around what is selected.
    fn select_outer(&mut self) {
        if self.display.cursor_mut().select_parent_block() {
            // The status bar shows which one it is.
            self.status_message = None;
        } else {
            self.status("There is nothing around this block");
        }
    }

    /// Go back to where [`Self::select_outer`] came from.
    fn select_inner(&mut self) {
        if self.display.cursor_mut().select_child_block() {
            self.status_message = None;
        }
    }

    fn move_line_start(&mut self, extend: bool) {
        self.with_ctx(|d, ctx| d.move_cursor_visual_line_start(extend, ctx));
        self.follow_cursor = true;
    }

    fn move_line_end(&mut self, extend: bool) {
        self.with_ctx(|d, ctx| d.move_cursor_visual_line_end_precise(extend, ctx));
        self.follow_cursor = true;
    }

    fn move_document_edge(&mut self, end: bool, extend: bool) {
        let document = self.display.editor().document();
        let position = if end {
            tree_walk::last_leaf_path(document).map(|path| {
                let len = tree_walk::leaf_text_len(document, &path);
                DocumentPosition::at(path, len)
            })
        } else {
            tree_walk::first_leaf_path(document).map(|path| DocumentPosition::at(path, 0))
        };
        let Some(position) = position else {
            return;
        };
        let mut cursor = self.display.cursor_mut();
        if extend {
            cursor.extend_selection_to(position);
        } else {
            cursor.set_cursor(position);
        }
        self.follow_cursor = true;
    }

    /// Move the cursor and show what follows it.
    fn go_to(&mut self, position: DocumentPosition) {
        if let Some((y, _)) = self.display.position_content_y(&position) {
            let max_scroll = self
                .last_total_lines
                .saturating_sub(self.last_viewport_height) as i32;
            self.display.set_scroll((y - 1).clamp(0, max_scroll));
        }
        self.display.cursor_mut().set_cursor(position);
        self.follow_cursor = true;
    }

    /// List all headings to pick one to go to.
    fn open_outline(&mut self) {
        let editor = self.display.editor();
        let document = editor.document();
        let mut items = Vec::new();
        for info in tree_walk::enumerate_leaves(document) {
            if let BlockType::Heading { level } = tree_walk::leaf_block_type(document, &info) {
                let indent = "  ".repeat(level.saturating_sub(1).into());
                let text = tree_walk::leaf_plain_text(document, &info.path);
                let text = images::visible_text(&text).replace('\n', " ");
                items.push(PickerItem {
                    label: format!("{indent}{text}"),
                    target: PickerTarget::Position(DocumentPosition::at(info.path, 0)),
                });
            }
        }
        if items.is_empty() {
            self.status("There are no headings");
            return;
        }
        // Start with the section the cursor is in.
        let cursor = editor.cursor();
        let current = items.iter().rposition(
            |item| matches!(&item.target, PickerTarget::Position(position) if *position <= cursor),
        );
        let outline = PickerState::new("Go to Heading", items);
        self.picker = Some(outline.with_selected(current.unwrap_or(0)));
    }

    fn select_all(&mut self) {
        self.display.cursor_mut().select_all();
        // The cursor is at the end now, but there is no need to go there.
        self.follow_cursor = false;
    }

    fn move_page(&mut self, down: bool, extend: bool) {
        // Classic Pure jumped ~90% of a viewport per Page key, measured in visual
        // rows — so the blank gaps between blocks count toward the distance. The
        // shared engine moves the cursor one *content line* at a time (skipping
        // those gaps), so step content lines until the cursor's content-y has
        // advanced by the target number of rows rather than stepping a fixed
        // count (which would overshoot by the height of every gap crossed).
        let viewport = self.last_viewport_height.max(1);
        let target_rows = (((viewport as f32) * 0.9).round() as i32).max(1);
        self.with_ctx(|d, ctx| {
            let start_y = d.cursor_content_y(ctx).map(|(y, _)| y);
            // Cap iterations defensively: a page can't cross more content lines
            // than it spans rows, so `target_rows` steps is always enough.
            for _ in 0..target_rows.max(1) {
                let before = d.cursor_content_y(ctx).map(|(y, _)| y);
                if down {
                    d.move_cursor_visual_down(extend, ctx);
                } else {
                    d.move_cursor_visual_up(extend, ctx);
                }
                let after = d.cursor_content_y(ctx).map(|(y, _)| y);
                // Stop at the document edge (no further movement)…
                if after == before {
                    break;
                }
                // …or once we've travelled a full page worth of rows.
                if let (Some(s), Some(a)) = (start_y, after)
                    && (a - s).abs() >= target_rows
                {
                    break;
                }
            }
        });
        self.follow_cursor = true;
    }

    fn scroll_by(&mut self, delta: i32) {
        // Clamp to the scrollable range so the wheel/Ctrl+arrows can't push the
        // whole document off the top into empty space (which reads as "scrolling
        // is broken"). `max_scroll` uses the last frame's measured geometry.
        let max_scroll = self
            .last_total_lines
            .saturating_sub(self.last_viewport_height) as i32;
        let next = (self.display.scroll_offset() + delta).clamp(0, max_scroll.max(0));
        self.display.set_scroll(next);
        self.follow_cursor = false;
    }

    // ----- links -----------------------------------------------------------

    fn open_link_dialog(&mut self) {
        if self.at_code_block() {
            // There are no links in code.
            self.open_language_dialog();
            return;
        }
        let editor = self.display.editor();
        if images::image_to_edit(editor).is_some() {
            self.open_image_dialog();
        } else if let Some(((path, index), url)) = self.display.find_link_near_cursor() {
            // Pre-fill the text field with the link's existing label.
            let label = self.display.link_label_near_cursor().unwrap_or_default();
            let label = images::visible_text(&label);
            self.link_edit = Some(LinkEdit::Existing { path, index });
            self.link_dialog = Some(LinkDialogState::new(label, url, true));
        } else if images::image_at_cursor(editor).is_some() {
            self.open_image_dialog();
        } else if self.has_selection() {
            // A link can be around an image, but not start or end in it.
            images::select_whole_images(self.display.editor_mut());
            let text = images::visible_text(&self.display.editor().get_selection_text());
            self.link_edit = Some(LinkEdit::Selection);
            self.link_dialog = Some(LinkDialogState::new(text, String::new(), false));
        } else {
            self.link_edit = Some(LinkEdit::Insert);
            self.link_dialog = Some(LinkDialogState::new(String::new(), String::new(), false));
        }
        self.link_resolver = Some(self.link_resolver());
    }

    /// Edit the image at the cursor, or insert a new one.
    fn open_image_dialog(&mut self) {
        if images::source_format(self.document_format).is_none() {
            self.status("Only Markdown, AsciiDoc, and HTML files can contain images");
            return;
        }
        let editor = self.display.editor();
        if !markup::accepts_units(editor) {
            self.status("There can be no image here");
            return;
        }
        let place = images::image_to_edit(editor).or_else(|| images::image_at_cursor(editor));
        let editing = place.is_some();
        let image = match &place {
            Some(place) => place.image.clone(),
            None => {
                let mut image = Image::default();
                image.alt = images::alt_text(&editor.get_selection_text());
                image
            }
        };
        self.link_dialog = Some(LinkDialogState::new_image(
            image.alt.clone(),
            image.target.clone(),
            editing,
        ));
        self.link_edit = Some(LinkEdit::Image {
            place: place.map(Box::new),
            image,
        });
        self.link_resolver = Some(self.link_resolver());
    }

    fn accept_image(&mut self, place: Option<Box<Place>>, old: Image, alt: String, target: String) {
        let Some(format) = images::source_format(self.document_format) else {
            return;
        };
        let editor = self.display.editor_mut();
        let is_same = old.alt == alt && old.target == target;
        let mut image = old;
        image.alt = alt;
        image.target = target;
        match place {
            Some(place) if !is_same => replace_image(editor, &place, &image, format),
            None if !image.target.is_empty() => {
                images::prepare_insertion(editor);
                markup::insert_units(editor, &image.to_spans(format));
            }
            _ => {}
        }
    }

    fn link_resolver(&self) -> LinkResolver {
        let document = self.display.editor().document();
        let format = self.document_format;
        let text = self.serialize(document).unwrap_or_default();
        let anchors = Anchors::new(format, document, &String::from_utf8_lossy(&text));
        LinkResolver::new(self.file_path.as_deref(), anchors)
    }

    /// Call after every change to the target in the link dialog.
    fn update_link_suggestions(&mut self) {
        if let (Some(dialog), Some(resolver)) = (&mut self.link_dialog, &self.link_resolver) {
            dialog.set_suggestions(resolver.complete(dialog.target()));
        }
    }

    /// List all the links to files and headings that do not exist.
    fn check_links(&mut self) {
        let resolver = self.link_resolver();
        let mut items = Vec::new();
        for link in find_links(self.display.editor().document()) {
            if let Some(problem) = resolver.problem(&link.target) {
                items.push(PickerItem {
                    label: format!("{}: {problem}", link.target),
                    target: PickerTarget::Position(link.position),
                });
            }
        }
        if items.is_empty() {
            self.status("No broken links");
        } else {
            self.picker = Some(PickerState::new("Broken Links", items));
        }
    }

    fn accept_link_dialog(&mut self) {
        let Some(dialog) = self.link_dialog.take() else {
            return;
        };
        let text = dialog.text().to_string();
        let target = dialog.target().to_string();
        let edit = self.link_edit.take();
        let problem = self
            .link_resolver
            .take()
            .and_then(|resolver| resolver.problem(&target));
        let result = match edit {
            Some(LinkEdit::Existing { path, index }) => {
                if target.is_empty() {
                    self.display.editor_mut().remove_link_at(path, index)
                } else {
                    let label = if text.is_empty() {
                        target.clone()
                    } else {
                        text
                    };
                    edit_link(self.display.editor_mut(), path, index, &target, &label)
                }
            }
            Some(LinkEdit::Image { place, image }) => {
                self.accept_image(place, image, text, target);
                Ok(())
            }
            Some(LinkEdit::Selection) => {
                if target.is_empty() {
                    Ok(())
                } else if !text.is_empty()
                    && text == images::visible_text(&self.display.editor().get_selection_text())
                {
                    // Label unchanged from the selection → keep the selected runs
                    // (with their inline styling) and just wrap them in the link.
                    link_selection(self.display.editor_mut(), &target)
                } else {
                    // A custom (or empty) label can't carry the original styling.
                    let label = if text.is_empty() {
                        target.clone()
                    } else {
                        text
                    };
                    self.display
                        .editor_mut()
                        .replace_selection_with_link(&target, &label)
                }
            }
            Some(LinkEdit::Insert) | None => {
                if target.is_empty() {
                    Ok(())
                } else {
                    let label = if text.is_empty() {
                        target.clone()
                    } else {
                        text
                    };
                    self.display
                        .editor_mut()
                        .insert_link_at_cursor(&target, &label)
                }
            }
        };
        if result.is_ok() {
            self.after_edit(UndoKind::Other);
            if let Some(problem) = problem {
                self.status(format!("Broken link: {problem}"));
            }
        }
    }

    fn cancel_link_dialog(&mut self) {
        self.link_dialog = None;
        self.link_resolver = None;
        self.link_edit = None;
    }

    // ----- find and replace ------------------------------------------------

    fn open_find_bar(&mut self) {
        let (last_term, replacement) = self.last_find.clone();
        let selected = images::visible_text(&self.display.editor().get_selection_text());
        let term = if selected.is_empty() || selected.contains('\n') {
            last_term
        } else {
            selected
        };
        self.find_bar = Some(FindBar {
            term: TextField::new(term),
            replacement: TextField::new(replacement),
            replacing: false,
            matches: Vec::new(),
            current: None,
        });
        self.update_find_matches();
    }

    fn close_find_bar(&mut self) {
        if let Some(bar) = self.find_bar.take() {
            self.last_find = (
                bar.term.text().to_string(),
                bar.replacement.text().to_string(),
            );
        }
    }

    /// Search again after the term or the document changed, and select the first
    /// match that isn't in front of the cursor or selection.
    fn update_find_matches(&mut self) {
        let editor = self.display.editor();
        let from = match editor.selection() {
            Some((a, b)) => a.min(b),
            None => editor.cursor(),
        };
        self.update_find_matches_from((from.path, None, from.offset));
    }

    /// Search again, and select the first match that isn't in front of `from`.
    fn update_find_matches_from(&mut self, from: find::Place) {
        let Some(bar) = &mut self.find_bar else {
            return;
        };
        bar.matches = find::find(self.display.editor().document(), bar.term.text());
        let next = bar.matches.iter().position(|found| found.place() >= from);
        bar.current = next.or((!bar.matches.is_empty()).then_some(0));
        if bar.current.is_some() {
            self.show_current_match();
        } else {
            let (path, _, offset) = from;
            let position = DocumentPosition::at(path, offset);
            self.display.cursor_mut().set_cursor(position);
        }
    }

    /// Select the current match in the document.
    fn show_current_match(&mut self) {
        let Some(bar) = &self.find_bar else {
            return;
        };
        let Some(found) = bar.current.and_then(|index| bar.matches.get(index)) else {
            return;
        };
        let mut cursor = self.display.cursor_mut();
        cursor.set_cursor(DocumentPosition::at(found.path.clone(), found.range.start));
        if !found.range.is_empty() {
            cursor.extend_selection_to(DocumentPosition::at(found.path.clone(), found.range.end));
        }
        self.follow_cursor = true;
    }

    fn move_to_match(&mut self, forward: bool) {
        if let Some(bar) = &mut self.find_bar
            && let Some(current) = bar.current
        {
            let count = bar.matches.len();
            let step = if forward { 1 } else { count - 1 };
            bar.current = Some((current + step) % count);
            self.show_current_match();
        }
    }

    /// Go to the next or previous match without the find bar.
    fn find_again(&mut self, forward: bool) {
        if self.last_find.0.is_empty() {
            self.open_find_bar();
            return;
        }
        let selection = self.display.editor().selection();
        self.display.cursor_mut().clear_selection();
        let mut bar = FindBar {
            term: TextField::new(self.last_find.0.clone()),
            replacement: TextField::new(self.last_find.1.clone()),
            replacing: false,
            matches: find::find(self.display.editor().document(), &self.last_find.0),
            current: None,
        };
        // The cursor is at the end of a match that is selected already.
        let cursor = self.display.editor().cursor();
        let start = match selection {
            Some((a, b)) => a.min(b),
            None => cursor.clone(),
        };
        let count = bar.matches.len();
        let position =
            |found: &find::Match| DocumentPosition::at(found.path.clone(), found.range.start);
        bar.current = if forward {
            let in_table =
                |found: &&find::Match| found.range.is_empty() && found.path == cursor.path;
            let next = bar
                .matches
                .iter()
                .position(|found| position(found) >= cursor && !in_table(&found));
            next.or((count > 0).then_some(0))
        } else {
            let previous = bar
                .matches
                .iter()
                .rposition(|found| position(found) < start);
            previous.or(count.checked_sub(1))
        };
        let summary = bar.summary();
        self.find_bar = Some(bar);
        self.show_current_match();
        self.find_bar = None;
        self.status(format!("“{}”: {summary}", self.last_find.0));
    }

    /// Replace the current match, and go to the next one.
    fn replace_match(&mut self) {
        let Some(bar) = &self.find_bar else {
            return;
        };
        let Some(found) = bar
            .current
            .and_then(|index| bar.matches.get(index))
            .cloned()
        else {
            return;
        };
        if !found.replaceable {
            self.move_to_match(true);
            return;
        }
        let text = bar.replacement.text().to_string();
        let (path, cell, start) = found.place();
        let end = start + text.len();
        let editor = self.display.editor_mut();
        // Undoing it selects the match again.
        editor.commit_undo_step(UndoKind::Other, Instant::now());
        find::replace(editor, std::slice::from_ref(&found), &text);
        let offset = if cell.is_some() { 0 } else { end };
        editor.set_cursor(DocumentPosition::at(path.clone(), offset));
        self.after_edit(UndoKind::Other);
        self.update_find_matches_from((path, cell, end));
    }

    fn replace_all_matches(&mut self) {
        let Some(bar) = &self.find_bar else {
            return;
        };
        let editor = self.display.editor_mut();
        editor.commit_undo_step(UndoKind::Other, Instant::now());
        let count = find::replace(editor, &bar.matches, bar.replacement.text());
        let skipped = bar.matches.len() - count;
        editor.clear_selection();
        self.after_edit(UndoKind::Other);
        self.close_find_bar();
        self.status(match skipped {
            0 => format!("Replaced {count}"),
            _ => format!("Replaced {count}, but not {skipped} in markup"),
        });
    }

    fn render_find_bar(&self, frame: &mut Frame, area: Rect) {
        let Some(bar) = &self.find_bar else {
            return;
        };
        let style = self.theme.menu_style();
        let hint_style = style.patch(self.theme.menu_disabled_style());
        let hint = if bar.replacing {
            "Enter: replace  ^R: all  ^N/^P: next/prev  Esc: close"
        } else {
            "^N/^P: next/previous   Tab: replace   Esc: close"
        };
        let rows = [
            ("Find: ", &bar.term, bar.summary(), !bar.replacing),
            (
                "Replace: ",
                &bar.replacement,
                hint.to_string(),
                bar.replacing,
            ),
        ];
        for (y, (label, field, info, focused)) in (area.y..area.bottom()).zip(rows) {
            const LABEL_WIDTH: u16 = 10;
            let row = Rect::new(area.x, y, area.width, 1);
            frame.render_widget(Clear, row);
            frame.render_widget(Paragraph::new(format!(" {label}")).style(hint_style), row);
            let info_width = info.chars().count() as u16 + 1;
            let field_area = Rect::new(
                area.x + LABEL_WIDTH,
                y,
                area.width.saturating_sub(LABEL_WIDTH + info_width + 1),
                1,
            )
            .intersection(row);
            // Without enough space, what is typed is more important.
            let (field_area, show_info) = if field_area.width < 12 {
                let wide = Rect::new(field_area.x, y, area.width.saturating_sub(LABEL_WIDTH), 1);
                (wide.intersection(row), false)
            } else {
                (field_area, true)
            };
            let caret = Line::from(field.before_cursor()).width() as u16;
            let scroll = (caret + 1).saturating_sub(field_area.width);
            frame.render_widget(
                Paragraph::new(field.text())
                    .style(style)
                    .scroll((0, scroll)),
                field_area,
            );
            if show_info {
                let info_area = Rect::new(area.right() - info_width, y, info_width, 1);
                frame.render_widget(Paragraph::new(info).style(hint_style), info_area);
            }
            if focused {
                let x = (field_area.x + caret - scroll).min(row.right().saturating_sub(1));
                frame.set_cursor_position(Position::new(x, y));
            }
        }
    }

    fn handle_find_key(&mut self, key: KeyEvent) {
        let Some(bar) = &mut self.find_bar else {
            return;
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let before = bar.term.text().to_string();
        match key.code {
            KeyCode::Esc => return self.close_find_bar(),
            KeyCode::Char('r') if ctrl => return self.replace_all_matches(),
            KeyCode::Enter if bar.replacing => return self.replace_match(),
            KeyCode::Enter | KeyCode::F(3) => return self.move_to_match(!shift),
            KeyCode::Char('f' | 'n') if ctrl => return self.move_to_match(true),
            KeyCode::Char('p') if ctrl => return self.move_to_match(false),
            // Terminals disagree on whether Shift changes the letter.
            KeyCode::Char('g' | 'G') if ctrl => return self.move_to_match(!shift),
            KeyCode::Char('z' | 'Z') if ctrl => {
                if shift {
                    self.redo();
                } else {
                    self.undo();
                }
                return self.update_find_matches();
            }
            KeyCode::Char('y') if ctrl => {
                self.redo();
                return self.update_find_matches();
            }
            KeyCode::Down => return self.move_to_match(true),
            KeyCode::Up => return self.move_to_match(false),
            KeyCode::Tab | KeyCode::BackTab => bar.replacing = !bar.replacing,
            KeyCode::Char('a') if ctrl => bar.focused().move_start(),
            KeyCode::Char('e') if ctrl => bar.focused().move_end(),
            KeyCode::Char('w') if ctrl => bar.focused().delete_word_backward(),
            KeyCode::Char(ch) if !ctrl => bar.focused().insert_str(ch.encode_utf8(&mut [0; 4])),
            KeyCode::Left => bar.focused().move_left(),
            KeyCode::Right => bar.focused().move_right(),
            KeyCode::Home => bar.focused().move_start(),
            KeyCode::End => bar.focused().move_end(),
            KeyCode::Backspace => bar.focused().backspace(),
            KeyCode::Delete => bar.focused().delete(),
            _ => {}
        }
        if bar.term.text() != before {
            self.update_find_matches();
        }
    }

    // ----- document properties ---------------------------------------------

    fn open_properties_dialog(&mut self) {
        let format = self.document_format;
        if !properties::are_supported(format) {
            self.status("Only .md, .adoc, and .html files have properties — use Save As first");
            return;
        }
        let metadata = self.display.editor().document().metadata.as_ref();
        self.properties_dialog = Some(PropertiesDialog::new(metadata, format));
    }

    fn apply_properties(&mut self) {
        let Some(dialog) = &self.properties_dialog else {
            return;
        };
        let mut document = self.display.editor().document().clone();
        let result = dialog.metadata().and_then(|metadata| {
            document.metadata = metadata;
            // Complain now rather than when the document is saved.
            self.serialize(&document).map_err(|error| error.to_string())
        });
        if let Err(error) = result {
            if let Some(dialog) = &mut self.properties_dialog {
                dialog.error = Some(error);
            }
            return;
        }
        self.properties_dialog = None;
        let current = &mut self.display.editor_mut().document_mut().metadata;
        let is_empty = |metadata: &Option<_>| metadata.as_ref().is_none_or(Metadata::is_empty);
        if *current != document.metadata && !(is_empty(current) && is_empty(&document.metadata)) {
            *current = document.metadata;
            self.after_edit(UndoKind::Other);
        }
    }

    // ----- footnotes, alerts, and other markup -----------------------------

    fn apply_markup(&mut self) {
        if let (Some(dialog), Some((path, unit))) =
            (self.markup_dialog.take(), self.markup_edit.take())
        {
            markup::set_source(self.display.editor_mut(), &path, &unit, &dialog.text());
            self.after_edit(UndoKind::Other);
        }
    }

    /// Call after another document was opened.
    fn find_unused_footnotes(&mut self) {
        self.unused_footnotes = rutle::footnotes::unused(self.display.editor().document());
    }

    /// Edit the footnote at the cursor, or a new one.
    fn open_footnote_dialog(&mut self) {
        let format = self.document_format;
        // The other formats save footnotes as paragraphs.
        if !matches!(
            format,
            DocumentFormat::Markdown | DocumentFormat::AsciiDoc | DocumentFormat::Html
        ) {
            self.status("Footnotes are only possible in Markdown, AsciiDoc, and HTML files");
            return;
        }
        let editor = self.display.editor();
        if !markup::accepts_units(editor) {
            self.status("There can be no footnote here");
            return;
        }
        let unit = markup::unit_at_cursor(editor).filter(|_| editor.selection().is_none());
        let document = editor.document();
        let label = unit.as_ref().and_then(|unit| unit.footnote.clone());
        self.markup_edit = unit
            .filter(|_| label.is_some())
            .map(|unit| (editor.cursor().path, unit));
        let label = label.unwrap_or_else(|| rutle::footnotes::next_label(document));
        let footnote = Footnote::of(document, &label, format);
        let mut dialog = MarkupDialog::new(&footnote.text);
        dialog.move_line_end();
        self.markup_dialog = Some(dialog);
        self.footnote_edit = Some(footnote);
    }

    /// Whether the markup dialog has a footnote without line breaks, as most are.
    fn is_single_line_footnote(&self) -> bool {
        let footnote = self.footnote_edit.as_ref();
        footnote.is_some_and(|footnote| !footnote.text.contains('\n'))
    }

    fn apply_footnote(&mut self) {
        let (Some(dialog), Some(old)) = (&self.markup_dialog, &self.footnote_edit) else {
            return;
        };
        let mut footnote = old.clone();
        footnote.text = dialog.text().trim().to_string();
        if footnote == *old {
            self.close_markup_dialog();
            return;
        }
        let editor = self.display.editor_mut();
        let content = if footnote.text.is_empty() {
            None
        } else if let Some(content) = footnote.parse(editor.document()) {
            Some(content)
        } else {
            self.status("This text is not possible in a footnote");
            return;
        };
        match (content, self.markup_edit.take()) {
            (Some(content), edit) => {
                let mut content = Document::new().with_paragraphs(content);
                images::add_marks(&mut content);
                if edit.is_none() {
                    images::prepare_insertion(editor);
                    let reference = tdoc::Span::new_footnote(&footnote.label);
                    markup::insert_units(editor, &[reference]);
                }
                let document = editor.document_mut();
                rutle::footnotes::set_content(document, &footnote.label, content.paragraphs);
                editor.after_external_change();
            }
            (None, Some((path, unit))) => {
                markup::replace_unit(editor, &path, &unit.range, None);
            }
            (None, None) => {}
        }
        self.close_markup_dialog();
        self.after_edit(UndoKind::Other);
    }

    fn close_markup_dialog(&mut self) {
        self.markup_dialog = None;
        self.markup_edit = None;
        self.footnote_edit = None;
    }

    fn open_alert_menu(&mut self) {
        // The other formats save alerts as quotes that start with the title.
        if !matches!(
            self.document_format,
            DocumentFormat::Markdown | DocumentFormat::AsciiDoc | DocumentFormat::Html
        ) {
            self.status("Alerts are only possible in Markdown, AsciiDoc, and HTML files");
            return;
        }
        if !markup::accepts_units(self.display.editor()) {
            self.status("There can be no alert here");
            return;
        }
        let current = self.display.editor().cursor_alert().cloned();
        let mut entries = vec![MenuEntry::Section("Alert")];
        let key = |label: &str| {
            MenuShortcut::new(label.to_ascii_lowercase().chars().next().unwrap_or(' '))
        };
        for kind in markup::ALERTS {
            let is_current = current
                .as_ref()
                .is_some_and(|current| current.title() == kind);
            entries.push(MenuEntry::Item(if is_current {
                MenuItem::disabled_with_shortcut(kind, key(kind))
            } else {
                MenuItem::enabled_with_shortcut(kind, MenuAction::SetAlert(kind), key(kind))
            }));
        }
        self.context_menu = Some(ContextMenuState::new(entries));
    }

    fn set_alert(&mut self, kind: &str) {
        let editor = self.display.editor_mut();
        markup::set_alert(editor, kind);
        self.after_edit(UndoKind::Other);
    }

    /// Edit the source of the markup at the cursor.
    fn edit_markup(&mut self) {
        let editor = self.display.editor();
        let place = images::image_to_edit(editor).or_else(|| images::image_at_cursor(editor));
        if place.is_some() {
            self.open_image_dialog();
            return;
        }
        let editor = self.display.editor();
        let Some(unit) = markup::unit_at_cursor(editor) else {
            self.status("There is no markup at the cursor");
            return;
        };
        if unit.footnote.is_some() {
            self.open_footnote_dialog();
            return;
        }
        self.markup_dialog = Some(MarkupDialog::new(&unit.source));
        self.markup_edit = Some((editor.cursor().path, unit));
    }

    // ----- code blocks -----------------------------------------------------

    fn at_code_block(&self) -> bool {
        let editor = self.display.editor();
        let path = editor.cursor().path;
        tree_walk::enumerate_leaves(editor.document())
            .iter()
            .any(|leaf| leaf.path == path && matches!(leaf.kind, ParaKind::CodeBlock { .. }))
    }

    fn open_language_dialog(&mut self) {
        if !self.at_code_block() {
            self.status("There is no code block at the cursor");
            return;
        }
        if matches!(
            self.document_format,
            DocumentFormat::Ftml | DocumentFormat::Gemini
        ) {
            self.status("Only Markdown and HTML files have a language for code");
            return;
        }
        let language = self.display.editor().code_language().unwrap_or_default();
        self.language_dialog = Some(TextField::new(language.to_string()));
    }

    fn handle_language_key(&mut self, key: KeyEvent) {
        let Some(field) = &mut self.language_dialog else {
            return;
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => self.language_dialog = None,
            KeyCode::Enter => {
                let new = field.text().trim().to_string();
                self.language_dialog = None;
                let editor = self.display.editor_mut();
                if editor.code_language().unwrap_or_default() != new
                    && editor.set_code_language(Some(&new)).is_ok()
                {
                    self.after_edit(UndoKind::Other);
                }
            }
            KeyCode::Char('w') if ctrl => field.delete_word_backward(),
            KeyCode::Char('a') if ctrl => field.move_start(),
            KeyCode::Char('e') if ctrl => field.move_end(),
            KeyCode::Char(ch) if !ctrl => field.insert_str(ch.encode_utf8(&mut [0; 4])),
            KeyCode::Backspace => field.backspace(),
            KeyCode::Delete => field.delete(),
            KeyCode::Left => field.move_left(),
            KeyCode::Right => field.move_right(),
            KeyCode::Home => field.move_start(),
            KeyCode::End => field.move_end(),
            _ => {}
        }
    }

    fn render_language_dialog(&self, frame: &mut Frame, area: Rect) {
        let Some(field) = &self.language_dialog else {
            return;
        };
        let (width, height) = (44.min(area.width), 4.min(area.height));
        let popup_area = Rect::new(
            area.x + (area.width - width) / 2,
            area.y + (area.height - height) / 2,
            width,
            height,
        );
        let popup_style = self.theme.menu_style();
        let block = Block::default()
            .title("Code Language")
            .borders(Borders::ALL)
            .style(popup_style)
            .border_style(Style::default().fg(Color::Gray));
        let inner = block.inner(popup_area);
        frame.render_widget(Clear, popup_area);
        frame.render_widget(block, popup_area);
        if inner.height < 2 || inner.width < 2 {
            return;
        }

        let caret = Line::from(field.before_cursor()).width() as u16;
        let scroll = (caret + 1).saturating_sub(inner.width);
        frame.render_widget(
            Paragraph::new(field.text())
                .style(self.theme.menu_selected_style())
                .scroll((0, scroll)),
            Rect::new(inner.x, inner.y, inner.width, 1),
        );
        frame.set_cursor_position(Position::new(inner.x + caret - scroll, inner.y));
        frame.render_widget(
            Paragraph::new("Enter: apply   Esc: cancel")
                .style(popup_style.patch(self.theme.menu_disabled_style())),
            Rect::new(inner.x, inner.bottom() - 1, inner.width, 1),
        );
    }

    // ----- tables ----------------------------------------------------------

    /// Edit the table at the cursor, or insert a new one.
    fn open_table_dialog(&mut self) {
        let path = self.display.editor().cursor().path;
        let is_table = self.at_table();
        let rows = is_table
            .then(|| table_rows(self.display.editor_mut().document_mut(), &path))
            .flatten();
        self.table_dialog = Some(match rows {
            Some(rows) => TableDialog::edit(path, rows),
            None => TableDialog::insert(),
        });
    }

    /// The first and last row of the locked block the cursor is on.
    fn locked_rows_at_cursor(&self) -> Option<(i32, i32)> {
        let document = self.display.editor().document();
        let path = &self.display.editor().cursor().path;
        if !tree_edit::para_at(document, path).is_some_and(tdoc::Paragraph::is_locked) {
            return None;
        }
        let row_of = |offset| {
            let position = DocumentPosition::at(path.clone(), offset);
            let (y, _) = self.display.position_content_y(&position)?;
            Some(self.display.y() + y - self.display.scroll_offset())
        };
        let end = tree_walk::leaf_text_len(document, path);
        Some((row_of(0)?, row_of(end)?))
    }

    fn at_table(&self) -> bool {
        matches!(
            self.display.editor().current_block_type(),
            BlockType::Table { .. }
        )
    }

    /// Text cannot be typed into tables and rules, so say what to do instead.
    /// Returns whether that is the case.
    fn explain_read_only(&mut self) -> bool {
        if self.has_selection() {
            return false;
        }
        let message = match self.display.editor().current_block_type() {
            BlockType::Table { .. } => "Tables are read-only here, press F2 to edit this one",
            BlockType::HorizontalRule => "Press Enter to write below the rule",
            _ => return false,
        };
        self.status(message);
        true
    }

    fn apply_table_dialog(&mut self) {
        let Some(dialog) = self.table_dialog.take() else {
            return;
        };
        let rows = dialog.rows();
        let editor = self.display.editor_mut();
        let path = match dialog.path {
            Some(path) => {
                if let Some(table) = table_rows(editor.document_mut(), &path) {
                    *table = rows;
                }
                path
            }
            None => {
                let cursor = editor.cursor();
                let index = match cursor.path.segments().first() {
                    Some(PathSegment::Paragraph(index)) => *index,
                    _ => 0,
                };
                let table = tdoc::Paragraph::new_table().with_rows(rows);
                let document = editor.document_mut();
                let path = &cursor.path;
                let at_start = cursor.offset == 0
                    && tree_walk::leaf_spans(document, path).is_some()
                    && tree_walk::prev_leaf_path(document, path).is_none_or(|previous| {
                        previous.segments().first() != path.segments().first()
                    });
                // Lists and quotes are not split.
                if path.segments().len() == 1
                    && (1..tree_walk::leaf_text_len(document, path)).contains(&cursor.offset)
                {
                    tree_edit::split_leaf(document, path, cursor.offset);
                }
                let paragraphs = &mut document.paragraphs;
                let index = match paragraphs.get_mut(index) {
                    // Take the place of an empty paragraph.
                    Some(tdoc::Paragraph::Text { content }) if content.is_empty() => {
                        paragraphs[index] = table;
                        index
                    }
                    Some(_) => {
                        let index = if at_start { index } else { index + 1 };
                        paragraphs.insert(index, table);
                        index
                    }
                    None => {
                        paragraphs.push(table);
                        paragraphs.len() - 1
                    }
                };
                TreePath::root(index)
            }
        };
        editor.after_external_change();
        editor.set_cursor(DocumentPosition::at(path, 0));
        self.after_edit(UndoKind::Other);
    }

    fn render_table_dialog(&self, frame: &mut Frame, area: Rect) {
        const MAX_COLUMN_WIDTH: usize = 24;
        let Some(dialog) = &self.table_dialog else {
            return;
        };
        let width = 76.min(area.width);
        let height = (area.height * 2 / 3).max(9).min(area.height);
        let popup_area = Rect::new(
            area.x + (area.width - width) / 2,
            area.y + (area.height - height) / 2,
            width,
            height,
        );
        let popup_style = self.theme.menu_style();
        let title = if dialog.path.is_some() {
            "Edit Table"
        } else {
            "Insert Table"
        };
        let alignment = match dialog.alignment(dialog.selected().1) {
            None => "",
            Some(Alignment::Left) => "Column: left",
            Some(Alignment::Center) => "Column: center",
            Some(Alignment::Right) => "Column: right",
        };
        let block = Block::default()
            .title(title)
            .title(Line::from(alignment).right_aligned())
            .borders(Borders::ALL)
            .style(popup_style)
            .border_style(Style::default().fg(Color::Gray));
        let inner = block.inner(popup_area);
        frame.render_widget(Clear, popup_area);
        frame.render_widget(block, popup_area);
        if inner.height < 5 || inner.width < 10 {
            return;
        }

        // The cells, with the selected one always visible.
        let grid = Rect::new(inner.x, inner.y, inner.width, inner.height - 4);
        let (selected_row, selected_column) = dialog.selected();
        let sources: Vec<Vec<&str>> = dialog.sources().collect();
        let widths: Vec<usize> = (0..sources[0].len())
            .map(|column| {
                let cells = sources.iter().map(|row| Line::from(row[column]).width());
                cells.max().unwrap_or(0).clamp(5, MAX_COLUMN_WIDTH) + 2
            })
            .collect();
        let end: usize = widths[..=selected_column].iter().map(|w| w + 1).sum();
        let scroll_x = end.saturating_sub(grid.width as usize) as u16;
        let scroll_y = (selected_row as u16 + 1).saturating_sub(grid.height);
        let lines: Vec<Line> = sources
            .iter()
            .enumerate()
            .map(|(row, cells)| {
                let mut spans = Vec::new();
                for (column, source) in cells.iter().enumerate() {
                    let mut style = popup_style;
                    if dialog.is_header(row) {
                        style = style.add_modifier(Modifier::BOLD);
                    }
                    if (row, column) == (selected_row, selected_column) {
                        style = self.theme.menu_selected_style();
                    }
                    spans.push(Span::styled(
                        fit_cell(source, widths[column], dialog.alignment(column)),
                        style,
                    ));
                    spans.push(Span::styled("│", self.theme.menu_disabled_style()));
                }
                Line::from(spans)
            })
            .collect();
        frame.render_widget(
            Paragraph::new(lines)
                .style(popup_style)
                .scroll((scroll_y, scroll_x)),
            grid,
        );

        const LABEL: &str = "Cell: ";
        let label_width = LABEL.len() as u16;
        let field_row = Rect::new(inner.x, inner.bottom() - 3, inner.width, 1);
        frame.render_widget(Paragraph::new(LABEL).style(popup_style), field_row);
        let field_area = Rect::new(
            inner.x + label_width,
            field_row.y,
            inner.width - label_width,
            1,
        );
        let caret = Line::from(dialog.field.before_cursor()).width() as u16;
        let scroll = (caret + 1).saturating_sub(field_area.width);
        frame.render_widget(
            Paragraph::new(dialog.field.text())
                .style(popup_style.add_modifier(Modifier::UNDERLINED))
                .scroll((0, scroll)),
            field_area,
        );
        frame.set_cursor_position(Position::new(field_area.x + caret - scroll, field_area.y));

        let hints = [
            "Alt+Arrows: add row/column   Ctrl+D/Ctrl+K: delete row/column",
            "Tab, Up/Down: other cell   Ctrl+L: align   Ctrl+S: apply   Esc: cancel",
        ];
        frame.render_widget(
            Paragraph::new(hints.map(Line::from).to_vec())
                .style(popup_style.patch(self.theme.menu_disabled_style())),
            Rect::new(inner.x, inner.bottom() - 2, inner.width, 2),
        );
    }

    fn handle_table_key(&mut self, key: KeyEvent) {
        let Some(dialog) = &mut self.table_dialog else {
            return;
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::Esc => {
                self.table_dialog = None;
                return;
            }
            KeyCode::Char('s') if ctrl => return self.apply_table_dialog(),
            KeyCode::Up if alt => return dialog.add_row(false),
            KeyCode::Down if alt => return dialog.add_row(true),
            KeyCode::Left if alt => return dialog.add_column(false),
            KeyCode::Right if alt => return dialog.add_column(true),
            KeyCode::Char('d') if ctrl => return dialog.remove_row(),
            KeyCode::Char('k') if ctrl => return dialog.remove_column(),
            KeyCode::Char('l') if ctrl => {
                // The other formats don't save it.
                if self.document_format == DocumentFormat::Markdown {
                    dialog.cycle_alignment();
                } else {
                    self.status("Columns can only be aligned in Markdown files");
                }
                return;
            }
            KeyCode::Tab => return dialog.next_cell(),
            KeyCode::BackTab => return dialog.previous_cell(),
            KeyCode::Up => return dialog.move_row(-1),
            KeyCode::Down | KeyCode::Enter => return dialog.move_row(1),
            KeyCode::Char('a') if ctrl => dialog.field.move_start(),
            KeyCode::Char('e') if ctrl => dialog.field.move_end(),
            KeyCode::Char('w') if ctrl => dialog.field.delete_word_backward(),
            KeyCode::Char(ch) if !ctrl && !alt => {
                dialog.field.insert_str(ch.encode_utf8(&mut [0; 4]))
            }
            KeyCode::Left => dialog.field.move_left(),
            KeyCode::Right => dialog.field.move_right(),
            KeyCode::Home => dialog.field.move_start(),
            KeyCode::End => dialog.field.move_end(),
            KeyCode::Backspace => dialog.field.backspace(),
            KeyCode::Delete => dialog.field.delete(),
            _ => {}
        }
        dialog.update_cell();
    }

    // ----- spell checking --------------------------------------------------

    /// Hand over where to remember the languages of documents.
    pub fn set_language_memory(&mut self, memory: LanguageMemory) {
        self.language_memory = Some(memory);
    }

    /// The language picked for this document, now or in another session.
    fn picked_language(&self) -> Option<String> {
        self.spell_language.clone().or_else(|| {
            let path = self.file_path.as_deref()?;
            self.language_memory.as_ref()?.get(path)
        })
    }

    /// The language to check: the one that was picked, or the one the document says it
    /// is in, or the one in the config.
    fn document_language(&self) -> String {
        let configured = &self.config.spell_language;
        self.picked_language()
            .or_else(|| {
                let metadata = self.display.editor().document().metadata.as_ref()?;
                let language = ["lang", "language"]
                    .iter()
                    .find_map(|key| metadata.get(*key)?.as_str())
                    .filter(|language| !language.trim().is_empty())?;
                // The config knows better which kind of English it is.
                let is_general = !language.contains(['-', '_']);
                let is_same = is_general && spell::is_same_language(language, configured);
                (!is_same).then(|| language.to_string())
            })
            .unwrap_or_else(|| configured.clone())
    }

    fn open_language_picker(&mut self) {
        let dictionaries = spell::available_dictionaries(&self.config);
        let current = spell::find_dictionary(&dictionaries, &self.document_language());
        let current = current.and_then(|found| dictionaries.iter().position(|d| d == found));
        let downloads: Vec<PickerItem> = match self.config.dictionary_dir() {
            Some(_) => spell::missing_dictionaries(&self.dictionary_index, &dictionaries)
                .into_iter()
                .map(|dictionary| PickerItem {
                    label: dictionary.label(),
                    target: PickerTarget::Download(dictionary.language.clone()),
                })
                .collect(),
            None => Vec::new(),
        };
        if dictionaries.len() < 2
            && downloads.is_empty()
            && let Some(directory) = self.config.dictionary_dir()
        {
            self.status(format!("Put more in {}", directory.display()));
        }
        if dictionaries.is_empty() && downloads.is_empty() {
            return;
        }
        let items = dictionaries
            .into_iter()
            .map(|dictionary| PickerItem {
                label: dictionary.label(),
                target: PickerTarget::Language(dictionary.language),
            })
            .chain(downloads)
            .collect();
        let mut picker = PickerState::new("Language of the Document", items);
        picker.hint = "Enter: use for this document   Esc: cancel";
        self.picker = Some(picker.with_selected(current.unwrap_or(0)));
    }

    fn set_spell_language(&mut self, language: String) {
        let saved = match (&self.language_memory, &self.file_path) {
            (Some(memory), Some(path)) => memory.set(path, &language),
            _ => Ok(()),
        };
        self.status(match saved {
            Ok(()) => format!("Language: {language}, press F7 to check the spelling"),
            Err(err) => format!("Language: {language}, for this session only — {err}"),
        });
        self.spell_language = Some(language);
    }

    /// Use other dictionaries for download than those Pure knows.
    pub fn set_dictionary_index(&mut self, index: downloads::Index) {
        self.dictionary_index = index;
    }

    /// Ask whether to download the dictionary for a language. Returns `false` if there is
    /// none.
    fn offer_download(&mut self, language: &str) -> bool {
        let dictionary = spell::find_download(&self.dictionary_index, language).cloned();
        let (Some(dictionary), Some(_)) = (dictionary, self.config.dictionary_dir()) else {
            return false;
        };
        if let Some(download) = &self.download {
            self.status(download.status());
            return true;
        }
        self.prompt = Some(PromptState::download(&dictionary));
        self.offered_dictionary = Some(dictionary);
        true
    }

    fn start_download(&mut self) {
        let dictionary = self.offered_dictionary.take();
        if let (Some(dictionary), Some(directory)) = (dictionary, self.config.dictionary_dir()) {
            let url = &self.dictionary_index.base_url;
            let download = Download::start(url, dictionary, &directory);
            self.status(download.status());
            self.download = Some(download);
        }
    }

    #[cfg(all(test, feature = "dictionary-downloads"))]
    pub(crate) fn is_downloading(&self) -> bool {
        self.download.is_some()
    }

    /// Show how far the download is, and use the dictionary when it is there.
    fn update_download(&mut self) {
        let Some(download) = &self.download else {
            return;
        };
        let Some(result) = download.poll() else {
            // Other messages are shown first.
            let is_free = match &self.status_message {
                Some((message, _)) => message.starts_with("Downloading "),
                None => true,
            };
            if is_free {
                self.status(download.status());
            }
            return;
        };
        let Some(download) = self.download.take() else {
            return;
        };
        let RemoteDictionary { language, name, .. } = download.dictionary;
        match result {
            Ok(()) if download.is_for_document => self.set_spell_language(language),
            Ok(()) => self.status(format!("Downloaded {name}")),
            Err(err) => self.status(format!("Cannot download {name}: {err}")),
        }
    }

    /// F7: check the selection, or else the document from the cursor on. This loads the
    /// dictionary on first use.
    fn start_spell_check(&mut self) {
        let language = self.document_language();
        let is_loaded = |checker: &SpellChecker| checker.is_for(&language);
        if !self.spell.as_ref().is_some_and(is_loaded) {
            match SpellChecker::load(&self.config, &language) {
                Ok(mut checker) => {
                    if let Some(previous) = self.spell.take() {
                        checker.keep_ignoring(previous);
                    }
                    self.spell = Some(checker);
                }
                Err(err) => {
                    let is_missing = matches!(err, SpellError::NoDictionary { .. });
                    if !is_missing || !self.offer_download(&language) {
                        self.status(err.to_string());
                    }
                    return;
                }
            }
        }
        let place = |position: DocumentPosition| (None, (position.path, None, position.offset));
        let editor = self.display.editor();
        let pass = match editor.selection() {
            Some((a, b)) if a != b => {
                let (start, end) = if a <= b { (a, b) } else { (b, a) };
                SpellPass::new(place(start), Some(place(end)))
            }
            _ => {
                // Begin with the word the cursor is in.
                let cursor = place(editor.cursor());
                let words = self.spell_scan();
                let current = words
                    .iter()
                    .find(|word| word.place() <= cursor && cursor <= word.end_place());
                SpellPass::new(current.map_or(cursor, Misspelling::place), None)
            }
        };
        self.spell_show_next(pass);
    }

    /// Review the next misspelling. The document is scanned again every time, because a
    /// replacement, an added word, or an ignored word all change what is left to find.
    fn spell_show_next(&mut self, pass: SpellPass) {
        let pending = pass.pending(self.spell_scan());
        let Some(current) = pending.first().cloned() else {
            self.spell_complete(&pass);
            return;
        };
        let context = spell::document_context(
            self.display.editor().document(),
            &current,
            SPELL_CONTEXT_WIDTH,
        );
        let suggestions = self
            .spell
            .as_ref()
            .map(|checker| checker.suggest(&current.word))
            .unwrap_or_default();

        // Select the word so it stays visible (and highlighted) behind the dialog. The
        // cursor can't get into tables and footnotes, so go to those.
        let mut cursor = self.display.cursor_mut();
        if current.footnote.is_some() {
            self.go_to_footnote_reference(&current);
        } else if current.cell.is_some() {
            cursor.set_cursor(DocumentPosition::at(current.path.clone(), 0));
        } else {
            let at = |offset| DocumentPosition::at(current.path.clone(), offset);
            cursor.set_cursor(at(current.start));
            cursor.extend_selection_to(at(current.end));
        }
        self.follow_cursor = true;

        match &mut self.spell_dialog {
            Some(dialog) => {
                dialog.pass = pass;
                dialog.show(current, context, suggestions, pending.len());
            }
            None => {
                self.spell_dialog = Some(SpellDialogState::new(
                    current,
                    context,
                    suggestions,
                    pending.len(),
                    pass,
                ))
            }
        }
    }

    /// Go to where the text refers to the footnote with this word.
    fn go_to_footnote_reference(&mut self, word: &Misspelling) {
        let document = self.display.editor().document();
        let footnotes = rutle::footnotes::all(document);
        let position = word
            .footnote
            .and_then(|index| footnotes.get(index)?.footnote_label())
            .and_then(|label| footnotes::find_reference(document, label));
        if let Some(position) = position {
            self.display.cursor_mut().set_cursor(position);
        } else {
            self.display.cursor_mut().clear_selection();
        }
    }

    /// The word under review for highlighting, if it is in a table.
    fn spell_match_in_cell(&self) -> Option<SearchMatch> {
        let word = self.spell_dialog.as_ref()?.current();
        if word.footnote.is_some() {
            return None;
        }
        Some(SearchMatch {
            block_index: word.block_index,
            start_offset: word.start,
            end_offset: word.end,
            cell: Some(word.cell?),
        })
    }

    /// Every misspelling in the document, in document order.
    fn spell_scan(&self) -> Vec<Misspelling> {
        match &self.spell {
            Some(checker) => checker.check_document(self.display.editor().document()),
            None => Vec::new(),
        }
    }

    /// There is nothing left to review. Go back to where the pass started.
    fn spell_complete(&mut self, pass: &SpellPass) {
        let position = |place: &spell::Place| {
            let (_, (path, _, offset)) = place;
            DocumentPosition::at(path.clone(), *offset)
        };
        let mut cursor = self.display.cursor_mut();
        cursor.set_cursor(position(pass.origin()));
        if let Some(end) = pass.end() {
            cursor.extend_selection_to(position(end));
        }
        self.follow_cursor = true;
        let summary = self.spell_close();
        let scope = if pass.is_selection() {
            "Spell check of the selection"
        } else {
            "Spell check"
        };
        self.status(if summary.is_empty() {
            format!("{scope} complete — no misspellings found")
        } else {
            format!("{scope} complete — {summary}")
        });
    }

    /// Stop early (Esc / Close), and stay at the current word.
    fn spell_stop(&mut self) {
        self.display.editor_mut().clear_selection();
        let summary = self.spell_close();
        self.status(if summary.is_empty() {
            "Spell check stopped".to_string()
        } else {
            format!("Spell check stopped — {summary}")
        });
    }

    /// Close the dialog. Returns what the pass did.
    fn spell_close(&mut self) -> String {
        self.spell_targets.clear();
        let dialog = self.spell_dialog.take();
        dialog.map_or_else(String::new, |dialog| dialog.tally().summary())
    }

    /// Replace the misspelling under review with the dialog's replacement text, or `all`
    /// of those with the same word that are left.
    fn spell_replace(&mut self, all: bool) {
        let words = if all { self.spell_scan() } else { Vec::new() };
        let Some(dialog) = &mut self.spell_dialog else {
            return;
        };
        if !dialog.can_replace() {
            self.status("Type a replacement first");
            return;
        }
        let current = dialog.current().clone();
        let replacement = dialog.replacement.text().trim().to_string();
        let mut words = dialog.pass.pending(words);
        words.retain(|word| word.word == current.word);
        words.sort_by_key(Misspelling::place);
        if !all {
            words = vec![current.clone()];
        }

        dialog.remember(SpellUndo::Replace);
        dialog.count_replaced(words.len());
        let mut pass = dialog.pass.clone();
        pass.review(&current);
        for word in words.iter().rev() {
            pass.shift(word, replacement.len());
        }

        let editor = self.display.editor_mut();
        // Undoing it selects the word again.
        editor.commit_undo_step(UndoKind::Other, Instant::now());
        editor.clear_selection();
        spell::replace(editor, &words, &replacement);
        self.after_edit(UndoKind::Other);
        self.spell_show_next(pass);
    }

    /// Leave the misspelling as it is. `all` also skips every further occurrence
    /// of the word for the rest of the session.
    fn spell_ignore(&mut self, all: bool) {
        let words = if all { self.spell_scan() } else { Vec::new() };
        let Some(dialog) = &mut self.spell_dialog else {
            return;
        };
        if !all {
            dialog.ignore();
            let pass = dialog.pass.clone();
            return self.spell_show_next(pass);
        }
        let current = dialog.current().clone();
        let mut count = 1;
        if let Some(checker) = &mut self.spell {
            dialog.remember(SpellUndo::IgnoreAll(current.word.clone()));
            checker.ignore_word(&current.word);
            let mut words = dialog.pass.pending(words);
            words.retain(|word| !checker.is_misspelled(&word.word));
            count = words.len();
        }
        dialog.count_ignored(count);
        let mut pass = dialog.pass.clone();
        pass.review(&current);
        self.spell_show_next(pass);
    }

    /// Leave the misspelling as it is, and go back to the previous one.
    fn spell_previous(&mut self) {
        let words = self.spell_scan();
        let Some(dialog) = &mut self.spell_dialog else {
            return;
        };
        if dialog.go_back(&words) {
            let pass = dialog.pass.clone();
            self.spell_show_next(pass);
        } else {
            self.status("This is the first misspelling");
        }
    }

    /// Teach the dictionary the misspelled word, saving it to the personal word
    /// list so later sessions accept it too.
    fn spell_add(&mut self) {
        let (Some(dialog), Some(checker)) = (&mut self.spell_dialog, &mut self.spell) else {
            return;
        };
        let current = dialog.current().clone();
        dialog.remember(SpellUndo::Add(current.word.clone()));
        dialog.count_added();
        let saved = checker.add_word(&current.word);
        let mut pass = dialog.pass.clone();
        pass.review(&current);
        self.spell_show_next(pass);
        // Reported after moving on, so a failed save isn't hidden by the
        // pass-finished message: the word still counts for this session, it just
        // won't be remembered next time.
        if let Err(err) = saved {
            self.status(format!(
                "Added {} for this session only — {err}",
                current.word
            ));
        }
    }

    /// Take back the last decision, and review that word again.
    fn spell_undo(&mut self) {
        let Some(dialog) = &mut self.spell_dialog else {
            return;
        };
        let Some(undo) = dialog.undo() else {
            self.status("Nothing to undo in this spell check");
            return;
        };
        let pass = dialog.pass.clone();
        match (undo, &mut self.spell) {
            (SpellUndo::Replace, _) => self.undo(),
            (SpellUndo::IgnoreAll(word), Some(checker)) => checker.stop_ignoring(&word),
            (SpellUndo::Add(word), Some(checker)) => {
                if let Err(err) = checker.remove_word(&word) {
                    self.status(format!("{word} is still in the dictionary: {err}"));
                }
            }
            _ => {}
        }
        self.spell_show_next(pass);
    }

    /// Run the focused control's action (Enter, or Space on a button). The
    /// replacement field's default action is Replace.
    fn activate_spell_control(&mut self) {
        let Some(focus) = self.spell_dialog.as_ref().map(|dialog| dialog.focus()) else {
            return;
        };
        match focus {
            SpellControl::ChangeTo | SpellControl::Replace => self.spell_replace(false),
            SpellControl::ReplaceAll => self.spell_replace(true),
            SpellControl::Add => self.spell_add(),
            SpellControl::Ignore => self.spell_ignore(false),
            SpellControl::IgnoreAll => self.spell_ignore(true),
            SpellControl::Close => self.spell_stop(),
        }
    }

    // ----- context menu ----------------------------------------------------

    fn open_context_menu(&mut self) {
        let checklist_state = match self.display.editor().current_block_type() {
            BlockType::ListItem {
                checkbox: Some(checked),
                ..
            } => Some(checked),
            _ => None,
        };
        let editor = self.display.editor();
        let block = editor.current_block_type();
        // Neither a table nor a rule holds inline content, so there is nothing to
        // re-type: offering the paragraph types on one would only ever drop it.
        let allow_paragraph_change =
            !matches!(block, BlockType::Table { .. } | BlockType::HorizontalRule);
        let nesting = NestingFlags {
            can_nest: CONTAINER_KINDS
                .iter()
                .any(|(_, kind, _)| editor.can_nest(*kind)),
            can_unnest: editor.can_outdent(),
            can_unwrap: editor.selected_container().is_some(),
            can_select_outer: editor
                .selected_blocks()
                .is_none_or(|range| range.parent().is_some()),
            can_select_inner: editor.selected_blocks().is_some(),
        };
        let paragraph_types = if editor.selected_container().is_some() {
            container_type_entries(|kind| editor.can_convert_selected_container(kind))
        } else {
            paragraph_type_entries(allow_paragraph_change)
        };
        let mut entries = build_context_menu_entries(
            checklist_state,
            self.has_selection(),
            self.has_selection() || self.can_style_typed_text(),
            nesting,
            paragraph_types,
            self.clipboard.is_some(),
        );
        if self.at_table() {
            let item = MenuItem::enabled_with_shortcut(
                "Edit Table...",
                MenuAction::EditTable,
                MenuShortcut::new('t'),
            );
            entries.splice(0..0, [MenuEntry::Item(item), MenuEntry::Separator]);
        } else if self.at_code_block() {
            let item = MenuItem::enabled_with_shortcut(
                "Code Language...",
                MenuAction::EditCodeLanguage,
                MenuShortcut::new('l'),
            );
            entries.splice(0..0, [MenuEntry::Item(item), MenuEntry::Separator]);
        }
        self.context_menu = Some(ContextMenuState::new(entries));
    }

    /// Open the "Nest inside…" submenu (reassigns the context menu; see `execute_menu_action`).
    fn open_nest_menu(&mut self) {
        self.context_menu = Some(ContextMenuState::new(build_nest_menu_entries(|kind| {
            self.display.editor().can_nest(kind)
        })));
    }

    fn nest_in_container(&mut self, kind: ContainerKind) {
        if self.display.editor_mut().nest(kind) {
            self.after_edit(UndoKind::Other);
        }
    }

    fn execute_menu_action(&mut self, action: MenuAction) {
        match action {
            MenuAction::SetParagraphType(pt) => self.set_paragraph_type(pt),
            MenuAction::ToggleChecklistItem => self.toggle_checklist_item(),
            MenuAction::ApplyInlineStyle(style) => self.apply_inline_style(style),
            MenuAction::SetAlert(kind) => self.set_alert(kind),
            MenuAction::OpenAlertMenu => self.open_alert_menu(),
            MenuAction::EditTable => self.open_table_dialog(),
            MenuAction::EditCodeLanguage => self.open_language_dialog(),
            MenuAction::EditLink => {
                // keep dialog open
                self.open_link_dialog();
            }
            // The submenu opener re-arms the context menu (the key handler clears it first).
            MenuAction::NestSubmenu => self.open_nest_menu(),
            MenuAction::NestInContainer(kind) => self.nest_in_container(kind),
            MenuAction::Unnest => self.unindent(),
            MenuAction::SelectOuter => self.select_outer(),
            MenuAction::SelectInner => self.select_inner(),
            MenuAction::Unwrap => {
                if self.display.editor_mut().dissolve_selected_container() {
                    self.after_edit(UndoKind::Other);
                }
            }
            MenuAction::Cut => {
                self.cut_selection();
            }
            MenuAction::Copy => {
                self.copy_selection();
            }
            MenuAction::Paste => self.paste_from_clipboard(),
        }
    }

    // ----- menu bar / app actions -----------------------------------------

    fn execute_app_action(&mut self, action: AppAction) -> Result<()> {
        match action {
            AppAction::New => self.close_document(PendingCommand::New),
            AppAction::Open => self.open_file_dialog(FileDialogKind::Open),
            AppAction::Save => self.save()?,
            AppAction::SaveAs => self.open_file_dialog(FileDialogKind::SaveAs),
            AppAction::Properties => self.open_properties_dialog(),
            AppAction::Quit => self.close_document(PendingCommand::Quit),
            AppAction::Undo => self.undo(),
            AppAction::Redo => self.redo(),
            AppAction::Cut => {
                self.cut_selection();
            }
            AppAction::Copy => {
                self.copy_selection();
            }
            AppAction::Paste => self.paste_from_clipboard(),
            AppAction::SelectAll => self.select_all(),
            AppAction::SelectOuter => self.select_outer(),
            AppAction::SelectInner => self.select_inner(),
            AppAction::MoveUp => self.move_paragraphs(true),
            AppAction::MoveDown => self.move_paragraphs(false),
            AppAction::Find => self.open_find_bar(),
            AppAction::FindNext => self.find_again(true),
            AppAction::CheckLinks => self.check_links(),
            AppAction::InsertLineBreak => self.insert_line_break(),
            AppAction::InsertSiblingParagraph => self.insert_continuation(),
            AppAction::InsertHorizontalRule => self.insert_horizontal_rule(),
            AppAction::Image => self.open_image_dialog(),
            AppAction::Footnote => self.open_footnote_dialog(),
            AppAction::Alert => self.open_alert_menu(),
            AppAction::CodeLanguage => self.open_language_dialog(),
            AppAction::EditMarkup => self.edit_markup(),
            AppAction::Table => self.open_table_dialog(),
            AppAction::FormattingMenu => self.open_context_menu(),
            AppAction::Bold => self.apply_inline_style(InlineStyle::Bold),
            AppAction::Italic => self.apply_inline_style(InlineStyle::Italic),
            AppAction::Underline => self.apply_inline_style(InlineStyle::Underline),
            AppAction::ToggleRevealCodes => self.toggle_reveal_codes(),
            AppAction::GoToHeading => self.open_outline(),
            AppAction::CheckSpelling => self.start_spell_check(),
            AppAction::SpellLanguage => self.open_language_picker(),
        }
        Ok(())
    }

    // ----- crash recovery --------------------------------------------------

    /// Keep unsaved changes from now on, and offer those that a previous session
    /// left behind. Call once after setting up the app.
    pub fn set_recovery(&mut self, recovery: Recovery) {
        self.recovery = Some(recovery);
        self.offer_recovery();
    }

    fn offer_recovery(&mut self) {
        let path = self.file_path.as_deref();
        self.leftover = self.recovery.as_ref().and_then(|r| r.find(path));
        if self.leftover.is_some() {
            self.prompt = Some(PromptState::recover(&self.file_name()));
        }
    }

    /// The format of the recovery file. Not every format can hold everything.
    fn recovery_format(&self) -> DocumentFormat {
        match self.document_format {
            DocumentFormat::Markdown => DocumentFormat::Markdown,
            DocumentFormat::AsciiDoc => DocumentFormat::AsciiDoc,
            _ => DocumentFormat::Html,
        }
    }

    fn recover(&mut self) {
        let (Some(leftover), Some(recovery)) = (self.leftover.take(), &mut self.recovery) else {
            return;
        };
        let changes = recovery.adopt(leftover);
        // Saving asks before it overwrites what was changed in the meantime.
        if !changes.based_on(self.file_content.as_deref()) {
            self.file_content = None;
        }
        match parse_document(self.recovery_format(), changes.content, self.locked_blocks) {
            Ok((mut document, _)) => {
                self.footnote_labels = footnotes::labels_of(&mut document);
                let editor = self.display.editor_mut();
                *editor.document_mut() = document;
                editor.after_external_change();
                editor.set_cursor(DocumentPosition::at(TreePath::root(0), 0));
                self.find_unused_footnotes();
                self.after_edit(UndoKind::Other);
                self.status("Recovered the unsaved changes");
            }
            Err(err) => self.status(format!("Recovery failed: {err}")),
        }
    }

    /// Bring the recovery file up to date, if it is time to do so.
    fn update_recovery(&mut self) {
        let revision = self.display.edit_revision();
        let due = |recovery: &Recovery| recovery.is_due(revision);
        if self.leftover.is_none() && self.recovery.as_ref().is_some_and(due) {
            self.write_recovery();
        }
    }

    fn write_recovery(&mut self) {
        if !self.dirty {
            if let Some(recovery) = &mut self.recovery {
                recovery.clear();
            }
            return;
        }
        let format = self.recovery_format();
        let source = self
            .current_source()
            .filter(|_| format == self.document_format);
        let document = self.display.editor().document();
        // Numbers could not be told from the labels in the file when it is recovered.
        let mut document = if format == DocumentFormat::AsciiDoc {
            document.clone()
        } else {
            footnotes::with_file_labels(document, &self.footnote_labels)
        };
        images::prepare_for_writing(&mut document, format);
        let content = serialize_with_footnotes(format, &document, source, false)
            .ok()
            .and_then(|content| String::from_utf8(content).ok());
        let revision = self.display.edit_revision();
        let (Some(recovery), Some(content)) = (&mut self.recovery, content) else {
            return;
        };
        let changes = Changes::new(
            self.file_path.as_deref(),
            self.file_content.as_deref(),
            content,
        );
        if let Err(err) = recovery.write(revision, &changes) {
            self.status(format!("Cannot keep unsaved changes: {err}"));
        }
    }

    /// Call at the end. Unless the user decided to quit, unsaved changes are kept.
    pub fn finish(&mut self) {
        if !self.should_quit {
            self.write_recovery();
        } else if let Some(recovery) = &mut self.recovery {
            recovery.clear();
        }
    }

    // ----- file I/O --------------------------------------------------------

    /// Run a command that closes the document, but ask first if there are unsaved
    /// changes.
    fn close_document(&mut self, command: PendingCommand) {
        if self.dirty {
            let description = command.description();
            self.prompt = Some(PromptState::unsaved(&self.file_name(), &description));
            self.pending_command = Some(command);
        } else {
            self.run_command(command);
        }
    }

    fn run_command(&mut self, command: PendingCommand) {
        match command {
            PendingCommand::Quit => self.should_quit = true,
            PendingCommand::New => self.new_document(),
            PendingCommand::Open(path) => self.open_file(path),
        }
    }

    fn run_pending_command(&mut self) {
        if let Some(command) = self.pending_command.take() {
            self.run_command(command);
        }
    }

    fn run_prompt_action(&mut self, action: PromptAction) -> Result<()> {
        self.prompt = None;
        match action {
            PromptAction::Save => self.save()?,
            PromptAction::Overwrite => {
                self.write_file();
            }
            PromptAction::Discard => self.run_pending_command(),
            PromptAction::Recover => self.recover(),
            PromptAction::DiscardRecovery => {
                if let Some(leftover) = self.leftover.take() {
                    leftover.discard();
                }
                // There may be more than one.
                self.offer_recovery();
            }
            PromptAction::Download => self.start_download(),
            PromptAction::Cancel => {
                self.offered_dictionary = None;
                self.leftover = None;
                self.pending_command = None;
            }
        }
        Ok(())
    }

    /// The name of the file without its directory, which may be too long for a
    /// dialog.
    fn file_name(&self) -> String {
        self.file_path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".to_string())
    }

    /// The path of the document as shown to the user.
    fn document_name(&self) -> String {
        self.file_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "Untitled".to_string())
    }

    fn new_document(&mut self) {
        let new = LoadedDocument::untitled();
        self.replace_document(new.document, None, new.format, new.source, new.content);
        self.status(new.message.unwrap_or_default());
    }

    fn replace_document(
        &mut self,
        mut document: Document,
        path: Option<PathBuf>,
        format: DocumentFormat,
        source: Option<SourceDocument>,
        content: Option<String>,
    ) {
        ensure_paragraph(&mut document);
        self.footnote_labels = footnotes::labels_of(&mut document);
        self.display.editor_mut().set_document(document);
        self.find_unused_footnotes();
        self.display.set_scroll(0);
        self.file_path = path;
        self.spell_language = None;
        if let Some(download) = &mut self.download {
            download.is_for_document = false;
        }
        self.document_format = format;
        self.set_source(source);
        self.set_file_content(content);
        self.mark_saved();
        self.follow_cursor = true;
    }

    fn open_file(&mut self, path: PathBuf) {
        match load_document_with(&path, self.locked_blocks) {
            Ok(loaded) => {
                let label = loaded
                    .message
                    .unwrap_or_else(|| format!("Opened {}", path.display()));
                self.replace_document(
                    loaded.document,
                    Some(path),
                    loaded.format,
                    loaded.source,
                    loaded.content,
                );
                self.status(label);
                self.offer_recovery();
            }
            Err(err) => self.status(format!("Open failed: {err}")),
        }
    }

    pub fn save(&mut self) -> Result<()> {
        let Some(path) = &self.file_path else {
            self.open_file_dialog(FileDialogKind::SaveAs);
            return Ok(());
        };
        if let Ok(content) = fs::read(path)
            && self.file_content.as_ref() != Some(&content)
        {
            self.prompt = Some(PromptState::overwrite(&self.file_name()));
            return Ok(());
        }
        self.write_file();
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn set_format_for_tests(&mut self, format: DocumentFormat) {
        self.document_format = format;
    }

    #[cfg(test)]
    pub(crate) fn file_path_for_tests(&self) -> &Path {
        self.file_path.as_deref().expect("a file")
    }

    /// What saving writes to the file.
    #[cfg(test)]
    pub(crate) fn serialized_for_tests(&self) -> String {
        String::from_utf8(self.serialize(self.document()).unwrap()).unwrap()
    }

    /// What Save As writes to a file in another format.
    #[cfg(test)]
    pub(crate) fn serialized(&self, format: DocumentFormat) -> String {
        let content = serialize_document(format, self.document(), None).unwrap();
        String::from_utf8(content).unwrap()
    }

    /// The text the document was loaded from, if it is in the current format.
    fn current_source(&self) -> Option<&SourceDocument> {
        self.source
            .as_ref()
            .filter(|(format, _)| *format == self.document_format)
            .map(|(_, source)| source)
    }

    /// What to save for this version of the document.
    fn serialize(&self, document: &Document) -> tdoc::Result<Vec<u8>> {
        let format = self.document_format;
        let source = self.current_source();
        // AsciiDoc numbers footnotes on its own. Only those with several references have a
        // name, which they keep.
        if format == DocumentFormat::AsciiDoc {
            return serialize_document(format, document, source);
        }
        let document = footnotes::with_file_labels(document, &self.footnote_labels);
        serialize_document(format, &document, source)
    }

    /// The labels the footnotes have in the file after saving.
    fn labels_when_saved(&self) -> Labels {
        let document = self.display.editor().document();
        let mut in_file = footnotes::with_file_labels(document, &self.footnote_labels);
        images::prepare_for_writing(&mut in_file, self.document_format);
        let original = self.current_source().map(SourceDocument::document);
        if original.is_some_and(|original| footnotes::is_unchanged(&in_file, original)) {
            return self.footnote_labels.clone();
        }
        footnotes::numbers(document)
    }

    /// Write the document to its file, replacing whatever is there. Returns
    /// whether that worked.
    fn write_file(&mut self) -> bool {
        let Some(path) = self.file_path.clone() else {
            return false;
        };
        let document = self.display.editor().document();
        let format = self.document_format;
        let result = self
            .serialize(document)
            .map_err(|err| anyhow::anyhow!("{err}"))
            .and_then(|content| {
                recovery::write_file(&path, &content)?;
                Ok(content)
            });

        match result {
            Ok(content) => {
                self.footnote_labels = self.labels_when_saved();
                self.file_content = Some(content.clone());
                // The next save builds on what is in the file now.
                let source = String::from_utf8(content)
                    .ok()
                    .and_then(|content| parse_document(format, content, self.locked_blocks).ok())
                    .and_then(|(_, source)| source);
                self.set_source(source);
                self.mark_saved();
                self.status(format!("Saved {}", path.display()));
                self.run_pending_command();
                true
            }
            Err(err) => {
                self.pending_command = None;
                self.status(format!("Save failed: {err}"));
                false
            }
        }
    }

    fn save_as(&mut self, path: PathBuf) {
        let format = match DocumentFormat::from_path(&path) {
            Ok(format) => format,
            Err(err) => {
                self.pending_command = None;
                self.status(format!("Save failed: {err}"));
                return;
            }
        };
        if self.file_path.as_deref() == Some(path.as_path()) {
            let _ = self.save();
            return;
        }
        // The dialog has already asked before replacing another file.
        let previous_format = std::mem::replace(&mut self.document_format, format);
        let language = self.picked_language();
        let previous_path = self.file_path.replace(path.clone());
        if !self.write_file() {
            self.document_format = previous_format;
            self.file_path = previous_path;
        } else if let (Some(language), Some(memory)) = (language, &self.language_memory) {
            let _ = memory.set(&path, &language);
        }
    }

    fn open_file_dialog(&mut self, kind: FileDialogKind) {
        let initial = match kind {
            // Open starts in the current file's directory; Save As pre-fills the
            // full path so it can be tweaked. Untitled documents start empty.
            FileDialogKind::Open => self
                .file_path
                .as_ref()
                .and_then(|p| p.parent())
                .filter(|d| !d.as_os_str().is_empty())
                .map(|d| format!("{}/", d.display()))
                .unwrap_or_default(),
            FileDialogKind::SaveAs => self
                .file_path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
        };
        self.file_dialog = Some(FileDialogState::new(kind, initial));
    }

    fn accept_file_dialog(&mut self, path: PathBuf) {
        let Some(dialog) = self.file_dialog.as_mut() else {
            return;
        };
        let kind = dialog.kind();
        // Overwriting a file warns once: the first Enter records a pending
        // confirmation, a second Enter on the same path goes through.
        let needs_confirmation = match kind {
            FileDialogKind::Open => false,
            FileDialogKind::SaveAs => {
                self.file_path.as_deref() != Some(path.as_path()) && path.exists()
            }
        };
        if needs_confirmation && dialog.pending_confirm() != Some(path.as_path()) {
            dialog.set_pending_confirm(path);
            return;
        }

        self.file_dialog = None;
        match kind {
            FileDialogKind::Open => self.close_document(PendingCommand::Open(path)),
            FileDialogKind::SaveAs => self.save_as(path),
        }
    }

    // ----- drawing ---------------------------------------------------------

    pub fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area();
        if area.height == 0 || area.width == 0 {
            return;
        }

        let vertical = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Min(1),
                Constraint::Length(if self.find_bar.is_some() { 2 } else { 0 }),
                Constraint::Length(1),
            ])
            .split(area);
        let editor_area = vertical[0];
        let find_area = vertical[1];
        let status_area = vertical[2];

        let horizontal = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Min(1), Constraint::Length(1)])
            .split(editor_area);
        let text_area = horizontal[0];
        let scrollbar_area = horizontal[1];

        self.last_text_area = text_area;
        self.last_viewport_height = text_area.height as usize;
        self.last_scrollbar_column = scrollbar_area.x;

        self.display.resize(
            text_area.x as i32,
            text_area.y as i32,
            text_area.width as i32,
            text_area.height as i32,
        );
        // Responsive page margin: indent (and, on wide terminals, center) the
        // content the way classic Pure did. The engine treats horizontal padding
        // symmetrically, so this both gutters and centers in one shot.
        self.display
            .set_horizontal_padding(page_margin(text_area.width as i32));

        match &self.find_bar {
            Some(bar) => {
                let matches = bar.matches.iter().map(|found| found.highlight.clone());
                self.display
                    .set_search_matches(matches.collect(), bar.current);
            }
            None => match self.spell_match_in_cell() {
                Some(found) => self.display.set_search_matches(vec![found], Some(0)),
                None => self.display.clear_search(),
            },
        }

        let follow = self.follow_cursor;
        let (page_bg, default_fg) = self.palette();
        let mut cursor_pos: Option<(i32, i32)> = None;
        let cursor_col: Option<usize>;
        let mut drawn = false;
        {
            let buf = frame.buffer_mut();
            let inline_code_fg = if self.line_drawing {
                self.theme.inline_code_fg
            } else {
                Color::Reset
            };
            let mut ctx = RatatuiDrawContext::new(buf, area)
                .with_link_color(self.theme.link_color)
                .with_inline_code_color(inline_code_fg)
                .with_palette(page_bg, default_fg)
                .with_selection_shown(self.find_bar.is_none())
                .with_image_background(self.theme.object_bg)
                .with_structural_style(self.theme.structural_style())
                .with_line_drawing(self.line_drawing)
                .with_reveal_codes(self.display.reveal_codes())
                .with_caret_affinity(self.config.caret_affinity);
            if follow {
                let current = self.display.current_search_match();
                let in_table = current.is_some_and(|found| found.cell.is_some());
                // The cursor can only be at the start of a table.
                if !in_table || !shows_current_match(&mut self.display, &mut ctx) {
                    self.display.ensure_cursor_visible(&mut ctx);
                }
                if in_table {
                    let start = self.display.scroll_offset();
                    let step = (self.display.h() / 2).max(1);
                    while !shows_current_match(&mut self.display, &mut ctx) {
                        let next = self.display.scroll_offset() + step;
                        if next >= self.display.content_height() {
                            self.display.set_scroll(start);
                            break;
                        }
                        self.display.set_scroll(next);
                    }
                }
            }
            // The layout may be outdated before drawing, so check again after.
            let mut images = ImagesInView::default();
            for _ in 0..2 {
                let line_scroll = find_line_scroll(&self.display, &mut ctx, self.line_scroll);
                let images_now = images::images_in_view(&self.display);
                if drawn && line_scroll == self.line_scroll && images_now == images {
                    break;
                }
                self.line_scroll = line_scroll;
                images = images_now;
                ctx.set_images(images);
                ctx.set_row_scroll(line_scroll.map(|scroll| (scroll.row, scroll.offset)));
                ctx.clear(text_area);
                self.display.draw(&mut ctx);
                drawn = true;
            }
            if self.line_drawing {
                let frames = code_frames(&self.display, &ctx);
                ctx.draw_code_frames(&frames, text_area, self.theme.code_bg);
            }
            if self.at_table()
                && !self.has_selection()
                && let Some((y, _)) = self.display.cursor_content_y(&mut ctx)
            {
                let top = self.display.y() + y - self.display.scroll_offset();
                ctx.highlight_table(top, text_area, self.theme.object_bg);
            }
            if !self.has_selection()
                && let Some((first, last)) = self.locked_rows_at_cursor()
            {
                let left = self.display.x() + self.display.horizontal_padding();
                ctx.highlight_rows(first..=last, left, text_area, self.theme.object_bg);
            }
            ctx.draw_overflow_markers(text_area);
            cursor_pos = self.display.cursor_screen_position(&mut ctx).or(cursor_pos);
            if let Some((x, _)) = &mut cursor_pos {
                match self.line_scroll {
                    Some(scroll) => *x -= scroll.offset,
                    // Spaces at the end of a line can reach past the margin.
                    None => *x = (*x).min(text_area.right() as i32 - 1),
                }
            }
            // Logical column relative to the line's text start, so centered or
            // indented lines (e.g. a centered H1) still report a natural column.
            cursor_col = self.display.cursor_column(&mut ctx);
        }

        // The scrollbar works in visual rows (every gap counts), so keep the
        // raw content height for it.
        self.last_total_lines = self.display.content_height().max(0) as usize;

        // The status bar reports classic Pure's *content* line numbers, which
        // count wrapped text rows plus collapsed inter-block margins but skip
        // decorations (heading rules, code fences) and block spacing.
        let (content_lines, cursor_line) = self.content_line_counts();
        self.content_lines = content_lines;
        self.cursor_line = cursor_line;
        if cursor_pos.is_some() {
            self.cursor_col = cursor_col.unwrap_or(1).max(1);
        }

        self.draw_scrollbar(frame, scrollbar_area);

        let overlay_active = self.context_menu.is_some()
            || self.menu_bar.is_some()
            || self.file_dialog.is_some()
            || self.link_dialog.is_some()
            || self.picker.is_some()
            || self.properties_dialog.is_some()
            || self.markup_dialog.is_some()
            || self.language_dialog.is_some()
            || self.table_dialog.is_some()
            || self.find_bar.is_some()
            || self.spell_dialog.is_some()
            || self.prompt.is_some();

        if !overlay_active
            && let Some((x, y)) = cursor_pos
            && x >= 0
            && y >= 0
        {
            frame.set_cursor_position(Position::new(x as u16, y as u16));
            if self.interactive {
                let cursor_style = if self.has_selection() {
                    SetCursorStyle::BlinkingUnderScore
                } else {
                    SetCursorStyle::DefaultUserShape
                };
                execute!(io::stdout(), cursor_style).ok();
            }
        }

        let status = self.status_line(status_area.width as usize);
        let status_widget = Paragraph::new(status).style(self.theme.status_bar_style());
        frame.render_widget(status_widget, status_area);

        self.render_find_bar(frame, find_area);

        self.menu_area = None;
        if self.context_menu.is_some() {
            self.menu_area = self.render_context_menu(frame, area);
        }
        if self.menu_bar.is_some() {
            self.menu_area = self.render_menu_bar(frame, area);
        }
        if self.file_dialog.is_some() {
            self.render_file_dialog(frame, area);
        }
        if self.link_dialog.is_some() {
            self.render_link_dialog(frame, area);
        }
        if self.spell_dialog.is_some() {
            self.spell_targets = self.render_spell_dialog(frame, area);
        }
        if self.picker.is_some() {
            self.render_picker(frame, area);
        }
        if self.table_dialog.is_some() {
            self.render_table_dialog(frame, area);
        }
        if self.properties_dialog.is_some() {
            self.render_properties_dialog(frame, area);
        }
        if self.markup_dialog.is_some() {
            self.render_markup_dialog(frame, area);
        }
        if self.language_dialog.is_some() {
            self.render_language_dialog(frame, area);
        }
        if self.prompt.is_some() {
            self.render_prompt(frame, area);
        }
    }

    /// Compute classic Pure's `(total_content_lines, cursor_content_line)` for
    /// the status bar. The shared engine reports the per-leaf layout-line count
    /// and where the cursor sits; here we add the collapse-by-max inter-block
    /// margins (which classic Pure counted as content) computed from the
    /// top-level paragraph types.
    fn content_line_counts(&self) -> (usize, usize) {
        let metrics = self.display.content_line_metrics();
        let doc = self.display.editor().document();

        // Leading margin before each top-level paragraph (and the trailing one
        // after the last), mirroring `rutle`'s classic spacing model.
        let mut leading: Vec<i32> = Vec::with_capacity(doc.paragraphs.len());
        let mut prev_bottom = 0i32;
        for (i, p) in shown_paragraphs(doc).enumerate() {
            let (top, bottom) = classic_block_margins(p.paragraph_type());
            let base_gap = if i > 0 { 1 } else { 0 };
            leading.push(base_gap.max(prev_bottom).max(top));
            prev_bottom = bottom;
        }
        let margins_total: i32 = leading.iter().sum::<i32>() + prev_bottom;
        let total = metrics.total_lines + margins_total.max(0) as usize;

        let cursor_line = match (metrics.cursor_line_ordinal, metrics.cursor_root_paragraph) {
            (Some(ord), Some(root)) => {
                let margins_before: i32 = leading.iter().take(root + 1).sum();
                ord + margins_before.max(0) as usize + 1
            }
            _ => 1,
        };

        (total.max(1), cursor_line.max(1))
    }

    fn status_line(&mut self, width: usize) -> Line<'static> {
        self.prune_status_message();

        if let Some((message, _)) = &self.status_message {
            // Classic Pure kept the cursor position in front of a transient
            // message (e.g. "4:1 Copied to clipboard"), not just the message.
            return Line::from(format!(
                "{}:{} {message}",
                self.cursor_line, self.cursor_col
            ));
        }

        // Classic Pure showed the path as given (with its directory), not just
        // the file name.
        let name = self.document_name();
        let dirty = if self.dirty { "*" } else { "" };
        let lines = self.content_lines.max(1);
        let words = self.word_count();
        // Breadcrumb: the block-type chain from outermost container to the pseudo-leaf
        // (`Quote`, `Quote > Heading 2`, `Bullet List`, …) followed by the inline styles
        // under the cursor (`Bold`, `Link`, …), joined with ` > `. The rightmost block
        // crumb is the pseudo-leaf — the exact type the context menu's number keys change.
        let mut crumbs: Vec<String> = Vec::new();
        let editor = self.display.editor();
        for block in editor.cursor_block_breadcrumb() {
            let label = match block {
                BlockType::Alert { kind } => format!("Alert ({kind})"),
                block => block_type_label(block).to_string(),
            };
            if !label.is_empty() {
                crumbs.push(label);
            }
        }
        let selected = editor.selected_blocks();
        if let Some(range) = &selected {
            mark_selected_blocks(&mut crumbs, range);
        }
        let inline = if selected.is_some() {
            Vec::new()
        } else {
            images::inline_labels(editor)
        };
        match self.pending_style() {
            Some(style) => {
                crumbs.extend(
                    inline
                        .iter()
                        .take(1)
                        .filter(|label| **label == "Link")
                        .map(|label| label.to_string()),
                );
                crumbs.extend(style_labels(style).map(String::from));
            }
            None => {
                crumbs.extend(inline.into_iter().map(String::from));
            }
        }
        let block_part = if crumbs.is_empty() {
            String::new()
        } else {
            format!(" {}", crumbs.join(" > "))
        };
        let pos = format!("{}:{} ", self.cursor_line, self.cursor_col);

        // The filename keeps its own accent color; the rest inherits the bar style.
        let info = format!("{block_part}, {lines} lines, {words} words");
        let left_len =
            pos.chars().count() + name.chars().count() + dirty.len() + info.chars().count();

        let mut spans = vec![
            Span::raw(pos),
            Span::styled(format!("{name}{dirty}"), self.theme.filename_style()),
            Span::raw(info),
        ];

        // Right-align the shortcut hints, fitting them most-important-first so a
        // long left side drops `Esc:Format`, then `F10:Menu`, before the save/quit
        // hints (rather than dropping them all at once), the way classic Pure
        // degraded them. F10 stays ahead of Esc because the menu bar is the
        // discovery root: its Format drop-down lists the formatting menu itself.
        const MIN_PADDING: usize = 1;
        let all_shortcuts = ["Esc:Format", "F10:Menu", "^S:Save", "^Q:Quit"];
        let mut shortcuts: Vec<&str> = Vec::new();
        let mut shortcuts_width = 0usize;
        for shortcut in all_shortcuts.iter().rev() {
            let test_width = if shortcuts.is_empty() {
                shortcut.chars().count()
            } else {
                shortcuts_width + 1 + shortcut.chars().count()
            };
            if left_len + MIN_PADDING + test_width <= width {
                shortcuts.insert(0, shortcut);
                shortcuts_width = test_width;
            } else {
                break;
            }
        }
        if !shortcuts.is_empty() {
            let padding = width
                .saturating_sub(left_len)
                .saturating_sub(shortcuts_width)
                .max(MIN_PADDING);
            spans.push(Span::raw(" ".repeat(padding)));
            spans.push(Span::raw(shortcuts.join(" ")));
        }
        Line::from(spans)
    }

    fn scrollbar_geometry(&self) -> Option<ScrollbarGeometry> {
        let viewport = self.last_viewport_height;
        let total = self.last_total_lines;
        if viewport == 0 || total <= viewport {
            return None;
        }
        let knob_size = ((viewport * viewport) / total).clamp(1, viewport);
        let knob_travel = viewport - knob_size;
        let max_scroll = total - viewport;
        let scroll = (self.display.scroll_offset().max(0) as usize).min(max_scroll);
        let knob_start = (scroll * knob_travel).checked_div(max_scroll).unwrap_or(0);
        Some(ScrollbarGeometry {
            knob_start,
            knob_size,
        })
    }

    fn draw_scrollbar(&self, frame: &mut Frame, area: Rect) {
        if area.height == 0 || self.last_total_lines <= self.last_viewport_height {
            return;
        }
        let Some(geometry) = self.scrollbar_geometry() else {
            return;
        };
        let knob_end = geometry.knob_start + geometry.knob_size;
        for row in 0..self.last_viewport_height.min(area.height as usize) {
            let y = area.y + row as u16;
            let style = if row >= geometry.knob_start && row < knob_end {
                self.theme
                    .scrollbar_knob_style()
                    .add_modifier(Modifier::REVERSED)
            } else {
                self.theme.scrollbar_track_style()
            };
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(" ", style))),
                Rect::new(area.x, y, 1, 1),
            );
        }
    }

    fn render_file_dialog(&self, frame: &mut Frame, area: Rect) {
        let Some(dialog) = &self.file_dialog else {
            return;
        };
        if area.width < 20 || area.height < 8 {
            return;
        }
        let popup_style = self.theme.menu_style();
        let width = 60.min(area.width.saturating_sub(4));
        let list_rows = dialog.candidates().len().clamp(1, 8) as u16;
        let height = (list_rows + 5).min(area.height.saturating_sub(2));
        let popup_area = Rect::new(
            area.x + (area.width.saturating_sub(width)) / 2,
            area.y + (area.height.saturating_sub(height)) / 2,
            width,
            height,
        );
        frame.render_widget(Clear, popup_area);

        let title = match dialog.kind() {
            FileDialogKind::Open => "Open File",
            FileDialogKind::SaveAs => "Save As",
        };
        let block = Block::default()
            .title(title)
            .borders(Borders::ALL)
            .style(popup_style)
            .border_style(Style::default().fg(Color::Gray));
        let inner = block.inner(popup_area);
        frame.render_widget(block, popup_area);
        if inner.width < 3 || inner.height < 4 {
            return;
        }

        let input_area = Rect::new(inner.x + 1, inner.y, inner.width - 2, 1);
        let visible = input_area.width as usize;
        let skip = (dialog.cursor() + 1).saturating_sub(visible);
        let shown: String = dialog.input().chars().skip(skip).take(visible).collect();
        frame.render_widget(Paragraph::new(shown).style(popup_style), input_area);
        frame.set_cursor_position(Position::new(
            input_area.x + (dialog.cursor() - skip) as u16,
            input_area.y,
        ));

        let separator = "─".repeat(inner.width as usize);
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                separator,
                Style::default().fg(Color::DarkGray),
            )))
            .style(popup_style),
            Rect::new(inner.x, inner.y + 1, inner.width, 1),
        );

        let list_area = Rect::new(
            inner.x,
            inner.y + 2,
            inner.width,
            inner.height.saturating_sub(3),
        );
        if dialog.candidates().is_empty() {
            frame.render_widget(
                Paragraph::new(" (no matching files)")
                    .style(popup_style.patch(self.theme.menu_disabled_style())),
                list_area,
            );
        } else {
            let items: Vec<ListItem> = dialog
                .candidates()
                .iter()
                .map(|candidate| {
                    let (name, style) = if candidate.is_dir {
                        (
                            format!(" {}/", candidate.name),
                            Style::default().add_modifier(Modifier::BOLD),
                        )
                    } else {
                        (format!(" {}", candidate.name), Style::default())
                    };
                    ListItem::new(Line::from(Span::styled(name, style)))
                })
                .collect();
            let mut list_state = ListState::default();
            list_state.select(dialog.selected());
            let list = List::new(items)
                .highlight_style(self.theme.menu_selected_style())
                .style(popup_style);
            frame.render_stateful_widget(list, list_area, &mut list_state);
        }

        let footer_area = Rect::new(inner.x + 1, inner.y + inner.height - 1, inner.width - 2, 1);
        let footer = if dialog.pending_confirm().is_some() {
            let warning = "File exists — press Enter again to overwrite";
            Span::styled(warning, Style::default().fg(Color::LightYellow))
        } else {
            let action = match dialog.kind() {
                FileDialogKind::Open => "open",
                FileDialogKind::SaveAs => "save",
            };
            Span::styled(
                format!("Tab: complete  Enter: {action}  Esc: cancel"),
                self.theme.menu_disabled_style(),
            )
        };
        frame.render_widget(
            Paragraph::new(Line::from(footer)).style(popup_style),
            footer_area,
        );
    }

    fn render_link_dialog(&self, frame: &mut Frame, area: Rect) {
        let Some(dialog) = &self.link_dialog else {
            return;
        };
        if area.width < 24 || area.height < 9 {
            return;
        }
        let popup_style = self.theme.menu_style();

        // Two input rows, a separator, the button row, and a footer, plus border.
        let width = 60.min(area.width.saturating_sub(4));
        let suggestions = dialog.suggestions();
        let list_rows = suggestions
            .len()
            .min(6)
            .min(area.height.saturating_sub(9).into()) as u16;
        let height = (7 + list_rows).min(area.height.saturating_sub(2));
        let popup_area = Rect::new(
            area.x + (area.width.saturating_sub(width)) / 2,
            area.y + (area.height.saturating_sub(height)) / 2,
            width,
            height,
        );
        frame.render_widget(Clear, popup_area);
        let title = match (dialog.is_image(), dialog.editing()) {
            (false, true) => "Edit Link",
            (false, false) => "Insert Link",
            (true, true) => "Edit Image",
            (true, false) => "Insert Image",
        };
        let block = Block::default()
            .title(title)
            .borders(Borders::ALL)
            .style(popup_style)
            .border_style(Style::default().fg(Color::Gray));
        let inner = block.inner(popup_area);
        frame.render_widget(block, popup_area);
        if inner.width < 10 || inner.height < 5 {
            return;
        }

        const LABEL_WIDTH: u16 = 6;
        let field_x = inner.x + LABEL_WIDTH;
        let field_width = inner.width.saturating_sub(LABEL_WIDTH).max(1);

        // The text and URL rows, each prefixed with its label.
        let labels = if dialog.is_image() {
            ("Alt:", "Path:")
        } else {
            ("Text:", "URL:")
        };
        let fields = [
            (LinkField::Text, labels.0, dialog.text(), inner.y),
            (LinkField::Target, labels.1, dialog.target(), inner.y + 1),
        ];
        for (field, label, value, y) in fields {
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    label,
                    self.theme.menu_disabled_style(),
                )))
                .style(popup_style),
                Rect::new(inner.x, y, LABEL_WIDTH, 1),
            );
            let focused = dialog.focus() == field;
            let caret = if focused {
                dialog.active_cursor().unwrap_or(0)
            } else {
                0
            };
            let visible = field_width as usize;
            let skip = if focused {
                (caret + 1).saturating_sub(visible)
            } else {
                0
            };
            let shown: String = value.chars().skip(skip).take(visible).collect();
            frame.render_widget(
                Paragraph::new(shown).style(popup_style),
                Rect::new(field_x, y, field_width, 1),
            );
            if focused {
                frame.set_cursor_position(Position::new(field_x + (caret - skip) as u16, y));
            }
        }

        // Separator below the inputs.
        let separator = "─".repeat(inner.width as usize);
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                separator,
                Style::default().fg(Color::DarkGray),
            )))
            .style(popup_style),
            Rect::new(inner.x, inner.y + 2 + list_rows, inner.width, 1),
        );

        if list_rows > 0 {
            let items = suggestions.iter().map(|target| ListItem::new(&**target));
            let list = List::new(items)
                .highlight_style(self.theme.menu_selected_style())
                .style(popup_style);
            let mut state = ListState::default();
            state.select(dialog.selected_suggestion());
            let list_area = Rect::new(field_x, inner.y + 2, field_width, list_rows);
            frame.render_stateful_widget(list, list_area, &mut state);
        }

        // Button row: Open on the left, Cancel and Save flush right.
        let button_row = inner.y + 3 + list_rows;
        let has_target = !dialog.target().trim().is_empty();
        let button_style = |field: LinkField, enabled: bool| -> Style {
            if dialog.focus() == field {
                self.theme.menu_selected_style()
            } else if enabled {
                popup_style
            } else {
                popup_style.patch(self.theme.menu_disabled_style())
            }
        };

        let open = "[ Open ]";
        let cancel = "[ Cancel ]";
        let save = "[ Save ]";
        let save_w = save.chars().count() as u16;
        let cancel_w = cancel.chars().count() as u16;
        let open_x = inner.x;
        let save_x = inner.x + inner.width.saturating_sub(save_w);
        let cancel_x = save_x.saturating_sub(cancel_w + 1);

        let buttons = [
            (
                LinkField::Open,
                open,
                open_x,
                open.chars().count() as u16,
                has_target,
            ),
            (LinkField::Cancel, cancel, cancel_x, cancel_w, true),
            (LinkField::Save, save, save_x, save_w, true),
        ];
        for (field, label, x, w, enabled) in buttons {
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    label,
                    button_style(field, enabled),
                )))
                .style(popup_style),
                Rect::new(x, button_row, w, 1),
            );
            // Park the caret on the focused button so it doesn't show through at
            // the document cursor's position.
            if dialog.focus() == field {
                frame.set_cursor_position(Position::new(x, button_row));
            }
        }

        // Footer hints.
        let hint = if dialog.focus().is_button() {
            "Space: activate   Enter: save   Esc: cancel"
        } else if dialog.selected_suggestion().is_some() {
            "Enter: use this   Esc: cancel"
        } else if list_rows > 0 {
            "Enter: save   Esc: cancel   Tab: complete   Down: select"
        } else {
            "Enter: save   Esc: cancel   Tab: next"
        };
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                hint,
                self.theme.menu_disabled_style(),
            )))
            .style(popup_style),
            Rect::new(inner.x, button_row + 1, inner.width, 1),
        );
    }

    /// The modal spell-check dialog: the misspelled word and its context, the
    /// editable replacement with the dictionary's suggestions, and the commands.
    /// Returns what can be clicked.
    fn render_spell_dialog(&self, frame: &mut Frame, area: Rect) -> Vec<(Rect, SpellTarget)> {
        let mut targets = Vec::new();
        let Some(dialog) = &self.spell_dialog else {
            return targets;
        };
        if area.width < 32 || area.height < 8 {
            return targets;
        }
        let popup_style = self.theme.menu_style();
        let dim = self.theme.menu_disabled_style();
        let flagged = Style::default().fg(Color::LightRed);

        let width = SPELL_DIALOG_WIDTH.min(area.width.saturating_sub(4));
        // The word, its context, a rule, the replacement field, a rule, two
        // button rows, and the key hints — the suggestion list is what flexes.
        const FIXED_ROWS: u16 = 8;
        let max_height = area.height.saturating_sub(2);
        let suggestion_rows = SPELL_SUGGESTION_ROWS
            .min(dialog.suggestions().len().max(1) as u16)
            .min(max_height.saturating_sub(FIXED_ROWS));
        let height = (FIXED_ROWS + suggestion_rows + 2).min(max_height);
        let popup_area = Rect::new(
            area.x + (area.width.saturating_sub(width)) / 2,
            area.y + (area.height.saturating_sub(height)) / 2,
            width,
            height,
        );
        frame.render_widget(Clear, popup_area);
        let language = self.spell.as_ref().map_or("", SpellChecker::language);
        let block = Block::default()
            .title(format!("Check Spelling — {} remaining", dialog.remaining()))
            .title(Line::from(language).right_aligned())
            .borders(Borders::ALL)
            .style(popup_style)
            .border_style(Style::default().fg(Color::Gray));
        let inner = block.inner(popup_area);
        frame.render_widget(block, popup_area);
        if inner.width < 20 || inner.height < 4 {
            return targets;
        }
        let inner_width = inner.width as usize;

        let mut lines: Vec<Line> = Vec::new();

        // The word itself, then a one-line excerpt with the word marked.
        lines.push(Line::from(vec![
            Span::styled("Not in dictionary: ", dim),
            Span::styled(
                dialog.current().word.clone(),
                flagged.add_modifier(Modifier::BOLD),
            ),
        ]));
        let (before, word, after) = dialog.context().parts();
        lines.push(Line::from(vec![
            Span::raw("  "),
            Span::styled(before.to_string(), dim),
            Span::styled(word.to_string(), flagged.add_modifier(Modifier::UNDERLINED)),
            Span::styled(after.to_string(), dim),
        ]));
        lines.push(rule_line(inner_width));

        // The replacement field, scrolled to keep its caret visible.
        const CHANGE_TO: &str = "Change to: ";
        let field_row = Rect::new(inner.x, inner.y + lines.len() as u16, inner.width, 1);
        let label_width = CHANGE_TO.len() as u16;
        let field_area = Rect::new(
            inner.x + label_width,
            field_row.y,
            inner.width - label_width,
            1,
        );
        let caret = Line::from(dialog.replacement.before_cursor()).width() as u16;
        let scroll = (caret + 1).saturating_sub(field_area.width);
        lines.push(Line::from(Span::styled(CHANGE_TO, dim)));
        targets.push((
            field_row,
            SpellTarget::Field {
                area: field_area,
                scroll,
            },
        ));

        // The suggestions, scrolled so the selected one stays in view.
        let rows = suggestion_rows as usize;
        if dialog.suggestions().is_empty() {
            if rows > 0 {
                lines.push(Line::from(Span::styled("  (no suggestions)", dim)));
            }
        } else {
            let selected = dialog.selected().unwrap_or(0);
            let first = selected.saturating_sub(rows.saturating_sub(1));
            for (index, suggestion) in dialog
                .suggestions()
                .iter()
                .enumerate()
                .skip(first)
                .take(rows)
            {
                let style = if Some(index) == dialog.selected() {
                    self.theme.menu_selected_style()
                } else {
                    popup_style
                };
                // Pad the row so a selected suggestion highlights edge to edge.
                let row = Rect::new(inner.x, inner.y + lines.len() as u16, inner.width, 1);
                targets.push((row, SpellTarget::Suggestion(index)));
                let label = format!("  {suggestion}");
                let padding = inner_width.saturating_sub(UnicodeWidthStr::width(label.as_str()));
                lines.push(Line::from(vec![
                    Span::styled(label, style),
                    Span::styled(" ".repeat(padding), style),
                ]));
            }
        }
        lines.push(rule_line(inner_width));

        // Two rows of buttons, in a grid whose columns fit the widest label.
        let button_grid = spell_button_grid();
        let columns: Vec<usize> = (0..button_grid[0].len())
            .map(|column| {
                button_grid
                    .iter()
                    .map(|row| row[column].1.chars().count())
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let buttons_top = inner.y + lines.len() as u16;
        for (row_index, row) in button_grid.iter().enumerate() {
            let mut spans: Vec<Span> = Vec::new();
            let mut column_x = 0usize;
            for (column_index, (control, label)) in row.iter().enumerate() {
                let enabled = spell_control_enabled(*control, dialog);
                let style = if dialog.focus() == *control {
                    self.theme.menu_selected_style()
                } else if enabled {
                    popup_style
                } else {
                    popup_style.patch(dim)
                };
                let button = Rect::new(
                    inner.x + column_x as u16,
                    buttons_top + row_index as u16,
                    label.chars().count() as u16,
                    1,
                );
                targets.push((button, SpellTarget::Control(*control)));
                spans.push(Span::styled(*label, style));
                // Pad to the column width, plus a two-cell gutter.
                let gap = columns[column_index].saturating_sub(label.chars().count()) + 2;
                spans.push(Span::raw(" ".repeat(gap)));
                column_x += columns[column_index] + 2;
            }
            lines.push(Line::from(spans));
        }

        lines.push(Line::from(Span::styled(
            "Enter/^R: replace  ^N/^P: next/prev  ^Z: undo  Esc: close",
            dim,
        )));

        frame.render_widget(Paragraph::new(lines).style(popup_style), inner);

        frame.render_widget(
            Paragraph::new(dialog.replacement.text())
                .style(popup_style)
                .scroll((0, scroll)),
            field_area.intersection(inner),
        );
        for (area, _) in &mut targets {
            *area = area.intersection(inner);
        }
        targets.retain(|(area, _)| !area.is_empty());

        // Park the caret in the replacement field, or on the focused button so
        // it doesn't show through at the document cursor's position.
        if dialog.focus() == SpellControl::ChangeTo {
            frame.set_cursor_position(Position::new(field_area.x + caret - scroll, field_area.y));
        } else if let Some((button, _)) = targets
            .iter()
            .find(|(_, target)| *target == SpellTarget::Control(dialog.focus()))
        {
            frame.set_cursor_position(button.as_position());
        }
        targets
    }

    fn render_picker(&self, frame: &mut Frame, area: Rect) {
        let Some(picker) = &self.picker else {
            return;
        };
        let matches = picker.matches();
        let width = 60.min(area.width);
        let height = (area.height * 2 / 3).max(5).min(area.height);
        let popup_area = Rect::new(
            area.x + (area.width - width) / 2,
            area.y + (area.height - height) / 2,
            width,
            height,
        );
        let popup_style = self.theme.menu_style();
        let block = Block::default()
            .title(picker.title)
            .borders(Borders::ALL)
            .style(popup_style)
            .border_style(Style::default().fg(Color::Gray));
        let inner = block.inner(popup_area);
        frame.render_widget(Clear, popup_area);
        frame.render_widget(block, popup_area);
        if inner.height < 3 || inner.width < 10 {
            return;
        }

        let row = |y: u16| Rect::new(inner.x, y, inner.width, 1);
        let label = "Filter: ";
        let visible = inner.width as usize - label.len() - 1;
        let typed = picker.filter().chars().count();
        let shown: String = picker
            .filter()
            .chars()
            .skip(typed.saturating_sub(visible))
            .collect();
        let caret = label.len() + shown.chars().count();
        let line = Line::from(vec![
            Span::styled(label, self.theme.menu_disabled_style()),
            Span::raw(shown),
        ]);
        frame.render_widget(Paragraph::new(line).style(popup_style), row(inner.y));
        frame.set_cursor_position(Position::new(inner.x + caret as u16, inner.y));

        let items = matches.iter().map(|item| ListItem::new(&*item.label));
        let list = List::new(items)
            .highlight_style(self.theme.menu_selected_style())
            .style(popup_style);
        let mut state = ListState::default();
        state.select((!matches.is_empty()).then(|| picker.selected()));
        let list_area = Rect::new(inner.x, inner.y + 1, inner.width, inner.height - 2);
        frame.render_stateful_widget(list, list_area, &mut state);

        let hint =
            Paragraph::new(picker.hint).style(popup_style.patch(self.theme.menu_disabled_style()));
        frame.render_widget(hint, row(inner.bottom() - 1));
    }

    fn render_properties_dialog(&self, frame: &mut Frame, area: Rect) {
        let Some(dialog) = &self.properties_dialog else {
            return;
        };
        let count = dialog.rows().count();
        let width = 72.min(area.width);
        let height = (count.min(100) as u16 + 5)
            .clamp(8, (area.height * 2 / 3).max(8))
            .min(area.height);
        let popup_area = Rect::new(
            area.x + (area.width - width) / 2,
            area.y + (area.height - height) / 2,
            width,
            height,
        );
        let popup_style = self.theme.menu_style();
        let block = Block::default()
            .title("Document Properties")
            .borders(Borders::ALL)
            .style(popup_style)
            .border_style(Style::default().fg(Color::Gray));
        let inner = block.inner(popup_area);
        frame.render_widget(Clear, popup_area);
        frame.render_widget(block, popup_area);
        if inner.height < 4 || inner.width < 10 {
            return;
        }

        let dim = popup_style.patch(self.theme.menu_disabled_style());
        let names = dialog
            .rows()
            .map(|(name, _)| UnicodeWidthStr::width(name.text()));
        let name_width = names.max().unwrap_or(0).clamp(12, 24) as u16 + 1;
        let name_width = name_width.min(inner.width / 2);
        let value_x = inner.x + name_width + 1;
        let value_width = inner.right() - value_x;
        frame.render_widget(
            Paragraph::new("Name").style(dim),
            Rect::new(inner.x, inner.y, name_width, 1),
        );
        frame.render_widget(
            Paragraph::new("Value").style(dim),
            Rect::new(value_x, inner.y, value_width, 1),
        );

        let (focused_row, in_value) = dialog.focus();
        let visible = inner.height as usize - 3;
        let first = (focused_row + 1).saturating_sub(visible);
        for (index, (name, value)) in dialog.rows().enumerate().skip(first).take(visible) {
            let y = inner.y + 1 + (index - first) as u16;
            let fields = [
                (name, inner.x, name_width, !in_value),
                (value, value_x, value_width, in_value),
            ];
            for (field, x, width, has_focus) in fields {
                // Values from a file can have several lines.
                let shown = |text: &str| text.replace('\n', "↵");
                let caret = UnicodeWidthStr::width(&*shown(field.before_cursor())) as u16;
                let has_focus = has_focus && index == focused_row;
                let scroll = match has_focus {
                    true => (caret + 1).saturating_sub(width),
                    false => 0,
                };
                frame.render_widget(
                    Paragraph::new(shown(field.text()))
                        .style(popup_style)
                        .scroll((0, scroll)),
                    Rect::new(x, y, width, 1),
                );
                if has_focus {
                    frame.set_cursor_position(Position::new(x + caret - scroll, y));
                }
            }
            if index + 1 == count && index != focused_row {
                frame.render_widget(
                    Paragraph::new("(new)").style(dim),
                    Rect::new(inner.x, y, name_width, 1),
                );
            }
        }

        let footer = match &dialog.error {
            Some(error) => Span::styled(&**error, Style::default().fg(Color::LightYellow)),
            None => Span::styled(
                "Enter: apply   Esc: cancel   Tab: next   Ctrl+D: remove",
                self.theme.menu_disabled_style(),
            ),
        };
        frame.render_widget(
            Paragraph::new(footer).style(popup_style),
            Rect::new(inner.x, inner.bottom() - 1, inner.width, 1),
        );
    }

    fn render_markup_dialog(&self, frame: &mut Frame, area: Rect) {
        let Some(dialog) = &self.markup_dialog else {
            return;
        };
        let width = 72.min(area.width);
        let (height, footer) = if self.is_single_line_footnote() {
            (5, "Enter: apply   Esc: cancel")
        } else {
            let height = (area.height * 2 / 3).max(5);
            (height, "Ctrl+S: apply   Esc: cancel")
        };
        let title = match self.footnote_edit {
            Some(_) => "Footnote",
            None => "Edit Markup",
        };
        let height = height.min(area.height);
        let popup_area = Rect::new(
            area.x + (area.width - width) / 2,
            area.y + (area.height - height) / 2,
            width,
            height,
        );
        let popup_style = self.theme.menu_style();
        let block = Block::default()
            .title(title)
            .borders(Borders::ALL)
            .style(popup_style)
            .border_style(Style::default().fg(Color::Gray));
        let inner = block.inner(popup_area);
        frame.render_widget(Clear, popup_area);
        frame.render_widget(block, popup_area);
        if inner.height < 2 || inner.width < 2 {
            return;
        }

        let text_area = Rect::new(inner.x, inner.y, inner.width, inner.height - 1);
        let (row, column) = dialog.cursor();
        let caret = Line::from(dialog.lines()[row].chars().take(column).collect::<String>());
        let caret = caret.width() as u16;
        let scroll_x = (caret + 1).saturating_sub(text_area.width);
        let scroll_y = (row as u16 + 1).saturating_sub(text_area.height);
        let lines: Vec<Line> = dialog.lines().iter().map(|line| (&**line).into()).collect();
        frame.render_widget(
            Paragraph::new(lines)
                .style(popup_style)
                .scroll((scroll_y, scroll_x)),
            text_area,
        );
        frame.set_cursor_position(Position::new(
            text_area.x + caret - scroll_x,
            text_area.y + row as u16 - scroll_y,
        ));

        let footer = Span::styled(footer, self.theme.menu_disabled_style());
        frame.render_widget(
            Paragraph::new(footer).style(popup_style),
            Rect::new(inner.x, inner.bottom() - 1, inner.width, 1),
        );
    }

    fn render_prompt(&self, frame: &mut Frame, area: Rect) {
        let Some(prompt) = &self.prompt else {
            return;
        };
        let popup_style = self.theme.menu_style();
        let width = 60.min(area.width);
        let height = 6.min(area.height);
        let popup_area = Rect::new(
            area.x + (area.width - width) / 2,
            area.y + (area.height - height) / 2,
            width,
            height,
        );
        let block = Block::default()
            .title(prompt.title)
            .borders(Borders::ALL)
            .style(popup_style)
            .border_style(Style::default().fg(Color::Gray));
        let inner = block.inner(popup_area);
        frame.render_widget(Clear, popup_area);
        frame.render_widget(block, popup_area);

        frame.render_widget(
            Paragraph::new(prompt.message.as_str())
                .style(popup_style)
                .wrap(Wrap { trim: true }),
            Rect::new(
                inner.x,
                inner.y,
                inner.width,
                inner.height.saturating_sub(1).max(1),
            )
            .intersection(inner),
        );

        let mut spans = Vec::new();
        for (index, button) in prompt.buttons.iter().enumerate() {
            let style = if index == prompt.focus() {
                self.theme.menu_selected_style()
            } else {
                popup_style
            };
            // The first letter activates the button.
            let (key, rest) = button.label.split_at(1);
            if index > 0 {
                spans.push(Span::raw(" "));
            }
            spans.push(Span::styled("[ ", style));
            spans.push(Span::styled(key, style.add_modifier(Modifier::UNDERLINED)));
            spans.push(Span::styled(rest, style));
            spans.push(Span::styled(" ]", style));
        }
        let buttons = Rect::new(inner.x, inner.bottom().saturating_sub(1), inner.width, 1);
        frame.render_widget(
            Paragraph::new(Line::from(spans).right_aligned()).style(popup_style),
            buttons.intersection(inner),
        );
    }

    fn render_menu_bar(&self, frame: &mut Frame, area: Rect) -> Option<MenuArea> {
        let state = self.menu_bar.as_ref()?;
        if area.width == 0 || area.height == 0 {
            return None;
        }
        let bar_style = self.theme.menu_bar_style();
        let bar_area = Rect::new(area.x, area.y, area.width, 1);

        let mut spans = vec![Span::styled(" ", bar_style)];
        for (index, menu) in MENU_BAR.iter().enumerate() {
            let selected = index == state.selected_menu();
            let (text_style, accel_style) = if selected {
                (
                    self.theme.menu_bar_selected_style(),
                    self.theme.menu_bar_selected_accel_style(),
                )
            } else {
                (bar_style, self.theme.menu_bar_accel_style())
            };
            let accel_start = menu
                .title
                .char_indices()
                .nth(menu.accel_index)
                .map(|(byte, ch)| (byte, ch.len_utf8()))
                .unwrap_or((0, 0));
            let before = &menu.title[..accel_start.0];
            let accel = &menu.title[accel_start.0..accel_start.0 + accel_start.1];
            let after = &menu.title[accel_start.0 + accel_start.1..];
            spans.push(Span::styled(" ", text_style));
            spans.push(Span::styled(before, text_style));
            spans.push(Span::styled(accel, accel_style));
            spans.push(Span::styled(after, text_style));
            spans.push(Span::styled(" ", text_style));
        }
        frame.render_widget(Clear, bar_area);
        frame.render_widget(Paragraph::new(Line::from(spans)).style(bar_style), bar_area);

        self.render_menu_dropdown(frame, area, state.selected_menu(), state.dropdown_item()?)
    }

    fn render_menu_dropdown(
        &self,
        frame: &mut Frame,
        area: Rect,
        menu_index: usize,
        selected_item: usize,
    ) -> Option<MenuArea> {
        if area.width < 5 || area.height < 4 {
            return None;
        }
        let menu = &MENU_BAR[menu_index];
        // Resolve labels up front: checked toggles get a checkmark prefix.
        let rows: Vec<Option<(String, Option<&'static str>, bool)>> = menu
            .entries
            .iter()
            .map(|entry| match entry {
                MenuBarEntry::Separator => None,
                MenuBarEntry::Item(item) => {
                    let checked = item.action == Some(AppAction::ToggleRevealCodes)
                        && self.display.reveal_codes();
                    let label = if checked {
                        format!("✓ {}", item.label)
                    } else {
                        item.label.to_string()
                    };
                    let shortcut = match item.action {
                        Some(AppAction::Italic) if !self.keyboard_enhanced => Some("Esc I"),
                        _ => item.shortcut,
                    };
                    Some((label, shortcut, item.action.is_some()))
                }
            })
            .collect();

        let max_label_width = rows
            .iter()
            .flatten()
            .map(|(label, _, _)| label.chars().count())
            .max()
            .unwrap_or(0);
        let max_shortcut_width = rows
            .iter()
            .flatten()
            .filter_map(|(_, shortcut, _)| shortcut.map(|s| s.chars().count()))
            .max()
            .unwrap_or(0);
        let gap_width = if max_shortcut_width > 0 { 2 } else { 0 };
        let content_width = max_label_width + gap_width + max_shortcut_width;

        let width = ((content_width + 4) as u16).min(area.width);
        let height = (menu.entries.len() as u16 + 2).min(area.height.saturating_sub(1));
        let mut x = area.x + menu_title_offset(menu_index) as u16;
        if x + width > area.right() {
            x = area.right().saturating_sub(width);
        }
        let popup_area = Rect::new(x, area.y + 1, width, height);
        frame.render_widget(Clear, popup_area);

        let popup_style = self.theme.menu_style();
        let separator_width = popup_area.width.saturating_sub(2) as usize;
        let mut items = Vec::new();
        for row in &rows {
            match row {
                None => {
                    let line = "─".repeat(separator_width);
                    items.push(ListItem::new(Line::from(Span::styled(
                        line,
                        Style::default().fg(Color::DarkGray),
                    ))));
                }
                Some((label, shortcut, enabled)) => {
                    let content = format!(
                        " {label:<max_label_width$}{gap}{shortcut:>max_shortcut_width$} ",
                        gap = " ".repeat(gap_width),
                        shortcut = shortcut.unwrap_or(""),
                    );
                    let style = if *enabled {
                        Style::default()
                    } else {
                        self.theme.menu_disabled_style()
                    };
                    items.push(ListItem::new(Line::from(Span::styled(content, style))));
                }
            }
        }
        let highlight_style = match rows.get(selected_item) {
            Some(Some((_, _, false))) => self.theme.menu_selected_disabled_style(),
            _ => self.theme.menu_selected_style(),
        };
        let mut list_state = ListState::default();
        list_state.select(Some(selected_item));
        let list = List::new(items)
            .highlight_style(highlight_style)
            .style(popup_style)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .style(popup_style)
                    .border_style(Style::default().fg(Color::Gray)),
            );
        frame.render_stateful_widget(list, popup_area, &mut list_state);
        let menu_area = MenuArea {
            popup: popup_area,
            offset: list_state.offset(),
        };
        draw_scroll_hints(frame, menu_area, rows.len());
        Some(menu_area)
    }

    fn render_context_menu(&self, frame: &mut Frame, area: Rect) -> Option<MenuArea> {
        let menu = self.context_menu.as_ref()?;
        if area.width < 3 || area.height < 3 {
            return None;
        }

        let mut max_label_width = 0usize;
        let mut max_section_width = 0usize;
        let mut has_shortcuts = false;
        let mut max_shortcut_width = 0usize;
        for entry in menu.entries() {
            match entry {
                MenuEntry::Item(item) => {
                    max_label_width = max_label_width.max(item.label.chars().count());
                    if let Some(shortcut) = item.shortcut {
                        has_shortcuts = true;
                        max_shortcut_width = max_shortcut_width.max(shortcut.key.len_utf8());
                    }
                }
                MenuEntry::Section(title) => {
                    max_section_width = max_section_width.max(title.chars().count());
                }
                MenuEntry::Separator => {}
            }
        }

        let gap_width = if has_shortcuts { 2 } else { 0 };
        let shortcut_width = if has_shortcuts {
            max_shortcut_width.max(1)
        } else {
            0
        };
        let item_width = if has_shortcuts {
            max_label_width + gap_width + shortcut_width
        } else {
            max_label_width
        };
        let base_content_width = item_width.max(max_section_width);
        let content_width = base_content_width as u16;
        let min_width = 10.min(area.width);
        let width = (content_width + 4).min(area.width).max(min_width);
        let desired_height = (menu.entries().len() as u16 + 2).min(area.height);
        let height = desired_height.max(3.min(area.height));
        let popup_area = Rect::new(
            area.x + (area.width.saturating_sub(width)) / 2,
            area.y + (area.height.saturating_sub(height)) / 2,
            width,
            height,
        );
        frame.render_widget(Clear, popup_area);

        let separator_width = popup_area.width.saturating_sub(4).max(4) as usize;
        let popup_style = self.theme.menu_style();
        let mut items = Vec::new();
        let gap = if has_shortcuts { "  " } else { "" };
        for entry in menu.entries() {
            match entry {
                MenuEntry::Section(title) => {
                    items.push(ListItem::new(Line::from(Span::styled(
                        *title,
                        popup_style.add_modifier(Modifier::BOLD),
                    ))));
                }
                MenuEntry::Separator => {
                    let line = "─".repeat(separator_width);
                    items.push(ListItem::new(Line::from(Span::styled(
                        line,
                        Style::default().fg(Color::DarkGray),
                    ))));
                }
                MenuEntry::Item(item) => {
                    let content = if has_shortcuts {
                        let shortcut = item.shortcut.map(|s| s.key.to_string()).unwrap_or_default();
                        format!(
                            "{label:<label_width$}{gap}{shortcut:>shortcut_width$}",
                            label = item.label,
                            label_width = max_label_width,
                        )
                    } else {
                        item.label.to_string()
                    };
                    let style = if item.is_enabled() {
                        Style::default()
                    } else {
                        self.theme.menu_disabled_style()
                    };
                    items.push(ListItem::new(Line::from(Span::styled(content, style))));
                }
            }
        }
        let mut state = ListState::default();
        state.select(Some(menu.selected_index()));
        let highlight_style = match &menu.entries()[menu.selected_index()] {
            MenuEntry::Item(item) if !item.is_enabled() => {
                self.theme.menu_selected_disabled_style()
            }
            _ => self.theme.menu_selected_style(),
        };
        let list = List::new(items)
            .highlight_style(highlight_style)
            .style(popup_style)
            .block(
                Block::default()
                    .title("Format")
                    .borders(Borders::ALL)
                    .style(popup_style)
                    .border_style(Style::default().fg(Color::Gray)),
            );
        frame.render_stateful_widget(list, popup_area, &mut state);
        let menu_area = MenuArea {
            popup: popup_area,
            offset: state.offset(),
        };
        draw_scroll_hints(frame, menu_area, menu.entries().len());
        Some(menu_area)
    }

    // ----- event handling --------------------------------------------------

    pub fn handle_event(&mut self, event: Event) -> Result<()> {
        match event {
            Event::Key(key) => self.handle_key(key)?,
            Event::Mouse(mouse) => self.handle_mouse(mouse)?,
            Event::Paste(text) => {
                if self.prompt.is_some() || self.context_menu.is_some() || self.menu_bar.is_some() {
                    // Nothing to paste into.
                } else if self.file_dialog.is_some()
                    || self.link_dialog.is_some()
                    || self.picker.is_some()
                    || self.properties_dialog.is_some()
                    || self.markup_dialog.is_some()
                    || self.language_dialog.is_some()
                    || self.table_dialog.is_some()
                    || self.spell_dialog.is_some()
                    || self.find_bar.is_some()
                {
                    self.handle_dialog_paste(&text);
                } else if let Some(path) = dropped_files::parse(&text).into_iter().next() {
                    // There is only room for one document.
                    self.close_document(PendingCommand::Open(path));
                } else {
                    self.paste_text(&text);
                }
            }
            _ => {}
        }
        // Moving away and back again starts over.
        if self.pending_style().is_none() {
            self.typing_style = None;
        }
        Ok(())
    }

    fn handle_dialog_paste(&mut self, text: &str) {
        // The only one that has several lines.
        let is_single_line = self.is_single_line_footnote();
        if let Some(dialog) = &mut self.markup_dialog {
            if is_single_line {
                let text = text.trim_end_matches(['\r', '\n']);
                dialog.insert_str(&text.replace("\r\n", " ").replace(['\r', '\n'], " "));
            } else {
                dialog.insert_str(text);
            }
            return;
        }
        let clean: String = text.chars().filter(|c| !c.is_control()).collect();
        if let Some(dialog) = &mut self.file_dialog {
            dialog.insert_str(&clean);
        } else if let Some(dialog) = &mut self.link_dialog {
            dialog.insert_str(&clean);
            self.update_link_suggestions();
        } else if let Some(picker) = &mut self.picker {
            picker.insert_str(&clean);
        } else if let Some(dialog) = &mut self.properties_dialog {
            dialog.insert_str(&clean);
        } else if let Some(field) = &mut self.language_dialog {
            field.insert_str(&clean);
        } else if let Some(dialog) = &mut self.table_dialog {
            dialog.field.insert_str(&clean);
            dialog.update_cell();
        } else if let Some(dialog) = &mut self.spell_dialog {
            dialog.set_focus(SpellControl::ChangeTo);
            dialog.edit(|field| field.insert_str(&clean));
        } else if let Some(bar) = &mut self.find_bar {
            bar.focused().insert_str(&clean);
            if !bar.replacing {
                self.update_find_matches();
            }
        }
    }

    fn handle_key(&mut self, key: KeyEvent) -> Result<()> {
        if key.kind == KeyEventKind::Release {
            return Ok(());
        }

        // Modal overlays consume keys first.
        if self.prompt.is_some() {
            return self.handle_prompt_key(key);
        }
        if self.file_dialog.is_some() {
            return self.handle_file_dialog_key(key);
        }
        if self.link_dialog.is_some() {
            self.handle_link_dialog_key(key);
            return Ok(());
        }
        if self.spell_dialog.is_some() {
            self.handle_spell_dialog_key(key);
            return Ok(());
        }
        if self.picker.is_some() {
            self.handle_picker_key(key);
            return Ok(());
        }
        if self.properties_dialog.is_some() {
            self.handle_properties_key(key);
            return Ok(());
        }
        if self.markup_dialog.is_some() {
            self.handle_markup_key(key);
            return Ok(());
        }
        if self.language_dialog.is_some() {
            self.handle_language_key(key);
            return Ok(());
        }
        if self.table_dialog.is_some() {
            self.handle_table_key(key);
            return Ok(());
        }
        if self.find_bar.is_some() {
            self.handle_find_key(key);
            return Ok(());
        }
        if self.context_menu.is_some() {
            self.handle_context_menu_key(key);
            return Ok(());
        }
        if self.menu_bar.is_some() {
            return self.handle_menu_bar_key(key);
        }

        let code = key.code;
        let m = key.modifiers;
        let ctrl = m.contains(KeyModifiers::CONTROL);
        let shift = m.contains(KeyModifiers::SHIFT);
        let alt = m.contains(KeyModifiers::ALT);

        // Menu activation.
        if code == KeyCode::F(10) {
            self.menu_bar = Some(MenuBarState::new());
            return Ok(());
        }
        if alt
            && let KeyCode::Char(ch) = code
            && let Some(index) = menu_with_accel(ch.to_ascii_lowercase())
        {
            self.menu_bar = Some(MenuBarState::open_at(index));
            return Ok(());
        }

        match (code, ctrl, alt) {
            // File / app
            (KeyCode::Char('q'), true, _) => self.close_document(PendingCommand::Quit),
            (KeyCode::Char('s'), true, _) => self.save()?,
            (KeyCode::Char('o'), true, _) => self.open_file_dialog(FileDialogKind::Open),
            (KeyCode::Char('n'), true, _) => self.close_document(PendingCommand::New),
            // Terminals disagree on whether Shift changes the letter.
            (KeyCode::Char('z' | 'Z'), true, _) if shift => self.redo(),
            (KeyCode::Char('a' | 'A'), true, _) if shift => self.select_all(),
            (KeyCode::Char('z'), true, _) => self.undo(),
            (KeyCode::Char('y'), true, _) => self.redo(),
            (KeyCode::Char('c'), true, _) => {
                self.copy_selection();
            }
            (KeyCode::Char('x'), true, _) => {
                self.cut_selection();
            }
            (KeyCode::Char('v'), true, _) => self.paste_from_clipboard(),
            (KeyCode::Char('b'), true, _) => self.apply_inline_style(InlineStyle::Bold),
            // Terminals that cannot tell Ctrl+I from Tab report it as Tab.
            (KeyCode::Char('i'), true, _) => self.apply_inline_style(InlineStyle::Italic),
            (KeyCode::Char('u'), true, _) => self.apply_inline_style(InlineStyle::Underline),
            (KeyCode::Char('k'), true, _) => self.open_link_dialog(),
            (KeyCode::Char('f'), true, _) => self.open_find_bar(),
            (KeyCode::F(2), _, _) => self.open_table_dialog(),
            (KeyCode::F(4), _, _) => self.open_footnote_dialog(),
            (KeyCode::F(3), _, _) => self.find_again(!shift),
            (KeyCode::Char('g'), true, _) => self.open_outline(),
            // Spell check (the Tools menu lists F7 as the accelerator).
            (KeyCode::F(7), _, _) => self.start_spell_check(),
            // Reveal codes (the View menu lists F9 as the accelerator).
            (KeyCode::F(9), _, _) => self.toggle_reveal_codes(),
            // Esc and Ctrl+Space open the formatting/context menu.
            (KeyCode::Char(' '), true, _) => self.open_context_menu(),
            (KeyCode::Esc, _, _) => self.open_context_menu(),
            (KeyCode::Char('p'), true, _) => self.insert_continuation(),
            (KeyCode::Char('j'), true, _) => self.insert_line_break(),

            // Word delete
            (KeyCode::Char('w'), true, _) => self.delete_word_backward(),
            (KeyCode::Backspace, true, _) | (KeyCode::Backspace, _, true) => {
                self.delete_word_backward()
            }
            (KeyCode::Delete, true, _) | (KeyCode::Delete, _, true) => self.delete_word_forward(),

            (KeyCode::Up, true, _) => self.move_paragraph(false, shift),
            (KeyCode::Down, true, _) => self.move_paragraph(true, shift),

            (KeyCode::Up, false, true) => self.move_paragraphs(true),
            (KeyCode::Down, false, true) => self.move_paragraphs(false),

            // Word movement
            (KeyCode::Left, true, _) => self.move_horizontal(false, true, shift),
            (KeyCode::Right, true, _) => self.move_horizontal(true, true, shift),

            (KeyCode::Home, true, _) => self.move_document_edge(false, shift),
            (KeyCode::End, true, _) => self.move_document_edge(true, shift),

            // Emacs-style line nav
            (KeyCode::Char('a'), true, _) => self.move_line_start(false),
            (KeyCode::Char('e'), true, _) => self.move_line_end(false),

            // Editing
            (KeyCode::Enter, false, false) if shift => self.insert_line_break(),
            (KeyCode::Enter, true, _) => self.insert_line_break(),
            (KeyCode::Enter, false, false) => self.insert_paragraph_break(),
            (KeyCode::Backspace, false, false) => self.backspace(),
            (KeyCode::Delete, false, false) => self.delete_forward(),
            (KeyCode::Tab, false, false) => self.tab(false),
            (KeyCode::BackTab, _, _) => self.tab(true),
            // Most terminals send the same code for Ctrl+] and Ctrl+5, which is
            // reported as the latter.
            (KeyCode::Char(']' | '5'), true, false) => self.tab(false),

            // Plain movement
            (KeyCode::Left, false, false) => self.move_horizontal(false, false, shift),
            (KeyCode::Right, false, false) => self.move_horizontal(true, false, shift),
            (KeyCode::Up, false, false) => self.move_vertical(false, shift),
            (KeyCode::Down, false, false) => self.move_vertical(true, shift),
            (KeyCode::Home, false, false) => self.move_line_start(shift),
            (KeyCode::End, false, false) => self.move_line_end(shift),
            (KeyCode::PageUp, false, false) => self.move_page(false, shift),
            (KeyCode::PageDown, false, false) => self.move_page(true, shift),

            (KeyCode::Char(ch), false, false) => self.insert_char(ch),
            (KeyCode::Char(ch), false, _) if shift => self.insert_char(ch),
            _ => {}
        }
        Ok(())
    }

    fn tab(&mut self, back: bool) {
        // Tab is dedicated to list/paragraph structure — no fallback text insertion.
        // Shift-Tab lifts a paragraph out of its container one level (list or quote);
        // Tab nests a list item deeper or a paragraph into the container above it.
        // Inside a definition list the pair switches a line between the two halves: Tab
        // makes a term a paragraph of the definition above, Shift-Tab makes a definition
        // the next term.
        let editor = self.display.editor();
        if back {
            if editor.can_outdent() {
                self.unindent();
            } else if editor.selected_blocks().is_none() && editor.cursor_can_unnest() {
                self.status("The selected paragraphs are not in the same container");
            }
        } else if editor.cursor_can_indent() {
            self.indent();
        }
    }

    fn run_selected_menu_item(&mut self) {
        let action = self.context_menu.take().and_then(|m| m.current_action());
        if let Some(action) = action {
            self.execute_menu_action(action);
        }
    }

    fn handle_context_menu_key(&mut self, key: KeyEvent) {
        let code = key.code;
        let m = key.modifiers;
        // Toggle/close shortcuts.
        if is_context_menu_shortcut(code, m) {
            self.context_menu = None;
            return;
        }
        match code {
            KeyCode::Up => {
                if let Some(menu) = &mut self.context_menu {
                    menu.move_selection(-1);
                }
            }
            KeyCode::Down => {
                if let Some(menu) = &mut self.context_menu {
                    menu.move_selection(1);
                }
            }
            KeyCode::Enter => self.run_selected_menu_item(),
            _ => {
                let result = self
                    .context_menu
                    .as_mut()
                    .map(|menu| menu.shortcut_action(code, m));
                if let Some((matched, action)) = result
                    && matched
                {
                    self.context_menu = None;
                    if let Some(action) = action {
                        self.execute_menu_action(action);
                    }
                }
            }
        }
    }

    fn handle_menu_bar_key(&mut self, key: KeyEvent) -> Result<()> {
        let code = key.code;
        match code {
            KeyCode::Esc | KeyCode::F(10) => self.menu_bar = None,
            KeyCode::Left => {
                if let Some(state) = &mut self.menu_bar {
                    state.move_menu(-1);
                }
            }
            KeyCode::Right => {
                if let Some(state) = &mut self.menu_bar {
                    state.move_menu(1);
                }
            }
            KeyCode::Up => {
                if let Some(state) = &mut self.menu_bar {
                    state.move_item(-1);
                }
            }
            KeyCode::Down => {
                if let Some(state) = &mut self.menu_bar {
                    if state.dropdown_item().is_none() {
                        state.open_dropdown();
                    } else {
                        state.move_item(1);
                    }
                }
            }
            KeyCode::Enter => {
                let action = self.menu_bar.as_ref().and_then(|s| s.selected_action());
                if let Some(action) = action {
                    self.menu_bar = None;
                    self.execute_app_action(action)?;
                } else if let Some(state) = &mut self.menu_bar {
                    state.open_dropdown();
                }
            }
            KeyCode::Char(ch) => {
                if let Some(index) = menu_with_accel(ch.to_ascii_lowercase())
                    && let Some(state) = &mut self.menu_bar
                {
                    state.select_menu(index);
                    state.open_dropdown();
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn handle_prompt_key(&mut self, key: KeyEvent) -> Result<()> {
        let Some(prompt) = &mut self.prompt else {
            return Ok(());
        };
        let action = match key.code {
            KeyCode::Esc => Some(PromptAction::Cancel),
            KeyCode::Enter => Some(prompt.focused_action()),
            KeyCode::Char(ch) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                prompt.action_for_key(ch)
            }
            KeyCode::Left | KeyCode::BackTab => {
                prompt.move_focus(-1);
                None
            }
            KeyCode::Right | KeyCode::Tab => {
                prompt.move_focus(1);
                None
            }
            _ => None,
        };
        match action {
            Some(action) => self.run_prompt_action(action),
            None => Ok(()),
        }
    }

    fn handle_file_dialog_key(&mut self, key: KeyEvent) -> Result<()> {
        let code = key.code;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match (code, ctrl) {
            (KeyCode::Esc, _) => {
                self.file_dialog = None;
                self.pending_command = None;
            }
            (KeyCode::Enter, _) => {
                let result = self.file_dialog.as_mut().map(|d| d.enter());
                if let Some(FileDialogResult::Accept(path)) = result {
                    self.accept_file_dialog(path);
                }
            }
            (KeyCode::Tab, _) => {
                if let Some(d) = &mut self.file_dialog {
                    d.complete();
                }
            }
            (KeyCode::Up, _) => {
                if let Some(d) = &mut self.file_dialog {
                    d.move_selection(-1);
                }
            }
            (KeyCode::Down, _) => {
                if let Some(d) = &mut self.file_dialog {
                    d.move_selection(1);
                }
            }
            (KeyCode::Left, _) => {
                if let Some(d) = &mut self.file_dialog {
                    d.move_cursor_left();
                }
            }
            (KeyCode::Right, _) => {
                if let Some(d) = &mut self.file_dialog {
                    d.move_cursor_right();
                }
            }
            (KeyCode::Char('a'), true) => {
                if let Some(d) = &mut self.file_dialog {
                    d.move_cursor_start();
                }
            }
            (KeyCode::Char('e'), true) => {
                if let Some(d) = &mut self.file_dialog {
                    d.move_cursor_end();
                }
            }
            (KeyCode::Char('w'), true) => {
                if let Some(d) = &mut self.file_dialog {
                    d.delete_word_backward();
                }
            }
            (KeyCode::Backspace, _) => {
                if let Some(d) = &mut self.file_dialog {
                    d.backspace();
                }
            }
            (KeyCode::Delete, _) => {
                if let Some(d) = &mut self.file_dialog {
                    d.delete();
                }
            }
            (KeyCode::Char(ch), false) => {
                if !ch.is_control()
                    && let Some(d) = &mut self.file_dialog
                {
                    d.insert_char(ch);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn handle_picker_key(&mut self, key: KeyEvent) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        let page = (self.last_viewport_height / 2).max(1) as i32;
        match key.code {
            KeyCode::Esc => self.picker = None,
            KeyCode::Enter => {
                let target = picker.selected_target();
                self.picker = None;
                match target {
                    Some(PickerTarget::Position(position)) => self.go_to(position),
                    Some(PickerTarget::Language(language)) => self.set_spell_language(language),
                    Some(PickerTarget::Download(language)) => {
                        self.offer_download(&language);
                    }
                    None => {}
                }
            }
            KeyCode::Up => picker.move_selection(-1),
            KeyCode::Down => picker.move_selection(1),
            KeyCode::PageUp => picker.move_selection(-page),
            KeyCode::PageDown => picker.move_selection(page),
            KeyCode::Backspace => picker.backspace(),
            KeyCode::Char(ch) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                picker.insert_str(ch.encode_utf8(&mut [0; 4]));
            }
            _ => {}
        }
    }

    fn handle_properties_key(&mut self, key: KeyEvent) {
        let Some(dialog) = &mut self.properties_dialog else {
            return;
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => self.properties_dialog = None,
            KeyCode::Enter => self.apply_properties(),
            KeyCode::Char('s') if ctrl => self.apply_properties(),
            KeyCode::Char('d') if ctrl => dialog.remove_row(),
            KeyCode::Char('a') if ctrl => dialog.move_cursor(isize::MIN),
            KeyCode::Char('e') if ctrl => dialog.move_cursor(isize::MAX),
            KeyCode::Char(ch) if !ctrl => dialog.insert_str(ch.encode_utf8(&mut [0; 4])),
            KeyCode::Tab => dialog.focus_next(),
            KeyCode::BackTab => dialog.focus_previous(),
            KeyCode::Backspace => dialog.backspace(),
            KeyCode::Delete => dialog.delete(),
            KeyCode::Left => dialog.move_cursor(-1),
            KeyCode::Right => dialog.move_cursor(1),
            KeyCode::Up => dialog.move_row(-1),
            KeyCode::Down => dialog.move_row(1),
            KeyCode::Home => dialog.move_cursor(isize::MIN),
            KeyCode::End => dialog.move_cursor(isize::MAX),
            _ => {}
        }
    }

    fn handle_markup_key(&mut self, key: KeyEvent) {
        let is_single_line = self.is_single_line_footnote();
        let Some(dialog) = &mut self.markup_dialog else {
            return;
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let page = (self.last_viewport_height / 2).max(1) as i32;
        match key.code {
            KeyCode::Esc => self.close_markup_dialog(),
            KeyCode::Enter if is_single_line => self.apply_footnote(),
            KeyCode::Char('s') if ctrl && self.footnote_edit.is_some() => self.apply_footnote(),
            KeyCode::Char('s') if ctrl => self.apply_markup(),
            KeyCode::Char('a') if ctrl => dialog.move_line_start(),
            KeyCode::Char('e') if ctrl => dialog.move_line_end(),
            KeyCode::Char(ch) if !ctrl => dialog.insert_char(ch),
            KeyCode::Enter => dialog.insert_newline(),
            KeyCode::Tab => dialog.indent(),
            KeyCode::Backspace => dialog.backspace(),
            KeyCode::Delete => dialog.delete(),
            KeyCode::Left => dialog.move_horizontal(-1),
            KeyCode::Right => dialog.move_horizontal(1),
            KeyCode::Up => dialog.move_vertical(-1),
            KeyCode::Down => dialog.move_vertical(1),
            KeyCode::PageUp => dialog.move_vertical(-page),
            KeyCode::PageDown => dialog.move_vertical(page),
            KeyCode::Home => dialog.move_line_start(),
            KeyCode::End => dialog.move_line_end(),
            _ => {}
        }
    }

    fn handle_link_dialog_key(&mut self, key: KeyEvent) {
        let target = |app: &Self| app.link_dialog.as_ref().map(|d| d.target().to_string());
        let before = target(self);
        self.edit_link_dialog(key);
        if target(self) != before {
            self.update_link_suggestions();
        }
    }

    fn edit_link_dialog(&mut self, key: KeyEvent) {
        let code = key.code;
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match code {
            KeyCode::Esc => self.cancel_link_dialog(),
            KeyCode::Enter => {
                let accepted = self.link_dialog.as_mut().map(|d| d.accept_suggestion());
                if accepted == Some(false) {
                    self.accept_link_dialog();
                }
            }
            KeyCode::Tab | KeyCode::Down => {
                if let Some(d) = &mut self.link_dialog {
                    let handled = match code {
                        KeyCode::Tab => d.complete_target(),
                        _ => d.move_suggestion(1),
                    };
                    if !handled {
                        d.focus_next();
                    }
                }
            }
            KeyCode::BackTab | KeyCode::Up => {
                if let Some(d) = &mut self.link_dialog
                    && !(code == KeyCode::Up && d.move_suggestion(-1))
                {
                    d.focus_prev();
                }
            }
            KeyCode::Char(' ') if self.link_field_is_button() => self.activate_link_button(),
            KeyCode::Left => {
                if let Some(d) = &mut self.link_dialog {
                    d.move_cursor_left();
                }
            }
            KeyCode::Right => {
                if let Some(d) = &mut self.link_dialog {
                    d.move_cursor_right();
                }
            }
            KeyCode::Char('a') if ctrl => {
                if let Some(d) = &mut self.link_dialog {
                    d.move_cursor_start();
                }
            }
            KeyCode::Char('e') if ctrl => {
                if let Some(d) = &mut self.link_dialog {
                    d.move_cursor_end();
                }
            }
            KeyCode::Char('w') if ctrl => {
                if let Some(d) = &mut self.link_dialog {
                    d.delete_word_backward();
                }
            }
            KeyCode::Backspace => {
                if let Some(d) = &mut self.link_dialog {
                    d.backspace();
                }
            }
            KeyCode::Delete => {
                if let Some(d) = &mut self.link_dialog {
                    d.delete();
                }
            }
            KeyCode::Char(ch) => {
                if (!ch.is_control() || shift)
                    && let Some(d) = &mut self.link_dialog
                {
                    d.insert_char(ch);
                }
            }
            _ => {}
        }
    }

    fn handle_spell_dialog_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        // Esc and a second F7 both leave the pass; every other key is either a
        // dialog command or an edit of the replacement field.
        match key.code {
            KeyCode::Esc | KeyCode::F(7) => return self.spell_stop(),
            KeyCode::Enter => return self.activate_spell_control(),
            KeyCode::Char(' ') if self.spell_focus_is_button() => {
                return self.activate_spell_control();
            }
            KeyCode::Char('z') if ctrl => return self.spell_undo(),
            KeyCode::Char('r') if ctrl => return self.spell_replace(false),
            KeyCode::Char('n') if ctrl => return self.spell_ignore(false),
            KeyCode::Char('p') if ctrl => return self.spell_previous(),
            _ => {}
        }
        let Some(dialog) = &mut self.spell_dialog else {
            return;
        };
        match key.code {
            KeyCode::Tab => dialog.focus_next(),
            KeyCode::BackTab => dialog.focus_prev(),
            KeyCode::Up => dialog.select_suggestion(-1),
            KeyCode::Down => dialog.select_suggestion(1),
            KeyCode::Left => dialog.edit(TextField::move_left),
            KeyCode::Right => dialog.edit(TextField::move_right),
            KeyCode::Home => dialog.edit(TextField::move_start),
            KeyCode::End => dialog.edit(TextField::move_end),
            KeyCode::Char('a') if ctrl => dialog.edit(TextField::move_start),
            KeyCode::Char('e') if ctrl => dialog.edit(TextField::move_end),
            KeyCode::Char('w') if ctrl => dialog.edit(TextField::delete_word_backward),
            KeyCode::Backspace => dialog.edit(TextField::backspace),
            KeyCode::Delete => dialog.edit(TextField::delete),
            KeyCode::Char(ch) if !ctrl => {
                dialog.edit(|field| field.insert_str(ch.encode_utf8(&mut [0; 4])));
            }
            _ => {}
        }
    }

    fn handle_spell_dialog_mouse(&mut self, mouse: MouseEvent) {
        let Some(dialog) = &mut self.spell_dialog else {
            return;
        };
        match mouse.kind {
            MouseEventKind::ScrollUp => dialog.select_suggestion(-1),
            MouseEventKind::ScrollDown => dialog.select_suggestion(1),
            MouseEventKind::Down(MouseButton::Left) => {
                let position = Position::new(mouse.column, mouse.row);
                let mut targets = self.spell_targets.iter();
                let target = targets.find(|(area, _)| area.contains(position));
                match target.map(|(_, target)| *target) {
                    Some(SpellTarget::Field { area, scroll }) => {
                        dialog.set_focus(SpellControl::ChangeTo);
                        let column = mouse.column.saturating_sub(area.x) + scroll;
                        dialog.edit(|field| field.move_to_column(column.into()));
                    }
                    Some(SpellTarget::Suggestion(index)) => {
                        dialog.set_focus(SpellControl::ChangeTo);
                        dialog.pick_suggestion(index);
                    }
                    Some(SpellTarget::Control(control)) => {
                        dialog.set_focus(control);
                        self.activate_spell_control();
                    }
                    None => {}
                }
            }
            _ => {}
        }
    }

    fn spell_focus_is_button(&self) -> bool {
        self.spell_dialog
            .as_ref()
            .map(|dialog| dialog.focus().is_button())
            .unwrap_or(false)
    }

    fn link_field_is_button(&self) -> bool {
        self.link_dialog
            .as_ref()
            .map(|d| d.focus().is_button())
            .unwrap_or(false)
    }

    fn activate_link_button(&mut self) {
        let Some(dialog) = &self.link_dialog else {
            return;
        };
        match dialog.focus() {
            LinkField::Open => {
                let target = dialog.target().to_string();
                if target.is_empty() {
                    self.status("No link target to open");
                } else {
                    if self.interactive {
                        open_in_browser(&target).ok();
                    }
                    self.status(format!("Opening {target}…"));
                }
            }
            LinkField::Cancel => self.cancel_link_dialog(),
            LinkField::Save => self.accept_link_dialog(),
            _ => {}
        }
    }

    // ----- mouse -----------------------------------------------------------

    fn handle_mouse(&mut self, mouse: MouseEvent) -> Result<()> {
        if self.context_menu.is_some() || self.menu_bar.is_some() {
            return self.handle_menu_mouse(mouse);
        }
        if self.spell_dialog.is_some() && self.prompt.is_none() {
            self.handle_spell_dialog_mouse(mouse);
            return Ok(());
        }
        // The other dialogs ignore the mouse for now.
        if self.prompt.is_some()
            || self.file_dialog.is_some()
            || self.link_dialog.is_some()
            || self.picker.is_some()
            || self.properties_dialog.is_some()
            || self.markup_dialog.is_some()
            || self.language_dialog.is_some()
            || self.table_dialog.is_some()
            || self.find_bar.is_some()
        {
            return Ok(());
        }

        match mouse.kind {
            MouseEventKind::ScrollUp => self.scroll_by(-MOUSE_SCROLL_LINES),
            MouseEventKind::ScrollDown => self.scroll_by(MOUSE_SCROLL_LINES),
            MouseEventKind::Down(MouseButton::Left) => {
                let extend = mouse.modifiers.contains(KeyModifiers::SHIFT);
                self.mouse_down(mouse.column, mouse.row, extend);
            }
            MouseEventKind::Drag(MouseButton::Left) => self.mouse_drag(mouse.column, mouse.row),
            MouseEventKind::Up(MouseButton::Left) => self.drag_state = None,
            _ => {}
        }
        Ok(())
    }

    /// Clicks run the entry they hit, or close the menu when they miss it.
    fn handle_menu_mouse(&mut self, mouse: MouseEvent) -> Result<()> {
        let delta = match mouse.kind {
            MouseEventKind::ScrollUp => -1,
            MouseEventKind::ScrollDown => 1,
            MouseEventKind::Down(MouseButton::Left) => 0,
            MouseEventKind::Up(MouseButton::Left) => {
                self.drag_state = None;
                return Ok(());
            }
            _ => return Ok(()),
        };
        let position = Position::new(mouse.column, mouse.row);
        let menu_area = self.menu_area;
        let hit = menu_area.is_some_and(|area| area.popup.contains(position));
        let entry = menu_area.and_then(|area| area.entry_at(position));

        if let Some(menu) = &mut self.context_menu {
            if delta != 0 {
                menu.move_selection(delta);
            } else if !hit {
                self.context_menu = None;
            } else if let Some(entry) = entry {
                menu.select(entry);
                if menu.selected_index() == entry && menu.current_action().is_some() {
                    self.run_selected_menu_item();
                }
            }
        } else if let Some(menu) = &mut self.menu_bar {
            if delta != 0 {
                menu.move_item(delta);
            } else if mouse.row == self.last_text_area.y
                && let Some(index) = menu_at_column(mouse.column as usize)
            {
                menu.select_menu(index);
            } else if !hit {
                self.menu_bar = None;
            } else if let Some(entry) = entry {
                menu.select_item(entry);
                if menu.dropdown_item() == Some(entry)
                    && let Some(action) = menu.selected_action()
                {
                    self.menu_bar = None;
                    self.execute_app_action(action)?;
                }
            }
        }
        Ok(())
    }

    fn mouse_down(&mut self, column: u16, row: u16, extend: bool) {
        // Scrollbar?
        if column == self.last_scrollbar_column
            && let Some(geometry) = self.scrollbar_geometry()
        {
            let rel = row.saturating_sub(self.last_text_area.y) as usize;
            let knob_end = geometry.knob_start + geometry.knob_size;
            let on_knob = rel >= geometry.knob_start && rel < knob_end;
            // Grabbing the knob keeps it under the pointer; clicking the track
            // jumps the knob to center on the click (and a plain click — no drag —
            // scrolls right away, which is what most terminals don't deliver a
            // drag stream for).
            let anchor = if on_knob {
                rel - geometry.knob_start
            } else {
                geometry.knob_size / 2
            }
            .min(geometry.knob_size.saturating_sub(1));
            self.drag_state = Some(DragState::Scrollbar {
                anchor_within_knob: anchor,
            });
            self.scrollbar_drag(row, anchor);
            return;
        }

        let Some(pos) = self.position_at(column, row) else {
            return;
        };

        self.drag_position = (column, row);
        if extend {
            self.display.cursor_mut().extend_selection_to(pos);
            self.drag_state = Some(DragState::Text);
            self.last_click_instant = None;
            self.follow_cursor = false;
            return;
        }

        let now = Instant::now();
        let same_spot = self.last_click_position == Some((column, row))
            && self.last_click_button == Some(MouseButton::Left)
            && self
                .last_click_instant
                .map(|t| now.duration_since(t) < DOUBLE_CLICK_TIMEOUT)
                .unwrap_or(false);
        self.mouse_click_count = if same_spot {
            (self.mouse_click_count % 3) + 1
        } else {
            1
        };
        self.last_click_instant = Some(now);
        self.last_click_position = Some((column, row));
        self.last_click_button = Some(MouseButton::Left);

        match self.mouse_click_count {
            2 if self.at_table() => self.open_table_dialog(),
            2 => self.display.cursor_mut().select_word_at(pos),
            3 => self.display.cursor_mut().select_line_at(pos),
            _ => {
                self.display.cursor_mut().set_cursor(pos);
                self.drag_state = Some(DragState::Text);
            }
        }
        self.follow_cursor = false;
    }

    fn mouse_drag(&mut self, column: u16, row: u16) {
        match self.drag_state.clone() {
            Some(DragState::Scrollbar { anchor_within_knob }) => {
                self.scrollbar_drag(row, anchor_within_knob);
            }
            Some(DragState::Text) => {
                self.drag_position = (column, row);
                self.drag_selection();
            }
            None => {}
        }
    }

    /// Whether selecting text with the mouse scrolls up (-1), down (1), or not at
    /// all. There is nothing above the text, so its first row has to do.
    fn drag_scroll_direction(&self) -> i32 {
        let row = self.drag_position.1;
        if !matches!(self.drag_state, Some(DragState::Text)) {
            0
        } else if row <= self.last_text_area.top() && self.display.scroll_offset() > 0 {
            -1
        } else if row >= self.last_text_area.bottom() {
            1
        } else {
            0
        }
    }

    /// Extend the selection to the mouse, and scroll if it is at the edge.
    fn drag_selection(&mut self) {
        let direction = self.drag_scroll_direction();
        if direction != 0 {
            self.scroll_by(direction);
        }
        let area = self.last_text_area;
        let (column, row) = self.drag_position;
        let column = column.min(area.right().saturating_sub(1)).max(area.left());
        let row = row.min(area.bottom().saturating_sub(1)).max(area.top());
        if let Some(pos) = self.position_at(column, row) {
            self.display.cursor_mut().extend_selection_to(pos);
        }
    }

    fn scrollbar_drag(&mut self, row: u16, anchor_within_knob: usize) {
        let Some(geometry) = self.scrollbar_geometry() else {
            return;
        };
        let viewport = self.last_viewport_height;
        let total = self.last_total_lines;
        if viewport == 0 || total <= viewport {
            return;
        }
        let rel = row.saturating_sub(self.last_text_area.y) as usize;
        let knob_travel = viewport.saturating_sub(geometry.knob_size).max(1);
        let new_start = rel.saturating_sub(anchor_within_knob).min(knob_travel);
        let max_scroll = total - viewport;
        let scroll = new_start * max_scroll / knob_travel;
        self.display.set_scroll(scroll as i32);
        self.follow_cursor = false;
    }

    /// Map a terminal cell to a document position via the engine (widget-relative
    /// coordinates). Returns `None` for clicks outside the editor text area.
    fn position_at(&mut self, column: u16, row: u16) -> Option<DocumentPosition> {
        let area = self.last_text_area;
        if column < area.x
            || column >= area.x + area.width
            || row < area.y
            || row >= area.y + area.height
        {
            return None;
        }
        let mut x = (column - area.x) as i32;
        let y = (row - area.y) as i32;
        if let Some(scroll) = self.line_scroll
            && scroll.row == row as i32
        {
            x += scroll.offset;
        }
        Some(self.display.xy_to_position(x, y))
    }
}

/// Puts the label of the selected blocks in brackets. There is one for each container around
/// the cursor, starting with the outermost one, and one for the paragraph it is in.
fn mark_selected_blocks(crumbs: &mut Vec<String>, range: &BlockRange) {
    let (index, is_item) = match range {
        BlockRange::Paragraphs { first, .. } => (first.len() - 1, false),
        BlockRange::Items { list, .. } => (list.len() - 1, true),
    };
    if index == crumbs.len() {
        // The only paragraph of a quote usually goes without saying.
        crumbs.push("Text".to_string());
    }
    let Some(crumb) = crumbs.get_mut(index) else {
        return;
    };
    *crumb = match (range.count(), is_item) {
        (1, false) => format!("[{crumb}]"),
        (1, true) => format!("[{crumb} Item]"),
        (count, false) => format!("[{count} Blocks]"),
        (count, true) => format!("[{count} {crumb} Items]"),
    };
}

/// A dialog's horizontal rule, `width` cells wide.
fn rule_line(width: usize) -> Line<'static> {
    Line::from(Span::styled(
        "─".repeat(width),
        Style::default().fg(Color::DarkGray),
    ))
}

/// Something to click in the spell-check dialog.
#[derive(Clone, Copy, Debug, PartialEq)]
enum SpellTarget {
    /// The replacement, whose text is in this area, scrolled by this many columns.
    Field {
        area: Rect,
        scroll: u16,
    },
    Suggestion(usize),
    Control(SpellControl),
}

/// Whether a spell-dialog button can act: replacing needs a replacement that
/// differs from the flagged word; the other commands are always available.
fn spell_control_enabled(control: SpellControl, dialog: &SpellDialogState) -> bool {
    match control {
        SpellControl::Replace | SpellControl::ReplaceAll => dialog.can_replace(),
        _ => true,
    }
}

/// The spell-check dialog's buttons, laid out as they're drawn: left to right,
/// top row before bottom. Also the Tab order (see `spell_dialog::FOCUS_ORDER`).
fn spell_button_grid() -> [[(SpellControl, &'static str); 3]; 2] {
    [
        [
            (SpellControl::Replace, "[ Replace ]"),
            (SpellControl::ReplaceAll, "[ Replace All ]"),
            (SpellControl::Add, "[ Add to Dictionary ]"),
        ],
        [
            (SpellControl::Ignore, "[ Ignore ]"),
            (SpellControl::IgnoreAll, "[ Ignore All ]"),
            (SpellControl::Close, "[ Close ]"),
        ],
    ]
}

/// Status-bar breadcrumb label for the block under the cursor, matching classic
/// Pure (which used `tdoc::ParagraphType`'s `Display`). Plain top-level body text
/// carries no label, so it returns `""`.
fn block_type_label(block: BlockType) -> &'static str {
    match block {
        BlockType::Paragraph => "Text",
        BlockType::Heading { level: 1 } => "Header Lvl 1",
        BlockType::Heading { level: 2 } => "Header Lvl 2",
        BlockType::Heading { level: 3 } => "Header Lvl 3",
        BlockType::Heading { level: 4 } => "Header Lvl 4",
        BlockType::Heading { level: 5 } => "Header Lvl 5",
        BlockType::Heading { .. } => "Header Lvl 6",
        BlockType::CodeBlock { .. } => "Code Block",
        BlockType::BlockQuote => "Quote",
        BlockType::Alert { .. } => "Alert",
        BlockType::ListItem {
            checkbox: Some(_), ..
        } => "Checklist",
        BlockType::ListItem { ordered: true, .. } => "Ordered List",
        BlockType::ListItem { .. } => "Unordered List",
        BlockType::Table { .. } => "Table",
        BlockType::HorizontalRule => "Horizontal Rule",
        // A definition's *body* keeps its own type (Text, Heading, …), so only a
        // term reports as the list — which is the useful thing to name here.
        BlockType::DefinitionTerm { .. } => "Definition List",
    }
}

/// Classic-Pure `(top, bottom)` block margins in line units (see
/// `rutle`'s `classic_margins`). Used to count content lines the way the
/// old renderer did: only headings and rules carry margins.
///
/// This must stay in step with `classic_margins`, or the status bar's line
/// numbers drift away from what the engine actually laid out.
fn classic_block_margins(pt: ParagraphType) -> (i32, i32) {
    match pt {
        ParagraphType::Header1 => (3, 3),
        ParagraphType::Header2 => (3, 2),
        ParagraphType::Header3
        | ParagraphType::Header4
        | ParagraphType::Header5
        | ParagraphType::Header6 => (2, 1),
        ParagraphType::HorizontalRule => (2, 2),
        _ => (0, 0),
    }
}

/// All paragraphs except for footnotes.
fn shown_paragraphs(doc: &Document) -> impl Iterator<Item = &tdoc::Paragraph> {
    let paragraphs = doc.paragraphs.iter();
    paragraphs.filter(|paragraph| paragraph.footnote_label().is_none())
}

/// Count words across the whole document (content, list entries, checklist
/// items and nested children), matching classic Pure's status-bar word count.
fn count_words(doc: &Document) -> usize {
    // A word can span several spans, so collect the text first.
    fn words_in_spans(spans: &[tdoc::Span]) -> usize {
        fn push_text(spans: &[tdoc::Span], text: &mut String) {
            for span in spans {
                // That would be the label of the footnote.
                if span.style != InlineStyle::Footnote {
                    text.push_str(&span.text);
                }
                push_text(&span.children, text);
            }
        }
        let mut text = String::new();
        push_text(spans, &mut text);
        // The mark of an image is not part of the text.
        let text = images::visible_text(&text);
        let words = text.split_whitespace().filter(|word| *word != images::MARK);
        words.count()
    }
    // A checklist item nests items, not paragraphs, so it recurses on itself.
    fn words_in_checklist_item(item: &tdoc::ChecklistItem) -> usize {
        words_in_spans(&item.content)
            + item
                .children
                .iter()
                .map(words_in_checklist_item)
                .sum::<usize>()
    }
    fn words_in_paragraph(p: &tdoc::Paragraph) -> usize {
        // Every place a paragraph can hold text, so that a container counts the
        // same wherever it sits. Each accessor answers empty for the shapes it
        // does not apply to, which is what lets them simply add up.
        let content = words_in_spans(p.content());
        let children: usize = p.children().iter().map(words_in_paragraph).sum();
        let entries: usize = p
            .entries()
            .iter()
            .flat_map(|entry| entry.iter())
            .map(words_in_paragraph)
            .sum();
        let checklist: usize = p
            .checklist_items()
            .iter()
            .map(words_in_checklist_item)
            .sum();
        // A definition list keeps its text in neither `content` nor `children`:
        // each item pairs its terms' spans with a definition of full paragraphs.
        let definitions: usize = p
            .definition_items()
            .iter()
            .map(|item| {
                item.terms.iter().map(|t| words_in_spans(t)).sum::<usize>()
                    + item
                        .definition
                        .iter()
                        .map(words_in_paragraph)
                        .sum::<usize>()
            })
            .sum();
        let table: usize = p
            .rows()
            .iter()
            .flat_map(|row| row.cells.iter())
            .map(|cell| words_in_spans(&cell.content))
            .sum();
        content + children + entries + checklist + definitions + table
    }
    shown_paragraphs(doc).map(words_in_paragraph).sum()
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod app_tests;
