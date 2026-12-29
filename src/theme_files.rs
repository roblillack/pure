//! Themes in files of their own, which the configuration picks by name.

use std::fs;
use std::path::{Component, Path};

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

/// Read the `[colors]` of the theme called `name`: the one of the user in `folder`, or
/// otherwise the one that is part of Pure.
pub fn load(name: &str, folder: Option<&Path>) -> Result<Table> {
    let mut parts = Path::new(name).components();
    if !matches!(
        (parts.next(), parts.next()),
        (Some(Component::Normal(part)), None) if part == name
    ) {
        bail!("\"{name}\" is not the name of a theme");
    }

    let own = folder
        .map(|folder| folder.join(format!("{name}.toml")))
        .filter(|path| path.exists());
    let source = match (&own, BUILT_IN.iter().find(|(known, _)| *known == name)) {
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
            let colors = load(name, None).unwrap();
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
            let error = load(name, None).unwrap_err().to_string();
            assert!(error.contains("not the name"), "{name}: {error}");
        }
        assert!(load("nrod", None).is_err());
    }

    #[test]
    fn a_theme_of_the_user_comes_first_and_sets_nothing_but_colors() {
        let folder = std::env::temp_dir().join(format!("pure_themes_{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let write = |source: &str| fs::write(folder.join("nord.toml"), source).unwrap();
        write("[colors.dark]\nlink = \"red\"");
        let own = load("nord", Some(&folder)).unwrap();
        assert_eq!(settings_in(&own), ["dark.link"]);
        assert!(load("gruvbox", Some(&folder)).is_ok());
        for source in [
            "spell_language = \"de\"\n[colors.dark]",
            "",
            "colors = 1",
            "[",
        ] {
            write(source);
            let error = load("nord", Some(&folder)).unwrap_err().to_string();
            assert!(error.contains("nord"), "{source}: {error}");
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
