//! Images, which are kept as their source like other markup without an equivalent
//! in the document model.
//!
//! The parsers show an image as its alternative text. While a document is open, an
//! image consists of a unit with the icon and the source, the text, which can be
//! edited like any other, and an invisible unit at the end:
//!
//! ```text
//! [▣ ]alternative text[]
//! ```
//!
//! The unit at the end makes a difference between the last position inside of the
//! image and the one behind it. An image without a text is nothing but an icon.
//! So is one in a table, along with its text, because tables are not edited in
//! place.
//!
//! The engine knows nothing about this, so edits that could tear an image apart
//! have to go through this module, and [`tidy`] has to be called after all of them.

use std::ops::Range;

use rutle::tree_path::TreePath;
use rutle::{
    Affinity, Block, DocumentPosition, Editor, InlineContent, Link, Renderer, TextRun, TextStyle,
    tree_walk,
};
use tdoc::inline::SourceFormat;
use tdoc::{ChecklistItem, Document, InlineStyle, Paragraph, Span, asciidoc, markdown};

use crate::app::DocumentFormat;
use crate::markup::put_units;
use crate::ratatui_draw_context::ImagesInView;

/// Shown in front of images.
pub const MARK: &str = "▣";
/// Invisible characters at both ends of an image with a text.
pub const START: char = '\u{2062}';
pub const END: char = '\u{2063}';
/// The units at both ends of an image with a text.
const OPEN: &str = "\u{2062}▣ ";
const CLOSE: &str = "\u{2063}";

/// What to show instead of a unit, or a part of one, if reveal codes are enabled.
pub fn reveal_tag(text: &str) -> Option<&'static str> {
    // The engine also measures units without the space at the end.
    match text {
        MARK => Some("[Image]"),
        CLOSE => Some("<Image]"),
        _ if text == OPEN || text == OPEN.trim_end() => Some("[Image>"),
        _ => None,
    }
}

fn is_image(span: &Span) -> bool {
    // In AsciiDoc files, videos look the same.
    let is_other_media = |source: &str| !source.starts_with("image:");
    span.raw.is_some()
        && span.style == InlineStyle::Link
        && !span
            .raw_source(SourceFormat::AsciiDoc)
            .is_some_and(is_other_media)
}

fn is_open(span: &Span) -> bool {
    is_image(span) && span.text == OPEN
}

fn is_close(span: &Span) -> bool {
    span.raw.is_some() && span.text == CLOSE
}

/// Whether the span with a source belongs to an image, rather than being another
/// kind of markup.
pub fn is_part_of_image(span: &Span) -> bool {
    is_image(span) || is_close(span)
}

/// Removes the invisible characters from the text of a document.
pub fn visible_text(text: &str) -> String {
    text.replace([START, END], "")
}

/// Text from a document, as it can be used for the alternative text of an image.
pub fn alt_text(text: &str) -> String {
    let text = visible_text(text).replace(&format!("{MARK} "), "");
    text.replace(MARK, "").replace('\n', " ")
}

// ----- loading and saving --------------------------------------------------------

fn visit_items(items: &mut [ChecklistItem], visit: &mut impl FnMut(&mut Vec<Span>, bool)) {
    for item in items {
        visit(&mut item.content, false);
        visit_items(&mut item.children, visit);
    }
}

/// Calls `visit` with all the text, and whether it is in a table.
fn visit_paragraphs(paragraphs: &mut [Paragraph], visit: &mut impl FnMut(&mut Vec<Span>, bool)) {
    for paragraph in paragraphs {
        match paragraph {
            Paragraph::Quote { children }
            | Paragraph::Alert { children, .. }
            | Paragraph::Footnote { children, .. } => {
                visit_paragraphs(children, visit);
            }
            Paragraph::OrderedList { entries } | Paragraph::UnorderedList { entries } => {
                for entry in entries {
                    visit_paragraphs(entry, visit);
                }
            }
            Paragraph::Checklist { items } => visit_items(items, visit),
            Paragraph::DefinitionList { items } => {
                for item in items {
                    for term in &mut item.terms {
                        visit(term, false);
                    }
                    visit_paragraphs(&mut item.definition, visit);
                }
            }
            Paragraph::Table { rows } => {
                for cell in rows.iter_mut().flat_map(|row| &mut row.cells) {
                    visit(&mut cell.content, true);
                }
            }
            Paragraph::HorizontalRule => {}
            paragraph => visit(paragraph.content_mut(), false),
        }
    }
}

fn text_of(spans: &[Span]) -> String {
    let texts = spans
        .iter()
        .map(|span| span.text.clone() + &text_of(&span.children));
    texts.collect()
}

/// Turns an image from the parser into what is shown in the document.
fn shown_spans(mut span: Span, in_table: bool) -> Vec<Span> {
    let has_alt = !Image::of_span(&span).alt.trim().is_empty();
    if !has_alt {
        span.text = MARK.to_string();
        span.children.clear();
        return vec![span];
    }
    if in_table {
        span.text = format!("{MARK} {}", span.text);
        return vec![span];
    }
    let mut content = std::mem::take(&mut span.children);
    if !span.text.is_empty() {
        content.insert(0, Span::new_text(std::mem::take(&mut span.text)));
    }
    let alt = text_of(&content).replace('\n', " ");
    // Text can be styled, but there is no way to edit an image in an image.
    fn is_text(span: &Span) -> bool {
        span.raw.is_none() && span.style != InlineStyle::Link && span.children.iter().all(is_text)
    }
    if !content.iter().all(is_text) {
        content = vec![Span::new_text(&*alt)];
    }
    let format = span.raw.as_ref().map(|raw| raw.format);
    span.text = OPEN.to_string();
    // Remember the text, to notice when it was edited.
    let close = Span::new_text(CLOSE)
        .with_raw(format.unwrap_or(SourceFormat::Markdown), "")
        .with_link_target(alt);
    let mut spans = vec![span];
    spans.append(&mut content);
    spans.push(close);
    spans
}

