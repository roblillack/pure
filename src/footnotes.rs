//! What footnotes look like while they are edited, and where they are in a file.
//!
//! In the editor, all footnotes are at the end of the document and not shown. See
//! [`rutle::footnotes`]. A dialog has their text, which is the source of a footnote in
//! the format of the file. [`put_back`] moves them to where they belong in the file.
//!
//! In files, footnotes are numbered in the order the text refers to them, which is what
//! the editor shows as well. While a document is open, they keep the labels they were
//! loaded with, so that undoing and pasting work. [`Labels`] has those in the file.

use std::collections::{HashMap, HashSet};
use std::io::Cursor;

use rutle::footnotes::{self, key};
use rutle::{BlockType, DocumentPosition, Editor, InlineContent, tree_walk};
use tdoc::{Document, InlineStyle, Paragraph, Span, asciidoc, html, markdown};

use crate::app::DocumentFormat;
use crate::images;

/// The labels of footnotes in the file by the [`key`]s of those in the open document.
pub type Labels = HashMap<String, String>;

/// Call for the document from the file. This moves the footnotes to the end, and changes
/// labels that are used more than once.
pub fn labels_of(document: &mut Document) -> Labels {
    footnotes::gather(&mut document.paragraphs);
    separate_duplicates(&mut document.paragraphs);
    let labels = footnotes::all(document).iter();
    labels
        .filter_map(|footnote| footnote.footnote_label())
        .map(|label| (key(label), label.to_string()))
        .collect()
}

/// References are to the first footnote with their label, so the others get another one.
fn separate_duplicates(paragraphs: &mut [Paragraph]) {
    let mut taken = HashSet::new();
    visit_labels(paragraphs, &mut |label| {
        taken.insert(key(label));
    });
    let mut seen = HashSet::new();
    visit_labels(paragraphs, &mut |label| {
        if !seen.insert(key(label)) {
            let name = std::mem::take(label);
            let new = (2..).map(|number| format!("{name}-{number}"));
            *label = new
                .into_iter()
                .find(|new| taken.insert(key(new)))
                .unwrap_or_default();
        }
    });
}

/// The labels of all footnotes, in the order of the document.
fn visit_labels(paragraphs: &mut [Paragraph], visit: &mut dyn FnMut(&mut String)) {
    for paragraph in paragraphs {
        match paragraph {
            Paragraph::Footnote { label, children } => {
                visit(label);
                visit_labels(children, visit);
            }
            Paragraph::Quote { children } | Paragraph::Alert { children, .. } => {
                visit_labels(children, visit);
            }
            Paragraph::OrderedList { entries } | Paragraph::UnorderedList { entries } => {
                for entry in entries {
                    visit_labels(entry, visit);
                }
            }
            Paragraph::DefinitionList { items } => {
                for item in items {
                    visit_labels(&mut item.definition, visit);
                }
            }
            _ => {}
        }
    }
}

/// Gives the footnotes the labels they have in the file. New ones get one that is not
/// used there.
pub fn with_file_labels(document: &Document, labels: &Labels) -> Document {
    let mut document = document.clone();
    let mut taken: HashSet<String> = labels.values().map(|label| key(label)).collect();
    let mut new_labels = labels.clone();
    for label in footnotes::all(&document)
        .iter()
        .filter_map(Paragraph::footnote_label)
    {
        new_labels.entry(key(label)).or_insert_with(|| {
            let mut new = (1..).map(|number| format!("new-{number}"));
            new.find(|new| taken.insert(key(new))).unwrap_or_default()
        });
    }
    footnotes::relabel(&mut document.paragraphs, &new_labels);
    document
}

/// The numbers of the footnotes, in the order the text refers to them, by the [`key`]s of
/// their labels.
pub fn numbers(document: &Document) -> Labels {
    let labels = footnotes::in_order(document)
        .into_iter()
        .filter_map(Paragraph::footnote_label);
    let mut numbers = Labels::new();
    for (label, number) in labels.zip(1..) {
        numbers.entry(key(label)).or_insert(format!("{number}"));
    }
    numbers
}

/// Whether nothing but the metadata differs from what was read from the file.
pub fn is_unchanged(document: &Document, original: &Document) -> bool {
    let mut original = Editor::with_tdoc(original.clone()).document().clone();
    separate_duplicates(&mut original.paragraphs);
    document.paragraphs == original.paragraphs
}

