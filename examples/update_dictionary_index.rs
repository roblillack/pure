//! Makes the list of the dictionaries that can be downloaded, `dictionaries/index.tsv`.
//!
//! It takes a clone of <https://github.com/wooorm/dictionaries>, and leaves out what
//! the spell checker can't use:
//!
//! ```sh
//! git clone --depth 1 https://github.com/wooorm/dictionaries /tmp/dictionaries
//! cargo run --release --example update_dictionary_index -- /tmp/dictionaries \
//!     $(git -C /tmp/dictionaries rev-parse HEAD)
//! ```

use std::fs;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use pure_tui::downloads::{Index, RemoteDictionary, RemoteFile, extension_for, sha256};
use pure_tui::spell::SpellChecker;

/// Fewer words than this are of no use.
const MIN_WORDS: usize = 500;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let clone = args
        .next()
        .context("the directory of the clone is missing")?;
    let commit = args.next().context("the commit is missing")?;
    ensure!(
        commit.len() == 40 && commit.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "{commit} is not a complete commit hash"
    );
    let clone = Path::new(&clone);
    let readme = fs::read_to_string(clone.join("readme.md"))?;

    let mut dictionaries = Vec::new();
    // | [`dictionary-de-at`](dictionaries/de-AT) | German (Austria) | [LICENSE](…) |
    for line in readme
        .lines()
        .filter(|line| line.starts_with("| [`dictionary-"))
    {
        let columns: Vec<&str> = line.split('|').map(str::trim).collect();
        let [_, link, name, license, ..] = columns[..] else {
            continue;
        };
        let directory = link
            .split_once("](dictionaries/")
            .and_then(|(_, rest)| rest.strip_suffix(')'))
            .with_context(|| format!("no directory in {line}"))?;
        let license = license.trim_start_matches('[');
        let license = license.split(']').next().unwrap_or(license);
        let license = license.strip_prefix('(').unwrap_or(license);
        let license = license.strip_suffix(')').unwrap_or(license);
        // The first two don't say which variant they are, and the last one is too long.
        let (language, name) = match directory {
            "en" => ("en_US".to_string(), "English (United States)"),
            "pt" => ("pt_BR".to_string(), "Portuguese (Brazil)"),
            "es-US" => ("es_US".to_string(), "Spanish (United States)"),
            _ => (directory.replace('-', "_"), name),
        };

        let path = clone.join("dictionaries").join(directory);
        let words = fs::read_to_string(path.join("index.dic"))?.lines().count();
        if words < MIN_WORDS {
            println!("Skipping {name}: only {words} words");
            continue;
        }
        if let Err(err) = SpellChecker::from_dic_path(&path.join("index.dic"), &language) {
            println!("Skipping {name}: {err}");
            continue;
        }
        let mut files = Vec::new();
        for name in ["license", "index.aff", "index.dic"] {
            // Some have no text of the license.
            if name == "license" && !path.join(name).exists() {
                continue;
            }
            let content = fs::read(path.join(name))?;
            files.push(RemoteFile {
                name: name.to_string(),
                extension: extension_for(name).context("unknown file")?,
                size: content.len() as u64,
                sha256: sha256(&content),
            });
        }
        dictionaries.push(RemoteDictionary {
            language,
            name: name.to_string(),
            license: license.to_string(),
            directory: directory.to_string(),
            files,
        });
    }
    dictionaries.sort_by(|a, b| a.name.cmp(&b.name));
    println!("{} dictionaries", dictionaries.len());
    let index = Index {
        base_url: format!(
            "https://raw.githubusercontent.com/wooorm/dictionaries/{commit}/dictionaries"
        ),
        dictionaries,
    };
    let header = "# Made by examples/update_dictionary_index.rs, do not edit.\n";
    fs::write(
        "dictionaries/index.tsv",
        header.to_string() + &index.to_text(),
    )?;
    Ok(())
}
