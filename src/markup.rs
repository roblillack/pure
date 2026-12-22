//! Markdown without an equivalent in the document model: footnotes, alerts, and
//! everything else that is kept as its source.
//!
//! Each piece of such markup is a *unit*, a span with the source attached. The
//! engine treats it like a single character. A footnote is a paragraph starting
//! with the unit `[^1]: `, and an alert is a quote starting with `[!NOTE]`.

use std::io::Cursor;
use std::ops::Range;

use rutle::tree_path::{PathSegment, TreePath};
use rutle::{BlockType, DocumentPosition, Editor, InlineContent, TextRun, TextStyle, tree_walk};
use tdoc::inline::SourceFormat;
use tdoc::{Document, Paragraph, Span, markdown};

/// The kinds of alerts, as GitHub knows them.
pub const ALERTS: [&str; 5] = ["Note", "Tip", "Important", "Warning", "Caution"];

pub fn new_unit(source: &str) -> Span {
    // A line break only separates it from the text.
    let shown = source.replace('\n', " ");
    Span::new_text(shown).with_raw(SourceFormat::Markdown, source)
}

/// A unit in the text of a paragraph.
#[derive(Debug, PartialEq)]
pub struct Unit {
    pub source: String,
    pub range: Range<usize>,
}

impl Unit {
    /// The name of the footnote this refers to.
    pub fn reference(&self) -> Option<&str> {
        self.source.strip_prefix("[^")?.strip_suffix(']')
    }

    /// The name of the footnote that starts here.
    pub fn definition(&self) -> Option<&str> {
        let (name, _) = self.source.strip_prefix("[^")?.split_once("]:")?;
        Some(name)
    }

    /// What to call it in the status bar.
    pub fn label(&self) -> &'static str {
        if self.source.starts_with("[^") {
            "Footnote"
        } else if self.source.starts_with("[!") {
            "Alert"
        } else {
            "Markup"
        }
    }
}

fn collect_units(content: &[InlineContent], mut offset: usize, units: &mut Vec<Unit>) {
    for item in content {
        let len = item.text_len();
        match item {
            InlineContent::Text(TextRun {
                raw: Some(span), ..
            }) => {
                if let Some(source) = span.raw_source(SourceFormat::Markdown) {
                    units.push(Unit {
                        source: source.to_string(),
                        range: offset..offset + len,
                    });
                }
            }
            InlineContent::Link { content, .. } => collect_units(content, offset, units),
            _ => {}
        }
        offset += len;
    }
}

/// The units of a paragraph.
fn units_in(document: &Document, path: &TreePath) -> Vec<Unit> {
    let mut units = Vec::new();
    collect_units(&tree_walk::leaf_inline(document, path), 0, &mut units);
    units
}

/// All units of the document. The ones in tables are at the start of the table.
fn all_units(document: &Document) -> Vec<(TreePath, Unit)> {
    let mut all = Vec::new();
    for info in tree_walk::enumerate_leaves(document) {
        let mut units = units_in(document, &info.path);
        if let BlockType::Table { rows } = tree_walk::leaf_block_type(document, &info) {
            for cell in rows.iter().flat_map(|row| &row.cells) {
                collect_units(&cell.content, 0, &mut units);
            }
            units.iter_mut().for_each(|unit| unit.range = 0..0);
        }
        all.extend(units.into_iter().map(|unit| (info.path.clone(), unit)));
    }
    all
}

/// The unit next to the cursor. The one in front of it takes precedence.
pub fn unit_at_cursor(editor: &Editor) -> Option<Unit> {
    let cursor = editor.cursor();
    let units = units_in(editor.document(), &cursor.path);
    let touching =
        |unit: &Unit| unit.range.start <= cursor.offset && cursor.offset <= unit.range.end;
    let mut units: Vec<Unit> = units.into_iter().filter(touching).collect();
    let before = units
        .iter()
        .position(|unit| unit.range.end == cursor.offset);
    (!units.is_empty()).then(|| units.swap_remove(before.unwrap_or(0)))
}

