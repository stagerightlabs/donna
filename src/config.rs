//! The settings in `config.toml`. Every setting has a default, so the file is optional.

use std::io::ErrorKind;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

#[derive(Debug, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// The program that shows a markdown file, then its arguments.
    pub viewer: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self { viewer: vec!["leaf".into()] }
    }
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let read = || format!("could not read {}", path.display());
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e).with_context(read),
        };
        let config: Self = toml::from_str(&text).with_context(read)?;
        if config.viewer.first().is_none_or(|program| program.is_empty()) {
            bail!("{}: viewer must name a program", path.display());
        }
        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_settings_over_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        assert_eq!(Config::load(&path).unwrap(), Config::default());

        let load = |text: &str| {
            std::fs::write(&path, text).unwrap();
            Config::load(&path)
        };
        assert_eq!(load("").unwrap().viewer, ["leaf"]);
        assert_eq!(load(r#"viewer = ["bat", "-p"]"#).unwrap().viewer, ["bat", "-p"]);
        for bad in ["viewer = []", r#"viewer = [""]"#, r#"viewer = "leaf""#, "veiwer = []"] {
            assert!(load(bad).is_err(), "{bad}");
        }
    }
}
