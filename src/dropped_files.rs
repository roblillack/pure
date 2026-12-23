//! Tells dropped files from pasted text.
//!
//! Terminals have no event for dropping a file onto the window. They paste its path
//! instead: always an absolute one, escaped or quoted, or a `file://` URI. Pasted text
//! only counts as a drop if it consists of nothing but paths of existing files, so prose,
//! relative names, and snippets are left alone.

use std::path::PathBuf;

use crate::links::percent_decode;

/// The dropped files, or nothing if this is ordinary text.
pub fn parse(text: &str) -> Vec<PathBuf> {
    split(text)
        .iter()
        .map(|token| to_path(token))
        .collect::<Option<_>>()
        .unwrap_or_default()
}

/// Splits at whitespace that is neither escaped nor quoted.
fn split(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current: Option<String> = None;
    let mut quote = None;
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        match ch {
            // Separates directories on Windows, and means itself in single quotes.
            '\\' if !cfg!(windows) && quote != Some('\'') => {
                current.get_or_insert_default().extend(chars.next());
            }
            '\'' | '"' if quote.is_none() => {
                quote = Some(ch);
                current.get_or_insert_default();
            }
            _ if quote == Some(ch) => quote = None,
            _ if ch.is_whitespace() && quote.is_none() => tokens.extend(current.take()),
            _ => current.get_or_insert_default().push(ch),
        }
    }
    tokens.extend(current);
    tokens
}

fn to_path(token: &str) -> Option<PathBuf> {
    let path = match token.strip_prefix("file://") {
        Some(rest) => {
            // The name of the host goes up to the first slash.
            let path = percent_decode(&rest[rest.find('/')?..]);
            // `file:///C:/...`
            let path = if cfg!(windows) { &path[1..] } else { &path };
            PathBuf::from(path)
        }
        None => PathBuf::from(token),
    };
    (path.is_absolute() && path.is_file()).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::{parse, split};
    use std::path::PathBuf;
    use std::slice::from_ref;

    /// Absolute path to an existing repository fixture.
    fn fixture(rel: &str) -> PathBuf {
        std::fs::canonicalize(rel).expect("fixture exists")
    }

    /// A temp file called `name`, returned as its absolute path.
    fn temp_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pure-drop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let path = dir.join(name);
        std::fs::write(&path, "x").expect("write temp file");
        path
    }

    #[test]
    fn absolute_path_to_existing_file_is_a_drop() {
        let abs = fixture("tests/fixtures/beta.md");
        assert_eq!(parse(&abs.to_string_lossy()), [abs]);
    }

    #[test]
    fn surrounding_whitespace_is_ignored() {
        let abs = fixture("tests/fixtures/beta.md");
        assert_eq!(parse(&format!("  {}\r\n", abs.display())), [abs]);
    }

    #[test]
    fn file_uri_is_decoded() {
        let target = temp_file("a file.md");
        let path = target.to_string_lossy().replace(' ', "%20");
        assert_eq!(parse(&format!("file://{path}")), from_ref(&target));
        assert_eq!(parse(&format!("file://localhost{path}")), from_ref(&target));
        let _ = std::fs::remove_file(&target);
    }

    #[test]
    fn escaped_and_quoted_spaces_belong_to_the_path() {
        let target = temp_file("my other file.md");
        let path = target.to_string_lossy();
        assert_eq!(parse(&path.replace(' ', "\\ ")), from_ref(&target));
        assert_eq!(parse(&format!("'{path}'")), from_ref(&target));
        let _ = std::fs::remove_file(&target);
    }

    #[test]
    fn several_files_keep_their_order() {
        let a = fixture("tests/fixtures/beta.md");
        let b = fixture("tests/fixtures/alpha.ftml");
        let payload = format!("file://{}\nfile://{}", a.display(), b.display());
        assert_eq!(parse(&payload), [a, b]);
    }

    #[test]
    fn everything_else_is_not_a_drop() {
        let file = fixture("tests/fixtures/beta.md");
        let directory = fixture("tests/fixtures");
        for text in [
            "",
            "Just some prose with /slashes/ in it.",
            "tests/fixtures/beta.md",
            "/nonexistent/pure/missing.md",
            &directory.to_string_lossy(),
            // A real file plus a word is a sentence.
            &format!("{} notafile", file.display()),
        ] {
            assert!(parse(text).is_empty(), "{text}");
        }
    }

    #[test]
    fn splitting_respects_quotes_and_escapes() {
        assert_eq!(split("/a/b /c/d"), ["/a/b", "/c/d"]);
        assert_eq!(split(r"/a/b\ c"), ["/a/b c"]);
        assert_eq!(split("\"/a/b c\" /d"), ["/a/b c", "/d"]);
        assert_eq!(split(r"'/a\b'"), [r"/a\b"]);
        assert_eq!(split(r"'/it'\''s'"), ["/it's"]);
    }
}
