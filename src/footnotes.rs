//! Footnotes in Markdown and AsciiDoc files.
//!
//! While a document is edited, a footnote is only a reference in the text, shown as
//! [`SHOWN`], which carries the text of the footnote. The source of such a span is what
//! the file has there, [`SEPARATOR`], and that text:
//!
//! - Markdown: `[^1]`, with the text elsewhere in the file as `[^1]: Text`. [`expand`]
//!   puts these definitions back where they were. New ones go in front of the heading
//!   after the first reference, or to the end.
//! - AsciiDoc: `footnote:[Text]`, or `footnote:name[Text]` and `footnote:name[]` to refer
//!   to the same one again.
//!
//! All references to a footnote carry its text, so any of them can be removed.
//! Definitions that nothing outside of tables refers to stay ordinary paragraphs.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Cursor;

use tdoc::inline::SourceFormat;
use tdoc::{ChecklistItem, Document, Paragraph, Span, asciidoc, markdown};

pub const SHOWN: &str = "[^]";
const SEPARATOR: char = '\0';

/// A footnote as it is in the text while editing.
#[derive(Clone, Debug, PartialEq)]
pub struct Footnote {
    pub format: SourceFormat,
    /// Empty for most footnotes in AsciiDoc.
    pub name: String,
    pub text: String,
}

impl Footnote {
    pub fn new(format: SourceFormat, name: &str, text: &str) -> Self {
        Self {
            format,
            name: name.to_string(),
            text: text.to_string(),
        }
    }

    /// Reads the source of a span in a document that is being edited.
    pub fn from_source(source: &str) -> Option<Self> {
        let (reference, text) = source.split_once(SEPARATOR)?;
        if let Some(name) = markdown_reference(reference) {
            return Some(Self::new(SourceFormat::Markdown, name, text));
        }
        let (name, _) = split_asciidoc(reference)?;
        Some(Self::new(SourceFormat::AsciiDoc, name, text))
    }

    fn of(span: &Span) -> Option<Self> {
        Self::from_source(&span.raw.as_ref()?.text)
    }

    pub fn to_span(&self) -> Span {
        let reference = match self.format {
            SourceFormat::AsciiDoc => format!("footnote:{}[]", self.name),
            _ => format!("[^{}]", self.name),
        };
        let source = format!("{reference}{SEPARATOR}{}", self.text);
        Span::new_text(SHOWN).with_raw(self.format, source)
    }

    /// Whether a file can have this text in a footnote.
    pub fn is_valid(&self) -> bool {
        match self.format {
            SourceFormat::AsciiDoc => parse_asciidoc(&self.asciidoc_source()).is_some(),
            _ => self.parse_definition().is_some(),
        }
    }

    fn asciidoc_source(&self) -> String {
        format!("footnote:{}[{}]", self.name, self.text.replace(']', "\\]"))
    }

    fn markdown_definition(&self) -> String {
        let mut source = format!("[^{}]: ", self.name);
        for (index, line) in self.text.split('\n').enumerate() {
            if index > 0 {
                source.push('\n');
                if !line.trim().is_empty() {
                    source.push_str("    ");
                }
            }
            source.push_str(line);
        }
        source
    }

    /// The definition as a paragraph.
    fn parse_definition(&self) -> Option<Paragraph> {
        let source = format!("{}\n", self.markdown_definition());
        let mut paragraphs = markdown::parse(Cursor::new(source)).ok()?.paragraphs;
        let paragraph = paragraphs.pop().filter(|_| paragraphs.is_empty())?;
        definition(&paragraph)
            .is_some_and(|(name, text)| name == self.name && !text.is_empty())
            .then_some(paragraph)
    }
}

fn markdown_reference(source: &str) -> Option<&str> {
    source.strip_prefix("[^")?.strip_suffix(']')
}

