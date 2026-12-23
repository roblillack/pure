//! Editing tables: the state of the dialog, and access to tables in a document.
//!
//! Cells are edited as Markdown, so that links and styles can be changed, too.

use std::io::Cursor;

use rutle::tree_path::TreePath;
use tdoc::paragraph::{TableCell, TableRow};
use tdoc::{Alignment, Document, Paragraph, Span, markdown};

use crate::find::TextField;
use crate::images::{add_marks_to_cell, remove_marks_from_cell};
use crate::markup::paragraph_mut;

/// The Markdown source of a cell.
fn cell_source(content: &[Span]) -> String {
    let mut content = content.to_vec();
    remove_marks_from_cell(&mut content);
    let cell = TableCell::new_header().with_content(content);
    let row = TableRow::new().with_cells(vec![cell]);
    let mut document = Document::new();
    document.add_paragraph(Paragraph::new_table().with_rows(vec![row]));
    let mut out = Vec::new();
    // Writing to memory doesn't fail.
    let _ = markdown::write(&mut out, &document);
    let out = String::from_utf8_lossy(&out);
    let line = out.lines().next().unwrap_or_default();
    let line = line.strip_prefix('|').unwrap_or(line);
    let line = line.strip_suffix('|').unwrap_or(line);
    line.trim().replace("\\|", "|")
}

/// The content of a cell with this Markdown source.
fn parse_cell(source: &str) -> Vec<Span> {
    let source = source.trim().replace('|', "\\|");
    if source.is_empty() {
        return Vec::new();
    }
    let table = format!("| {source} |\n| --- |\n");
    let cell = markdown::parse(Cursor::new(table))
        .ok()
        .and_then(|document| match document.paragraphs.into_iter().next() {
            Some(Paragraph::Table { rows }) => rows.into_iter().next(),
            _ => None,
        })
        .and_then(|row| row.cells.into_iter().next());
    match cell {
        Some(mut cell) => {
            add_marks_to_cell(&mut cell.content);
            cell.content
        }
        None => vec![Span::new_text(source)],
    }
}

/// The rows of the table at this position.
pub fn table_rows<'a>(
    document: &'a mut Document,
    path: &TreePath,
) -> Option<&'a mut Vec<TableRow>> {
    match paragraph_mut(document, path)? {
        Paragraph::Table { rows } => Some(rows),
        _ => None,
    }
}

struct Cell {
    is_header: bool,
    alignment: Option<Alignment>,
    source: String,
    /// What the cell contained originally, and the source of that.
    original: (Vec<Span>, String),
}

impl Cell {
    fn new(cell: TableCell) -> Self {
        let source = cell_source(&cell.content);
        Self {
            is_header: cell.is_header,
            alignment: cell.alignment,
            source: source.clone(),
            original: (cell.content, source),
        }
    }

    fn empty(is_header: bool) -> Self {
        Self::new(TableCell::new(is_header))
    }
}

pub struct TableDialog {
    /// The table to change, or `None` to insert a new one.
    pub path: Option<TreePath>,
    /// Never empty, and all of the rows have the same length.
    rows: Vec<Vec<Cell>>,
    row: usize,
    column: usize,
    /// The text of the selected cell.
    pub field: TextField,
}

impl TableDialog {
    /// A table with a header and two rows.
    pub fn insert() -> Self {
        let row = |is_header| (0..2).map(|_| Cell::empty(is_header)).collect();
        Self::with_rows(None, vec![row(true), row(false), row(false)])
    }

    pub fn edit(path: TreePath, rows: &[TableRow]) -> Self {
        let columns = rows.iter().map(|row| row.cells.len()).max();
        let columns = columns.unwrap_or(0).max(1);
        let mut rows: Vec<Vec<Cell>> = rows
            .iter()
            .map(|row| {
                let mut cells: Vec<Cell> = row.cells.iter().cloned().map(Cell::new).collect();
                let is_header = cells.last().is_some_and(|cell| cell.is_header);
                cells.resize_with(columns, || Cell::empty(is_header));
                cells
            })
            .collect();
        if rows.is_empty() {
            rows.push((0..columns).map(|_| Cell::empty(true)).collect());
        }
        Self::with_rows(Some(path), rows)
    }

    fn with_rows(path: Option<TreePath>, rows: Vec<Vec<Cell>>) -> Self {
        let mut dialog = Self {
            path,
            rows,
            row: 0,
            column: 0,
            field: TextField::default(),
        };
        dialog.select(0, 0);
        dialog
    }

