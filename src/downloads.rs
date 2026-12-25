//! Dictionaries that can be downloaded.
//!
//! Pure comes with a list of them, `dictionaries/index.tsv`, so it only goes online to get
//! one that was asked for. The list has the checksums of the files at a certain commit, so
//! nothing else than what was there when the list was made is ever used. To make a new list,
//! run `examples/update_dictionary_index.rs`.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;

/// One file of a dictionary.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteFile {
    /// Its name in the directory of the dictionary.
    pub name: String,
    /// What to call it here, after the language and a dot.
    pub extension: &'static str,
    pub size: u64,
    pub sha256: String,
}

/// A dictionary that can be downloaded.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteDictionary {
    /// The language tag, such as `de_AT`.
    pub language: String,
    pub name: String,
    pub license: String,
    /// Below [`Index::base_url`].
    pub directory: String,
    /// The `.dic` file is last: there is no dictionary without it.
    pub files: Vec<RemoteFile>,
}

impl RemoteDictionary {
    pub fn size(&self) -> u64 {
        self.files.iter().map(|file| file.size).sum()
    }

    /// `German (de), download 1.1 MB`
    pub fn label(&self) -> String {
        let size = display_size(self.size());
        format!("{} ({}), download {size}", self.name, self.language)
    }
}

pub fn display_size(bytes: u64) -> String {
    let tenths = bytes.div_ceil(100_000);
    format!("{}.{} MB", tenths / 10, tenths % 10)
}

/// The dictionaries that can be downloaded.
#[derive(Clone, Debug, Default)]
pub struct Index {
    pub base_url: String,
    pub dictionaries: Vec<RemoteDictionary>,
}

impl Index {
    /// The list Pure comes with. Empty if it was built without downloads.
    pub fn shipped() -> Self {
        #[cfg(feature = "dictionary-downloads")]
        return Self::parse(include_str!("../dictionaries/index.tsv")).unwrap_or_default();
        #[cfg(not(feature = "dictionary-downloads"))]
        Self::default()
    }

    /// Lines starting with `#` are comments. The first other one is the URL, and each of the
    /// rest is a dictionary, see [`Index::to_text`].
    pub fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines().filter(|line| !line.starts_with('#'));
        let base_url = lines.next()?.to_string();
        let dictionaries = lines.map(parse_dictionary).collect::<Option<_>>()?;
        Some(Self {
            base_url,
            dictionaries,
        })
    }

    pub fn to_text(&self) -> String {
        let mut text = format!("{}\n", self.base_url);
        for dictionary in &self.dictionaries {
            let mut columns = vec![
                dictionary.language.clone(),
                dictionary.name.clone(),
                dictionary.license.clone(),
                dictionary.directory.clone(),
            ];
            for file in &dictionary.files {
                columns.extend([
                    file.name.clone(),
                    file.size.to_string(),
                    file.sha256.clone(),
                ]);
            }
            text += &columns.join("\t");
            text.push('\n');
        }
        text
    }
}

fn parse_dictionary(line: &str) -> Option<RemoteDictionary> {
    let mut columns = line.split('\t').map(str::to_string);
    let mut dictionary = RemoteDictionary {
        language: columns.next()?,
        name: columns.next()?,
        license: columns.next()?,
        directory: columns.next()?,
        files: Vec::new(),
    };
    while let Some(name) = columns.next() {
        dictionary.files.push(RemoteFile {
            extension: extension_for(&name)?,
            name,
            size: columns.next()?.parse().ok()?,
            sha256: columns.next()?,
        });
    }
    Some(dictionary)
}

/// What a file is called here, `None` if it isn't needed.
pub fn extension_for(name: &str) -> Option<&'static str> {
    match name {
        "index.aff" => Some("aff"),
        "index.dic" => Some("dic"),
        "license" => Some("license"),
        _ => None,
    }
}

/// A download that goes on in the background.
pub struct Download {
    pub dictionary: RemoteDictionary,
    /// Whether the document that it was started for is still open.
    pub is_for_document: bool,
    received: Arc<AtomicU64>,
    result: Receiver<Result<(), String>>,
}

