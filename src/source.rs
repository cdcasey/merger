//! Reading the merge inputs.

use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
};

use crate::cli::MergePaths;

/// The text of the three inputs. `base` is `None` when there is no common base.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sources {
    pub base: Option<String>,
    pub local: String,
    pub remote: String,
}

#[derive(Debug)]
pub enum LoadError {
    Unreadable(PathBuf, io::Error),
    NotText(PathBuf),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(path, error) => write!(f, "cannot read {}: {error}", path.display()),
            Self::NotText(path) => write!(
                f,
                "{} is not UTF-8 text; merger cannot show binary files",
                path.display()
            ),
        }
    }
}

impl std::error::Error for LoadError {}

impl Sources {
    pub fn load(paths: &MergePaths) -> Result<Self, LoadError> {
        Ok(Self {
            base: paths.base.as_deref().map_or(Ok(None), read_base)?,
            local: read_text(&paths.local)?,
            remote: read_text(&paths.remote)?,
        })
    }
}

/// A missing or empty base means that the two sides have no common ancestor.
fn read_base(path: &Path) -> Result<Option<String>, LoadError> {
    match read_text(path) {
        Ok(text) => Ok(Some(text).filter(|text| !text.is_empty())),
        Err(LoadError::Unreadable(_, error)) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn read_text(path: &Path) -> Result<String, LoadError> {
    let bytes = fs::read(path).map_err(|error| LoadError::Unreadable(path.into(), error))?;
    String::from_utf8(bytes)
        .ok()
        // NUL is valid UTF-8, but as for Git it marks a file as binary.
        .filter(|text| !text.contains('\0'))
        .ok_or_else(|| LoadError::NotText(path.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_or_empty_base_is_no_base() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str, text: &str| {
            let path = dir.path().join(name);
            fs::write(&path, text).unwrap();
            path
        };
        let mut paths = MergePaths {
            base: Some(file("base", "b\n")),
            local: file("local", "l\r\n"),
            remote: file("remote", ""),
            merged: dir.path().join("merged"),
        };
        let sources = Sources::load(&paths).unwrap();
        assert_eq!(sources.base.as_deref(), Some("b\n"));
        assert_eq!((&*sources.local, &*sources.remote), ("l\r\n", ""));

        for base in [
            None,
            Some(PathBuf::new()),
            Some(dir.path().join("nowhere")),
            Some(file("empty", "")),
        ] {
            paths.base = base;
            assert_eq!(Sources::load(&paths).unwrap().base, None, "{paths:?}");
        }
    }
}
