//! The properties of a document, such as its author, and the dialog to edit them.
//!
//! While a document is open, they are in [`Document::metadata`]. In a file, they are
//! the YAML front matter (Markdown), the attributes in the header (AsciiDoc), or the
//! `<title>` and `<meta>` elements (HTML). `tdoc` takes care of AsciiDoc; this module
//! does so for the others, and leaves everything alone that wasn't edited.

use std::ops::Range;

use html_escape::{decode_html_entities, encode_double_quoted_attribute, encode_text};
use tdoc::html::{self, gockl::Token, gockl::Tokenizer};
use tdoc::metadata::{self, Metadata, Value};
use tdoc::{Document, SourceDocument, markdown};

use crate::app::DocumentFormat;
use crate::markup::separate_alert_markers;

/// Whether files of this format have a place for properties.
pub fn are_supported(format: DocumentFormat) -> bool {
    match format {
        DocumentFormat::Markdown | DocumentFormat::AsciiDoc | DocumentFormat::Html => true,
        DocumentFormat::Ftml | DocumentFormat::Gemini => false,
    }
}

// ----- values ---------------------------------------------------------------

/// What the dialog shows for a value. Lists look like they do in YAML.
fn to_text(value: &Value, format: DocumentFormat) -> String {
    match value {
        Value::Null => String::new(),
        // An attribute that is set, but has no value.
        Value::Bool(true) if format == DocumentFormat::AsciiDoc => String::new(),
        Value::String(text) => text.clone(),
        value => to_flow(value),
    }
}

/// Writes a value as YAML that fits on a line.
fn to_flow(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(value) => value.to_string(),
        Value::Integer(value) => value.to_string(),
        Value::Float(value) => format!("{value:?}"),
        Value::String(text) => {
            let is_simple = |ch: char| ch.is_alphanumeric() || " _-./+@".contains(ch);
            if text.chars().all(is_simple) && parse_scalar(text).as_ref() == Some(value) {
                return text.clone();
            }
            let text = text.replace('\\', "\\\\").replace('"', "\\\"");
            let text = text.replace('\n', "\\n").replace('\r', "\\r");
            format!("\"{}\"", text.replace('\t', "\\t"))
        }
        Value::Array(values) => {
            let values: Vec<_> = values.iter().map(to_flow).collect();
            format!("[{}]", values.join(", "))
        }
        Value::Object(entries) => {
            let entries: Vec<_> = entries
                .iter()
                .map(|(key, value)| {
                    format!("{}: {}", to_flow(&key.as_str().into()), to_flow(value))
                })
                .collect();
            format!("{{{}}}", entries.join(", "))
        }
    }
}

/// Turns what was typed into a value. Everything is a string, but in Markdown files
/// that already had another type, or that are new, it may look like something else:
/// site generators expect `draft: true`, not `draft: 'true'`.
fn to_value(text: &str, old: Option<&Value>, format: DocumentFormat) -> Value {
    if let Some(old) = old
        && to_text(old, format) == text
    {
        return old.clone();
    }
    if format != DocumentFormat::Markdown || matches!(old, Some(Value::String(_))) {
        return text.into();
    }
    if text.is_empty() {
        return Value::Null;
    }
    // Never change what was typed: 1.10 is not the number 1.1.
    let bare = |text: &str| text.replace([' ', '"', '\''], "");
    match parse_scalar(text) {
        Some(value @ (Value::Array(_) | Value::Object(_)))
            if bare(&to_flow(&value)) == bare(text) =>
        {
            value
        }
        Some(value @ (Value::Bool(_) | Value::Integer(_) | Value::Float(_)))
            if to_flow(&value) == text =>
        {
            value
        }
        _ => text.into(),
    }
}

/// Reads a YAML value that is on a single line.
fn parse_scalar(text: &str) -> Option<Value> {
    if text.contains(['\n', '\r']) {
        return None;
    }
    parse_yaml(&format!("v: {text}\n"))?.shift_remove("v")
}

// ----- Markdown -------------------------------------------------------------

fn parse_yaml(text: &str) -> Option<Metadata> {
    match metadata::extract(&format!("---\n{text}---\n")) {
        Ok((metadata, "")) => metadata,
        _ => None,
    }
}

