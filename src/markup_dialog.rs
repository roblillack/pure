//! The dialog to edit the source of markup that is shown as a whole: a small text
//! editor.

pub struct MarkupDialog {
    /// Never empty.
    lines: Vec<String>,
    row: usize,
    /// Cursor position in the line, as a char index.
    column: usize,
}

impl MarkupDialog {
    pub fn new(text: &str) -> Self {
        Self {
            lines: text
                .trim_end_matches('\n')
                .split('\n')
                .map(str::to_string)
                .collect(),
            row: 0,
            column: 0,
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

    /// Tabs would be hard to tell apart from spaces.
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

    #[test]
    fn the_dialog_edits_several_lines() {
        let mut dialog = MarkupDialog::new("tags:\n");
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