/// The name and text of a footnote in an AsciiDoc file.
fn split_asciidoc(source: &str) -> Option<(&str, &str)> {
    let source = source.strip_prefix("footnote:")?.strip_suffix(']')?;
    source.split_once('[')
}

fn parse_asciidoc(source: &str) -> Option<Span> {
    let document = asciidoc::parse(Cursor::new(format!("{source}\n"))).ok()?;
    let [Paragraph::Text { content }] = &document.paragraphs[..] else {
        return None;
    };
    let [span] = &content[..] else {
        return None;
    };
    (span.raw_source(SourceFormat::AsciiDoc) == Some(source)).then(|| span.clone())
}

/// The name and text of a footnote that is defined by this paragraph of a Markdown file.
fn definition(paragraph: &Paragraph) -> Option<(String, String)> {
    let Paragraph::Text { content } = paragraph else {
        return None;
    };
    let start = content.first()?.raw_source(SourceFormat::Markdown)?;
    if !start.starts_with("[^") || !start.contains("]:") {
        return None;
    }
    let source = if content.len() == 1 && !content[0].children.is_empty() {
        start.to_string()
    } else {
        let mut out = Vec::new();
        let document = Document::new().with_paragraphs(vec![paragraph.clone()]);
        markdown::write(&mut out, &document).ok()?;
        String::from_utf8(out).ok()?
    };
    let source = source.replace("\r\n", "\n");
    let (name, text) = source.strip_prefix("[^")?.split_once("]:")?;
    let lines = text.trim().split('\n').map(|line| {
        let spaces = line.len() - line.trim_start_matches(' ').len();
        line.strip_prefix('\t').unwrap_or(&line[spaces.min(4)..])
    });
    Some((name.to_string(), lines.collect::<Vec<_>>().join("\n")))
}

/// The definitions in a Markdown file that are not shown, by their index.
fn hidden_definitions(paragraphs: &[Paragraph]) -> Vec<(usize, Footnote)> {
    let mut definitions = Vec::new();
    let mut names = HashSet::new();
    for (index, paragraph) in paragraphs.iter().enumerate() {
        if let Some((name, text)) = definition(paragraph)
            && names.insert(name.clone())
        {
            let footnote = Footnote::new(SourceFormat::Markdown, &name, &text);
            definitions.push((index, footnote));
        }
    }
    if definitions.is_empty() {
        return definitions;
    }
    let mut used = HashSet::new();
    let mut others = paragraphs.to_vec();
    others.retain(|paragraph| definition(paragraph).is_none());
    for_each_raw(&mut others, false, &mut |span| {
        let source = span.raw_source(SourceFormat::Markdown);
        used.extend(source.and_then(markdown_reference).map(str::to_string));
    });
    definitions.retain(|(_, footnote)| used.contains(&footnote.name));
    definitions
}

/// Prepares a document that was just read for editing.
pub fn collapse(document: &mut Document) {
    let hidden = hidden_definitions(&document.paragraphs);
    let indices: HashSet<usize> = hidden.iter().map(|(index, _)| *index).collect();
    let texts: HashMap<String, Footnote> = hidden
        .into_iter()
        .map(|(_, footnote)| (footnote.name.clone(), footnote))
        .collect();
    let mut index = 0;
    document.paragraphs.retain(|_| {
        index += 1;
        !indices.contains(&(index - 1))
    });
    if !texts.is_empty() {
        for_each_raw(&mut document.paragraphs, true, &mut |span| {
            let source = span.raw_source(SourceFormat::Markdown);
            if let Some(footnote) = source
                .and_then(markdown_reference)
                .and_then(|n| texts.get(n))
            {
                *span = footnote.to_span();
            }
        });
    }

    let mut named: HashMap<String, String> = HashMap::new();
    let mut read = |span: &Span| {
        let (name, text) = split_asciidoc(span.raw_source(SourceFormat::AsciiDoc)?)?;
        let text = text
            .replace("\\]", "]")
            .replace("\r\n", "\n")
            .replace('\n', " ");
        if text.is_empty() {
            let text = named.get(name)?;
            return Some(Footnote::new(SourceFormat::AsciiDoc, name, text));
        }
        if !name.is_empty() {
            named.entry(name.to_string()).or_insert(text.clone());
        }
        Some(Footnote::new(SourceFormat::AsciiDoc, name, &text))
    };
    // The ones in tables can't be edited, and their text would not be visible.
    for_each_raw(&mut document.paragraphs, false, &mut |span| {
        if let Some(footnote) = read(span) {
            *span = footnote.to_span();
        }
    });
}