/// The text between the delimiters of the front matter, if `source` has any.
fn front_matter(source: &str) -> Option<String> {
    let (metadata, content) = metadata::extract(source).ok()?;
    metadata?;
    let front = source[..source.len() - content.len()].trim_end();
    let (_, text) = front.split_once('\n')?;
    // The last line is the closing delimiter.
    let text = &text[..text.rfind('\n').map_or(0, |at| at + 1)];
    Some(text.replace("\r\n", "\n"))
}

/// Writes a Markdown file, copying what wasn't edited from `source`.
pub fn write_markdown(
    document: &Document,
    source: Option<&SourceDocument>,
) -> tdoc::Result<Vec<u8>> {
    let mut document = document.clone();
    separate_alert_markers(&mut document.paragraphs);
    let mut out = Vec::new();
    let Some(source) = source else {
        markdown::write(&mut out, &document)?;
        return Ok(out);
    };
    let old = &source.document().metadata;
    if document.metadata == *old {
        markdown::write_spliced(&mut out, source, &document)?;
        return Ok(out);
    }

    let content = Document::new().with_paragraphs(document.paragraphs.clone());
    markdown::write_spliced(&mut out, source, &content)?;
    let content = String::from_utf8(out)?;
    let Some(new) = &document.metadata else {
        let content = content.trim_start_matches(['\r', '\n']);
        return Ok(content.as_bytes().to_vec());
    };
    let text = front_matter(source.source()).unwrap_or_default();
    let text = edit_yaml(&text, old.as_ref().unwrap_or(&Metadata::new()), new)?;
    let blank = if old.is_none() { "\n" } else { "" };
    let mut front = format!("---\n{text}---\n{blank}");
    if source.source().contains("\r\n") {
        front = front.replace('\n', "\r\n");
    }
    Ok((front + &content).into_bytes())
}

/// An entry of the front matter.
#[derive(Default)]
struct YamlEntry {
    /// Comments and blank lines in front of it.
    leading: String,
    text: String,
}

/// Splits front matter into its entries, and whatever comes after the last one.
fn split_yaml(text: &str) -> (Vec<YamlEntry>, String) {
    let mut entries: Vec<YamlEntry> = Vec::new();
    // Lines that belong to the next entry, unless the current one goes on.
    let mut pending = String::new();
    for line in text.split_inclusive('\n') {
        if line.trim().is_empty() || line.starts_with('#') {
            pending.push_str(line);
        } else if line.starts_with([' ', '\t', '-', ']', '}'])
            && let Some(entry) = entries.last_mut()
        {
            entry.text.push_str(&std::mem::take(&mut pending));
            entry.text.push_str(line);
        } else {
            entries.push(YamlEntry {
                leading: std::mem::take(&mut pending),
                text: line.to_string(),
            });
        }
    }
    (entries, pending)
}

/// Changes front matter that contains `old` so that it contains `new`.
fn edit_yaml(text: &str, old: &Metadata, new: &Metadata) -> tdoc::Result<String> {
    const TOO_COMPLEX: &str = "This front matter is too complex to be edited";
    let (entries, tail) = split_yaml(text);
    if entries.len() != old.len() {
        return Err(TOO_COMPLEX.into());
    }

    let mut output = String::new();
    let mut entries = old.iter().zip(entries).peekable();
    for (key, value) in new {
        let mut replaced = None;
        // Entries that are gone leave the comments above them behind.
        while let Some(((old_key, old_value), entry)) =
            entries.next_if(|((old_key, _), _)| *old_key == key || !new.contains_key(*old_key))
        {
            output.push_str(&entry.leading);
            let is_same = old_key == key;
            replaced = Some((old_value, entry));
            // A new entry takes the place of the first one that is gone.
            if is_same || !old.contains_key(key) {
                break;
            }
        }
        match replaced {
            Some((old_value, entry)) if old_value == value && old.contains_key(key) => {
                output.push_str(&entry.text);
            }
            replaced => output.push_str(&yaml_entry(key, value, replaced)?),
        }
    }
    for (_, entry) in entries {
        output.push_str(&entry.leading);
    }
    output.push_str(&tail);

    // Better safe than sorry: there is more to YAML than what's handled here.
    match parse_yaml(&output) {
        Some(result) if result == *new => Ok(output),
        _ => Err(TOO_COMPLEX.into()),
    }
}

