//! Finding the theme a command names: a local folder or scheme file, an
//! `https://` URL, GitHub's `owner/repo`, or a name in the Omarchy catalog.

use std::ffi::OsStr;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use motif_core::cache::Cache;
use motif_core::catalog::{Catalog, CatalogError, Entry, Lookup};
use motif_core::fetch::{self, Checkout, FetchError, Limits, Remote, RemoteError};
use motif_core::wallpaper::{self, Scan, WallpaperError};
use motif_core::{LoadError, Loaded};

/// A theme ready to read, fetched or local.
#[derive(Debug)]
pub(crate) enum Located {
    /// A folder, or a theme file such as a Base16 scheme, on this machine.
    Local(PathBuf),
    /// A repository fetched into the cache, removed when this is dropped.
    Fetched(Box<Checkout>),
}

impl Located {
    /// Returns the theme folder, or the theme file of a format whose themes
    /// are single files.
    pub(crate) fn dir(&self) -> &Path {
        match self {
            Self::Local(dir) => dir,
            Self::Fetched(checkout) => checkout.dir(),
        }
    }

    /// Reads the theme.
    pub(crate) fn load(&self) -> Result<Loaded, LoadError> {
        match self {
            Self::Local(path) => motif_core::source::load_path(path),
            Self::Fetched(checkout) => checkout.load(),
        }
    }

    /// Returns the name to show for a path in the theme folder: for a
    /// fetched theme, its URL in the repository, since the folder is
    /// removed when the command ends.
    pub(crate) fn name(&self, path: &Path) -> PathBuf {
        match self {
            Self::Local(_) => path.to_owned(),
            Self::Fetched(checkout) => checkout.name(path),
        }
    }

    /// Lists the theme's wallpapers, naming the files of a fetched theme
    /// as [`name`](Self::name) does in any error. A theme file has none.
    pub(crate) fn wallpapers(&self) -> Result<Scan, WallpaperError> {
        if !self.dir().is_dir() {
            return Ok(Scan::default());
        }
        wallpaper::scan(self.dir()).map_err(|err| match err {
            WallpaperError::Read { path, source } => WallpaperError::Read {
                path: self.name(&path),
                source,
            },
            WallpaperError::Symlink { path } => WallpaperError::Symlink {
                path: self.name(&path),
            },
            WallpaperError::TooManyFiles { path } => WallpaperError::TooManyFiles {
                path: self.name(&path),
            },
            other => other,
        })
    }

    /// Prints a warning for each file of a fetched repository that was left
    /// out.
    pub(crate) fn warn_skipped(&self) {
        if let Self::Fetched(checkout) = self {
            for skipped in checkout.skipped() {
                crate::warning(&format_args!("{}: {skipped}", checkout.remote()));
            }
        }
    }
}

/// The error returned when a theme cannot be found or fetched.
#[derive(Debug, thiserror::Error)]
pub(crate) enum LocateError {
    #[error("cannot read {}", path.display())]
    Path {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{} is neither a folder nor a file", path.display())]
    NotAFolder { path: PathBuf },
    #[error("cannot fetch {arg:?}")]
    Address {
        arg: String,
        #[source]
        source: RemoteError,
    },
    #[error("cannot fetch {remote}")]
    Fetch {
        remote: Remote,
        #[source]
        source: FetchError,
    },
    #[error("cannot find the cache folder: neither XDG_CACHE_HOME nor HOME is an absolute path")]
    NoCache,
    #[error("cannot look {name:?} up in the catalog")]
    Catalog {
        name: String,
        #[source]
        source: CatalogError,
    },
    #[error(
        "no folder, repository or catalog theme is named {name:?}{}",
        closest(matches)
    )]
    Missing { name: String, matches: Vec<Entry> },
    #[error(
        "{name:?} names more than one catalog theme: {}; pass the repository instead",
        list(matches)
    )]
    Ambiguous { name: String, matches: Vec<Entry> },
}

fn list(entries: &[Entry]) -> String {
    let mut out = String::new();
    for (i, entry) in entries.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        let _ = write!(out, "{} ({})", entry.name, entry.repo.path());
    }
    out
}

fn closest(entries: &[Entry]) -> String {
    if entries.is_empty() {
        String::new()
    } else {
        format!("; the closest catalog themes are {}", list(entries))
    }
}

/// Returns motif's cache.
pub(crate) fn cache() -> Result<Cache, LocateError> {
    Cache::from_env().ok_or(LocateError::NoCache)
}

/// Finds the theme `arg` names and fetches it if it is remote.
///
/// An argument with `://` is an address; an existing path, or one that
/// starts with `/`, `.` or `~`, is a local folder or theme file;
/// `owner/repo` is a GitHub repository; a name without a slash is looked up
/// in the catalog.
pub(crate) fn locate(arg: &OsStr) -> Result<Located, LocateError> {
    let path = Path::new(arg);
    let text = arg.to_str();
    if let Some(text) = text.filter(|t| t.contains("://")) {
        return fetch_remote(text);
    }
    if fs::symlink_metadata(path).is_ok() {
        return local(path);
    }
    match text {
        Some(text) if looks_like_path(text) => local(path),
        Some(text) if Remote::is_shorthand(text) => fetch_remote(text),
        Some(text) if !text.contains('/') => from_catalog(text),
        // Anything else can only be a path, and it does not exist; reading
        // it reports why.
        _ => local(path),
    }
}

/// Reports whether `text` can only mean a path: an absolute one, or one
/// starting with `.` or `~`.
fn looks_like_path(text: &str) -> bool {
    text.starts_with(['/', '.', '~'])
}

fn local(path: &Path) -> Result<Located, LocateError> {
    let path = fs::canonicalize(path).map_err(|source| LocateError::Path {
        path: path.to_owned(),
        source,
    })?;
    if !path.is_dir() && !path.is_file() {
        return Err(LocateError::NotAFolder { path });
    }
    Ok(Located::Local(path))
}

fn fetch_remote(text: &str) -> Result<Located, LocateError> {
    let remote = Remote::parse(text).map_err(|source| LocateError::Address {
        arg: text.to_owned(),
        source,
    })?;
    fetch_entry(remote)
}

/// Fetches the repository `remote` into motif's cache.
pub(crate) fn fetch_entry(remote: Remote) -> Result<Located, LocateError> {
    let cache = cache()?;
    match fetch::fetch(&remote, &cache, &Limits::default()) {
        Ok(checkout) => Ok(Located::Fetched(Box::new(checkout))),
        Err(source) => Err(LocateError::Fetch { remote, source }),
    }
}

fn from_catalog(name: &str) -> Result<Located, LocateError> {
    let catalog_error = |source| LocateError::Catalog {
        name: name.to_owned(),
        source,
    };
    let catalog = Catalog::load(&cache()?, false).map_err(catalog_error)?;
    match catalog.find(name) {
        Lookup::Found(entry) => fetch_entry(entry.repo.clone()),
        Lookup::Ambiguous(matches) => Err(LocateError::Ambiguous {
            name: name.to_owned(),
            matches: matches.into_iter().cloned().collect(),
        }),
        Lookup::Missing(matches) => Err(LocateError::Missing {
            name: name.to_owned(),
            matches: matches.into_iter().cloned().collect(),
        }),
    }
}