/// Replaces the text in this range, which must be inside of a single run.
fn put_unit(content: &mut Vec<InlineContent>, range: &Range<usize>, span: Option<&Span>) -> bool {
    let mut offset = 0;
    for index in 0..content.len() {
        let len = content[index].text_len();
        if range.start < offset || range.end > offset + len || range.is_empty() {
            offset += len;
            continue;
        }
        let (start, end) = (range.start - offset, range.end - offset);
        match &mut content[index] {
            InlineContent::Link { content, .. } => return put_unit(content, &(start..end), span),
            InlineContent::HardBreak => return false,
            InlineContent::Text(run) => {
                let style = run.style;
                let text = |text: &str| InlineContent::Text(TextRun::new(text, style));
                let mut pieces = Vec::new();
                if start > 0 {
                    pieces.push(text(&run.text[..start]));
                }
                let unit = span.and_then(|span| TextRun::from_raw_span(span, style));
                pieces.extend(unit.map(InlineContent::Text));
                if end < len {
                    pieces.push(text(&run.text[end..]));
                }
                content.splice(index..=index, pieces);
                return true;
            }
        }
    }
    false
}

/// Whether the text at the cursor can contain units.
pub fn accepts_units(editor: &Editor) -> bool {
    !matches!(
        editor.current_block_type(),
        BlockType::CodeBlock { .. } | BlockType::Table { .. } | BlockType::HorizontalRule
    )
}

/// Inserts a unit at the cursor, replacing the selection.
pub fn insert_unit(editor: &mut Editor, span: &Span) {
    // The engine knows where text goes at the edge of links and styles.
    const PLACEHOLDER: &str = "\u{fffc}";
    let _ = editor.insert_text(PLACEHOLDER);
    let end = editor.cursor();
    let start = end.offset.saturating_sub(PLACEHOLDER.len());
    replace_unit(editor, &end.path, &(start..end.offset), Some(span));
}

/// Replaces or removes the unit in this range, and puts the cursor behind it.
pub fn replace_unit(
    editor: &mut Editor,
    path: &TreePath,
    range: &Range<usize>,
    span: Option<&Span>,
) {
    let mut content = tree_walk::leaf_inline(editor.document(), path);
    if !put_unit(&mut content, range, span) {
        return;
    }
    tree_walk::set_leaf_inline(editor.document_mut(), path, &content);
    editor.after_external_change();
    let shown = span.and_then(|span| TextRun::from_raw_span(span, TextStyle::plain()));
    let len = shown.map_or(0, |run| run.len());
    editor.set_cursor(DocumentPosition::at(path.clone(), range.start + len));
}

/// Changes the source of a unit. A whole block of markup can turn into anything.
pub fn set_source(editor: &mut Editor, path: &TreePath, unit: &Unit, source: &str) {
    let source = source.trim_end_matches('\n');
    if source.trim().is_empty() {
        replace_unit(editor, path, &unit.range, None);
        return;
    }
    let is_block = matches!(
        &tree_walk::leaf_inline(editor.document(), path)[..],
        [InlineContent::Text(TextRun { raw: Some(span), .. })] if !span.children.is_empty()
    );
    let parsed = is_block
        .then(|| markdown::parse(Cursor::new(format!("{source}\n"))).ok())
        .flatten()
        .map(|document| document.paragraphs)
        .filter(|paragraphs| !paragraphs.is_empty());
    match (parsed, path.segments()) {
        (Some(paragraphs), [PathSegment::Paragraph(index)]) => {
            let all = &mut editor.document_mut().paragraphs;
            all.splice(*index..=*index, paragraphs);
            editor.after_external_change();
            editor.set_cursor(DocumentPosition::at(path.clone(), 0));
        }
        (Some(mut paragraphs), _) if paragraphs.len() == 1 => {
            if let Some(paragraph) = paragraph_mut(editor.document_mut(), path) {
                *paragraph = paragraphs.remove(0);
            }
            editor.after_external_change();
            editor.set_cursor(DocumentPosition::at(path.clone(), 0));
        }
        _ => {
            // Keep the line break that belongs to it.
            let end = if unit.source.ends_with('\n') {
                "\n"
            } else {
                ""
            };
            let span = new_unit(&format!("{source}{end}"));
            replace_unit(editor, path, &unit.range, Some(&span));
        }
    }
}

