//! Links to local files and headings: finding the broken ones, and completing
//! the target of a link while it is typed.

use std::fs;
use std::path::{Path, PathBuf};

use rutle::{BlockType, DocumentPosition, InlineContent, tree_walk};
use tdoc::{Document, InlineStyle};

use crate::app::{DocumentFormat, load_document};

/// The names a link can use to point into a document.
#[derive(Default)]
pub struct Anchors(Vec<String>);

impl Anchors {
    /// Collects the anchors of a document. `text` is what its file looks like,
    /// which may contain more anchors than the document model knows about.
    pub fn new(format: DocumentFormat, document: &Document, text: &str) -> Self {
        let mut anchors = Self::default();
        // Headings of HTML files can only be linked to if they have an ID.
        if format != DocumentFormat::Html {
            for info in tree_walk::enumerate_leaves(document) {
                let block = tree_walk::leaf_block_type(document, &info);
                if matches!(block, BlockType::Heading { .. }) {
                    let heading = tree_walk::leaf_plain_text(document, &info.path);
                    match format {
                        DocumentFormat::AsciiDoc => anchors.add_section(&heading),
                        _ => anchors.add_heading(&heading),
                    }
                }
            }
        }
        if format == DocumentFormat::AsciiDoc {
            for (start, end) in [("[[", ']'), ("[#", ']'), ("anchor:", '[')] {
                for (at, _) in text.match_indices(start) {
                    let id = text[at + start.len()..]
                        .split([end, ',', '.', '%', '\n'])
                        .next();
                    anchors.0.extend(id.map(str::to_string));
                }
            }
        }
        for attribute in [" id=", " name="] {
            for (at, _) in text.match_indices(attribute) {
                let value = &text[at + attribute.len()..];
                let id = match value.chars().next() {
                    Some(quote @ ('"' | '\'')) => value[1..].split(quote).next(),
                    _ => value.split([' ', '>', '\n']).next(),
                };
                anchors.0.extend(id.map(str::to_string));
            }
        }
        anchors
    }

    fn of_file(path: &Path) -> Option<Self> {
        let loaded = load_document(&path.to_path_buf()).ok()?;
        let text = loaded.content.unwrap_or_default();
        Some(Self::new(loaded.format, &loaded.document, &text))
    }

    /// Adds the anchor of a heading, the way GitHub and others derive it.
    fn add_heading(&mut self, heading: &str) {
        let slug: String = heading
            .trim()
            .chars()
            .filter(|ch| ch.is_alphanumeric() || matches!(ch, ' ' | '-' | '_'))
            .flat_map(char::to_lowercase)
            .map(|ch| if ch == ' ' { '-' } else { ch })
            .collect();
        let unique = (1..)
            .map(|count| format!("{slug}-{count}"))
            .find(|name| !self.0.contains(name));
        match unique {
            Some(unique) if self.0.contains(&slug) => self.0.push(unique),
            _ => self.0.push(slug),
        }
    }

    /// Adds the anchor of a heading, the way Asciidoctor derives it.
    fn add_section(&mut self, heading: &str) {
        let words: String = heading
            .to_lowercase()
            .chars()
            .filter(|ch| ch.is_alphanumeric() || " _-.".contains(*ch))
            .map(|ch| if " -.".contains(ch) { '_' } else { ch })
            .collect();
        let words: Vec<_> = words.split('_').filter(|word| !word.is_empty()).collect();
        let id = format!("_{}", words.join("_"));
        let repeated = (2..).map(|count| format!("{id}_{count}"));
        let unique = std::iter::once(id.clone())
            .chain(repeated)
            .find(|id| !self.0.contains(id));
        self.0.extend(unique);
    }

    fn contains(&self, name: &str) -> bool {
        name.is_empty() || name == "top" || self.0.iter().any(|anchor| anchor == name)
    }
}

/// Something in a document that points to somewhere else.
pub struct LinkTarget {
    /// A position inside of the link, or the table it is in.
    pub position: DocumentPosition,
    pub target: String,
}