/// Turns a document that is being edited into what is written to a file. `original` is
/// what was read from it, if it has the same format.
pub fn expand(document: &Document, format: SourceFormat, original: Option<&Document>) -> Document {
    let mut document = document.clone();
    expand_asciidoc(&mut document, format, original);
    expand_markdown(&mut document, format, original);
    document
}

fn expand_asciidoc(document: &mut Document, format: SourceFormat, original: Option<&Document>) {
    // Spans that are the same as before keep everything, such as their numbers, or their
    // paragraphs would count as edited.
    let mut known: HashMap<String, VecDeque<Span>> = HashMap::new();
    if let Some(original) = original {
        for_each_raw(&mut original.paragraphs.clone(), true, &mut |span| {
            let source = span.raw_source(SourceFormat::AsciiDoc);
            if let Some(source) = source.filter(|source| split_asciidoc(source).is_some()) {
                let spans = known.entry(source.to_string()).or_default();
                spans.push_back(span.clone());
            }
        });
    }
    let mut count = 0;
    let mut numbers: HashMap<String, usize> = HashMap::new();
    for_each_raw(&mut document.paragraphs, true, &mut |span| {
        let Some(footnote) = Footnote::of(span) else {
            return;
        };
        if footnote.format != SourceFormat::AsciiDoc {
            return;
        }
        // The first one has the text.
        let known_number = numbers.get(&footnote.name).copied();
        let number = known_number.unwrap_or_else(|| {
            count += 1;
            count
        });
        let source = if known_number.is_some() {
            format!("footnote:{}[]", footnote.name)
        } else {
            footnote.asciidoc_source()
        };
        if !footnote.name.is_empty() {
            numbers.insert(footnote.name.clone(), number);
        }
        // Line breaks in the text are not kept when it is edited.
        let same = known.get_mut(&source).and_then(VecDeque::pop_front);
        if let Some(original) = same.filter(|_| format == SourceFormat::AsciiDoc) {
            *span = original;
            return;
        }
        let shown = if known_number.is_some() {
            vec![Span::new_text(format!("[{number}")), Span::new_text("]")]
        } else {
            let mut children = parse_asciidoc(&source).map_or_else(
                || {
                    let text = format!(": {}", footnote.text);
                    vec![
                        Span::new_text(""),
                        Span::new_text(text),
                        Span::new_text("]"),
                    ]
                },
                |span| span.children,
            );
            if let Some(first) = children.first_mut() {
                first.text = format!("[{number}");
            }
            children
        };
        *span = Span::new_text("")
            .with_children(shown)
            .with_raw(SourceFormat::AsciiDoc, source);
    });
}

