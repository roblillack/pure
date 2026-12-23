//! Finding and replacing text, and the state of the bar to do so.
//!
//! Letter case only matters if the search term contains capital letters.

use std::ops::Range;

use rutle::renderer::SearchMatch;
use rutle::tree_path::{PathSegment, TreePath};
use rutle::{BlockType, Editor, InlineContent, TextRun, tree_walk};
use tdoc::{Document, Paragraph, Span};
use unicode_width::UnicodeWidthChar;

/// A place in the document that contains the search term.
#[derive(Clone, Debug, PartialEq)]
pub struct Match {
    pub path: TreePath,
    /// The part of the text of the paragraph. Empty in tables.
    pub range: Range<usize>,
    /// `false` in markup that can only be edited as a whole.
    pub replaceable: bool,
    /// What to highlight on the screen.
    pub highlight: SearchMatch,
}

/// Where something is in the document: the paragraph, the row and column of the
/// cell if that is a table, and the position in the text of either. Ordered like
/// the document.
pub type Place = (TreePath, Option<(usize, usize)>, usize);

impl Match {
    pub fn place(&self) -> Place {
        let highlight = &self.highlight;
        (self.path.clone(), highlight.cell, highlight.start_offset)
    }
}

/// Where the term is in the text, without overlaps.
fn find_in_text(text: &str, term: &str) -> Vec<Range<usize>> {
    let ignore_case = !term.chars().any(char::is_uppercase);
    let fold = |ch: char| {
        let lower = ignore_case.then(|| ch.to_lowercase());
        let same = (!ignore_case).then_some(ch);
        lower.into_iter().flatten().chain(same)
    };
    let term: Vec<char> = term.chars().flat_map(fold).collect();
    if term.is_empty() {
        return Vec::new();
    }
    // Changing the case can change the length, so keep track of the origin.
    let text: Vec<(char, Range<usize>)> = text
        .char_indices()
        .flat_map(|(at, ch)| fold(ch).map(move |folded| (folded, at..at + ch.len_utf8())))
        .collect();
    let mut found: Vec<Range<usize>> = Vec::new();
    let mut at = 0;
    while at + term.len() <= text.len() {
        let candidate = &text[at..at + term.len()];
        if candidate.iter().map(|(ch, _)| ch).eq(&term) {
            found.push(candidate[0].1.start..candidate[term.len() - 1].1.end);
            at += term.len();
        } else {
            at += 1;
        }
    }
    found
}

/// The ranges of the text that stand for markup without an equivalent.
pub(crate) fn raw_ranges(content: &[InlineContent], mut offset: usize) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    for item in content {
        match item {
            InlineContent::Text(run) if run.raw.is_some() => {
                ranges.push(offset..offset + run.len());
            }
            InlineContent::Link { content, .. } => ranges.extend(raw_ranges(content, offset)),
            _ => {}
        }
        offset += item.text_len();
    }
    ranges
}

fn overlaps(ranges: &[Range<usize>], range: &Range<usize>) -> bool {
    ranges
        .iter()
        .any(|other| other.start < range.end && range.start < other.end)
}

pub fn find(document: &Document, term: &str) -> Vec<Match> {
    let mut matches = Vec::new();
    let leaves = tree_walk::enumerate_leaves(document);
    for (block_index, info) in leaves.into_iter().enumerate() {
        let highlight = |range: &Range<usize>, cell| SearchMatch {
            block_index,
            start_offset: range.start,
            end_offset: range.end,
            cell,
        };
        let path = info.path.clone();
        if let BlockType::Table { rows } = tree_walk::leaf_block_type(document, &info) {
            let cells = rows.iter().enumerate().flat_map(|(y, row)| {
                let cells = row.cells.iter().enumerate();
                cells.map(move |(x, cell)| ((y, x), cell))
            });
            for (at, cell) in cells {
                let raw = raw_ranges(&cell.content, 0);
                for range in find_in_text(&cell.to_plain_text(), term) {
                    matches.push(Match {
                        path: path.clone(),
                        range: 0..0,
                        replaceable: !overlaps(&raw, &range),
                        highlight: highlight(&range, Some(at)),
                    });
                }
            }
            continue;
        }
        let found = find_in_text(&tree_walk::leaf_plain_text(document, &path), term);
        if found.is_empty() {
            continue;
        }
        let raw = raw_ranges(&tree_walk::leaf_inline(document, &path), 0);
        matches.extend(found.into_iter().map(|range| Match {
            path: path.clone(),
            replaceable: !overlaps(&raw, &range),
            highlight: highlight(&range, None),
            range,
        }));
    }
    matches
}