impl Download {
    /// Download a dictionary to a directory, which is created if necessary.
    pub fn start(base_url: &str, dictionary: RemoteDictionary, directory: &Path) -> Self {
        let received = Arc::new(AtomicU64::new(0));
        let (sender, result) = channel();
        let download = Self {
            dictionary: dictionary.clone(),
            is_for_document: true,
            received: received.clone(),
            result,
        };
        let (base_url, directory) = (base_url.to_string(), directory.to_path_buf());
        thread::spawn(move || {
            // Nobody is waiting for it if Pure is about to quit.
            let _ = sender.send(fetch(&base_url, &dictionary, &directory, &received));
        });
        download
    }

    pub fn status(&self) -> String {
        let total = self.dictionary.size().max(1);
        let percent = self.received.load(Ordering::Relaxed).min(total) * 100 / total;
        format!("Downloading {}: {percent}%", self.dictionary.name)
    }

    /// The result, once it is there.
    pub fn poll(&self) -> Option<Result<(), String>> {
        match self.result.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("it was interrupted".to_string())),
        }
    }
}

#[cfg(not(feature = "dictionary-downloads"))]
fn fetch(_: &str, _: &RemoteDictionary, _: &Path, _: &AtomicU64) -> Result<(), String> {
    Err("Pure was built without downloads".to_string())
}

/// What is behind an error: the outer ones only say that a request failed.
#[cfg(feature = "dictionary-downloads")]
fn cause(mut error: &dyn std::error::Error) -> String {
    while let Some(source) = error.source() {
        error = source;
    }
    error.to_string()
}

/// Nothing is written before all files are complete and have the right content.
#[cfg(feature = "dictionary-downloads")]
fn fetch(
    base_url: &str,
    dictionary: &RemoteDictionary,
    directory: &Path,
    received: &AtomicU64,
) -> Result<(), String> {
    use std::io::Read;
    use std::time::Duration;
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

    // Has to match the features in Cargo.toml.
    let provider = if cfg!(windows) {
        TlsProvider::NativeTls
    } else {
        TlsProvider::Rustls
    };
    let tls = TlsConfig::builder()
        .provider(provider)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    let agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_secs(300)))
        .user_agent("pure")
        .build()
        .new_agent();
    let mut contents = Vec::new();
    for file in &dictionary.files {
        let url = format!("{base_url}/{}/{}", dictionary.directory, file.name);
        let response = agent.get(&url).call().map_err(|err| cause(&err))?;
        // One byte more shows that it is too long.
        let mut reader = response.into_body().into_reader().take(file.size + 1);
        let mut content = Vec::new();
        let mut buffer = [0; 16 * 1024];
        loop {
            let count = reader.read(&mut buffer).map_err(|err| cause(&err))?;
            if count == 0 {
                break;
            }
            content.extend_from_slice(&buffer[..count]);
            received.fetch_add(count as u64, Ordering::Relaxed);
        }
        if sha256(&content) != file.sha256 {
            return Err(format!("{} is not the expected file", file.name));
        }
        contents.push((file, content));
    }
    std::fs::create_dir_all(directory).map_err(|err| err.to_string())?;
    for (file, content) in contents {
        let path = directory.join(format!("{}.{}", dictionary.language, file.extension));
        crate::recovery::write_file(&path, &content)
            .map_err(|err| format!("{}: {err}", path.display()))?;
    }
    Ok(())
}

#[cfg(feature = "dictionary-downloads")]
pub fn sha256(content: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(content);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(all(test, feature = "dictionary-downloads"))]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_index_is_complete() {
        let text = include_str!("../dictionaries/index.tsv");
        let index = Index::parse(text).expect("valid");
        assert!(text.ends_with(&index.to_text()));
        assert!(index.base_url.starts_with("https://"));
        assert!(index.dictionaries.len() > 50);
        for dictionary in &index.dictionaries {
            let extensions: Vec<_> = dictionary.files.iter().map(|file| file.extension).collect();
            assert!(extensions.ends_with(&["aff", "dic"]), "{dictionary:?}");
            assert!(dictionary.files.iter().all(|file| file.sha256.len() == 64));
            // It becomes a part of a file name.
            let is_plain = |ch: char| ch.is_ascii_alphanumeric() || ch == '_';
            assert!(dictionary.language.chars().all(is_plain), "{dictionary:?}");
            assert!(!dictionary.license.is_empty());
        }
    }

    #[test]
    fn sizes_are_rounded_up() {
        assert_eq!(display_size(10), "0.1 MB");
        assert_eq!(display_size(1_234_567), "1.3 MB");
    }
}