/// The paragraph at this position, unless it is an item of a checklist or a term.
pub fn paragraph_mut<'a>(document: &'a mut Document, path: &TreePath) -> Option<&'a mut Paragraph> {
    let mut segments = path.segments().iter();
    let Some(PathSegment::Paragraph(index)) = segments.next() else {
        return None;
    };
    let mut paragraph = document.paragraphs.get_mut(*index)?;
    for segment in segments {
        paragraph = match (paragraph, segment) {
            (Paragraph::Quote { children }, PathSegment::QuoteChild(child)) => {
                children.get_mut(*child)?
            }
            (
                Paragraph::OrderedList { entries } | Paragraph::UnorderedList { entries },
                PathSegment::ListEntry { entry, para },
            ) => entries.get_mut(*entry)?.get_mut(*para)?,
            (Paragraph::DefinitionList { items }, PathSegment::DefinitionPara { item, para }) => {
                items.get_mut(*item)?.definition.get_mut(*para)?
            }
            _ => return None,
        };
    }
    Some(paragraph)
}

// ----- footnotes -----------------------------------------------------------------

/// Goes from a reference to its footnote or back, or inserts a new footnote if the
/// cursor is at neither of them.
pub fn go_to_or_insert_footnote(editor: &mut Editor) {
    let cursor = editor.cursor();
    let unit = unit_at_cursor(editor).filter(|_| editor.selection().is_none());
    if let Some(name) = unit.as_ref().and_then(Unit::reference) {
        go_to_footnote(editor, name);
        return;
    }
    let units = units_in(editor.document(), &cursor.path);
    if let Some(name) = units.first().and_then(Unit::definition) {
        let mut all = all_units(editor.document()).into_iter();
        if let Some((path, unit)) = all.find(|(_, unit)| unit.reference() == Some(name)) {
            editor.set_cursor(DocumentPosition::at(path, unit.range.end));
        }
        return;
    }
    let used = all_units(editor.document())
        .into_iter()
        .filter_map(|(_, unit)| {
            let name = unit.reference().or(unit.definition())?;
            name.parse::<u32>().ok()
        });
    let name = (used.max().unwrap_or(0) + 1).to_string();
    insert_unit(editor, &new_unit(&format!("[^{name}]")));
    go_to_footnote(editor, &name);
}

/// Puts the cursor at the end of the footnote, which is created if necessary.
fn go_to_footnote(editor: &mut Editor, name: &str) {
    let existing = all_units(editor.document())
        .into_iter()
        .find(|(_, unit)| unit.definition() == Some(name));
    let path = match existing {
        Some((path, _)) => path,
        None => {
            let definition = new_unit(&format!("[^{name}]: "));
            let paragraph = Paragraph::new_text().with_content(vec![definition]);
            let paragraphs = &mut editor.document_mut().paragraphs;
            paragraphs.push(paragraph);
            let path = TreePath::root(paragraphs.len() - 1);
            editor.after_external_change();
            path
        }
    };
    let end = tree_walk::leaf_text_len(editor.document(), &path);
    editor.set_cursor(DocumentPosition::at(path, end));
}

// ----- alerts --------------------------------------------------------------------

/// The source of the marker, if the content starts with one.
fn alert_marker(content: &[Span]) -> Option<&str> {
    let source = content.first()?.raw_source(SourceFormat::Markdown)?;
    source.starts_with("[!").then_some(source)
}

/// The innermost quote around the cursor.
fn quote_path(path: &TreePath) -> Option<TreePath> {
    let segments = path.segments();
    let is_child = |segment: &PathSegment| matches!(segment, PathSegment::QuoteChild(_));
    let depth = segments.iter().rposition(is_child)?;
    Some(TreePath(segments[..depth].to_vec()))
}

