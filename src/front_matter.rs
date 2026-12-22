//! The YAML front matter of Markdown files, and the dialog to edit it.
//!
//! `tdoc` parses front matter into values, which loses comments and formatting.
//! So while a document is open, its metadata holds nothing but the source text.
//! This way, it takes part in undo, and in telling whether there are unsaved
//! changes.

use tdoc::metadata::{self, Metadata};
use tdoc::{Document, SourceDocument, markdown};

/// The name of the entry with the source text.
const TEXT: &str = "";

/// The text between the delimiters of the front matter, if `source` has any.
fn text_of_source(source: &str) -> Option<String> {
    let (metadata, content) = metadata::extract(source).ok()?;
    metadata?;
    let front = source[..source.len() - content.len()].trim_end();
    let (_, text) = front.split_once('\n')?;
    // The last line is the closing delimiter.
    let text = &text[..text.rfind('\n').map_or(0, |at| at + 1)];
    Some(text.replace("\r\n", "\n"))
}

/// Makes the document hold the text of its front matter instead of the values.
pub fn keep_text(document: &mut Document, source: &str) {
    if document.metadata.is_some() {
        document.metadata = text_of_source(source).map(from_text);
    }
}

fn from_text(text: String) -> Metadata {
    Metadata::from_iter([(TEXT.to_string(), text.into())])
}

/// The text of the front matter, without the delimiters.
pub fn text(document: &Document) -> Option<String> {
    let metadata = document.metadata.as_ref()?;
    match metadata.get(TEXT).and_then(|text| text.as_str()) {
        Some(text) => Some(text.to_string()),
        None => text_of_source(&metadata::serialize(metadata).ok()?),
    }
}

/// Replaces the front matter, or removes it if `text` is blank. Fails if it isn't
/// valid YAML.
pub fn set_text(document: &mut Document, text: &str) -> tdoc::Result<()> {
    if text.trim().is_empty() {
        document.metadata = None;
        return Ok(());
    }
    let text = format!("{}\n", text.trim_end_matches('\n'));
    let (_, rest) = metadata::extract(&format!("---\n{text}---\n"))
        .map(|(metadata, rest)| (metadata, rest.to_string()))?;
    if !rest.is_empty() {
        return Err("a line of --- ends the front matter".into());
    }
    document.metadata = Some(from_text(text));
    Ok(())
}

/// Writes a Markdown file, copying what wasn't edited from `source`.
pub fn write_markdown(
    document: &Document,
    source: Option<&SourceDocument>,
) -> tdoc::Result<Vec<u8>> {
    let text = text(document);
    let mut document = Document::new().with_paragraphs(document.paragraphs.clone());
    let mut out = Vec::new();
    let Some(source) = source else {
        markdown::write(&mut out, &document)?;
        if let Some(text) = text {
            out.splice(..0, format!("---\n{text}---\n\n").into_bytes());
        }
        return Ok(out);
    };

    let old = text_of_source(source.source());
    if text == old {
        document.metadata = source.document().metadata.clone();
        markdown::write_spliced(&mut out, source, &document)?;
        return Ok(out);
    }
    markdown::write_spliced(&mut out, source, &document)?;
    let mut content = String::from_utf8(out)?;
    if let Some(text) = text {
        let blank = if old.is_none() { "\n" } else { "" };
        let mut front = format!("---\n{text}---\n{blank}");
        if source.source().contains("\r\n") {
            front = front.replace('\n', "\r\n");
        }
        content.insert_str(0, &front);
    } else {
        content = content.trim_start_matches(['\r', '\n']).to_string();
    }
    Ok(content.into_bytes())
}

/// A small text editor for the front matter.
pub struct FrontMatterDialog {
    /// Never empty.
    lines: Vec<String>,
    row: usize,
    /// Cursor position in the line, as a char index.
    column: usize,
    /// What was wrong with the text when it was last applied.
    pub error: Option<String>,
}

impl FrontMatterDialog {
    pub fn new(text: &str) -> Self {
        Self {
            lines: text
                .trim_end_matches('\n')
                .split('\n')
                .map(str::to_string)
                .collect(),
            row: 0,
            column: 0,
            error: None,
        }
    }

    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    /// The row and column of the cursor.
    pub fn cursor(&self) -> (usize, usize) {
        (self.row, self.column)
    }

    fn line_len(&self) -> usize {
        self.lines[self.row].chars().count()
    }

    fn byte_index(&self, column: usize) -> usize {
        let line = &self.lines[self.row];
        line.char_indices()
            .nth(column)
            .map_or(line.len(), |(at, _)| at)
    }

    pub fn insert_char(&mut self, ch: char) {
        self.error = None;
        let at = self.byte_index(self.column);
        self.lines[self.row].insert(at, ch);
        self.column += 1;
    }