/// Writes an entry in the style of the one it replaces.
fn yaml_entry(
    key: &str,
    value: &Value,
    replaced: Option<(&Value, YamlEntry)>,
) -> tdoc::Result<String> {
    let serialize = |value: &Value| -> tdoc::Result<String> {
        let entry = Metadata::from_iter([(key.to_string(), value.clone())]);
        let text = metadata::serialize(&entry)?;
        let text = text.trim_start_matches("---\n");
        Ok(text.strip_suffix("---\n").unwrap_or(text).to_string())
    };
    let is_single_line = |text: &str| text.trim_end().lines().count() == 1;
    let on_one_line = replaced
        .as_ref()
        .is_none_or(|(_, entry)| is_single_line(&entry.text));
    let mut text = match value {
        Value::Null | Value::Array(_) | Value::Object(_) if on_one_line => {
            let empty = serialize(&Value::Null)?;
            let name = empty.trim_end().trim_end_matches("null").trim_end();
            let value = match value {
                Value::Null => String::new(),
                value => format!(" {}", to_flow(value)),
            };
            format!("{name}{value}\n")
        }
        value => serialize(value)?,
    };

    if let Some((old_value, entry)) = replaced
        && on_one_line
        && is_single_line(&text)
    {
        let old = entry.text.trim_end();
        let comment = old.match_indices(" #").find_map(|(at, _)| {
            let before = parse_yaml(&format!("{}\n", &old[..at]))?;
            let is_whole = before.values().next() == Some(old_value);
            is_whole.then(|| &old[old[..at].trim_end().len()..])
        });
        if let Some(comment) = comment {
            text = format!("{}{comment}\n", text.trim_end());
        }
    }
    Ok(text)
}

// ----- HTML -----------------------------------------------------------------

/// The `<title>`, or a `<meta>` element with a name.
struct HeadElement {
    name: String,
    value: String,
    range: Range<usize>,
    /// Where the value is, including quotes.
    value_range: Range<usize>,
}

struct Head {
    elements: Vec<HeadElement>,
    /// Where new elements go.
    end: usize,
    /// Whether there is another element to be aligned with in front of `end`.
    is_after_element: bool,
}

impl Head {
    fn parse(html: &str) -> Self {
        const BOM: char = '\u{feff}';
        let start = html.len() - html.trim_start_matches(BOM).len();
        let mut head = Head {
            elements: Vec::new(),
            end: start,
            is_after_element: false,
        };
        let mut at = start;
        loop {
            let mut tokenizer = Tokenizer::new(&html[at..]);
            let Ok(token) = tokenizer.next_token() else {
                break;
            };
            let range = at..at + tokenizer.position();
            at = range.end;
            let name = match &token {
                Token::Comment(_) => continue,
                Token::Text(text) if text.trim().is_empty() => continue,
                Token::Directive(_) | Token::ProcInst(_) => {
                    head.end = at;
                    continue;
                }
                Token::StartElement(tag) => tag.name().to_ascii_lowercase(),
                Token::EmptyElement(tag) => tag.name().to_ascii_lowercase(),
                Token::EndElement(tag) if !tag.name().eq_ignore_ascii_case("head") => continue,
                _ => break,
            };
            match name.as_str() {
                "html" | "head" => head.end = at,
                "link" | "base" => {}
                "meta" => {
                    head.end = at;
                    head.is_after_element = true;
                    head.elements.extend(HeadElement::from_meta(html, range));
                }
                "title" | "style" | "script" | "noscript" => {
                    // Their content isn't made of tags.
                    let content = range.end;
                    let rest = html[content..].to_ascii_lowercase();
                    let Some(length) = rest.find(&format!("</{name}")) else {
                        break;
                    };
                    let value_range = content..content + length;
                    at = html[value_range.end..]
                        .find('>')
                        .map_or(html.len(), |end| value_range.end + end + 1);
                    if name == "title" {
                        head.end = at;
                        head.is_after_element = true;
                        let value = decode_html_entities(&html[value_range.clone()]);
                        head.elements.push(HeadElement {
                            name,
                            value: value.split_whitespace().collect::<Vec<_>>().join(" "),
                            range: range.start..at,
                            value_range,
                        });
                    }
                }
                _ => break,
            }
        }
        head
    }
}