/// All the links and images of a document.
pub fn find_links(document: &Document) -> Vec<LinkTarget> {
    fn collect(
        content: &[InlineContent],
        mut offset: usize,
        found: &mut impl FnMut(usize, String),
    ) {
        for item in content {
            let text = item.to_plain_text();
            // Two links can touch, so point to the inside.
            let inside = offset + text.chars().next().map_or(0, char::len_utf8);
            match item {
                InlineContent::Link { link, content } => {
                    found(inside, link.destination.clone());
                    collect(content, offset, found);
                }
                InlineContent::Text(run) => {
                    if let Some(span) = &run.raw
                        && span.style == InlineStyle::Link
                        && let Some(target) = &span.link_target
                    {
                        // The text of an image starts behind the icon.
                        found(offset + run.len(), target.clone());
                    }
                }
                InlineContent::HardBreak => {}
            }
            offset += item.text_len();
        }
    }

    let mut links = Vec::new();
    for info in tree_walk::enumerate_leaves(document) {
        let path = &info.path;
        if let BlockType::Table { rows } = tree_walk::leaf_block_type(document, &info) {
            for cell in rows.iter().flat_map(|row| &row.cells) {
                collect(&cell.content, 0, &mut |_, target| {
                    let position = DocumentPosition::at(path.clone(), 0);
                    links.push(LinkTarget { position, target });
                });
            }
        } else {
            collect(
                &tree_walk::leaf_inline(document, path),
                0,
                &mut |at, target| {
                    let position = DocumentPosition::at(path.clone(), at);
                    links.push(LinkTarget { position, target });
                },
            );
        }
    }
    links
}

/// Whether the target is on another server, or at a place that only the server
/// knows, rather than in a file next to the document.
fn is_remote(target: &str) -> bool {
    let has_scheme = target.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|ch: char| ch.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.'))
    });
    has_scheme || target.starts_with('/')
}

/// Splits a target into the path of the file and the anchor.
fn split_target(target: &str) -> (&str, Option<&str>) {
    match target.split_once('#') {
        Some((path, anchor)) => (path, Some(anchor)),
        None => (target, None),
    }
}

pub(crate) fn percent_decode(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&byte, tail)) = rest.split_first() {
        let code = (byte == b'%')
            .then(|| tail.get(..2))
            .flatten()
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        bytes.push(code.unwrap_or(byte));
        rest = if code.is_some() { &tail[2..] } else { tail };
    }
    String::from_utf8(bytes).unwrap_or_else(|_| text.to_string())
}

/// Resolves link targets relative to a document.
pub struct LinkResolver {
    /// The directory the document is in, if it has a file.
    directory: Option<PathBuf>,
    /// The anchors in the document itself.
    anchors: Anchors,
}