    /// The table with all the changes.
    pub fn rows(&self) -> Vec<TableRow> {
        let cell = |cell: &Cell| {
            // Don't touch what was not edited.
            let content = if cell.source == cell.original.1 {
                cell.original.0.clone()
            } else {
                parse_cell(&cell.source)
            };
            TableCell::new(cell.is_header)
                .with_alignment(cell.alignment)
                .with_content(content)
        };
        self.rows
            .iter()
            .map(|row| TableRow::new().with_cells(row.iter().map(cell).collect()))
            .collect()
    }

    /// The source of the cells, for display.
    pub fn sources(&self) -> impl Iterator<Item = Vec<&str>> {
        self.rows
            .iter()
            .map(|row| row.iter().map(|cell| &*cell.source).collect())
    }

    pub fn is_header(&self, row: usize) -> bool {
        self.rows[row].iter().all(|cell| cell.is_header)
    }

    /// The row and column of the selected cell.
    pub fn selected(&self) -> (usize, usize) {
        (self.row, self.column)
    }

    /// How a column is aligned. As when saving, the first cell that has an
    /// alignment decides.
    pub fn alignment(&self, column: usize) -> Option<Alignment> {
        self.rows.iter().find_map(|row| row[column].alignment)
    }

    /// Switch the selected column to the next alignment: none, left, center, right.
    pub fn cycle_alignment(&mut self) {
        let next = match self.alignment(self.column) {
            None => Some(Alignment::Left),
            Some(Alignment::Left) => Some(Alignment::Center),
            Some(Alignment::Center) => Some(Alignment::Right),
            Some(Alignment::Right) => None,
        };
        for row in &mut self.rows {
            row[self.column].alignment = next;
        }
    }

    fn select(&mut self, row: usize, column: usize) {
        self.row = row.min(self.rows.len() - 1);
        self.column = column.min(self.rows[0].len() - 1);
        self.field = TextField::new(self.rows[self.row][self.column].source.clone());
    }

    /// Call after changing the text field.
    pub fn update_cell(&mut self) {
        self.rows[self.row][self.column].source = self.field.text().to_string();
    }

    pub fn move_row(&mut self, delta: isize) {
        self.select(self.row.saturating_add_signed(delta), self.column);
    }

    /// Go to the next cell. There is always one, if need be in a new row.
    pub fn next_cell(&mut self) {
        if self.column + 1 < self.rows[0].len() {
            self.select(self.row, self.column + 1);
        } else {
            if self.row + 1 == self.rows.len() {
                self.insert_row(true);
            }
            self.select(self.row + 1, 0);
        }
    }

    pub fn previous_cell(&mut self) {
        if self.column > 0 {
            self.select(self.row, self.column - 1);
        } else if self.row > 0 {
            self.select(self.row - 1, usize::MAX);
        }
    }

    /// Add a row next to the selected one, which stays selected. There is
    /// nothing above a header.
    fn insert_row(&mut self, below: bool) {
        let at = if below || self.is_header(self.row) {
            self.row + 1
        } else {
            self.row
        };
        let row = self.rows[self.row].iter().map(|cell| Cell {
            alignment: cell.alignment,
            ..Cell::empty(false)
        });
        let row: Vec<_> = row.collect();
        self.rows.insert(at, row);
        if at == self.row {
            self.row += 1;
        }
    }

    /// Add a row and go there.
    pub fn add_row(&mut self, below: bool) {
        let above_header = self.is_header(self.row);
        self.insert_row(below);
        let row = if below || above_header {
            self.row + 1
        } else {
            self.row - 1
        };
        self.select(row, self.column);
    }

    /// Add a column and go there.
    pub fn add_column(&mut self, right: bool) {
        let at = self.column + usize::from(right);
        for row in &mut self.rows {
            let is_header = row[self.column].is_header;
            row.insert(at, Cell::empty(is_header));
        }
        self.select(self.row, at);
    }

    pub fn remove_row(&mut self) {
        if self.rows.len() == 1 {
            return;
        }
        let was_header = self.is_header(self.row);
        self.rows.remove(self.row);
        // Markdown tables always have one.
        if was_header && self.row == 0 {
            for cell in &mut self.rows[0] {
                cell.is_header = true;
            }
        }
        self.select(self.row, self.column);
    }