impl HeadElement {
    fn from_meta(html: &str, range: Range<usize>) -> Option<Self> {
        let attributes = attributes(html, range.clone());
        let find = |name: &str| {
            let mut found = attributes.iter().filter(|(other, _)| other == name);
            let (_, range) = found.next()?;
            let value = &html[range.clone()];
            let unquoted = ['"', '\''].iter().find_map(|quote| {
                let value = value.strip_prefix(*quote)?;
                Some(value.strip_suffix(*quote).unwrap_or(value))
            });
            let value = decode_html_entities(unquoted.unwrap_or(value)).into_owned();
            Some((value, range.clone()))
        };
        let (name, _) = find("name")?;
        let (value, value_range) = find("content")?;
        Some(Self {
            name: name.trim().to_string(),
            value,
            range,
            value_range,
        })
    }
}

/// The names of the attributes of a tag, and where their values are, including quotes.
fn attributes(html: &str, tag: Range<usize>) -> Vec<(String, Range<usize>)> {
    let text = html[tag.clone()].trim_end_matches('>');
    let skip = |at: usize, matches: &dyn Fn(char) -> bool| {
        let rest = &text[at..];
        at + rest.find(|ch| !matches(ch)).unwrap_or(rest.len())
    };
    let is_blank = |ch: char| ch.is_ascii_whitespace();

    let mut found = Vec::new();
    let mut at = skip(0, &|ch| !is_blank(ch));
    loop {
        at = skip(at, &|ch| is_blank(ch) || ch == '/' || ch == '=');
        let name = at..skip(at, &|ch| !is_blank(ch) && ch != '/' && ch != '=');
        if name.is_empty() {
            return found;
        }
        at = skip(name.end, &is_blank);
        if !text[at..].starts_with('=') {
            continue;
        }
        at = skip(at + 1, &is_blank);
        let end = match text[at..].chars().next() {
            Some(quote @ ('"' | '\'')) => text[at + 1..]
                .find(quote)
                .map_or(text.len(), |length| at + 1 + length + 1),
            _ => skip(at, &|ch| !is_blank(ch)),
        };
        let name = text[name].to_ascii_lowercase();
        found.push((name, tag.start + at..tag.start + end));
        at = end;
    }
}

/// The properties of an HTML file.
pub fn read_html(source: &str) -> Option<Metadata> {
    let mut metadata = Metadata::new();
    for element in Head::parse(source).elements {
        // This is about the page, not about the document.
        if !element.name.eq_ignore_ascii_case("viewport") {
            let entry = metadata.entry(element.name);
            entry.or_insert(element.value.into());
        }
    }
    (!metadata.is_empty()).then_some(metadata)
}

/// Writes an HTML file, copying what wasn't edited from `source`.
pub fn write_html(document: &Document, source: Option<&SourceDocument>) -> tdoc::Result<Vec<u8>> {
    let mut out = Vec::new();
    match source {
        Some(source) => html::write_spliced(&mut out, source, document)?,
        None => html::write_document(&mut out, document)?,
    }
    let old = source.and_then(|source| read_html(source.source()));
    let html = String::from_utf8(out)?;
    let empty = Metadata::new();
    let new = document.metadata.as_ref().unwrap_or(&empty);
    Ok(edit_head(html, &old.unwrap_or_default(), new).into_bytes())
}