fn expand_markdown(document: &mut Document, format: SourceFormat, original: Option<&Document>) {
    // The footnotes and the first paragraphs they are in.
    let mut footnotes: Vec<(usize, Footnote)> = Vec::new();
    let mut names = HashSet::new();
    for (index, paragraph) in document.paragraphs.iter_mut().enumerate() {
        for_each_raw(std::slice::from_mut(paragraph), true, &mut |span| {
            let Some(footnote) = Footnote::of(span) else {
                return;
            };
            if footnote.format == SourceFormat::Markdown {
                let reference = format!("[^{}]", footnote.name);
                *span = Span::new_text(&reference).with_raw(SourceFormat::Markdown, &reference);
                if names.insert(footnote.name.clone()) {
                    footnotes.push((index, footnote));
                }
            }
        });
    }
    if footnotes.is_empty() {
        return;
    }

    let is_markdown = format == SourceFormat::Markdown;
    let to_paragraph = |footnote: &Footnote| {
        let source = footnote.markdown_definition();
        if !is_markdown && let Some(paragraph) = footnote.parse_definition() {
            return paragraph;
        }
        let span = Span::new_text(&source).with_raw(SourceFormat::Markdown, &source);
        Paragraph::new_text().with_content(vec![span])
    };
    let original = original.filter(|_| is_markdown);
    let original = original.map_or(&[][..], |original| &original.paragraphs[..]);
    let paragraphs = &document.paragraphs;
    let mut inserted: Vec<(usize, Paragraph)> = Vec::new();

    let hidden = hidden_definitions(original);
    let indices: HashSet<usize> = hidden.iter().map(|(index, _)| *index).collect();
    let shown: Vec<&Paragraph> = (0..original.len())
        .filter(|index| !indices.contains(index))
        .map(|index| &original[index])
        .collect();
    let places = if hidden.is_empty() {
        Vec::new()
    } else {
        find_again(&shown, paragraphs)
    };
    for (nth, (index, old)) in hidden.iter().enumerate() {
        let position = footnotes.iter().position(|(_, new)| new.name == old.name);
        let Some((reference, new)) = position.map(|position| footnotes.remove(position)) else {
            continue;
        };
        let paragraph = if new.text == old.text {
            original[*index].clone()
        } else {
            // Like this, it replaces the old one without any changes around it.
            let is_line = !new.text.contains('\n') && !old.text.contains('\n');
            let edited = new.parse_definition().filter(|_| is_line);
            edited.unwrap_or_else(|| to_paragraph(&new))
        };
        let next = index - nth;
        let place = if next == shown.len() {
            paragraphs.len()
        } else if let Some(previous) = next.checked_sub(1).and_then(|at| places[at]) {
            previous + 1
        } else {
            places[next].unwrap_or_else(|| end_of_section(paragraphs, reference))
        };
        inserted.push((place, paragraph));
    }
    for (reference, footnote) in &footnotes {
        let place = end_of_section(paragraphs, *reference);
        inserted.push((place, to_paragraph(footnote)));
    }

    inserted.sort_by_key(|(place, _)| *place);
    for (place, paragraph) in inserted.into_iter().rev() {
        document.paragraphs.insert(place, paragraph);
    }
}

fn end_of_section(paragraphs: &[Paragraph], index: usize) -> usize {
    let is_heading = |paragraph: &Paragraph| {
        matches!(
            paragraph,
            Paragraph::Header1 { .. }
                | Paragraph::Header2 { .. }
                | Paragraph::Header3 { .. }
                | Paragraph::Header4 { .. }
                | Paragraph::Header5 { .. }
                | Paragraph::Header6 { .. }
        )
    };
    let mut rest = paragraphs.iter().skip(index + 1);
    rest.position(is_heading)
        .map_or(paragraphs.len(), |offset| index + 1 + offset)
}

/// Where each of the old paragraphs is now, unless it was edited.
fn find_again(old: &[&Paragraph], new: &[Paragraph]) -> Vec<Option<usize>> {
    let mut places = vec![None; old.len()];
    let shorter = old.len().min(new.len());
    let start = (0..shorter)
        .take_while(|&index| *old[index] == new[index])
        .count();
    let end = (0..shorter - start)
        .take_while(|&index| *old[old.len() - 1 - index] == new[new.len() - 1 - index])
        .count();
    for (index, place) in places.iter_mut().enumerate().take(start) {
        *place = Some(index);
    }
    for index in 1..=end {
        places[old.len() - index] = Some(new.len() - index);
    }
    let mut from = start;
    for index in start..old.len() - end {
        let mut rest = new[from..new.len() - end].iter();
        if let Some(offset) = rest.position(|paragraph| paragraph == old[index]) {
            places[index] = Some(from + offset);
            from += offset + 1;
        }
    }
    places
}