impl LinkResolver {
    pub fn new(document_path: Option<&Path>, anchors: Anchors) -> Self {
        let directory = document_path.map(|path| match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
            _ => PathBuf::from("."),
        });
        Self { directory, anchors }
    }

    /// What is wrong with a link, or `None` if it is fine or can't be checked.
    pub fn problem(&self, target: &str) -> Option<String> {
        if is_remote(target) {
            return None;
        }
        let (path, anchor) = split_target(target);
        let anchor = anchor.map(percent_decode);
        let path = percent_decode(path.split('?').next().unwrap_or_default());
        if path.is_empty() {
            let anchor = anchor.filter(|anchor| !self.anchors.contains(anchor))?;
            return Some(format!("no heading #{anchor}"));
        }
        let file = self.directory.as_ref()?.join(&path);
        if !file.exists() {
            return Some(format!("no file {path}"));
        }
        let anchor = anchor.filter(|anchor| !anchor.is_empty())?;
        let missing = !Anchors::of_file(&file)?.contains(&anchor);
        missing.then(|| format!("no heading #{anchor} in {path}"))
    }

    /// The targets that start with `input`.
    pub fn complete(&self, input: &str) -> Vec<String> {
        if input.is_empty() || is_remote(input) {
            return Vec::new();
        }
        let mut targets = match split_target(input) {
            (path, Some(anchor)) => self.complete_anchor(path, anchor),
            (path, None) => self.complete_path(path),
        };
        targets.retain(|target| target != input);
        targets
    }

    fn complete_anchor(&self, path: &str, prefix: &str) -> Vec<String> {
        let of_file;
        let anchors = if path.is_empty() {
            &self.anchors
        } else {
            let file = self
                .directory
                .as_ref()
                .map(|d| d.join(percent_decode(path)));
            of_file = file.and_then(|file| Anchors::of_file(&file));
            match &of_file {
                Some(anchors) => anchors,
                None => return Vec::new(),
            }
        };
        let prefix = prefix.to_lowercase();
        let matching = anchors.0.iter().filter(|name| {
            // Anchors that aren't derived from headings may be in any case.
            name.to_lowercase().starts_with(&prefix)
        });
        matching.map(|name| format!("{path}#{name}")).collect()
    }

    fn complete_path(&self, input: &str) -> Vec<String> {
        let (directory, prefix) = input.split_at(input.rfind('/').map_or(0, |at| at + 1));
        let prefix = percent_decode(prefix);
        let Some(base) = &self.directory else {
            return Vec::new();
        };
        let Ok(entries) = fs::read_dir(base.join(percent_decode(directory))) else {
            return Vec::new();
        };
        let mut names: Vec<(bool, String)> = entries
            .flatten()
            .map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                (!entry.path().is_dir(), name)
            })
            .filter(|(_, name)| name.starts_with(&prefix))
            .filter(|(_, name)| prefix.starts_with('.') || !name.starts_with('.'))
            .collect();
        names.sort();
        names
            .into_iter()
            .map(|(is_file, name)| {
                let name = name
                    .replace('%', "%25")
                    .replace(' ', "%20")
                    .replace('#', "%23");
                format!("{directory}{name}{}", if is_file { "" } else { "/" })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anchors(source: &str) -> Anchors {
        let document = tdoc::markdown::parse(std::io::Cursor::new(source)).unwrap();
        Anchors::new(DocumentFormat::Markdown, &document, source)
    }

    #[test]
    fn headings_become_anchors() {
        let source = "# What's *new* in C++?\n\n## Übersicht\n\n## Setup\n\n## Setup\n\n\
                      #### Deep one\n\n<a id=\"custom\"></a>text\n";
        assert_eq!(
            anchors(source).0,
            [
                "whats-new-in-c",
                "übersicht",
                "setup",
                "setup-1",
                "deep-one",
                "custom"
            ]
        );
    }

    #[test]
    fn asciidoc_sections_have_the_ids_asciidoctor_gives_them() {
        let source =
            "= Title\n\n== What's new in v1.2?\n\n[#own,x]\n== Setup\n\n[[id]]\n== Setup\n";
        let document = tdoc::asciidoc::parse(std::io::Cursor::new(source)).unwrap();
        let anchors = Anchors::new(DocumentFormat::AsciiDoc, &document, source);
        for id in ["_whats_new_in_v1_2", "_setup", "_setup_2", "own", "id"] {
            assert!(anchors.contains(id), "{id} is not in {:?}", anchors.0);
        }
    }

    #[test]
    fn missing_headings_are_reported() {
        let resolver = LinkResolver::new(None, anchors("# Über uns\n"));
        assert_eq!(resolver.problem("#über-uns"), None);
        assert_eq!(resolver.problem("#%C3%BCber-uns"), None);
        assert_eq!(resolver.problem("#"), None);
        assert_eq!(
            resolver.problem("#nope").as_deref(),
            Some("no heading #nope")
        );
        // Without a file, there is no place to look for others.
        assert_eq!(resolver.problem("other.md"), None);
    }

    #[test]
    fn remote_targets_are_not_checked() {
        let resolver = LinkResolver::new(Some(Path::new("a.md")), Anchors::default());
        for target in ["https://example.test/x", "mailto:a@b.c", "//host/x", "/abs"] {
            assert_eq!(resolver.problem(target), None, "{target}");
            assert!(resolver.complete(target).is_empty(), "{target}");
        }
    }

    #[test]
    fn links_in_tables_and_images_are_found() {
        let source = "[a](1)[b](2) ![c](3)\n\n| h |\n| --- |\n| [d](4) |\n";
        let document = tdoc::markdown::parse(std::io::Cursor::new(source)).unwrap();
        let links = find_links(&document);
        let targets: Vec<_> = links.iter().map(|link| link.target.as_str()).collect();
        assert_eq!(targets, ["1", "2", "3", "4"]);
        let offsets: Vec<_> = links.iter().map(|link| link.position.offset).collect();
        assert_eq!(offsets, [1, 2, 4, 0]);
    }
}