fn add_marks_to(spans: &mut Vec<Span>, in_table: bool) {
    for mut span in std::mem::take(spans) {
        if is_image(&span) && !span.text.contains(MARK) {
            spans.extend(shown_spans(span, in_table));
        } else {
            add_marks_to(&mut span.children, in_table);
            spans.push(span);
        }
    }
}

/// Makes the images of a document editable. Call after loading it.
pub fn add_marks(document: &mut Document) {
    visit_paragraphs(&mut document.paragraphs, &mut add_marks_to);
}

/// Adds the marks to the text of a table cell.
pub fn add_marks_to_cell(spans: &mut Vec<Span>) {
    add_marks_to(spans, true);
}

/// Turns the images back into what the parsers make of them, or, if they were
/// edited or are in another format, into something that can be written.
fn restore(spans: &mut Vec<Span>, format: Option<SourceFormat>) {
    let mut items = std::mem::take(spans).into_iter();
    while let Some(mut span) = items.next() {
        if is_close(&span) {
            continue;
        }
        if !is_image(&span) {
            restore(&mut span.children, format);
            spans.push(span);
            continue;
        }
        let own_format = span.raw.as_ref().map(|raw| raw.format);
        let mut edited = None;
        if is_open(&span) {
            let mut original = None;
            for item in items.by_ref() {
                if is_close(&item) {
                    original = item.link_target;
                    break;
                }
                span.children.push(item);
            }
            span.text.clear();
            let alt = text_of(&span.children).replace('\n', " ");
            edited = (original.as_ref() != Some(&alt)).then_some(alt);
        } else if span.text == MARK {
            span.text = span.link_target.clone().unwrap_or_default();
            if let Some(source) = span.raw_source(SourceFormat::AsciiDoc)
                && let Some(original) = parse_asciidoc_image(source)
            {
                span = original;
            }
            if own_format == Some(SourceFormat::Html) {
                let source = span.raw.as_ref().map(|raw| raw.text.clone());
                let text = Some(std::mem::take(&mut span.text))
                    .filter(|text| !text.trim().is_empty())
                    .or(source);
                span.children = vec![Span::new_text(text.unwrap_or_default())];
            }
        } else if let Some(text) = span.text.strip_prefix(MARK) {
            span.text = text.trim_start().to_string();
        }
        let target_format = format.or(own_format);
        if let Some(target_format) = target_format
            && (edited.is_some() || own_format != Some(target_format))
        {
            let mut image = Image::of_span(&span);
            if let Some(alt) = edited {
                image.alt = alt;
            }
            span = image.to_source_span(target_format);
        }
        spans.push(span);
    }
}

/// Removes the marks, and makes sure that images are in a format that can be
/// written. Call before saving a document.
pub fn prepare_for_writing(document: &mut Document, format: DocumentFormat) {
    let format = source_format(format);
    visit_paragraphs(&mut document.paragraphs, &mut |spans, _| {
        restore(spans, format);
    });
}

/// Removes the marks from the text of a table cell.
pub fn remove_marks_from_cell(spans: &mut Vec<Span>) {
    restore(spans, Some(SourceFormat::Markdown));
}