/// Changes the head of a page that contains `old` so that it contains `new`.
fn edit_head(mut html: String, old: &Metadata, new: &Metadata) -> String {
    let head = Head::parse(&html);
    let line_break = if html.contains("\r\n") { "\r\n" } else { "\n" };
    let to_html = |name: &str, value: &str| match name {
        "title" => encode_text(value).into_owned(),
        _ => format!("\"{}\"", encode_double_quoted_attribute(value)),
    };

    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut added = Vec::new();
    for (name, value) in new {
        let value = match value {
            Value::Array(values) => {
                let values = values
                    .iter()
                    .map(|value| to_text(value, DocumentFormat::Html));
                values.collect::<Vec<_>>().join(", ")
            }
            value => to_text(value, DocumentFormat::Html),
        };
        match head.elements.iter().find(|element| element.name == *name) {
            Some(element) if element.value == value => {}
            Some(element) => edits.push((element.value_range.clone(), to_html(name, &value))),
            None if name == "title" => {
                added.push(format!("<title>{}</title>", to_html(name, &value)));
            }
            None => {
                let name = encode_double_quoted_attribute(name);
                let value = to_html(&name, &value);
                added.push(format!("<meta name=\"{name}\" content={value}>"));
            }
        }
    }
    for element in &head.elements {
        if old.contains_key(&element.name) && !new.contains_key(&element.name) {
            edits.push((whole_line(&html, element.range.clone()), String::new()));
        }
    }
    if !added.is_empty() {
        let before = &html[..head.end];
        let line = &before[before.rfind('\n').map_or(0, |at| at + 1)..];
        let indentation = match head.is_after_element {
            true => &line[..line.len() - line.trim_start().len()],
            false => "",
        };
        let text = if before.trim_start_matches('\u{feff}').is_empty() {
            added.join(line_break) + line_break
        } else {
            let lines = added
                .iter()
                .map(|tag| format!("{line_break}{indentation}{tag}"));
            lines.collect()
        };
        edits.push((head.end..head.end, text));
    }

    // From back to front, so that the ranges stay valid. A line that is removed may
    // reach past the point where something is added.
    edits.sort_by_key(|(range, _)| std::cmp::Reverse((range.start, range.end)));
    let mut limit = html.len();
    for (range, text) in edits {
        let end = range.end.min(limit);
        limit = range.start;
        html.replace_range(range.start..end, &text);
    }
    html
}

/// Extends `range` to the whole line, including the line break in front of it, if there
/// is nothing else in it.
fn whole_line(text: &str, range: Range<usize>) -> Range<usize> {
    let before = text[..range.start].trim_end_matches([' ', '\t']);
    let after = text[range.end..].trim_start_matches([' ', '\t']);
    if !(after.is_empty() || after.starts_with(['\r', '\n'])) {
        return range;
    }
    match before.strip_suffix('\n') {
        Some(before) => before.trim_end_matches('\r').len()..range.end,
        None => range,
    }
}

// ----- the dialog -----------------------------------------------------------

/// A line of text with a cursor.
#[derive(Clone, Default)]
pub struct Field {
    text: String,
    /// As a char index.
    cursor: usize,
}

impl Field {
    fn new(text: String) -> Self {
        let cursor = text.chars().count();
        Self { text, cursor }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The text in front of the cursor.
    pub fn before_cursor(&self) -> &str {
        &self.text[..self.byte_index()]
    }

    fn byte_index(&self) -> usize {
        let mut indices = self.text.char_indices();
        indices
            .nth(self.cursor)
            .map_or(self.text.len(), |(at, _)| at)
    }
}

struct Row {
    name: Field,
    value: Field,
    /// What the row was made from, unless it is new.
    original: Option<(String, Value)>,
}

impl Row {
    fn is_empty(&self) -> bool {
        self.name.text.trim().is_empty() && self.value.text.is_empty()
    }
}

/// Edits names and values. There is always an empty row at the end for another one.
pub struct PropertiesDialog {
    format: DocumentFormat,
    rows: Vec<Row>,
    row: usize,
    /// Whether the cursor is in the value rather than in the name.
    in_value: bool,
    /// Why the properties could not be applied.
    pub error: Option<String>,
}

impl PropertiesDialog {
    pub fn new(metadata: Option<&Metadata>, format: DocumentFormat) -> Self {
        let rows = metadata.into_iter().flatten().map(|(name, value)| Row {
            name: Field::new(name.clone()),
            value: Field::new(to_text(value, format)),
            original: Some((name.clone(), value.clone())),
        });
        let mut dialog = Self {
            format,
            rows: rows.collect(),
            row: 0,
            in_value: metadata.is_some_and(|metadata| !metadata.is_empty()),
            error: None,
        };
        dialog.add_empty_row();
        dialog
    }

    fn add_empty_row(&mut self) {
        if self.rows.last().is_none_or(|row| !row.is_empty()) {
            self.rows.push(Row {
                name: Field::default(),
                value: Field::default(),
                original: None,
            });
        }
    }

