//! Themes listed by where to find them, before any is read.
//!
//! A [`Collection`] lists [`Item`]s: a name and a [`Location`] to read the
//! theme from. Listing is quick and reads no theme; [`peek`](crate::peek)
//! reads one when it is wanted. `motif browse` shows every collection it is
//! given, so a new kind of theme becomes browsable by implementing
//! [`Collection`] for it, and by adding a [`Location`] when its themes are
//! found in a way the existing locations do not cover.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::Mode;
use crate::cache::Cache;
use crate::catalog::{Catalog, CatalogError};
use crate::fetch::Remote;
use crate::file::ReadError;
use crate::source;

/// The most themes listed from one folder of theme folders.
pub const MAX_FOLDER_ITEMS: usize = 5000;

/// A theme that can be read when wanted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// The name to list the theme under.
    pub name: String,
    /// The name of the collection that listed it, such as `omarchy`.
    pub collection: &'static str,
    /// Where the theme is read from.
    pub location: Location,
    /// Whether the theme is dark or light, when the collection knows
    /// without reading it.
    pub mode: Option<Mode>,
}

/// Where a listed theme is read from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Location {
    /// A repository, fetched when the theme is read.
    Remote(Remote),
    /// A theme folder on this machine.
    Folder(PathBuf),
}

impl fmt::Display for Location {
    /// Writes the repository's `owner/repo` path, or the folder.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Remote(remote) => f.write_str(remote.path()),
            Self::Folder(path) => write!(f, "{}", path.display()),
        }
    }
}

/// A source of themes to list.
pub trait Collection: fmt::Debug + Send + Sync {
    /// Returns a short lowercase name for the collection, such as `omarchy`,
    /// which the browser shows and filters by.
    fn name(&self) -> &'static str;

    /// Lists the collection's themes in the order to show them.
    ///
    /// # Errors
    ///
    /// Returns a [`ListError`] if the collection cannot be read.
    fn list(&self) -> Result<Vec<Item>, ListError>;
}

/// The error returned when a collection cannot be listed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ListError {
    /// The Omarchy catalog could not be loaded.
    #[error(transparent)]
    Catalog(#[from] CatalogError),
    /// A folder could not be read.
    #[error("cannot read {}", path.display())]
    Folder {
        /// The folder.
        path: PathBuf,
        /// The underlying error.
        #[source]
        source: io::Error,
    },
    /// A folder could not be inspected for a theme.
    #[error(transparent)]
    Detect(#[from] ReadError),
    /// A folder holds more theme folders than [`MAX_FOLDER_ITEMS`].
    #[error("{} has more than {MAX_FOLDER_ITEMS} theme folders", path.display())]
    TooMany {
        /// The folder.
        path: PathBuf,
    },
}

/// The themes of the Omarchy catalog on omarchy.org.
#[derive(Debug, Clone)]
pub struct OmarchyCatalog {
    cache: Cache,
    refresh: bool,
}

impl OmarchyCatalog {
    /// Returns the catalog kept in `cache`, downloaded again first when
    /// `refresh` is set.
    #[must_use]
    pub fn new(cache: Cache, refresh: bool) -> Self {
        Self { cache, refresh }
    }
}

impl Collection for OmarchyCatalog {
    fn name(&self) -> &'static str {
        "omarchy"
    }

    fn list(&self) -> Result<Vec<Item>, ListError> {
        let catalog = Catalog::load(&self.cache, self.refresh)?;
        Ok(catalog
            .entries()
            .iter()
            .map(|entry| Item {
                name: entry.name.clone(),
                collection: self.name(),
                location: Location::Remote(entry.repo.clone()),
                mode: None,
            })
            .collect())
    }
}

/// Theme folders on this machine.
///
/// Each path is either a theme folder or a folder of theme folders, such as
/// a checkout of Omarchy's `themes` folder. Subfolders that no source
/// recognizes are left out.
#[derive(Debug, Clone, Default)]
pub struct Folders {
    paths: Vec<PathBuf>,
}

impl Folders {
    /// Returns the themes in or under `paths`.
    #[must_use]
    pub fn new(paths: Vec<PathBuf>) -> Self {
        Self { paths }
    }
}

impl Collection for Folders {
    fn name(&self) -> &'static str {
        "local"
    }

    fn list(&self) -> Result<Vec<Item>, ListError> {
        let mut items = Vec::new();
        for path in &self.paths {
            let dir = fs::canonicalize(path).map_err(|source| ListError::Folder {
                path: path.clone(),
                source,
            })?;
            if source::detect(&dir)?.is_some() {
                items.push(self.item(dir));
                continue;
            }
            for sub in theme_folders(&dir)? {
                items.push(self.item(sub));
            }
        }
        Ok(items)
    }
}

impl Folders {
    fn item(&self, dir: PathBuf) -> Item {
        let name = dir.file_name().map_or_else(
            || dir.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        Item {
            name,
            collection: self.name(),
            location: Location::Folder(dir),
            mode: None,
        }
    }
}

/// Returns the subfolders of `dir` that hold a theme, sorted by name.
/// Hidden folders and symbolic links are left out.
fn theme_folders(dir: &Path) -> Result<Vec<PathBuf>, ListError> {
    let read_error = |source| ListError::Folder {
        path: dir.to_owned(),
        source,
    };
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).map_err(read_error)? {
        let entry = entry.map_err(read_error)?;
        let hidden = entry.file_name().to_string_lossy().starts_with('.');
        // file_type does not follow symbolic links.
        let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
        if hidden || !is_dir {
            continue;
        }
        let path = entry.path();
        if source::detect(&path)?.is_some() {
            if found.len() == MAX_FOLDER_ITEMS {
                return Err(ListError::TooMany {
                    path: dir.to_owned(),
                });
            }
            found.push(path);
        }
    }
    found.sort();
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme(dir: &Path) {
        fs::create_dir_all(dir).unwrap();
        fs::write(
            dir.join("colors.toml"),
            "background = \"#000000\"\nforeground = \"#ffffff\"\n",
        )
        .unwrap();
    }

    #[test]
    fn lists_a_theme_folder_and_a_folder_of_them() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path();
        theme(&root.join("one"));
        theme(&root.join("many/b-theme"));
        theme(&root.join("many/a-theme"));
        theme(&root.join("many/.hidden"));
        fs::create_dir_all(root.join("many/empty")).unwrap();
        std::os::unix::fs::symlink(root.join("one"), root.join("many/link")).unwrap();

        let folders = Folders::new(vec![root.join("one"), root.join("many")]);
        let items = folders.list().unwrap();
        let names: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["one", "a-theme", "b-theme"]);
        assert!(items.iter().all(|i| i.collection == "local"));
        assert!(matches!(&items[1].location, Location::Folder(p) if p.ends_with("many/a-theme")));
    }

    #[test]
    fn reports_a_missing_folder() {
        let folders = Folders::new(vec![PathBuf::from("/nonexistent/motif")]);
        assert!(matches!(folders.list(), Err(ListError::Folder { .. })));
    }

    #[test]
    fn shows_locations() {
        let remote: Remote = "a/b".parse().unwrap();
        assert_eq!(Location::Remote(remote).to_string(), "a/b");
        assert_eq!(Location::Folder("/x/y".into()).to_string(), "/x/y");
    }
}