/// The first place where the text refers to this footnote.
pub fn find_reference(document: &Document, label: &str) -> Option<DocumentPosition> {
    fn find(content: &[InlineContent], mut offset: usize, label: &str) -> Option<usize> {
        for item in content {
            let found = match item {
                InlineContent::Link { content, .. } => find(content, offset, label),
                InlineContent::Text(run) => run
                    .raw
                    .as_ref()
                    .filter(|span| span.style == InlineStyle::Footnote)
                    .filter(|span| key(&span.text) == key(label))
                    .map(|_| offset),
                InlineContent::HardBreak => None,
            };
            if found.is_some() {
                return found;
            }
            offset += item.text_len();
        }
        None
    }

    tree_walk::enumerate_leaves(document)
        .iter()
        .find_map(|leaf| {
            let offset = match tree_walk::leaf_block_type(document, leaf) {
                BlockType::Table { rows } => {
                    let mut cells = rows.iter().flat_map(|row| &row.cells);
                    let found = cells.any(|cell| find(&cell.content, 0, label).is_some());
                    found.then_some(0)
                }
                _ => find(&tree_walk::leaf_inline(document, &leaf.path), 0, label),
            };
            offset.map(|offset| DocumentPosition::at(leaf.path.clone(), offset))
        })
}

pub fn count_references(document: &Document) -> usize {
    footnotes::references(&document.paragraphs).len()
}

/// Numbers the footnotes, and puts them in this order. Those in quotes, lists, or other
/// footnotes stay there.
pub fn number(document: &mut Document, numbers: &Labels) {
    visit_labels(&mut document.paragraphs, &mut |label| {
        if let Some(number) = numbers.get(&key(label)) {
            label.clone_from(number);
        }
    });
    // The labels of footnotes at the top level are changed already.
    let (places, mut footnotes): (Vec<usize>, Vec<Paragraph>) = document
        .paragraphs
        .iter_mut()
        .enumerate()
        .filter(|(_, paragraph)| paragraph.footnote_label().is_some())
        .map(|(place, paragraph)| (place, std::mem::replace(paragraph, Paragraph::new_text())))
        .unzip();
    for footnote in &mut footnotes {
        footnotes::relabel(footnote.children_mut(), numbers);
    }
    footnotes::relabel(&mut document.paragraphs, numbers);
    footnotes.sort_by_key(|footnote| {
        let number = footnote.footnote_label().map(str::parse::<usize>);
        number.and_then(Result::ok).unwrap_or(usize::MAX)
    });
    for (place, footnote) in places.into_iter().zip(footnotes) {
        document.paragraphs[place] = footnote;
    }
}

/// A footnote in the dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct Footnote {
    pub label: String,
    pub text: String,
    /// The syntax of the text. The one of HTML is Markdown, if that is possible.
    syntax: DocumentFormat,
}

impl Footnote {
    /// The footnote with this label. The text is empty if there is none yet.
    pub fn of(document: &Document, label: &str, format: DocumentFormat) -> Self {
        let mut footnote = Self {
            label: label.to_string(),
            text: String::new(),
            syntax: match format {
                DocumentFormat::Html => DocumentFormat::Markdown,
                format => format,
            },
        };
        let mut document = document.clone();
        images::prepare_for_writing(&mut document, format);
        let document = &document;
        let Some(content) = footnotes::content(document, label) else {
            return footnote;
        };
        if footnote.syntax == DocumentFormat::AsciiDoc {
            footnote.text = asciidoc_source(document, content);
            return footnote;
        }
        // References in the text are the numbers that are shown.
        let mut numbered = content.to_vec();
        footnotes::relabel(&mut numbered, &numbers(document));
        let numbered = Document::new().with_paragraphs(numbered);
        footnote.text = write(|out| markdown::write(out, &numbered));
        let is_html = format == DocumentFormat::Html;
        if is_html && footnote.parse(document).as_deref() != Some(content) {
            footnote.syntax = format;
            footnote.text = write(|out| html::write(out, &numbered));
        }
        footnote
    }

