//! Where Donna keeps its data, and the one form that every other path is saved in.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail};

#[derive(Debug, PartialEq)]
pub struct Paths {
    pub database: PathBuf,
    /// Lists the folders to read. See `Sources`.
    pub sources: PathBuf,
}

impl Paths {
    /// Uses `DONNA_HOME` when it is set, else the XDG folders for data and settings.
    pub fn from_env() -> Result<Self> {
        match std::env::var_os("DONNA_HOME") {
            Some(home) => Self::in_home(home),
            None => Ok(Self {
                database: dirs::data_dir()
                    .context("no data folder for this user")?
                    .join("donna/donna.db"),
                sources: dirs::config_dir()
                    .context("no settings folder for this user")?
                    .join("donna/sources.toml"),
            }),
        }
    }

    /// An empty value is an error. A fallback would use the real data by surprise.
    pub(crate) fn in_home(home: OsString) -> Result<Self> {
        if home.is_empty() {
            bail!("DONNA_HOME is set but empty");
        }
        let home = PathBuf::from(home);
        Ok(Self { database: home.join("donna.db"), sources: home.join("sources.toml") })
    }
}

/// The form that every path is saved and compared in, so that one file always has the same text.
/// A path that exists becomes its real path: absolute, with no symlinks, `..` or slash at the
/// end. Any other path can't be looked up on disk, so only its text is cleaned up.
pub fn real_path(path: &Path) -> Result<PathBuf> {
    if let Ok(real) = path.canonicalize() {
        return Ok(real);
    }
    let mut clean = PathBuf::new();
    for part in std::path::absolute(path)?.components() {
        match part {
            Component::ParentDir => _ = clean.pop(),
            Component::CurDir => {}
            part => clean.push(part),
        }
    }
    // `missing/../a.md` does not exist, but `a.md` can.
    Ok(clean.canonicalize().unwrap_or(clean))
}

/// Reads a `~/` at the start as the home folder. A shell does that too, but not inside quotes.
pub fn expand_home(path: &str) -> PathBuf {
    let rest = if path == "~" { Some("") } else { path.strip_prefix("~/") };
    match (rest, dirs::home_dir()) {
        (Some(""), Some(home)) => home,
        // A second slash would make the rest absolute, and lose the home folder.
        (Some(rest), Some(home)) => home.join(rest.trim_start_matches('/')),
        _ => path.into(),
    }
}

/// Prints a path in the home folder with `~`.
pub fn from_home(link: String) -> String {
    let home = dirs::home_dir();
    match home.as_ref().and_then(|home| Path::new(&link).strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~/{}", rest.display()),
        None => link,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_in_the_home_folder_are_short() {
        let home = dirs::home_dir().unwrap();
        let text = |path: &Path| path.display().to_string();
        assert_eq!(from_home(text(&home.join("plans/kite.md"))), "~/plans/kite.md");
        assert_eq!(from_home(text(&home)), "~");
        // This is another folder, although the text starts the same.
        let other = text(&home) + "-old/kite.md";
        for link in [&other, "/elsewhere/kite.md", "ENG-245", "https://example.test/a"] {
            assert_eq!(from_home(link.into()), link);
        }
        for path in ["~/plans/kite.md", "~//plans/kite.md"] {
            assert_eq!(expand_home(path), home.join("plans/kite.md"));
        }
        assert_eq!((expand_home("~"), expand_home("~/")), (home.clone(), home));
        for path in ["~sam/kite.md", "a/~/b", "/a", ""] {
            assert_eq!(expand_home(path), PathBuf::from(path));
        }
    }

    #[cfg(unix)]
    #[test]
    fn one_file_has_one_form() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir(root.join("plans")).unwrap();
        std::fs::write(root.join("plans/a.md"), "").unwrap();
        std::os::unix::fs::symlink(root.join("plans"), root.join("alias")).unwrap();
        for (path, expected) in [
            ("plans/", "plans"),
            ("plans/../plans/./a.md", "plans/a.md"),
            ("alias/a.md", "plans/a.md"),
            ("alias/", "plans"),
            ("missing/../alias/a.md", "plans/a.md"),
            // These do not exist.
            ("plans/b.md/", "plans/b.md"),
            ("new/.././new//b.md", "new/b.md"),
        ] {
            // Paths are equal by their parts, and the text must be equal too.
            let real = real_path(&root.join(path)).unwrap();
            assert_eq!(real.as_os_str(), root.join(expected).as_os_str(), "{path}");
        }
        assert_eq!(real_path(Path::new("/../..")).unwrap(), PathBuf::from("/"));
    }

    #[test]
    fn donna_home_holds_the_database() {
        let paths = Paths::in_home("/tmp/x".into()).unwrap();
        assert_eq!(paths.database, PathBuf::from("/tmp/x/donna.db"));
        assert_eq!(paths.sources, PathBuf::from("/tmp/x/sources.toml"));
        assert!(Paths::in_home("".into()).is_err());
    }
}