/// The format images are written in, if there can be any.
pub fn source_format(format: DocumentFormat) -> Option<SourceFormat> {
    match format {
        DocumentFormat::Markdown => Some(SourceFormat::Markdown),
        DocumentFormat::Html => Some(SourceFormat::Html),
        DocumentFormat::AsciiDoc => Some(SourceFormat::AsciiDoc),
        DocumentFormat::Ftml | DocumentFormat::Gemini => None,
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Image {
    /// The text to show instead of the image.
    pub alt: String,
    pub target: String,
    /// What it looked like before, to keep the rest of it.
    source: Option<(SourceFormat, String)>,
}

impl Image {
    /// From a span that has no marks.
    fn of_span(span: &Span) -> Self {
        let source = span.raw.as_ref().map(|raw| (raw.format, raw.text.clone()));
        let alt = match &source {
            Some((SourceFormat::Html, source)) => attribute(source, "alt")
                .map(|range| unescape_html(source[range].trim_matches(['"', '\''])))
                .unwrap_or_default(),
            // Without a text, the target is shown.
            Some((_, source)) if source.starts_with("![]") => String::new(),
            // Asciidoctor makes one up from the name of the file.
            Some((SourceFormat::AsciiDoc, source)) if !has_asciidoc_alt(source) => String::new(),
            _ => text_of(std::slice::from_ref(span)),
        };
        Self {
            alt,
            target: span.link_target.clone().unwrap_or_default(),
            source,
        }
    }

    /// What to show in a document.
    pub fn to_spans(&self, format: SourceFormat) -> Vec<Span> {
        shown_spans(self.to_source_span(format), false)
    }

    /// What the parser makes of the image.
    fn to_source_span(&self, format: SourceFormat) -> Span {
        let old = self.source.as_ref().filter(|(old, _)| *old == format);
        let old = old.map(|(_, source)| source.as_str());
        let source = match format {
            SourceFormat::Html => self.html(old.unwrap_or("<img>")),
            SourceFormat::AsciiDoc => self.asciidoc(old.unwrap_or("image:[]")),
            _ => self.markdown(old),
        };
        let mut span = Span::new_styled(InlineStyle::Link)
            .with_link_target(&*self.target)
            .with_raw(format, source);
        if self.alt.is_empty() {
            span.text = self.target.clone();
        } else {
            span = span.with_children(vec![Span::new_text(&*self.alt)]);
        }
        span
    }

    fn markdown(&self, old: Option<&str>) -> String {
        // An image is written like a link, except for the first character.
        let label = if self.alt.is_empty() { "x" } else { &self.alt };
        let link = Span::new_styled(InlineStyle::Link)
            .with_link_target(&*self.target)
            .with_children(vec![Span::new_text(label)]);
        let paragraph = Paragraph::new_text().with_content(vec![link]);
        let document = Document::new().with_paragraphs(vec![paragraph]);
        let mut out = Vec::new();
        // Writing to memory doesn't fail.
        let _ = markdown::write(&mut out, &document);
        let link = String::from_utf8_lossy(&out).trim_end().replace('\n', " ");
        let link = if self.alt.is_empty() {
            link.replacen("[x]", "[]", 1)
        } else {
            link
        };
        match (old.and_then(title), link.strip_suffix(')')) {
            (Some(title), Some(link)) => format!("!{link} {title})"),
            _ => format!("!{link}"),
        }
    }

    fn asciidoc(&self, old: &str) -> String {
        let name = if old.starts_with("image::") {
            "image::"
        } else {
            "image:"
        };
        let alt = self.alt.replace('\n', " ").replace('{', "\\{");
        let alt = if alt.contains([',', '"', '=']) || alt.trim() != alt {
            format!("\"{}\"", alt.replace('"', "\\\""))
        } else {
            alt
        };
        let mut attributes = asciidoc_attributes(old);
        if attributes.first().is_some_and(|first| !is_named(first)) {
            attributes.remove(0);
        }
        attributes.retain(|attribute| !is_asciidoc_alt(attribute));
        // Inside of a line, the first bracket is the end.
        let alt = match name {
            "image:" => alt.replace(']', "\\]"),
            _ => alt,
        };
        if !alt.is_empty() || attributes.first().is_some_and(|first| !is_named(first)) {
            attributes.insert(0, &alt);
        }
        let target = self.target.replace(' ', "%20").replace('[', "%5B");
        format!("{name}{target}[{}]", attributes.join(","))
    }

    fn html(&self, old: &str) -> String {
        let mut source = old.to_string();
        for (name, value) in [("alt", &self.alt), ("src", &self.target)] {
            let value = format!("\"{}\"", escape_html(value));
            match attribute(&source, name) {
                Some(range) => source.replace_range(range, &value),
                None => source.insert_str("<img".len(), &format!(" {name}={value}")),
            }
        }
        source
    }
}

/// The parts between the brackets of an image in AsciiDoc.
fn asciidoc_attributes(source: &str) -> Vec<&str> {
    let Some((_, attributes)) = source.split_once('[') else {
        return Vec::new();
    };
    let attributes = attributes.strip_suffix(']').unwrap_or(attributes);
    let mut in_quotes = false;
    let mut is_escaped = false;
    let parts = attributes.split(|ch| {
        in_quotes ^= ch == '"' && !is_escaped;
        is_escaped = ch == '\\' && !is_escaped;
        ch == ',' && !in_quotes
    });
    parts.collect()
}

fn parse_asciidoc_image(source: &str) -> Option<Span> {
    let document = asciidoc::parse(source.as_bytes()).ok()?;
    let span = document.paragraphs.first()?.content().first()?;
    is_image(span).then(|| span.clone())
}

fn is_asciidoc_alt(attribute: &str) -> bool {
    let name = attribute.split_once('=').map(|(name, _)| name.trim());
    name == Some("alt")
}

fn is_named(attribute: &str) -> bool {
    !attribute.trim_start().starts_with('"') && attribute.contains('=')
}

fn has_asciidoc_alt(source: &str) -> bool {
    let attributes = asciidoc_attributes(source);
    let first = attributes.first();
    first.is_some_and(|first| !is_named(first) && !first.trim().is_empty())
        || attributes
            .iter()
            .any(|attribute| is_asciidoc_alt(attribute))
}

/// The title of an image in Markdown, with its quotes.
fn title(source: &str) -> Option<&str> {
    let source = source.strip_suffix(')')?.trim_end();
    let quote = source
        .chars()
        .next_back()
        .filter(|ch| matches!(ch, '"' | '\''))?;
    let start = [' ', '\n']
        .iter()
        .filter_map(|space| source.rfind(&format!("{space}{quote}")))
        .max()?;
    Some(&source[start + 1..]).filter(|title| title.len() > 1)
}

/// Where the value of an attribute is, including its quotes.
fn attribute(tag: &str, name: &str) -> Option<Range<usize>> {
    let mut at = tag.find(|ch: char| ch.is_whitespace())?;
    loop {
        at += tag[at..].find(|ch: char| !ch.is_whitespace() && ch != '/')?;
        let end = at + tag[at..].find(|ch: char| ch.is_whitespace() || "=/>".contains(ch))?;
        let found = tag[at..end].eq_ignore_ascii_case(name);
        let rest = tag[end..].trim_start();
        at = end;
        if let Some(value) = rest.strip_prefix('=') {
            let value = value.trim_start();
            let start = tag.len() - value.len();
            let len = match value.chars().next()? {
                quote @ ('"' | '\'') => value[1..].find(quote)? + 2,
                _ => value.find(|ch: char| ch.is_whitespace() || ch == '>')?,
            };
            if found {
                return Some(start..start + len);
            }
            at = start + len;
        } else if at == tag.len() || rest.starts_with('>') || rest.is_empty() {
            return None;
        }
    }
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
}

fn unescape_html(text: &str) -> String {
    text.replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

// ----- finding images ------------------------------------------------------------

/// A part of a paragraph that isn't a link, but may be inside of one.
#[derive(Clone)]
struct Piece {
    offset: usize,
    item: InlineContent,
    /// The link around it, with a number to tell links apart.
    link: Option<(usize, Link)>,
}

impl Piece {
    fn end(&self) -> usize {
        self.offset + self.item.text_len()
    }

    fn raw(&self) -> Option<&Span> {
        match &self.item {
            InlineContent::Text(run) => run.raw.as_deref(),
            _ => None,
        }
    }

    fn style(&self) -> TextStyle {
        match &self.item {
            InlineContent::Text(run) => run.style,
            _ => TextStyle::plain(),
        }
    }

    fn link_number(&self) -> Option<usize> {
        self.link.as_ref().map(|(number, _)| *number)
    }
}

fn pieces_of(content: &[InlineContent]) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut offset = 0;
    for (number, item) in content.iter().enumerate() {
        if let InlineContent::Link { link, content } = item {
            pieces.extend(pieces_of(content).into_iter().map(|mut piece| {
                piece.offset += offset;
                piece.link = Some((number, link.clone()));
                piece
            }));
        } else {
            pieces.push(Piece {
                offset,
                item: item.clone(),
                link: None,
            });
        }
        offset += item.text_len();
    }
    pieces
}

/// The opposite of [`pieces_of`].
fn content_of(pieces: Vec<Piece>) -> Vec<InlineContent> {
    fn push(content: &mut Vec<InlineContent>, item: InlineContent) {
        if let (Some(InlineContent::Text(last)), InlineContent::Text(run)) =
            (content.last_mut(), &item)
            && last.style == run.style
            && last.raw.is_none()
            && run.raw.is_none()
        {
            last.text.push_str(&run.text);
        } else {
            content.push(item);
        }
    }

    let mut content = Vec::new();
    let mut last_link = None;
    for piece in pieces {
        let number = piece.link_number();
        match (piece.link, content.last_mut()) {
            (Some(_), Some(InlineContent::Link { content, .. })) if number == last_link => {
                push(content, piece.item);
            }
            (Some((_, link)), _) => content.push(InlineContent::Link {
                link,
                content: vec![piece.item],
            }),
            (None, _) => push(&mut content, piece.item),
        }
        last_link = number;
    }
    content
}

/// An image, and where it is.
pub struct Place {
    path: TreePath,
    range: Range<usize>,
    /// Where the text is. There is none if the image is just an icon.
    text: Option<Range<usize>>,
    /// Where the link around it is.
    link: Option<Range<usize>>,
    pub image: Image,
}

impl Place {
    fn contains(&self, offset: usize) -> bool {
        let text = self.text.as_ref();
        text.is_some_and(|text| text.start <= offset && offset <= text.end)
    }

    fn touches(&self, offset: usize) -> bool {
        self.range.start <= offset && offset <= self.range.end
    }
}

fn contains_images(spans: &[Span]) -> bool {
    spans
        .iter()
        .any(|span| is_part_of_image(span) || contains_images(&span.children))
}

fn has_images(document: &Document, path: &TreePath) -> bool {
    tree_walk::leaf_spans(document, path).is_some_and(contains_images)
}

/// The images of a paragraph.
fn places(document: &Document, path: &TreePath) -> Vec<Place> {
    if !has_images(document, path) {
        return Vec::new();
    }
    let pieces = pieces_of(&tree_walk::leaf_inline(document, path));
    let mut places = Vec::new();
    for (index, piece) in pieces.iter().enumerate() {
        let Some(span) = piece.raw().filter(|span| is_image(span)) else {
            continue;
        };
        let link = piece.link_number().map(|number| {
            let mut parts = pieces
                .iter()
                .filter(|piece| piece.link_number() == Some(number));
            let start = parts.next().map_or(piece.offset, |part| part.offset);
            start..parts.next_back().unwrap_or(piece).end()
        });
        let mut range = piece.offset..piece.end();
        let mut text = None;
        let mut alt = String::new();
        if is_open(span) {
            let start = range.end;
            for part in &pieces[index + 1..] {
                if part.raw().is_some_and(is_close) {
                    range.end = part.end();
                    text = Some(start..part.offset);
                    break;
                }
                alt.push_str(&part.item.to_plain_text().replace('\n', " "));
            }
        } else if span.text != MARK {
            alt = Image::of_span(span).alt;
        }
        places.push(Place {
            path: path.clone(),
            range,
            text,
            link,
            image: Image {
                alt,
                target: span.link_target.clone().unwrap_or_default(),
                source: span.raw.as_ref().map(|raw| (raw.format, raw.text.clone())),
            },
        });
    }
    places
}

/// The images in the paragraph the cursor is in.
fn places_near_cursor(editor: &Editor) -> Vec<Place> {
    places(editor.document(), &editor.cursor().path)
}

fn ordered_selection(editor: &Editor) -> Option<(DocumentPosition, DocumentPosition)> {
    let (a, b) = editor.selection()?;
    Some(if a <= b { (a, b) } else { (b, a) })
}

/// The image whose text the cursor, and the selection, if there is one, are in.
pub fn image_around_cursor(editor: &Editor) -> Option<Place> {
    let cursor = editor.cursor();
    let (start, end) = ordered_selection(editor).unwrap_or((cursor.clone(), cursor));
    if start.path != end.path {
        return None;
    }
    places(editor.document(), &start.path)
        .into_iter()
        .find(|place| place.contains(start.offset) && place.contains(end.offset))
}

/// The image next to the cursor, unless there is a selection.
pub fn image_at_cursor(editor: &Editor) -> Option<Place> {
    let offset = editor.cursor().offset;
    if editor.selection().is_some() {
        return None;
    }
    places_near_cursor(editor)
        .into_iter()
        .find(|place| place.touches(offset))
}

/// The names of what the cursor is in, from the outside to the inside. There is no
/// position inside of an image that is just an icon, so the cursor has to be on it,
/// like for other markup.
pub fn inline_labels(editor: &Editor) -> Vec<&'static str> {
    let mut labels = editor.cursor_inline_labels();
    let offset = editor.cursor().offset;
    let is_in_text = image_around_cursor(editor).is_some();
    let is_on_icon = places_near_cursor(editor)
        .iter()
        .any(|place| place.range.start == offset && place.text.is_none());
    // The engine doesn't know that the units can be just the ends of an image.
    labels.retain(|label| match *label {
        "Image" => is_on_icon,
        "Markup" => !is_in_text,
        _ => true,
    });
    if is_in_text {
        labels.push("Image");
    }
    labels
}

/// The image the cursor is in, or the one next to it if both are in the same link.
/// At the edge of a link, there is a position inside of it and one outside.
pub fn image_to_edit(editor: &Editor) -> Option<Place> {
    let around = image_around_cursor(editor);
    if around.is_some() || editor.selection().is_some() {
        return around;
    }
    let cursor = editor.cursor();
    let offset = cursor.offset;
    let count_styles = |at_end: bool| {
        // The names of the styles in front of the cursor.
        let pieces = pieces_of(&tree_walk::leaf_inline(editor.document(), &cursor.path));
        let piece = pieces.into_iter().find(|piece| piece.end() == offset);
        let style = piece
            .filter(|piece| at_end || piece.link.is_none())
            .map_or(TextStyle::plain(), |piece| piece.style());
        let flags = [
            style.bold,
            style.italic,
            style.underline,
            style.strikethrough,
            style.highlight,
            style.code,
        ];
        flags.into_iter().filter(|flag| *flag).count()
    };
    let is_inside = |link: &Range<usize>| {
        // With reveal codes, the tags of other styles come before the one of the
        // link. Each is a position of its own.
        let stop = editor.cursor_reveal_stop();
        if offset == link.start {
            if editor.reveal_codes() {
                stop > count_styles(false)
            } else {
                editor.cursor_affinity() == Affinity::Right
            }
        } else if offset == link.end {
            if editor.reveal_codes() {
                stop <= count_styles(true)
            } else {
                editor.cursor_affinity() == Affinity::Left
            }
        } else {
            true
        }
    };
    places_near_cursor(editor)
        .into_iter()
        .find(|place| place.touches(offset) && place.link.as_ref().is_some_and(is_inside))
}

/// Finds out what to know to draw the images.
pub fn images_in_view(display: &Renderer) -> ImagesInView {
    let editor = display.editor();
    let document = editor.document();
    // The engine also draws the line above the first visible one.
    let first_line = display.scroll_offset() - 1;
    let Some(top) = (-1..display.h()).find_map(|y| {
        let position = display.xy_to_position(-1, y);
        let (line, _) = display.position_content_y(&position)?;
        (line >= first_line).then_some(position)
    }) else {
        return ImagesInView::default();
    };
    let is_around_top = |place: &Place| {
        place.text.is_some() && place.range.start < top.offset && top.offset < place.range.end
    };
    let starts_inside = places(document, &top.path).iter().any(is_around_top);
    let start_of = |place: &Place| DocumentPosition::at(place.path.clone(), place.range.start);
    let current = image_around_cursor(editor).and_then(|current| {
        let start = start_of(&current);
        if start < top {
            return (current.path == top.path && is_around_top(&current)).then_some(0);
        }
        let paths = tree_walk::leaf_paths(document).into_iter();
        let paths = paths.filter(|path| *path >= top.path && *path <= current.path);
        let places = paths.flat_map(|path| places(document, &path));
        let is_drawn = |place: &Place| {
            let position = start_of(place);
            place.text.is_some() && position >= top && position <= start
        };
        Some(places.filter(is_drawn).count())
    });
    ImagesInView {
        starts_inside,
        current,
    }
}

// ----- editing -------------------------------------------------------------------

/// A replaced part of the text, and how long it is now.
type Change = (Range<usize>, usize);

/// Where a position is after the changes.
fn moved(offset: usize, changes: &[Change]) -> usize {
    let mut moved = offset;
    for (range, len) in changes {
        if offset <= range.start {
            break;
        }
        if offset < range.end {
            return moved - (offset - range.start) + len;
        }
        moved = moved + len - range.len();
    }
    moved
}

/// How to tidy up a paragraph.
#[derive(Clone, Copy)]
struct Tidying {
    /// Where an image ends that lost its end: this is where something was deleted.
    end: Option<usize>,
    /// Turn images whose text is gone into an icon.
    collapse: bool,
    /// Remove styles, links, and line breaks from the text of images.
    simplify: bool,
}

/// Repairs the images after an edit, if necessary.
fn tidy_content(
    content: &[InlineContent],
    how: Tidying,
) -> Option<(Vec<InlineContent>, Vec<Change>)> {
    let mut pieces: std::collections::VecDeque<_> = pieces_of(content).into();
    let len = pieces.back().map_or(0, Piece::end);
    let mut out: Vec<Piece> = Vec::new();
    let mut changes: Vec<Change> = Vec::new();
    let mut is_changed = false;
    while let Some(piece) = pieces.pop_front() {
        if piece.raw().is_some_and(is_close) {
            // The rest of an image without its start is ordinary text.
            changes.push((piece.offset..piece.end(), 0));
            is_changed = true;
            continue;
        }
        let Some(open) = piece.raw().filter(|span| is_open(span)).cloned() else {
            out.push(piece);
            continue;
        };

        let is_edge = |piece: &Piece| piece.raw().is_some_and(|raw| is_open(raw) || is_close(raw));
        let edge = pieces.iter().position(is_edge);
        let has_end = edge.is_some_and(|edge| pieces[edge].raw().is_some_and(is_close));
        let limit = edge.map_or(len, |edge| pieces[edge].offset);
        let end = match how.end {
            Some(end) if !has_end && (piece.end()..=limit).contains(&end) => end,
            _ => limit,
        };
        let mut text = Vec::new();
        while pieces.front().is_some_and(|part| part.offset < end)
            && let Some(part) = pieces.pop_front()
        {
            if part.end() > end
                && let InlineContent::Text(run) = &part.item
            {
                let (left, right) = run.split_at(end - part.offset);
                let with = |offset, run| Piece {
                    offset,
                    item: InlineContent::Text(run),
                    link: part.link.clone(),
                };
                pieces.push_front(with(end, right));
                text.push(with(part.offset, left));
            } else {
                text.push(part);
            }
        }
        let close = has_end.then(|| pieces.pop_front()).flatten();
        let whole = piece.offset..close.as_ref().map_or(end, Piece::end);

        if text.is_empty() && how.collapse {
            let raw = open.raw.map(|raw| (raw.format, raw.text));
            let format = raw.as_ref().map_or(SourceFormat::Markdown, |raw| raw.0);
            let icon = Image {
                alt: String::new(),
                target: open.link_target.unwrap_or_default(),
                source: raw,
            };
            let icon = icon.to_spans(format).into_iter().next();
            let run = icon.and_then(|icon| TextRun::from_raw_span(&icon, piece.style()));
            changes.push((whole, MARK.len()));
            is_changed = true;
            out.extend(run.map(|run| Piece {
                item: InlineContent::Text(run),
                ..piece
            }));
            continue;
        }

        let belongs = |part: &Piece| {
            part.style() == piece.style() && part.link_number() == piece.link_number()
        };
        for part in &mut text {
            let is_plain = matches!(&part.item, InlineContent::Text(run) if run.raw.is_none());
            if how.simplify && !(is_plain && belongs(part)) {
                let text = part.item.to_plain_text().replace('\n', " ");
                part.item = InlineContent::Text(TextRun::new(text, piece.style()));
                part.link = piece.link.clone();
                is_changed = true;
            }
        }
        let close = match close {
            Some(close) if belongs(&close) => close,
            close => {
                if close.is_none() {
                    changes.push((end..end, CLOSE.len()));
                }
                is_changed = true;
                let span = close.as_ref().and_then(Piece::raw).cloned();
                // Without the original text, the image counts as edited.
                let span =
                    span.unwrap_or(Span::new_text(CLOSE).with_raw(SourceFormat::Markdown, ""));
                Piece {
                    offset: end,
                    item: InlineContent::Text(TextRun {
                        text: CLOSE.to_string(),
                        style: piece.style(),
                        raw: Some(Box::new(span)),
                    }),
                    link: piece.link.clone(),
                }
            }
        };
        out.push(piece);
        out.append(&mut text);
        out.push(close);
    }
    is_changed.then(|| (content_of(out), changes))
}

fn tidy_paragraph(editor: &mut Editor, path: &TreePath, how: Tidying) {
    let content = tree_walk::leaf_inline(editor.document(), path);
    let Some((content, changes)) = tidy_content(&content, how) else {
        return;
    };
    let cursor = editor.cursor();
    let affinity = editor.cursor_affinity();
    let selection = editor.selection();
    tree_walk::set_leaf_inline(editor.document_mut(), path, &content);
    editor.after_external_change();
    let update = |mut position: DocumentPosition| {
        if position.path == *path {
            position.offset = moved(position.offset, &changes);
        }
        position
    };
    editor.set_cursor_with_affinity(update(cursor), affinity);
    if let Some((start, end)) = selection {
        editor.set_selection(update(start), update(end));
    }
}

/// Repairs the images. Call after every edit.
pub fn tidy(editor: &mut Editor) {
    let cursor = editor.cursor();
    let (start, end) = ordered_selection(editor).unwrap_or((cursor.clone(), cursor.clone()));
    for path in tree_walk::leaf_paths(editor.document()) {
        if !has_images(editor.document(), &path) {
            continue;
        }
        let how = Tidying {
            end: (path == cursor.path).then_some(cursor.offset),
            collapse: true,
            // Leave alone what wasn't edited, or it would be written anew.
            simplify: path == cursor.path || (start.path <= path && path <= end.path),
        };
        tidy_paragraph(editor, &path, how);
    }
}

/// Repairs the images in a part of a document that was copied.
pub fn tidy_fragment(document: &mut Document) {
    let how = Tidying {
        end: None,
        collapse: true,
        simplify: true,
    };
    for path in tree_walk::leaf_paths(document) {
        if has_images(document, &path)
            && let Some((content, _)) = tidy_content(&tree_walk::leaf_inline(document, &path), how)
        {
            tree_walk::set_leaf_inline(document, &path, &content);
        }
    }
}

/// If the icon of an image is selected, select the rest of it, too. Returns whether
/// the selection starts or ends in a paragraph with images.
pub fn expand_selection(editor: &mut Editor) -> bool {
    let Some((start, mut end)) = ordered_selection(editor) else {
        return false;
    };
    let document = editor.document();
    if start == end || !(has_images(document, &start.path) || has_images(document, &end.path)) {
        return false;
    }
    for place in places(document, &end.path) {
        let from = DocumentPosition::at(end.path.clone(), place.range.start);
        if from >= start && from < end {
            end.offset = end.offset.max(place.range.end);
        }
    }
    editor.set_selection(start, end);
    true
}

/// Makes the selection start and end outside of images, unless it is in the text of
/// a single one.
pub fn select_whole_images(editor: &mut Editor) {
    let Some((mut start, mut end)) = ordered_selection(editor) else {
        return;
    };
    if start == end || image_around_cursor(editor).is_some() {
        return;
    }
    let document = editor.document();
    let around = |position: &DocumentPosition| {
        let mut places = places(document, &position.path).into_iter();
        places
            .find(|place| place.range.start < position.offset && position.offset < place.range.end)
    };
    let (first, last) = (around(&start), around(&end));
    if first.is_none() && last.is_none() {
        return;
    }
    if let Some(place) = first {
        start.offset = place.range.start;
    }
    if let Some(place) = last {
        end.offset = place.range.end;
    }
    editor.set_selection(start, end);
}

/// Deletes the selection if there could be images in the way. Otherwise, leaves that
/// to the engine and returns `false`.
pub fn delete_selection(editor: &mut Editor) -> bool {
    if !expand_selection(editor) {
        return false;
    }
    let _ = editor.delete_selection();
    // Text can still be typed in the place of the old one.
    let cursor = editor.cursor();
    let how = Tidying {
        end: Some(cursor.offset),
        collapse: false,
        simplify: false,
    };
    tidy_paragraph(editor, &cursor.path, how);
    true
}

/// Moves the cursor to the other side of the end of an image that is in the way.
fn step_over_end(editor: &mut Editor, forward: bool) {
    let cursor = editor.cursor();
    for place in places_near_cursor(editor) {
        let Some(text) = place.text else {
            continue;
        };
        let (from, to) = if forward {
            (text.end, place.range.end)
        } else {
            (place.range.end, text.end)
        };
        if cursor.offset == from {
            editor.set_cursor(DocumentPosition::at(cursor.path, to));
            return;
        }
    }
}

/// Deletes the selection, or else the character in front of the cursor or behind
/// it. Deleting the icon of an image deletes all of it.
pub fn delete_character(editor: &mut Editor, forward: bool) {
    if delete_selection(editor) {
        return;
    }
    let delete = if forward {
        Editor::delete_forward
    } else {
        Editor::delete_backward
    };
    // With reveal codes, there can be a tag to delete before the end of the image.
    let at_tag = !forward && editor.reveal_codes() && editor.cursor_reveal_stop() > 0;
    if editor.selection().is_some() || at_tag {
        let _ = delete(editor);
        return;
    }
    step_over_end(editor, forward);
    let DocumentPosition { path, offset } = editor.cursor();
    let icon_is_next = |place: &Place| {
        let text = place.text.as_ref();
        text.is_some_and(|text| {
            offset
                == if forward {
                    place.range.start
                } else {
                    text.start
                }
        })
    };
    let place = places_near_cursor(editor).into_iter().find(icon_is_next);
    let len = tree_walk::leaf_text_len(editor.document(), &path);
    let _ = delete(editor);
    if let Some(place) = place
        && tree_walk::leaf_text_len(editor.document(), &path) + OPEN.len() == len
    {
        let start = place.range.start;
        let rest = start + place.range.len() - OPEN.len();
        editor.set_selection(
            DocumentPosition::at(path.clone(), start),
            DocumentPosition::at(path, rest),
        );
        let _ = editor.delete_selection();
    }
}

/// Deletes the selection, or else the word in front of the cursor or behind it.
pub fn delete_word(editor: &mut Editor, forward: bool) {
    if delete_selection(editor) {
        return;
    }
    if editor.selection().is_none() && has_images(editor.document(), &editor.cursor().path) {
        step_over_end(editor, forward);
        let from = editor.cursor();
        let text = image_around_cursor(editor).and_then(|place| place.text);
        if !forward && text.as_ref().is_some_and(|text| text.start == from.offset) {
            delete_character(editor, forward);
            return;
        }
        if forward {
            editor.move_word_right_extend();
        } else {
            editor.move_word_left_extend();
        }
        let mut to = editor.cursor();
        editor.set_cursor(from.clone());
        if to.path == from.path && to != from {
            // Stay in the image.
            if let Some(text) = text {
                to.offset = to.offset.clamp(text.start, text.end);
            }
            editor.set_selection(from.clone().min(to.clone()), from.max(to));
            delete_selection(editor);
            return;
        }
    }
    let _ = if forward {
        editor.delete_word_forward()
    } else {
        editor.delete_word_backward()
    };
}

/// Call before inserting something that can't be in the text of an image, such as a
/// new paragraph. It will be behind the image instead.
pub fn prepare_insertion(editor: &mut Editor) {
    delete_selection(editor);
    if editor.selection().is_none()
        && let Some(place) = image_around_cursor(editor)
    {
        editor.set_cursor(DocumentPosition::at(place.path, place.range.end));
    }
}

/// Changes an image. Without a target, there is nothing left of it.
pub fn replace_image(editor: &mut Editor, place: &Place, image: &Image, format: SourceFormat) {
    let mut block = Block::paragraph();
    block.content = tree_walk::leaf_inline(editor.document(), &place.path);
    let old_len = block.text_len();
    if image.target.is_empty() {
        block.delete_text_range(place.range.start, place.range.end);
    } else {
        // Replace the icon, so that the new image is in the same link.
        let icon_end = place
            .text
            .as_ref()
            .map_or(place.range.end, |text| text.start);
        block.delete_text_range(icon_end, place.range.end);
        let icon = place.range.start..icon_end;
        put_units(&mut block.content, &icon, &image.to_spans(format));
    }
    let end = place.range.end + block.text_len() - old_len;
    tree_walk::set_leaf_inline(editor.document_mut(), &place.path, &block.content);
    editor.after_external_change();
    // Stay in the link around it.
    let position = DocumentPosition::at(place.path.clone(), end);
    editor.set_cursor_with_affinity(position, Affinity::Left);
}

/// Whether all images are complete.
#[cfg(test)]
pub(crate) fn is_tidy(document: &Document) -> bool {
    let how = Tidying {
        end: None,
        collapse: true,
        simplify: false,
    };
    tree_walk::leaf_paths(document)
        .iter()
        .all(|path| tidy_content(&tree_walk::leaf_inline(document, path), how).is_none())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn parse(source: &str) -> Document {
        let mut document = markdown::parse(Cursor::new(source)).unwrap();
        add_marks(&mut document);
        document
    }

    fn edited(source: &str, alt: &str, target: &str) -> String {
        let mut editor = Editor::with_tdoc(parse(source));
        let place = image_at_cursor(&editor).expect("image");
        let mut image = place.image.clone();
        image.alt = alt.to_string();
        image.target = target.to_string();
        replace_image(&mut editor, &place, &image, SourceFormat::Markdown);
        let mut document = editor.document().clone();
        prepare_for_writing(&mut document, DocumentFormat::Markdown);
        let mut out = Vec::new();
        markdown::write(&mut out, &document).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn marks_are_removed_again() {
        let source = "![a](b) ![](c)\n\n- [![d](e)](f)\n\n| ![g](h) |\n| --- |\n";
        let mut document = parse(source);
        let text = tree_walk::leaf_plain_text(&document, &TreePath::root(0));
        assert_eq!(visible_text(&text), "▣ a ▣");
        prepare_for_writing(&mut document, DocumentFormat::Markdown);
        assert_eq!(document, markdown::parse(Cursor::new(source)).unwrap());
    }

    #[test]
    fn the_rest_of_an_image_is_kept() {
        assert_eq!(edited("![a](b)\n", "x", "y z.png"), "![x](y%20z.png)\n");
        assert_eq!(
            edited("![a](b \"A 'title'\")\n", "[x]", "y"),
            "![\\[x\\]](y \"A 'title'\")\n"
        );
        assert_eq!(edited("[![a](b)](c)\n", "", "y"), "[![](y)](c)\n");
        assert_eq!(edited("![a](b)c\n", "a", ""), "c\n");
    }

    #[test]
    fn asciidoc_images_keep_their_attributes() {
        let cases = [
            ("image::a.png[]", "", "b c.png", "image::b%20c.png[]"),
            ("image::a.png[A,200]", "B", "a.png", "image::a.png[B,200]"),
            ("image::a.png[A,200]", "", "a.png", "image::a.png[,200]"),
            (
                "image::a.png[role=x,alt=A]",
                "B, [C]",
                "a.png",
                "image::a.png[\"B, [C]\",role=x]",
            ),
            (
                "image::a.png[\"A, B\",link=\"x,y\"]",
                "C",
                "a.png",
                "image::a.png[C,link=\"x,y\"]",
            ),
        ];
        for (source, alt, target, expected) in cases {
            let document = tdoc::asciidoc::parse(Cursor::new(source)).unwrap();
            let mut marked = document.clone();
            add_marks(&mut marked);
            assert_ne!(marked, document, "{source} is no image");
            let mut unmarked = marked.clone();
            prepare_for_writing(&mut unmarked, DocumentFormat::AsciiDoc);
            assert_eq!(unmarked, document, "{source}");

            let mut image = Image::of_span(&document.paragraphs[0].content()[0]);
            image.alt = alt.to_string();
            image.target = target.to_string();
            assert_eq!(image.asciidoc(source), expected);
            let result = tdoc::asciidoc::parse(Cursor::new(expected)).unwrap();
            let result = Image::of_span(&result.paragraphs[0].content()[0]);
            assert_eq!(result.alt, alt, "{expected}");
        }
        let video = tdoc::asciidoc::parse(Cursor::new("video::a.mp4[]")).unwrap();
        let mut marked = video.clone();
        add_marks(&mut marked);
        assert_eq!(marked, video);
    }

    #[test]
    fn html_attributes_are_replaced() {
        let image = Image {
            alt: "a \"b\"".to_string(),
            target: "x.png?a&b".to_string(),
            source: None,
        };
        assert_eq!(
            image.html("<img>"),
            "<img src=\"x.png?a&amp;b\" alt=\"a &quot;b&quot;\">"
        );
        assert_eq!(
            image.html("<img data-src=\"1\" SRC=old width=3 alt=''/>"),
            "<img data-src=\"1\" SRC=\"x.png?a&amp;b\" width=3 alt=\"a &quot;b&quot;\"/>"
        );
    }

    fn written(editor: &Editor) -> String {
        let mut document = editor.document().clone();
        prepare_for_writing(&mut document, DocumentFormat::Markdown);
        let mut out = Vec::new();
        markdown::write(&mut out, &document).unwrap();
        String::from_utf8(out).unwrap()
    }

    /// Selects a part of what is shown of the first paragraph.
    fn select(editor: &mut Editor, text: &str) {
        let path = TreePath::root(0);
        let all = tree_walk::leaf_plain_text(editor.document(), &path);
        let start = all.find(text).expect("text");
        editor.set_selection(
            DocumentPosition::at(path.clone(), start),
            DocumentPosition::at(path, start + text.len()),
        );
    }

    #[test]
    fn selections_can_cut_through_images() {
        let source = "x ![one two](a) y ![three](b) z\n";
        for (selected, expected) in [
            // Without its icon, there is nothing left of an image.
            ("x \u{2062}▣ one", " y ![three](b) z\n"),
            ("\u{2062}▣ ", "x  y ![three](b) z\n"),
            // Otherwise, it ends where the deleted text was.
            (" two\u{2063} y", "x ![one](a) ![three](b) z\n"),
            ("two\u{2063} y \u{2062}▣ th", "x ![one ](a) z\n"),
            ("one two", "x ![](a) y ![three](b) z\n"),
            ("one two\u{2063} y", "x ![](a) ![three](b) z\n"),
            ("e t", "x ![onwo](a) y ![three](b) z\n"),
        ] {
            let mut editor = Editor::with_tdoc(parse(source));
            select(&mut editor, selected);
            assert!(delete_selection(&mut editor));
            tidy(&mut editor);
            // The writer keeps spaces that would get lost otherwise.
            let text = written(&editor).replace("&emsp14;", " ");
            assert_eq!(text, expected, "without {selected:?}");
        }
    }

    #[test]
    fn copied_parts_of_images_are_complete() {
        for (selected, expected) in [
            ("▣ one", "![one](a)\n"),
            ("\u{2062}▣ ", "![](a)\n"),
            ("two\u{2063} y", "two y\n"),
            ("two", "two\n"),
        ] {
            let mut editor = Editor::with_tdoc(parse("x ![one two](a) y\n"));
            select(&mut editor, selected);
            let mut fragment = editor.get_selection_document().unwrap();
            tidy_fragment(&mut fragment);
            assert_eq!(written(&Editor::with_tdoc(fragment)), expected);
        }
    }

    #[test]
    fn images_cannot_be_formatted_partially() {
        for (selected, expected) in [
            ("one", "x ![one two](a) y\n"),
            ("x \u{2062}▣ one", "**x ![one two](a)** y\n"),
            ("two\u{2063} y", "x ![one two](a)** y**\n"),
        ] {
            let mut editor = Editor::with_tdoc(parse("x ![one two](a) y\n"));
            select(&mut editor, selected);
            editor.toggle_bold().unwrap();
            tidy(&mut editor);
            let text = written(&editor);
            // Where spaces go is up to the writer.
            assert_eq!(text.replace(' ', ""), expected.replace(' ', ""));
        }
    }

    #[test]
    fn untouched_images_stay_the_same() {
        let source = "![**a**\nb](c 'd')\n\n[![](e)](f) ![*g*](h)\n\nx\n";
        let mut editor = Editor::with_tdoc(parse(source));
        editor.set_cursor(DocumentPosition::at(TreePath::root(2), 1));
        editor.insert_text("y").unwrap();
        tidy(&mut editor);
        let mut document = editor.document().clone();
        prepare_for_writing(&mut document, DocumentFormat::Markdown);
        let original = markdown::parse(Cursor::new(source)).unwrap();
        assert_eq!(document.paragraphs[..2], original.paragraphs[..2]);
    }
}
