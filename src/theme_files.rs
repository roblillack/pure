//! Themes in files of their own, which the configuration picks by name.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::{env, fs};

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use toml::Table;

/// The themes that are part of Pure, so that they are there however it was installed.
const BUILT_IN: [(&str, &str); 6] = [
    ("catppuccin", include_str!("../themes/catppuccin.toml")),
    ("dracula", include_str!("../themes/dracula.toml")),
    ("gruvbox", include_str!("../themes/gruvbox.toml")),
    ("nord", include_str!("../themes/nord.toml")),
    ("solarized", include_str!("../themes/solarized.toml")),
    ("tokyo-night", include_str!("../themes/tokyo-night.toml")),
];

/// All that a theme can set. It may come from anywhere, so it has no say in the rest of
/// the configuration.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeFile {
    colors: Table,
}

/// The folders to look for themes in: the one in the `config` folder of the user comes
/// first, then those for the whole system.
pub fn folders(config: Option<&Path>) -> Vec<PathBuf> {
    // What was installed along with this very Pure may be in neither of the usual places,
    // as with Homebrew and Nix.
    let installed = env::current_exe()
        .and_then(|program| program.canonicalize())
        .ok()
        .and_then(|program| Some(program.parent()?.parent()?.join("share")));

    let mut folders: Vec<PathBuf> = config.map(|dir| dir.join("themes")).into_iter().collect();
    for folder in system_dirs().into_iter().chain(installed) {
        let folder = folder.join("pure").join("themes");
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    folders
}

#[cfg(not(windows))]
fn system_dirs() -> Vec<PathBuf> {
    data_dirs(env::var_os("XDG_DATA_DIRS"))
}

#[cfg(windows)]
fn system_dirs() -> Vec<PathBuf> {
    absolute_dirs(&env::var_os("PROGRAMDATA").unwrap_or_default())
}

/// The folders in `$XDG_DATA_DIRS`, or the ones to use without it.
#[cfg(not(windows))]
fn data_dirs(value: Option<OsString>) -> Vec<PathBuf> {
    let value = value.filter(|value| !value.is_empty());
    absolute_dirs(&value.unwrap_or_else(|| "/usr/local/share:/usr/share".into()))
}

/// Relative ones are to be ignored.
fn absolute_dirs(value: &OsString) -> Vec<PathBuf> {
    env::split_paths(value)
        .filter(|folder| folder.is_absolute())
        .collect()
}

/// Read the `[colors]` of the theme called `name` from the first of the `folders` that
/// has it, or otherwise the one that is part of Pure.
pub fn load(name: &str, folders: &[PathBuf]) -> Result<Table> {
    let mut parts = Path::new(name).components();
    if !matches!(
        (parts.next(), parts.next()),
        (Some(Component::Normal(part)), None) if part == name
    ) {
        bail!("\"{name}\" is not the name of a theme");
    }

    let file = format!("{name}.toml");
    let path = folders
        .iter()
        .map(|folder| folder.join(&file))
        .find(|path| path.exists());
    let source = match (&path, BUILT_IN.iter().find(|(known, _)| *known == name)) {
        (Some(path), _) => fs::read_to_string(path)
            .with_context(|| format!("unable to read {}", path.display()))?,
        (None, Some((_, source))) => source.to_string(),
        (None, None) => bail!("there is no theme \"{name}\""),
    };
    let ThemeFile { colors } =
        toml::from_str(&source).with_context(|| format!("invalid theme \"{name}\""))?;
    Ok(colors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::DEFAULT_COLORS;

    /// The names of all settings in `table`, like `popup.bg`.
    fn settings_in(table: &Table) -> Vec<String> {
        let mut names = Vec::new();
        for (name, value) in table {
            match value.as_table() {
                Some(table) => {
                    names.extend(settings_in(table).iter().map(|key| format!("{name}.{key}")));
                }
                None => names.push(name.clone()),
            }
        }
        names.sort();
        names
    }

    /// So that none of the default colors end up in between.
    #[test]
    fn built_in_themes_set_all_colors() {
        // The default of `marks` is only set on light terminals.
        let expected = settings_in(&Table::try_from(DEFAULT_COLORS.light).unwrap());
        for (name, _) in BUILT_IN {
            let colors = load(name, &[]).unwrap();
            DEFAULT_COLORS.with(&colors).expect(name);
            for background in ["dark", "light"] {
                let scheme = colors[background].as_table().unwrap();
                assert_eq!(settings_in(scheme), expected, "{name}, {background}");
            }
        }
    }

    #[test]
    fn every_theme_in_the_repository_is_built_in() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("themes");
        let mut names: Vec<String> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .map(|path| path.file_stem().unwrap().to_str().unwrap().to_string())
            .collect();
        names.sort();
        assert_eq!(names, BUILT_IN.map(|(name, _)| name));
    }

    #[test]
    fn a_name_is_no_path() {
        for name in ["../themes/nord", "/nord", "..", ".", "nord/", "./nord", ""] {
            let error = load(name, &[]).unwrap_err().to_string();
            assert!(error.contains("not the name"), "{name}: {error}");
        }
        assert!(load("nrod", &[]).is_err());
    }

    #[test]
    fn the_first_folder_with_the_theme_decides() {
        let root = env::temp_dir().join(format!("pure_themes_{}", std::process::id()));
        let folders = ["user", "system"].map(|name| root.join(name));
        for folder in &folders {
            fs::create_dir_all(folder).unwrap();
        }
        let write = |folder: &Path, source: &str| {
            fs::write(folder.join("nord.toml"), source).unwrap();
        };
        write(&folders[1], "[colors.dark]\nlink = \"red\"");
        assert_eq!(settings_in(&load("nord", &folders).unwrap()), ["dark.link"]);
        write(&folders[0], "[colors.dark]\ncode = \"red\"");
        assert_eq!(settings_in(&load("nord", &folders).unwrap()), ["dark.code"]);
        // The built-in ones come last.
        assert!(load("gruvbox", &folders).is_ok());

        // A theme sets nothing but colors.
        for source in [
            "spell_language = \"de\"\n[colors.dark]",
            "",
            "colors = 1",
            "[",
        ] {
            write(&folders[0], source);
            let error = load("nord", &folders).unwrap_err().to_string();
            assert!(error.contains("nord"), "{source}: {error}");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn themes_of_the_user_come_before_those_of_the_system() {
        let config = Path::new("/home/me/.config/pure");
        let found = folders(Some(config));
        assert_eq!(found[0], config.join("themes"));
        assert!(found.len() > 1);
        assert!(
            found[1..]
                .iter()
                .all(|folder| folder.ends_with("pure/themes"))
        );
        assert_eq!(folders(None), found[1..]);
    }

    #[cfg(not(windows))]
    #[test]
    fn system_wide_folders_are_those_for_data() {
        let usual = ["/usr/local/share", "/usr/share"].map(PathBuf::from);
        assert_eq!(data_dirs(None), usual);
        assert_eq!(data_dirs(Some("".into())), usual);
        let folders = data_dirs(Some("/opt/share:relative::/usr/share".into()));
        assert_eq!(folders, ["/opt/share", "/usr/share"].map(PathBuf::from));
    }
}