    /// Insert pasted text.
    pub fn insert_str(&mut self, text: &str) {
        for ch in text.replace("\r\n", "\n").chars() {
            match ch {
                '\n' | '\r' => self.break_line(""),
                '\t' => self.indent(),
                ch if ch.is_control() => {}
                ch => self.insert_char(ch),
            }
        }
    }

    /// YAML doesn't allow tabs.
    pub fn indent(&mut self) {
        self.insert_char(' ');
        self.insert_char(' ');
    }

    /// Start a new line with the same indentation.
    pub fn insert_newline(&mut self) {
        let before = &self.lines[self.row][..self.byte_index(self.column)];
        let indentation = before.len() - before.trim_start().len();
        let indentation = before[..indentation].to_string();
        self.break_line(&indentation);
    }

    fn break_line(&mut self, indentation: &str) {
        self.error = None;
        let at = self.byte_index(self.column);
        let rest = self.lines[self.row].split_off(at);
        self.row += 1;
        self.lines.insert(self.row, format!("{indentation}{rest}"));
        self.column = indentation.chars().count();
    }

    pub fn backspace(&mut self) {
        if self.row > 0 || self.column > 0 {
            self.move_horizontal(-1);
            self.delete();
        }
    }

    pub fn delete(&mut self) {
        self.error = None;
        if self.column < self.line_len() {
            let at = self.byte_index(self.column);
            self.lines[self.row].remove(at);
        } else if self.row + 1 < self.lines.len() {
            let next = self.lines.remove(self.row + 1);
            self.lines[self.row].push_str(&next);
        }
    }

    pub fn move_horizontal(&mut self, delta: i32) {
        if delta < 0 && self.column == 0 {
            if self.row > 0 {
                self.row -= 1;
                self.column = self.line_len();
            }
        } else if delta > 0 && self.column == self.line_len() {
            if self.row + 1 < self.lines.len() {
                self.row += 1;
                self.column = 0;
            }
        } else {
            self.column = self.column.saturating_add_signed(delta as isize);
        }
    }

    pub fn move_vertical(&mut self, delta: i32) {
        self.row = self
            .row
            .saturating_add_signed(delta as isize)
            .min(self.lines.len() - 1);
        self.column = self.column.min(self.line_len());
    }

    pub fn move_line_start(&mut self) {
        self.column = 0;
    }

    pub fn move_line_end(&mut self) {
        self.column = self.line_len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Replaces the front matter of a file, and returns the resulting file.
    fn edited(source: &str, text: &str) -> String {
        let original = markdown::parse_with_source(std::io::Cursor::new(source)).unwrap();
        let mut document = original.document().clone();
        keep_text(&mut document, source);
        set_text(&mut document, text).unwrap();
        String::from_utf8(write_markdown(&document, Some(&original)).unwrap()).unwrap()
    }

    #[test]
    fn everything_but_the_front_matter_stays_the_same() {
        let source = "---\n# note\ntitle:  A\n---\n\nText\n====\n";
        assert_eq!(edited(source, "# note\ntitle:  A"), source);
        assert_eq!(
            edited(source, "# changed\ntitle:  A\n"),
            "---\n# changed\ntitle:  A\n---\n\nText\n====\n"
        );
        assert_eq!(edited(source, " \n"), "Text\n====\n");
        assert_eq!(edited("Text\n", "a: 1"), "---\na: 1\n---\n\nText\n");
        assert_eq!(
            edited("---\r\na: 1\r\n---\r\nText\r\n", "a: 2"),
            "---\r\na: 2\r\n---\r\nText\r\n"
        );
    }

    #[test]
    fn invalid_front_matter_is_rejected() {
        let mut document = Document::new();
        for text in ["title: [", "just text", "a: 1\n---\nb: 2"] {
            assert!(set_text(&mut document, text).is_err(), "{text:?}");
        }
        assert_eq!(document.metadata, None);
    }

    #[test]
    fn the_dialog_edits_several_lines() {
        let mut dialog = FrontMatterDialog::new("tags:\n");
        dialog.move_line_end();
        dialog.insert_newline();
        dialog.indent();
        dialog.insert_str("- ä");
        dialog.insert_newline();
        dialog.insert_str("- b\r\nx: 1");
        assert_eq!(dialog.text(), "tags:\n  - ä\n  - b\nx: 1");
        dialog.move_line_start();
        dialog.backspace();
        assert_eq!(dialog.text(), "tags:\n  - ä\n  - bx: 1");
        dialog.move_vertical(-5);
        dialog.move_line_start();
        dialog.delete();
        assert_eq!(dialog.text(), "ags:\n  - ä\n  - bx: 1");
    }
}