/// The kind of the alert at the cursor. `None` if it is not in a quote,
/// `Some(None)` if that is not an alert.
pub fn alert_at_cursor(editor: &mut Editor) -> Option<Option<String>> {
    let path = quote_path(&editor.cursor().path)?;
    let first = path.child(PathSegment::QuoteChild(0));
    let content = tree_walk::leaf_spans(editor.document(), &first).unwrap_or_default();
    Some(alert_marker(content).map(|marker| {
        let name = marker.trim_start_matches("[!").trim_end();
        name.trim_end_matches(']').to_string()
    }))
}

/// Turns the quote at the cursor into an alert of this kind, or into an ordinary
/// quote again.
pub fn set_alert(editor: &mut Editor, kind: Option<&str>) {
    let cursor = editor.cursor();
    let Some(path) = quote_path(&cursor.path) else {
        return;
    };
    let first = path.child(PathSegment::QuoteChild(0));
    let len = |editor: &Editor| tree_walk::leaf_text_len(editor.document(), &first);
    let old_len = len(editor);
    let Some(Paragraph::Quote { children }) = paragraph_mut(editor.document_mut(), &path) else {
        return;
    };
    let marker = kind.map(|kind| new_unit(&format!("[!{}]\n", kind.to_uppercase())));
    let count = children.len();
    let has_marker = matches!(
        children.first(),
        Some(Paragraph::Text { content }) if alert_marker(content).is_some()
    );
    match children.first_mut() {
        // The marker is a paragraph of its own.
        Some(Paragraph::Text { content }) if has_marker && content.len() == 1 && count > 1 => {
            content.clear();
            content.extend(marker);
            if content.is_empty() {
                children.remove(0);
            }
        }
        Some(Paragraph::Text { content }) => {
            content.splice(..usize::from(has_marker), marker);
        }
        _ => {
            let paragraph = marker.map(|marker| Paragraph::new_text().with_content(vec![marker]));
            children.splice(0..0, paragraph);
        }
    }
    let shift = children.len() as isize - count as isize;
    editor.after_external_change();
    let mut position = cursor;
    if shift != 0 {
        let depth = path.segments().len();
        if let PathSegment::QuoteChild(child) = &mut position.path.0[depth] {
            *child = child.saturating_add_signed(shift);
        }
    } else if position.path == first {
        position.offset = (position.offset + len(editor)).saturating_sub(old_len);
    }
    editor.set_cursor(position);
}