/// Puts new definitions right below the one above them, without a blank line, unless
/// the file has blank lines between its definitions. Edited ones that were on adjacent
/// lines stay there.
pub fn join_definitions(output: Vec<u8>, original: Option<&str>) -> Vec<u8> {
    let Ok(text) = std::str::from_utf8(&output) else {
        return output;
    };
    let name = |line: &str| {
        let (name, _) = line.strip_prefix("[^")?.split_once("]: ")?;
        Some(name.to_string())
    };
    let old: Vec<&str> = original.unwrap_or_default().lines().collect();
    let old_names: HashSet<String> = old.iter().filter_map(|line| name(line)).collect();
    let adjacent: HashSet<(String, String)> = old
        .windows(2)
        .filter_map(|lines| Some((name(lines[0])?, name(lines[1])?)))
        .collect();
    let is_spaced = old.windows(3).any(|lines| {
        name(lines[0]).is_some() && lines[1].trim().is_empty() && name(lines[2]).is_some()
    });
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut joined = String::with_capacity(text.len());
    for (index, line) in lines.iter().enumerate() {
        let around = (index > 0 && line.trim().is_empty())
            .then(|| Some((name(lines[index - 1])?, name(lines.get(index + 1)?)?)))
            .flatten();
        let is_joined = around.is_some_and(|pair| {
            adjacent.contains(&pair) || (!is_spaced && !old_names.contains(&pair.1))
        });
        if !is_joined {
            joined.push_str(line);
        }
    }
    joined.into_bytes()
}

/// Changes the text of all references to a footnote with a name.
pub fn set_text(document: &mut Document, changed: &Footnote) {
    for_each_raw(&mut document.paragraphs, true, &mut |span| {
        if Footnote::of(span)
            .is_some_and(|old| old.format == changed.format && old.name == changed.name)
        {
            *span = changed.to_span();
        }
    });
}

type Visitor<'a> = dyn FnMut(&mut Span) + 'a;

/// Visits all spans that have a source.
fn for_each_raw(paragraphs: &mut [Paragraph], in_tables: bool, visit: &mut Visitor) {
    for paragraph in paragraphs {
        match paragraph {
            Paragraph::Quote { children } | Paragraph::Alert { children, .. } => {
                for_each_raw(children, in_tables, visit);
            }
            Paragraph::OrderedList { entries } | Paragraph::UnorderedList { entries } => {
                for entry in entries {
                    for_each_raw(entry, in_tables, visit);
                }
            }
            Paragraph::Checklist { items } => in_checklist(items, visit),
            Paragraph::DefinitionList { items } => {
                for item in items {
                    item.terms.iter_mut().for_each(|term| in_spans(term, visit));
                    for_each_raw(&mut item.definition, in_tables, visit);
                }
            }
            Paragraph::Table { rows } => {
                let cells = rows.iter_mut().flat_map(|row| &mut row.cells);
                for cell in cells.filter(|_| in_tables) {
                    in_spans(&mut cell.content, visit);
                }
            }
            Paragraph::HorizontalRule => {}
            _ => in_spans(paragraph.content_mut(), visit),
        }
    }
}

fn in_checklist(items: &mut [ChecklistItem], visit: &mut Visitor) {
    for item in items {
        in_spans(&mut item.content, visit);
        in_checklist(&mut item.children, visit);
    }
}

fn in_spans(spans: &mut [Span], visit: &mut Visitor) {
    for span in spans {
        if span.raw.is_some() {
            visit(span);
        } else {
            in_spans(&mut span.children, visit);
        }
    }
}