    /// The content for this text, unless it is not possible in a footnote.
    pub fn parse(&self, document: &Document) -> Option<Vec<Paragraph>> {
        let text = &self.text;
        let numbers = numbers(document);
        let mut paragraphs = match self.syntax {
            DocumentFormat::AsciiDoc => {
                // Nothing at the start of the text makes it anything but a paragraph.
                let source = format!("x {}\n", text.replace('\n', " "));
                let mut paragraphs = asciidoc::parse(Cursor::new(source)).ok()?.paragraphs;
                let [Paragraph::Text { content }] = &mut paragraphs[..] else {
                    return None;
                };
                let first = content.first_mut()?;
                first.text = first.text.strip_prefix("x ")?.to_string();
                content.retain(|span| *span != Span::new_text(""));
                paragraphs
            }
            DocumentFormat::Html => html::parse(Cursor::new(text)).ok()?.paragraphs,
            _ => {
                // References need something to refer to.
                let mut all: Vec<Paragraph> =
                    numbers.values().map(Paragraph::new_footnote).collect();
                let count = all.len();
                let word = Paragraph::new_text().with_content(vec![Span::new_text("x")]);
                all.iter_mut()
                    .for_each(|footnote| footnote.add_child(word.clone()));
                let all = Document::new().with_paragraphs(all);
                let source = write(|out| markdown::write(out, &all));
                let source = format!("{source}\n\n{text}\n");
                let mut paragraphs = markdown::parse(Cursor::new(source)).ok()?.paragraphs;
                if paragraphs.len() <= count {
                    return None;
                }
                paragraphs.split_off(count)
            }
        };
        if self.syntax != DocumentFormat::AsciiDoc {
            let labels = footnotes::all(document)
                .iter()
                .filter_map(Paragraph::footnote_label);
            let by_number = labels
                .filter_map(|label| Some((numbers.get(&key(label))?.clone(), label.to_string())))
                .collect();
            footnotes::relabel(&mut paragraphs, &by_number);
        }
        let mut gathered = Document::new().with_paragraphs(paragraphs);
        footnotes::gather(&mut gathered.paragraphs);
        let is_possible = footnotes::all(&gathered).is_empty() && !gathered.paragraphs.is_empty();
        is_possible.then_some(gathered.paragraphs)
    }
}

fn write<E>(write: impl FnOnce(&mut Vec<u8>) -> Result<(), E>) -> String {
    let mut out = Vec::new();
    // Writing to memory does not fail.
    let _ = write(&mut out);
    String::from_utf8_lossy(&out).trim_end().to_string()
}

/// The text between the brackets of a footnote.
fn asciidoc_source(document: &Document, content: &[Paragraph]) -> String {
    let label = footnotes::next_label(document);
    let reference = Paragraph::new_text().with_content(vec![Span::new_footnote(&label)]);
    let mut paragraphs = vec![
        reference,
        Paragraph::new_footnote(&label).with_children(content.to_vec()),
    ];
    paragraphs.extend(footnotes::all(document).iter().cloned());
    let single = Document::new().with_paragraphs(paragraphs);
    let source = write(|out| asciidoc::write(out, &single));
    let text = source
        .split_once('[')
        .and_then(|(_, text)| text.strip_suffix(']'))
        .unwrap_or_default();

    // Most characters are only a problem in the file.
    let parse = |text: &str| {
        let footnote = Footnote {
            label: label.clone(),
            text: text.to_string(),
            syntax: DocumentFormat::AsciiDoc,
        };
        footnote.parse(document)
    };
    let content = parse(text);
    let decoded = html_escape::decode_html_entities(text).into_owned();
    [decoded, text.replace("&#93;", "]")]
        .into_iter()
        .find(|readable| parse(readable) == content)
        .unwrap_or_else(|| text.to_string())
}

/// Removes the footnotes that nothing refers to anymore. `unused` are those that nothing
/// ever referred to.
pub fn remove_unused(document: &mut Document, unused: &HashSet<String>) -> bool {
    let mut removed = footnotes::unused(document);
    removed.retain(|key| !unused.contains(key));
    if removed.is_empty() {
        return false;
    }
    document.paragraphs.retain(|paragraph| {
        let label = paragraph.footnote_label();
        label.is_none_or(|label| !removed.contains(&key(label)))
    });
    true
}