    /// The properties as they were entered, `None` if there aren't any.
    pub fn metadata(&self) -> Result<Option<Metadata>, String> {
        let mut metadata = Metadata::new();
        for row in self.rows.iter().filter(|row| !row.is_empty()) {
            let name = row.name.text.trim();
            let original = row.original.as_ref();
            if name.is_empty() {
                return Err(format!("\"{}\" needs a name", row.value.text));
            }
            let is_word = |ch: char| ch.is_alphanumeric() || ch == '_' || ch == '-';
            if self.format == DocumentFormat::AsciiDoc
                && original.is_none_or(|(old, _)| old != name)
                && (name.starts_with('-') || !name.chars().all(is_word))
            {
                return Err("Names can only have letters, digits, - and _".to_string());
            }
            let old = original.map(|(_, value)| value);
            let value = to_value(&row.value.text, old, self.format);
            if metadata.insert(name.to_string(), value).is_some() {
                return Err(format!("There is more than one \"{name}\""));
            }
        }
        Ok((!metadata.is_empty()).then_some(metadata))
    }

    /// The names and values.
    pub fn rows(&self) -> impl Iterator<Item = (&Field, &Field)> {
        self.rows.iter().map(|row| (&row.name, &row.value))
    }

    /// The row the cursor is in, and whether it is in the value.
    pub fn focus(&self) -> (usize, bool) {
        (self.row, self.in_value)
    }

    fn field(&mut self) -> &mut Field {
        let row = &mut self.rows[self.row];
        match self.in_value {
            true => &mut row.value,
            false => &mut row.name,
        }
    }

    pub fn insert_str(&mut self, text: &str) {
        self.error = None;
        let field = self.field();
        let at = field.byte_index();
        field.text.insert_str(at, text);
        field.cursor += text.chars().count();
        self.add_empty_row();
    }

    pub fn backspace(&mut self) {
        if self.field().cursor > 0 {
            self.move_cursor(-1);
            self.delete();
        }
    }

    pub fn delete(&mut self) {
        self.error = None;
        let field = self.field();
        let at = field.byte_index();
        if at < field.text.len() {
            field.text.remove(at);
        }
    }

    pub fn remove_row(&mut self) {
        self.error = None;
        self.rows.remove(self.row);
        self.add_empty_row();
        self.move_row(0);
    }

    pub fn move_cursor(&mut self, delta: isize) {
        let field = self.field();
        let end = field.text.chars().count();
        field.cursor = field.cursor.saturating_add_signed(delta).min(end);
    }

    pub fn move_row(&mut self, delta: isize) {
        let last = self.rows.len() - 1;
        self.row = self.row.saturating_add_signed(delta).min(last);
    }

    pub fn focus_next(&mut self) {
        if self.in_value {
            self.row = (self.row + 1) % self.rows.len();
        }
        self.in_value = !self.in_value;
    }