    pub fn remove_column(&mut self) {
        if self.rows[0].len() == 1 {
            return;
        }
        for row in &mut self.rows {
            row.remove(self.column);
        }
        self.select(self.row, self.column);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: &str = "| A | B |\n| --- | --- |\n| 1 | 2 |\n";

    fn dialog(source: &str) -> TableDialog {
        let mut document = markdown::parse(Cursor::new(source)).unwrap();
        let path = TreePath::root(0);
        let rows = table_rows(&mut document, &path).unwrap().clone();
        TableDialog::edit(path, &rows)
    }

    fn texts(dialog: &TableDialog) -> Vec<Vec<String>> {
        dialog
            .sources()
            .map(|row| row.into_iter().map(str::to_string).collect())
            .collect()
    }

    #[test]
    fn cells_are_shown_as_markdown() {
        for source in ["**b** [x](y)", "`a|b`", "1 \\* 2", ""] {
            assert_eq!(cell_source(&parse_cell(source)), source);
        }
        let content = parse_cell("a|b");
        assert_eq!(content, [Span::new_text("a|b")]);
        assert_eq!(parse_cell(&cell_source(&content)), content);
    }

    #[test]
    fn unchanged_tables_stay_the_same() {
        let source = "| A | *B* |\n| --- | --- |\n| ![x](y.png) | <b>2</b> |\n";
        let mut document = markdown::parse(Cursor::new(source)).unwrap();
        let rows = table_rows(&mut document, &TreePath::root(0)).unwrap();
        assert_eq!(TableDialog::edit(TreePath::root(0), rows).rows(), *rows);
    }

    #[test]
    fn rows_and_columns_are_added_next_to_the_cell() {
        let mut dialog = dialog(TABLE);
        dialog.add_row(false);
        assert_eq!(dialog.selected(), (1, 0), "below the header");
        dialog.move_row(1);
        dialog.add_column(true);
        assert_eq!(dialog.selected(), (2, 1));
        dialog.field.insert_str("x");
        dialog.update_cell();
        assert_eq!(
            texts(&dialog),
            [["A", "", "B"], ["", "", ""], ["1", "x", "2"]]
        );
        assert!(dialog.is_header(0) && !dialog.is_header(1));
    }

    #[test]
    fn columns_keep_their_alignment() {
        let mut dialog = dialog("| A | B |\n| :-: | --: |\n| 1 | 2 |\n");
        dialog.add_column(true);
        dialog.add_row(true);
        dialog.remove_row();
        dialog.add_row(true);
        let alignments: Vec<Vec<_>> = dialog
            .rows()
            .iter()
            .map(|row| row.cells.iter().map(|cell| cell.alignment).collect())
            .collect();
        let expected = vec![Some(Alignment::Center), None, Some(Alignment::Right)];
        assert_eq!(alignments, vec![expected; 3]);
        dialog.previous_cell();
        dialog.remove_column();
        assert_eq!(dialog.rows()[0].cells[0].alignment, None);
    }

    #[test]
    fn alignments_are_switched_for_the_whole_column() {
        let mut dialog = dialog(TABLE);
        dialog.next_cell();
        for expected in [
            Some(Alignment::Left),
            Some(Alignment::Center),
            Some(Alignment::Right),
            None,
        ] {
            dialog.cycle_alignment();
            for row in dialog.rows() {
                assert_eq!(row.cells[0].alignment, None);
                assert_eq!(row.cells[1].alignment, expected);
            }
        }
    }

    #[test]
    fn something_always_remains() {
        let mut dialog = dialog(TABLE);
        dialog.remove_row();
        dialog.remove_row();
        dialog.remove_column();
        dialog.remove_column();
        assert_eq!(texts(&dialog), [["2"]]);
        assert!(dialog.is_header(0));
    }

    #[test]
    fn leaving_the_last_cell_adds_a_row() {
        let mut dialog = dialog(TABLE);
        for _ in 0..4 {
            dialog.next_cell();
        }
        assert_eq!(dialog.selected(), (2, 0));
        dialog.previous_cell();
        assert_eq!(dialog.selected(), (1, 1));
        assert_eq!(dialog.field.text(), "2");
    }

    #[test]
    fn tables_are_found_in_containers() {
        let source = "> - text\n>\n>   | A |\n>   | --- |\n";
        let mut document = markdown::parse(Cursor::new(source)).unwrap();
        let path = rutle::tree_walk::last_leaf_path(&document).unwrap();
        assert_eq!(table_rows(&mut document, &path).unwrap().len(), 1);
    }
}