/// Moves the footnotes from the end of the document to where they were in the
/// `original`, which was read from the file. New ones go in front of the heading after
/// the first reference, or to the end. That is also where they go if others are there
/// despite a heading in between.
pub fn put_back(document: &Document, original: Option<&Document>) -> Document {
    let mut document = document.clone();
    let count = footnotes::all(&document).len();
    if count == 0 {
        return document;
    }
    let start = document.paragraphs.len() - count;
    let mut footnotes = document.paragraphs.split_off(start);
    let paragraphs = &mut document.paragraphs;
    if let Some(original) = original {
        let mut original = original.paragraphs.clone();
        separate_duplicates(&mut original);
        put_back_into(paragraphs, &original, &mut footnotes);
    }

    let first_reference = |footnote: &Paragraph| {
        let key = footnote.footnote_label().map(key).unwrap_or_default();
        paragraphs.iter().position(|paragraph| {
            let labels = footnotes::references(std::slice::from_ref(paragraph));
            labels.iter().any(|label| self::key(label) == key)
        })
    };
    let is_footnote = |paragraph: &Paragraph| paragraph.footnote_label().is_some();
    let are_collected = paragraphs.iter().enumerate().any(|(place, paragraph)| {
        is_footnote(paragraph)
            && first_reference(paragraph).is_some_and(|at| end_of_section(paragraphs, at) < place)
    });
    let behind_last = paragraphs.iter().rposition(is_footnote).map(|at| at + 1);
    let mut inserted = Vec::new();
    for footnote in footnotes {
        let reference = first_reference(&footnote);
        let place = match (behind_last, reference) {
            (Some(place), _) if are_collected => place,
            (_, Some(at)) => end_of_section(paragraphs, at),
            _ => paragraphs.len(),
        };
        inserted.push((place, reference, footnote));
    }
    inserted.sort_by_key(|(place, reference, _)| (*place, *reference));
    for (place, _, footnote) in inserted.into_iter().rev() {
        paragraphs.insert(place, footnote);
    }
    document
}

/// Moves footnotes to where they were in these paragraphs, or in something they contain.
fn put_back_into(new: &mut Vec<Paragraph>, old: &[Paragraph], footnotes: &mut Vec<Paragraph>) {
    let is_footnote = |paragraph: &&Paragraph| paragraph.footnote_label().is_some();
    let shown: Vec<&Paragraph> = old.iter().filter(|old| !is_footnote(old)).collect();
    let without_footnotes: Vec<Paragraph> = shown
        .iter()
        .map(|paragraph| {
            let mut paragraphs = vec![(*paragraph).clone()];
            footnotes::gather(&mut paragraphs);
            paragraphs.swap_remove(0)
        })
        .collect();
    // The editor needs a paragraph where there is none.
    if shown.is_empty() && !old.is_empty() && *new == [Paragraph::new_text()] {
        new.clear();
    }
    let places = find_again(&without_footnotes, new);
    for (old, place) in shown.iter().zip(&places) {
        if let Some(place) = place {
            put_back_inside(&mut new[*place], old, footnotes);
        }
    }

    let mut inserted: Vec<(usize, Paragraph)> = Vec::new();
    let mut next = 0;
    for paragraph in old {
        let Some(label) = paragraph.footnote_label() else {
            next += 1;
            continue;
        };
        let is_same = |footnote: &Paragraph| footnote.footnote_label().map(key) == Some(key(label));
        let Some(index) = footnotes.iter().position(is_same) else {
            continue;
        };
        let place = if next == shown.len() {
            Some(new.len())
        } else if let Some(previous) = next.checked_sub(1).and_then(|at| places[at]) {
            Some(previous + 1)
        } else {
            places[next]
        };
        let Some(place) = place else { continue };
        let mut footnote = footnotes.remove(index);
        put_back_inside(&mut footnote, paragraph, footnotes);
        inserted.push((place, footnote));
    }
    inserted.sort_by_key(|(place, _)| *place);
    for (place, footnote) in inserted.into_iter().rev() {
        new.insert(place, footnote);
    }
}

fn put_back_inside(new: &mut Paragraph, old: &Paragraph, footnotes: &mut Vec<Paragraph>) {
    match (new, old) {
        (Paragraph::Quote { children: new }, Paragraph::Quote { children: old })
        | (Paragraph::Alert { children: new, .. }, Paragraph::Alert { children: old, .. })
        | (Paragraph::Footnote { children: new, .. }, Paragraph::Footnote { children: old, .. }) => {
            put_back_into(new, old, footnotes);
        }
        (Paragraph::OrderedList { entries: new }, Paragraph::OrderedList { entries: old })
        | (Paragraph::UnorderedList { entries: new }, Paragraph::UnorderedList { entries: old }) => {
            put_back_into_all(new.iter_mut().collect(), old.iter().collect(), footnotes);
        }
        (Paragraph::DefinitionList { items: new }, Paragraph::DefinitionList { items: old }) => {
            let new = new.iter_mut().map(|item| &mut item.definition).collect();
            let old = old.iter().map(|item| &item.definition).collect();
            put_back_into_all(new, old, footnotes);
        }
        _ => {}
    }
}