/// Replaces a part of the text, which gets the style of what was there before.
/// `text` is taken by the first run that is changed.
fn replace_range(content: &mut Vec<InlineContent>, range: &Range<usize>, text: &mut Option<&str>) {
    let mut offset = 0;
    content.retain_mut(|item| {
        let len = item.text_len();
        let start = range.start.saturating_sub(offset).min(len);
        let end = range.end.saturating_sub(offset).min(len);
        offset += len;
        if start >= end {
            return true;
        }
        match item {
            InlineContent::Text(TextRun { text: run, .. }) => {
                run.replace_range(start..end, text.take().unwrap_or_default());
            }
            InlineContent::Link { content, .. } => replace_range(content, &(start..end), text),
            InlineContent::HardBreak => return false,
        }
        item.text_len() > 0
    });
}

/// The content of a table cell.
fn cell_mut<'a>(
    document: &'a mut Document,
    path: &TreePath,
    (row, column): (usize, usize),
) -> Option<&'a mut Vec<Span>> {
    let (first, rest) = path.segments().split_first()?;
    let PathSegment::Paragraph(index) = first else {
        return None;
    };
    let mut paragraph = document.paragraphs.get_mut(*index)?;
    for segment in rest {
        paragraph = match (paragraph, segment) {
            (
                Paragraph::Quote { children } | Paragraph::Alert { children, .. },
                PathSegment::QuoteChild(child),
            ) => children.get_mut(*child)?,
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
    let Paragraph::Table { rows } = paragraph else {
        return None;
    };
    Some(&mut rows.get_mut(row)?.cells.get_mut(column)?.content)
}

fn replace_in_leaf(document: &mut Document, path: &TreePath, range: &Range<usize>, text: &str) {
    let mut content = tree_walk::leaf_inline(document, path);
    replace_range(&mut content, range, &mut Some(text));
    tree_walk::set_leaf_inline(document, path, &content);
}

/// Replaces a part of the text of a paragraph, or of a cell if it is a table. Follow up with
/// [`Editor::after_external_change`].
pub(crate) fn replace_text(
    document: &mut Document,
    path: &TreePath,
    cell: Option<(usize, usize)>,
    range: &Range<usize>,
    text: &str,
) -> bool {
    let Some(cell) = cell else {
        replace_in_leaf(document, path, range, text);
        return true;
    };
    let Some(content) = cell_mut(document, path, cell) else {
        return false;
    };
    // Cells can't be edited in place, so treat it as a paragraph meanwhile.
    let paragraph = Paragraph::new_text().with_content(std::mem::take(content));
    let mut single = Document::new().with_paragraphs(vec![paragraph]);
    let path = TreePath::root(0);
    replace_in_leaf(&mut single, &path, range, text);
    if let Some(changed) = tree_walk::leaf_spans_mut(&mut single, &path) {
        *content = std::mem::take(changed);
    }
    true
}

/// Replaces some of the matches of the document. The other ones become outdated.
pub fn replace(editor: &mut Editor, matches: &[Match], text: &str) -> usize {
    let mut count = 0;
    // From the end, so that the remaining ranges stay valid.
    for found in matches.iter().rev().filter(|found| found.replaceable) {
        let document = editor.document_mut();
        let range = found.highlight.start_offset..found.highlight.end_offset;
        if replace_text(document, &found.path, found.highlight.cell, &range, text) {
            count += 1;
        }
    }
    editor.after_external_change();
    count
}

/// A line of text that is being edited.
#[derive(Default)]
pub struct TextField {
    text: String,
    /// Cursor position as a byte index.
    cursor: usize,
}

impl TextField {
    pub fn new(text: String) -> Self {
        let cursor = text.len();
        Self { text, cursor }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn before_cursor(&self) -> &str {
        &self.text[..self.cursor]
    }

    pub fn insert_str(&mut self, text: &str) {
        for ch in text.chars().filter(|ch| !ch.is_control()) {
            self.text.insert(self.cursor, ch);
            self.cursor += ch.len_utf8();
        }
    }

    pub fn delete(&mut self) {
        if self.cursor < self.text.len() {
            self.text.remove(self.cursor);
        }
    }

    pub fn backspace(&mut self) {
        if self.cursor > 0 {
            self.move_left();
            self.delete();
        }
    }

    pub fn delete_word_backward(&mut self) {
        let kept = self.before_cursor().trim_end();
        let start = kept.rfind(char::is_whitespace).map_or(0, |at| {
            at + kept[at..].chars().next().map_or(0, char::len_utf8)
        });
        self.text.replace_range(start..self.cursor, "");
        self.cursor = start;
    }

    pub fn move_left(&mut self) {
        let last = self.before_cursor().chars().next_back();
        self.cursor -= last.map_or(0, char::len_utf8);
    }

    pub fn move_right(&mut self) {
        let next = self.text[self.cursor..].chars().next();
        self.cursor += next.map_or(0, char::len_utf8);
    }

    pub fn move_start(&mut self) {
        self.cursor = 0;
    }

    pub fn move_end(&mut self) {
        self.cursor = self.text.len();
    }

    /// Put the cursor in front of the character at this column.
    pub fn move_to_column(&mut self, column: usize) {
        let mut end = 0;
        let chars = self.text.char_indices().map(|(at, ch)| (at, ch.width()));
        let mut chars = chars.map(|(at, width)| {
            end += width.unwrap_or(0);
            (at, end)
        });
        let found = chars.find(|(_, end)| *end > column);
        self.cursor = found.map_or(self.text.len(), |(at, _)| at);
    }
}

/// The bar below the document.
pub struct FindBar {
    pub term: TextField,
    pub replacement: TextField,
    /// Whether the replacement is being edited instead of the search term.
    pub replacing: bool,
    pub matches: Vec<Match>,
    /// Index of the match that is selected in the document.
    pub current: Option<usize>,
}

impl FindBar {
    pub fn focused(&mut self) -> &mut TextField {
        if self.replacing {
            &mut self.replacement
        } else {
            &mut self.term
        }
    }

    /// Which of the matches is selected, for display.
    pub fn summary(&self) -> String {
        match (self.current, self.matches.len()) {
            _ if self.term.text().is_empty() => String::new(),
            (_, 0) => "not found".to_string(),
            (Some(current), count) => format!("{} of {count}", current + 1),
            (None, count) => format!("{count} found"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(source: &str) -> Document {
        tdoc::markdown::parse(std::io::Cursor::new(source)).unwrap()
    }

    fn replaced(source: &str, term: &str, text: &str) -> String {
        let mut editor = Editor::with_tdoc(parse(source));
        let matches = find(editor.document(), term);
        replace(&mut editor, &matches, text);
        let mut out = Vec::new();
        tdoc::markdown::write(&mut out, editor.document()).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn case_matters_only_with_capital_letters() {
        assert_eq!(find_in_text("Word word WORD", "word").len(), 3);
        assert_eq!(find_in_text("Word word WORD", "Word"), vec![0..4]);
        assert_eq!(find_in_text("aaaa", "aa"), [0..2, 2..4]);
        assert_eq!(find_in_text("ÄÖ İx", "ö"), vec![2..4]);
        // The lowercase version of this letter is longer.
        assert_eq!(find_in_text("İx", "x"), vec![2..3]);
        assert!(find_in_text("text", "").is_empty());
    }

    #[test]
    fn replacements_keep_the_formatting() {
        assert_eq!(
            replaced("a **foo** [foo bar](u)\n", "foo", "x"),
            "a **x** [x bar](u)\n"
        );
        assert_eq!(replaced("f**oo** b\n", "foo", "bar"), "bar b\n");
        assert_eq!(replaced("a **b** c\n", "b ", ""), "a c\n");
        assert_eq!(
            replaced("- one\n- one two\n", "one", "1st"),
            "- 1st\n- 1st two\n"
        );
    }

    #[test]
    fn markup_is_found_but_not_replaced() {
        let source = "x ![x](x.png)\n\n| x |\n| --- |\n| ![x](x.png) x |\n";
        let matches = find(&parse(source), "x");
        let replaceable: Vec<_> = matches.iter().map(|found| found.replaceable).collect();
        assert_eq!(replaceable, [true, false, true, false, true]);
        let text = replaced(source, "x", "y");
        assert!(text.starts_with("y ![x](x.png)\n"), "{text}");
        assert!(text.contains("| ![x](x.png) y |"), "{text}");
    }

    #[test]
    fn tables_keep_their_formatting() {
        let table = "| a | b |\n| :-: | --- |\n| **a** [a b](u) | a |\n";
        for (before, indent) in [("", ""), ("", "> "), ("- list\n\n", "  ")] {
            let lines = table.lines().map(|line| format!("{indent}{line}\n"));
            let source = before.to_string() + &lines.collect::<String>();
            let text = replaced(&source, "a", "x|y");
            let mut editor = Editor::with_tdoc(parse(&text));
            assert_eq!(find(editor.document(), "x|y").len(), 4, "{text}");
            let matches = find(editor.document(), "x|y");
            replace(&mut editor, &matches, "a");
            assert_eq!(*editor.document(), parse(&source), "{text}");
        }
    }

    #[test]
    fn columns_are_not_characters() {
        let mut field = TextField::new("a日本b".to_string());
        for (column, before) in [
            (0, ""),
            (1, "a"),
            (2, "a"),
            (3, "a日"),
            (5, "a日本"),
            (9, "a日本b"),
        ] {
            field.move_to_column(column);
            assert_eq!(field.before_cursor(), before, "{column}");
        }
    }

    #[test]
    fn words_are_deleted_backward() {
        let mut field = TextField::new("one twö ".to_string());
        field.delete_word_backward();
        assert_eq!(field.text(), "one ");
        field.delete_word_backward();
        assert_eq!(field.text(), "");
        field.delete_word_backward();
        field.backspace();
        assert_eq!(field.text(), "");
    }
}