    pub fn focus_previous(&mut self) {
        if !self.in_value {
            self.row = self.row.checked_sub(1).unwrap_or(self.rows.len() - 1);
        }
        self.in_value = !self.in_value;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// Enters `value` for `name` in the dialog, or removes it.
    fn enter(dialog: &mut PropertiesDialog, name: &str, value: Option<&str>) {
        let found = dialog.rows.iter().position(|row| row.name.text == name);
        dialog.row = found.unwrap_or(dialog.rows.len() - 1);
        let Some(value) = value else {
            return dialog.remove_row();
        };
        dialog.rows[dialog.row].name = Field::new(name.to_string());
        dialog.rows[dialog.row].value = Field::default();
        dialog.in_value = true;
        dialog.insert_str(value);
    }

    fn edited(
        format: DocumentFormat,
        original: SourceDocument,
        edits: &[(&str, Option<&str>)],
    ) -> tdoc::Result<String> {
        let mut document = original.document().clone();
        if format == DocumentFormat::Html {
            document.metadata = read_html(original.source());
        }
        let mut dialog = PropertiesDialog::new(document.metadata.as_ref(), format);
        for (name, value) in edits {
            enter(&mut dialog, name, *value);
        }
        document.metadata = dialog.metadata()?;
        let mut out = Vec::new();
        match format {
            DocumentFormat::Markdown => out = write_markdown(&document, Some(&original))?,
            DocumentFormat::Html => out = write_html(&document, Some(&original))?,
            _ => tdoc::asciidoc::write_spliced(&mut out, &original, &document)?,
        }
        Ok(String::from_utf8(out)?)
    }

    fn markdown(source: &str, edits: &[(&str, Option<&str>)]) -> tdoc::Result<String> {
        let original = markdown::parse_with_source(Cursor::new(source))?;
        edited(DocumentFormat::Markdown, original, edits)
    }

    fn html(source: &str, edits: &[(&str, Option<&str>)]) -> String {
        let original = html::parse_with_source(Cursor::new(source)).unwrap();
        edited(DocumentFormat::Html, original, edits).unwrap()
    }

    fn asciidoc(source: &str, edits: &[(&str, Option<&str>)]) -> tdoc::Result<String> {
        let original = tdoc::asciidoc::parse_with_source(Cursor::new(source))?;
        edited(DocumentFormat::AsciiDoc, original, edits)
    }

    #[test]
    fn front_matter_keeps_what_was_not_edited() {
        let source = "---\n# note\ntitle:  \"A\" # inline\n\n# list\ntags:\n  - x # why\n  - y\n\
                      nested: {a: 1}\ntext: |\n  one\n\n  two\n# end\n---\n\nText\n====\n";
        assert_eq!(markdown(source, &[]).unwrap(), source);
        assert_eq!(
            markdown(source, &[("title", Some("B"))]).unwrap(),
            source.replace("title:  \"A\"", "title: B")
        );
        assert_eq!(
            markdown(source, &[("tags", None), ("new", Some("a: b"))]).unwrap(),
            source
                .replace("tags:\n  - x # why\n  - y\n", "")
                .replace("# end\n", "new: 'a: b'\n# end\n")
        );
        assert_eq!(
            markdown(source, &[("tags", Some("[x, z]"))]).unwrap(),
            source.replace("tags:\n  - x # why\n  - y\n", "tags:\n- x\n- z\n")
        );
    }

    #[test]
    fn front_matter_can_be_added_and_removed() {
        assert_eq!(
            markdown("Text\n", &[("a", Some("1"))]).unwrap(),
            "---\na: 1\n---\n\nText\n"
        );
        assert_eq!(
            markdown("", &[("a", Some("1"))]).unwrap(),
            "---\na: 1\n---\n\n"
        );
        assert_eq!(
            markdown("---\na: 1\n---\n\nText\n", &[("a", None)]).unwrap(),
            "Text\n"
        );
        assert_eq!(
            markdown("---\r\na: 1\r\n---\r\nText\r\n", &[("a", Some("2"))]).unwrap(),
            "---\r\na: 2\r\n---\r\nText\r\n"
        );
    }

    #[test]
    fn front_matter_has_the_types_one_would_expect() {
        for (value, yaml) in [
            ("true", "true"),
            ("3", "3"),
            ("2026-12-22", "2026-12-22"),
            ("[a, b c]", "[a, b c]"),
            ("[a]: b", "'[a]: b'"),
            ("1.10", "'1.10'"),
            ("null", "'null'"),
            ("a #b", "'a #b'"),
            ("\"a\"", "'\"a\"'"),
        ] {
            assert_eq!(
                markdown("---\nx: y\n---\n", &[("a", Some(value))]).unwrap(),
                format!("---\nx: y\na: {yaml}\n---\n")
            );
        }
        // What is a string stays one.
        assert_eq!(
            markdown("---\nv: '1'\n---\n", &[("v", Some("2"))]).unwrap(),
            "---\nv: '2'\n---\n"
        );
    }

    #[test]
    fn front_matter_is_never_damaged() {
        for source in [
            "---\n{a: 1, b: 2}\n---\n",
            "---\na: 1\n2: x\n---\n",
            "---\na: &x 1\nb: *x\n---\n",
        ] {
            assert_eq!(markdown(source, &[]).unwrap(), source);
            assert!(markdown(source, &[("a", Some("3"))]).is_err(), "{source}");
        }
    }

    #[test]
    fn a_renamed_property_stays_where_it_is() {
        let original =
            markdown::parse_with_source(Cursor::new("---\na: 1\nb: 2\nc: 3\n---\n")).unwrap();
        let mut document = original.document().clone();
        let mut dialog =
            PropertiesDialog::new(document.metadata.as_ref(), DocumentFormat::Markdown);
        dialog.move_row(1);
        dialog.focus_previous();
        dialog.insert_str("x");
        document.metadata = dialog.metadata().unwrap();
        let out = write_markdown(&document, Some(&original)).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "---\na: 1\nbx: 2\nc: 3\n---\n"
        );
    }