/// Does the same for the items of a list.
fn put_back_into_all(
    mut new: Vec<&mut Vec<Paragraph>>,
    old: Vec<&Vec<Paragraph>>,
    footnotes: &mut Vec<Paragraph>,
) {
    let without_footnotes: Vec<Vec<Paragraph>> = old
        .iter()
        .map(|paragraphs| {
            let mut document = Document::new().with_paragraphs(paragraphs.to_vec());
            footnotes::gather(&mut document.paragraphs);
            let count = footnotes::all(&document).len();
            let mut paragraphs = document.paragraphs;
            paragraphs.truncate(paragraphs.len() - count);
            paragraphs
        })
        .collect();
    let current: Vec<Vec<Paragraph>> = new.iter().map(|item| item.to_vec()).collect();
    let places = find_again(&without_footnotes, &current);
    for (old, place) in old.into_iter().zip(places) {
        if let Some(place) = place {
            put_back_into(new[place], old, footnotes);
        }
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

/// Where each of the old paragraphs or items is now. Edited ones are only found if there
/// are as many between those that weren't as before.
fn find_again<T: PartialEq>(old: &[T], new: &[T]) -> Vec<Option<usize>> {
    let mut places = vec![None; old.len()];
    let shorter = old.len().min(new.len());
    let start = (0..shorter)
        .take_while(|&index| old[index] == new[index])
        .count();
    let end = (0..shorter - start)
        .take_while(|&index| old[old.len() - 1 - index] == new[new.len() - 1 - index])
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
        if let Some(offset) = rest.position(|paragraph| *paragraph == old[index]) {
            places[index] = Some(from + offset);
            from += offset + 1;
        }
    }

    let mut index = 0;
    while index < old.len() {
        let count = places[index..]
            .iter()
            .take_while(|place| place.is_none())
            .count();
        if count > 0 {
            let first = match index.checked_sub(1) {
                Some(previous) => places[previous].map_or(0, |place| place + 1),
                None => 0,
            };
            let next = places.get(index + count).copied().flatten();
            if next.unwrap_or(new.len()) - first == count {
                for offset in 0..count {
                    places[index + offset] = Some(first + offset);
                }
            }
        }
        index += count + 1;
    }
    places
}

/// Gives the footnotes of an AsciiDoc file the labels they have in `original`, which was
/// read from it. Most have none in the file, so they are numbered whenever it is read, and
/// with other labels, the paragraphs that refer to them would count as edited.
pub fn with_original_labels(document: &Document, original: &Document) -> Document {
    let mut document = document.clone();
    let is_number = |label: &str| label.chars().all(|ch| ch.is_ascii_digit());
    let mut free: Vec<(&str, &[Paragraph])> = footnotes::all(original)
        .iter()
        .filter_map(|footnote| Some((footnote.footnote_label()?, footnote.children())))
        .filter(|(label, _)| is_number(label))
        .collect();
    let mut both = document.clone();
    both.paragraphs
        .extend(footnotes::all(original).iter().cloned());
    let mut next = footnotes::next_label(&both).parse::<u64>().unwrap_or(1);
    let mut labels = HashMap::new();
    for label in footnotes::references(&document.paragraphs) {
        if !is_number(&label) || labels.contains_key(&key(&label)) {
            continue;
        }
        let content = footnotes::content(&document, &label);
        let same = free.iter().position(|(_, old)| Some(*old) == content);
        let new = same.map_or_else(
            || {
                next += 1;
                (next - 1).to_string()
            },
            |index| free.remove(index).0.to_string(),
        );
        labels.insert(key(&label), new);
    }
    footnotes::relabel(&mut document.paragraphs, &labels);
    document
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
        let is_joined = around.is_some_and(|pair| !is_spaced || adjacent.contains(&pair));
        if !is_joined {
            joined.push_str(line);
        }
    }
    joined.into_bytes()
}