/// The first line of an alert has nothing but the marker on it. If text was added
/// behind a marker that didn't have any, put a line break between them.
pub fn separate_alert_markers(paragraphs: &mut [Paragraph]) {
    for paragraph in paragraphs {
        match paragraph {
            Paragraph::Quote { children } => {
                if let Some(Paragraph::Text { content }) = children.first_mut()
                    && content.len() > 1
                    && let Some(marker) = alert_marker(content)
                    && !marker.ends_with('\n')
                {
                    content[0] = new_unit(&format!("{marker}\n"));
                }
                separate_alert_markers(children);
            }
            Paragraph::OrderedList { entries } | Paragraph::UnorderedList { entries } => {
                entries
                    .iter_mut()
                    .for_each(|entry| separate_alert_markers(entry));
            }
            Paragraph::DefinitionList { items } => {
                for item in items {
                    separate_alert_markers(&mut item.definition);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor(source: &str) -> Editor {
        Editor::with_tdoc(markdown::parse(Cursor::new(source)).unwrap())
    }

    fn text(editor: &Editor) -> String {
        let mut out = Vec::new();
        markdown::write(&mut out, editor.document()).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn units_can_go_inside_of_styles_and_links() {
        for (source, offset, expected) in [
            ("**bold**\n", 2, "**bo<x>ld**\n"),
            ("a [link](u)\n", 4, "a [li<x>nk](u)\n"),
            ("text\n", 0, "<x>text\n"),
            ("text\n", 4, "text<x>\n"),
        ] {
            let mut editor = editor(source);
            editor.set_cursor(DocumentPosition::at(TreePath::root(0), offset));
            insert_unit(&mut editor, &new_unit("<x>"));
            assert_eq!(text(&editor), expected);
            assert_eq!(editor.cursor().offset, offset + 3);
        }
    }

    #[test]
    fn footnotes_get_the_next_number() {
        let mut editor = editor("a[^2]\n\n| b[^7] |\n| --- |\n\n[^2]: Two\n\n[^7]: Seven\n");
        editor.set_cursor(DocumentPosition::at(TreePath::root(0), 1));
        editor.set_cursor(DocumentPosition::at(TreePath::root(0), 0));
        go_to_or_insert_footnote(&mut editor);
        editor.insert_text("Eight").unwrap();
        let text = text(&editor);
        assert!(text.starts_with("[^8]a[^2]\n"), "{text}");
        assert!(text.ends_with("[^7]: Seven\n\n[^8]: Eight\n"), "{text}");
    }

    #[test]
    fn units_can_be_edited_and_removed() {
        let source = "<div>\none\n</div>\n\na <b>\n";
        let mut editor = editor(source);
        let first = TreePath::root(0);
        let unit = unit_at_cursor(&editor).unwrap();
        assert_eq!(unit.source, "<div>\none\n</div>");
        set_source(&mut editor, &first, &unit, "<p>\ntwo\n</p>\n\n# Title");
        let second = TreePath::root(2);
        editor.set_cursor(DocumentPosition::at(second.clone(), 2));
        let unit = unit_at_cursor(&editor).unwrap();
        set_source(&mut editor, &second, &unit, "<i>");
        assert_eq!(text(&editor), "<p>\ntwo\n</p>\n\n# Title\n\na <i>\n");
        let unit = unit_at_cursor(&editor).unwrap();
        set_source(&mut editor, &second, &unit, "");
        assert_eq!(tree_walk::leaf_plain_text(editor.document(), &second), "a ");
    }

    #[test]
    fn quotes_turn_into_alerts_and_back() {
        let mut editor = editor("> text\n");
        editor.set_cursor(DocumentPosition::at(editor.cursor().path, 2));
        set_alert(&mut editor, Some("Note"));
        assert_eq!(text(&editor), "> [!NOTE]\n> text\n");
        assert_eq!(alert_at_cursor(&mut editor), Some(Some("NOTE".into())));
        set_alert(&mut editor, Some("Tip"));
        assert_eq!(text(&editor), "> [!TIP]\n> text\n");
        set_alert(&mut editor, None);
        assert_eq!(text(&editor), "> text\n");
        assert_eq!(editor.cursor().offset, 2);
        assert_eq!(alert_at_cursor(&mut editor), Some(None));
    }

    #[test]
    fn alerts_can_start_with_a_list() {
        let mut editor = editor("> - one\n> - two\n");
        let last = tree_walk::last_leaf_path(editor.document()).unwrap();
        editor.set_cursor(DocumentPosition::at(last.clone(), 1));
        set_alert(&mut editor, Some("Note"));
        assert!(text(&editor).starts_with("> [!NOTE]\n"));
        editor.insert_text("x").unwrap();
        assert!(text(&editor).contains("> - txwo\n"));
        set_alert(&mut editor, None);
        assert_eq!(text(&editor), "> - one\n> - txwo\n");
        assert_eq!(editor.cursor(), DocumentPosition::at(last, 2));
    }

    #[test]
    fn text_behind_a_marker_gets_its_own_line() {
        let mut document = markdown::parse(Cursor::new("> [!NOTE]\n>\n> more\n")).unwrap();
        let Paragraph::Quote { children } = &mut document.paragraphs[0] else {
            panic!("no quote");
        };
        let Paragraph::Text { content } = &mut children[0] else {
            panic!("no text");
        };
        content.push(Span::new_text("text"));
        separate_alert_markers(&mut document.paragraphs);
        assert_eq!(
            text(&Editor::with_tdoc(document)),
            "> [!NOTE]\n> text\n> \n> more\n"
        );
    }
}