    #[test]
    fn html_properties_are_in_the_head() {
        let source = "<!DOCTYPE html>\n<html>\n<head>\n  <meta charset=\"utf-8\">\n  \
                      <META content='A &amp; B' Name=author />\n  <meta name=\"viewport\" content=\"w\">\n  \
                      <title>\n    Old\n  </title>\n  <script>\"<title>no</title>\"</script>\n</head>\n\
                      <body><p>Text</p><svg><title>Icon</title></svg></body>\n</html>\n";
        let metadata = read_html(source).unwrap();
        assert_eq!(metadata.len(), 2);
        assert_eq!(metadata["title"].as_str(), Some("Old"));
        assert_eq!(metadata["author"].as_str(), Some("A & B"));

        assert_eq!(html(source, &[]), source);
        assert_eq!(
            html(
                source,
                &[
                    ("title", Some("<New>")),
                    ("author", Some("\"C\"")),
                    ("x", Some("y"))
                ]
            ),
            source.replace("'A &amp; B'", "\"&quot;C&quot;\"").replace(
                "\n    Old\n  </title>",
                "&lt;New&gt;</title>\n  <meta name=\"x\" content=\"y\">"
            )
        );
        assert_eq!(
            html(source, &[("author", None)]),
            source.replace("  <META content='A &amp; B' Name=author />\n", "")
        );
        assert_eq!(
            html(source, &[("title", None), ("x", Some("y"))]),
            source.replace(
                "  <title>\n    Old\n  </title>",
                "  <meta name=\"x\" content=\"y\">"
            )
        );
    }

    #[test]
    fn html_without_a_head_can_have_properties() {
        let source = "<p>Text</p>\n";
        let result = html(source, &[("title", Some("T")), ("a", Some("b"))]);
        assert_eq!(
            result,
            "<title>T</title>\n<meta name=\"a\" content=\"b\">\n<p>Text</p>\n"
        );
        assert_eq!(html(&result, &[]), result);
        assert_eq!(read_html(&result).unwrap().len(), 2);
        assert_eq!(
            html("<html><body>Text</body></html>", &[("title", Some("T"))]),
            "<html>\n<title>T</title><body>Text</body></html>"
        );
    }

    #[test]
    fn asciidoc_properties_are_attributes() {
        let source = "= Title\nJane Doe <jane@example.com>\n:toc:\n// note\n:lang: en\n\nText\n";
        assert_eq!(asciidoc(source, &[]).unwrap(), source);
        assert_eq!(
            asciidoc(source, &[("lang", Some("de")), ("icons", Some("font"))]).unwrap(),
            source.replace(":lang: en\n", ":lang: de\n:icons: font\n")
        );
        assert_eq!(
            asciidoc(source, &[("toc", None), ("sectnums", Some(""))]).unwrap(),
            source
                .replace(":toc:\n", "")
                .replace("en\n", "en\n:sectnums:\n")
        );
        assert!(asciidoc(source, &[("not: valid", Some("x"))]).is_err());
    }

    #[test]
    fn properties_survive_a_change_of_format() {
        let source = "---\ntitle: A\ntags: [x, y]\ndraft: true\n---\n\nText\n";
        let document = markdown::parse(Cursor::new(source)).unwrap();
        let out = String::from_utf8(write_html(&document, None).unwrap()).unwrap();
        let metadata = read_html(&out).unwrap();
        assert_eq!(metadata["title"].as_str(), Some("A"));
        assert_eq!(metadata["tags"].as_str(), Some("x, y"));
        assert_eq!(metadata["draft"].as_str(), Some("true"));
    }

    #[test]
    fn the_dialog_checks_names() {
        let mut dialog = PropertiesDialog::new(None, DocumentFormat::Markdown);
        assert_eq!(dialog.metadata(), Ok(None));
        dialog.focus_next();
        dialog.insert_str("value");
        assert!(dialog.metadata().is_err(), "no name");
        dialog.focus_previous();
        dialog.insert_str("name");
        assert_eq!(dialog.metadata().unwrap().unwrap().len(), 1);
        dialog.move_row(1);
        dialog.insert_str(" name ");
        assert!(dialog.metadata().is_err(), "the same name twice");
        dialog.remove_row();
        assert_eq!(dialog.metadata().unwrap().unwrap().len(), 1);
    }
}
