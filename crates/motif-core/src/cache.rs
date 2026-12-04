//! motif's cache folder.
//!
//! The cache holds a fixed set of entries: the catalog index, the
//! repositories in [`kept`](crate::kept), and the work folders of fetches in
//! progress, which are removed when a fetch ends. Every entry is capped by the
//! limits of the fetch or download that wrote it, so the cache's size is
//! bounded without evicting anything.

use std::env;
use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use tempfile::TempDir;

/// How old a fetch's work folder must be before another fetch removes it.
/// A fetch is bounded by its git timeouts, so a folder this old belongs to a
/// process that was killed.
const STALE: Duration = Duration::from_secs(60 * 60);

/// The prefix of a fetch's work folder.
const WORK_PREFIX: &str = "fetch-";

/// motif's cache: the catalog index, kept repositories and the work
/// folders of fetches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cache {
    root: PathBuf,
}

impl Cache {
    /// Returns a cache in the folder `root`, which is created when first
    /// needed.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Returns `$XDG_CACHE_HOME/motif`, or `~/.cache/motif` when
    /// `XDG_CACHE_HOME` is unset or not absolute, or `None` when neither
    /// variable is an absolute path.
    #[must_use]
    pub fn from_env() -> Option<Self> {
        let absolute = |var| {
            env::var_os(var)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
        };
        let base =
            absolute("XDG_CACHE_HOME").or_else(|| absolute("HOME").map(|h| h.join(".cache")))?;
        Some(Self::new(base.join("motif")))
    }

    /// Returns the cache folder.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns the path of the cached catalog index.
    #[must_use]
    pub fn catalog_path(&self) -> PathBuf {
        self.root.join("catalog.json")
    }

    /// Creates the cache folder, readable only by its owner, if it is
    /// missing.
    pub(crate) fn create(&self) -> io::Result<()> {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.root)
    }

    /// Creates a new, empty work folder for a fetch, after removing the work
    /// folders of fetches that were killed. The folder is removed when the
    /// returned value is dropped.
    pub(crate) fn work_dir(&self) -> io::Result<TempDir> {
        self.create()?;
        self.sweep(STALE);
        tempfile::Builder::new()
            .prefix(WORK_PREFIX)
            .tempdir_in(&self.root)
    }

    /// Removes work folders last changed more than `age` ago. Errors are
    /// ignored: a folder that cannot be removed now is tried again next time.
    fn sweep(&self, age: Duration) {
        let Ok(entries) = fs::read_dir(&self.root) else {
            return;
        };
        let now = SystemTime::now();
        for entry in entries.flatten() {
            let is_work = entry
                .file_name()
                .to_str()
                .is_some_and(|n| n.starts_with(WORK_PREFIX));
            let Ok(metadata) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            let old = metadata
                .modified()
                .ok()
                .and_then(|m| now.duration_since(m).ok())
                .is_some_and(|elapsed| elapsed > age);
            if is_work && metadata.is_dir() && old {
                // remove_dir_all never follows symbolic links.
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_and_removes_work_folders() {
        let tmp = TempDir::new().unwrap();
        let cache = Cache::new(tmp.path().join("motif"));
        let work = cache.work_dir().unwrap();
        assert!(work.path().starts_with(cache.root()));
        let mode = fs::metadata(cache.root()).unwrap().permissions();
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(&mode) & 0o777,
            0o700
        );
        let path = work.path().to_owned();
        drop(work);
        assert!(!path.exists());
    }

    #[test]
    fn sweeps_only_old_work_folders() {
        let tmp = TempDir::new().unwrap();
        let cache = Cache::new(tmp.path());
        fs::create_dir(tmp.path().join("fetch-old")).unwrap();
        fs::create_dir(tmp.path().join("keep")).unwrap();
        fs::write(tmp.path().join("catalog.json"), "[]").unwrap();
        cache.sweep(Duration::from_secs(3600));
        assert!(tmp.path().join("fetch-old").exists());
        std::thread::sleep(Duration::from_millis(20));
        cache.sweep(Duration::from_millis(1));
        assert!(!tmp.path().join("fetch-old").exists());
        assert!(tmp.path().join("keep").exists());
        assert!(tmp.path().join("catalog.json").exists());
    }
}
