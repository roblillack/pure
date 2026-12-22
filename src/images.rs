//! Images, which are kept as their source like other markup without an equivalent
//! in the document model.
//!
//! The parsers show an image as its alternative text. While a document is open,
//! there is a mark in front of it to tell images from links.

use std::ops::Range;

use rutle::tree_path::TreePath;
use rutle::{DocumentPosition, Editor, tree_walk};
use tdoc::inline::SourceFormat;
use tdoc::{ChecklistItem, Document, InlineStyle, Paragraph, Span, markdown};

use crate::app::DocumentFormat;
use crate::markup::{raw_spans, replace_unit};

/// Shown in front of images.
pub const MARK: &str = "▣";

fn is_image(span: &Span) -> bool {
    // In AsciiDoc files, videos look the same.
    let is_other_media = |source: &str| !source.starts_with("image:");
    span.raw.is_some()
        && span.style == InlineStyle::Link
        && !span
            .raw_source(SourceFormat::AsciiDoc)
            .is_some_and(is_other_media)
}

fn visit_spans(spans: &mut [Span], visit: &mut impl FnMut(&mut Span)) {
    for span in spans {
        visit_spans(&mut span.children, visit);
        visit(span);
    }
}

fn visit_items(items: &mut [ChecklistItem], visit: &mut impl FnMut(&mut Span)) {
    for item in items {
        visit_spans(&mut item.content, visit);
        visit_items(&mut item.children, visit);
    }
}

fn visit_paragraphs(paragraphs: &mut [Paragraph], visit: &mut impl FnMut(&mut Span)) {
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
                        visit_spans(term, visit);
                    }
                    visit_paragraphs(&mut item.definition, visit);
                }
            }
            Paragraph::Table { rows } => {
                for cell in rows.iter_mut().flat_map(|row| &mut row.cells) {
                    visit_spans(&mut cell.content, visit);
                }
            }
            Paragraph::HorizontalRule => {}
            paragraph => visit_spans(paragraph.content_mut(), visit),
        }
    }
}

fn mark(span: &mut Span) {
    if is_image(span) && !span.text.starts_with(MARK) {
        span.text = format!("{MARK} {}", span.text);
    }
}

fn unmark(span: &mut Span) {
    if let Some(text) = span.text.strip_prefix(MARK) {
        span.text = text.trim_start().to_string();
    }
}

/// Adds the marks. Call after loading a document.
pub fn add_marks(document: &mut Document) {
    visit_paragraphs(&mut document.paragraphs, &mut mark);
}

/// Adds the marks to a part of a document.
pub fn add_marks_to_spans(spans: &mut [Span]) {
    visit_spans(spans, &mut mark);
}

/// Removes the marks, and makes sure that images are in a format that can be
/// written. Call before saving a document.
pub fn prepare_for_writing(document: &mut Document, format: DocumentFormat) {
    let format = source_format(format);
    visit_paragraphs(&mut document.paragraphs, &mut |span| {
        if !is_image(span) {
            return;
        }
        unmark(span);
        let is_other = |format| span.raw_source(format).is_none();
        if let Some(format) = format.filter(|format| is_other(*format)) {
            let image = Image::of_span(span);
            *span = image.to_span(format);
            unmark(span);
        }
    });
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
    fn of_span(span: &Span) -> Self {
        fn text(spans: &[Span], out: &mut String) {
            for span in spans {
                out.push_str(&span.text);
                text(&span.children, out);
            }
        }
        let source = span.raw.as_ref().map(|raw| (raw.format, raw.text.clone()));
        let alt = match &source {
            Some((SourceFormat::Html, source)) => attribute(source, "alt")
                .map(|range| unescape_html(source[range].trim_matches(['"', '\''])))
                .unwrap_or_default(),
            // Without a text, the target is shown.
            Some((_, source)) if source.starts_with("![]") => String::new(),
            // Asciidoctor makes one up from the name of the file.
            Some((SourceFormat::AsciiDoc, source)) if !has_asciidoc_alt(source) => String::new(),
            _ => {
                let mut shown = span.clone();
                unmark(&mut shown);
                let mut alt = String::new();
                text(&[shown], &mut alt);
                alt
            }
        };
        Self {
            alt,
            target: span.link_target.clone().unwrap_or_default(),
            source,
        }
    }

    pub fn to_span(&self, format: SourceFormat) -> Span {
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
        mark(&mut span);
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

/// The image next to the cursor, and where it is.
pub fn image_at_cursor(editor: &Editor) -> Option<(Range<usize>, Image)> {
    let DocumentPosition { path, offset } = editor.cursor();
    let mut spans = Vec::new();
    raw_spans(
        &tree_walk::leaf_inline(editor.document(), &path),
        0,
        &mut spans,
    );
    let touching = |range: &Range<usize>| range.start <= offset && offset <= range.end;
    let mut images = spans
        .into_iter()
        .filter(|(range, span)| touching(range) && is_image(span));
    images
        .next()
        .map(|(range, span)| (range, Image::of_span(&span)))
}

/// Changes an image. Without a target, there is nothing left of it.
pub fn replace_image(
    editor: &mut Editor,
    path: &TreePath,
    range: &Range<usize>,
    image: &Image,
    format: SourceFormat,
) {
    let span = (!image.target.is_empty()).then(|| image.to_span(format));
    replace_unit(editor, path, range, span.as_ref());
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
        let (range, mut image) = image_at_cursor(&editor).expect("image");
        image.alt = alt.to_string();
        image.target = target.to_string();
        let path = editor.cursor().path;
        replace_image(&mut editor, &path, &range, &image, SourceFormat::Markdown);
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
        assert_eq!(text, "▣ a ▣ c");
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
}
