//! Where Donna keeps its files.

use std::ffi::OsString;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};

#[derive(Debug, PartialEq)]
pub struct Paths {
    pub config: PathBuf,
    pub database: PathBuf,
}

impl Paths {
    /// Uses `DONNA_HOME` for every file when it is set, else the XDG folders.
    pub fn from_env() -> Result<Self> {
        match std::env::var_os("DONNA_HOME") {
            Some(home) => Self::in_home(home),
            None => Ok(Self {
                config: dirs::config_dir()
                    .context("no config folder for this user")?
                    .join("donna/config.toml"),
                database: dirs::data_dir()
                    .context("no data folder for this user")?
                    .join("donna/donna.db"),
            }),
        }
    }

    /// An empty value is an error. A fallback would use the real data by surprise.
    pub(crate) fn in_home(home: OsString) -> Result<Self> {
        if home.is_empty() {
            bail!("DONNA_HOME is set but empty");
        }
        let home = PathBuf::from(home);
        Ok(Self { config: home.join("config.toml"), database: home.join("donna.db") })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn donna_home_holds_every_file() {
        let paths = Paths::in_home("/tmp/x".into()).unwrap();
        assert_eq!(paths.config, PathBuf::from("/tmp/x/config.toml"));
        assert_eq!(paths.database, PathBuf::from("/tmp/x/donna.db"));
        assert!(Paths::in_home("".into()).is_err());
    }
}
