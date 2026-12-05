//! Fetching theme repositories.
//!
//! [`fetch`] makes a shallow clone of a repository into motif's cache and
//! writes out its files, checked, for a source to read. Everything in a
//! repository is a stranger's data, so the clone is hardened against running
//! code or reaching anything but the host named:
//!
//! - only `https://` addresses with a plain host and path are accepted (see
//!   [`Remote`]);
//! - git runs with a cleared environment, no system or global configuration,
//!   no hooks, no credential prompts, no Git LFS, no submodules and only the
//!   `https` transport, and it checks every object it receives;
//! - the clone is bare and shallow, so git never checks out a working tree;
//!   motif writes each regular file itself after checking its path, and
//!   treats symbolic links and submodules as absent;
//! - the clone's size, the number of files, each file's size, their total
//!   and the time taken are capped (see [`Limits`]);
//! - the written files are checked again with [`check_tree`] before anything
//!   reads them.
//!
//! The work folder is removed when the [`Checkout`] is dropped, and on any
//! failure. A folder left behind by a process that was killed is removed by
//! the next fetch once it is an hour old, so the cache holds at most one
//! capped clone per running motif.

mod git;
mod remote;
mod tree;

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tempfile::TempDir;

pub use remote::{Remote, RemoteError};
pub use tree::{PathError, TreeError, TreeSummary, check_path, check_tree};

use crate::cache::Cache;
use crate::file::ReadError;
use crate::source::{self, LoadError, Loaded};

/// Caps on what a fetch downloads and writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// The most files a repository may have.
    pub max_files: usize,
    /// The largest file written, in bytes. Larger files are left out.
    pub max_file_bytes: u64,
    /// The largest total size of the files written, in bytes.
    pub max_total_bytes: u64,
    /// The largest size of the clone itself, in bytes.
    pub max_repo_bytes: u64,
    /// The most components a path may have.
    pub max_depth: usize,
    /// The longest path, in bytes.
    pub max_path_len: usize,
    /// The longest a single git command may run.
    pub timeout: Duration,
}

impl Default for Limits {
    /// Returns limits that fit every theme in the Omarchy catalog with room
    /// to spare: the largest wallpaper there is about 50 MB, and the largest
    /// theme, videos included, about 280 MB.
    fn default() -> Self {
        Self {
            max_files: 5000,
            max_file_bytes: crate::wallpaper::MAX_IMAGE_BYTES,
            max_total_bytes: 512 * 1024 * 1024,
            max_repo_bytes: 640 * 1024 * 1024,
            max_depth: 16,
            max_path_len: 1024,
            timeout: Duration::from_secs(300),
        }
    }
}

/// A file of the repository that was not written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    /// The path in the repository.
    pub path: String,
    /// Why it was left out.
    pub reason: SkipReason,
}

impl fmt::Display for Skipped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.reason)
    }
}

/// Why a file of a repository was not written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SkipReason {
    /// It is a symbolic link, which motif never follows.
    Symlink,
    /// It is a submodule, which motif never fetches.
    Submodule,
    /// It is larger than [`Limits::max_file_bytes`].
    TooLarge,
}

impl fmt::Display for SkipReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Symlink => "left out because it is a symbolic link",
            Self::Submodule => "left out because it is a submodule",
            Self::TooLarge => "left out because it is too large",
        })
    }
}

/// The error returned when a repository cannot be fetched.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum FetchError {
    /// git is not installed.
    #[error("git is not installed")]
    NoGit,
    /// motif's cache folder could not be prepared.
    #[error("cannot prepare the cache folder {}", path.display())]
    Cache {
        /// The folder.
        path: PathBuf,
        /// The underlying error.
        #[source]
        source: io::Error,
    },
    /// A git command failed.
    #[error("git {step} failed: {message}")]
    Git {
        /// The git command.
        step: &'static str,
        /// The last line git printed.
        message: String,
    },
    /// git printed something motif does not understand.
    #[error("git {step} printed something motif does not understand")]
    Unexpected {
        /// The git command.
        step: &'static str,
    },
    /// A git command ran past the time limit.
    #[error("git took longer than {seconds} seconds")]
    Timeout {
        /// The limit.
        seconds: u64,
    },
    /// The clone grew past the size limit.
    #[error("the repository is larger than {limit} bytes")]
    RepoTooLarge {
        /// The limit.
        limit: u64,
    },
    /// The repository has more files than the limit.
    #[error("the repository has more than {limit} files")]
    TooManyFiles {
        /// The limit.
        limit: usize,
    },
    /// The repository's files add up to more than the limit.
    #[error("the repository's files add up to more than {limit} bytes")]
    TooLarge {
        /// The limit.
        limit: u64,
    },
    /// A path in the repository is not a plain relative path.
    #[error("the repository has an unsafe path {path:?}: it {kind}")]
    UnsafePath {
        /// The path, with bytes that are not UTF-8 replaced.
        path: String,
        /// What is wrong with it.
        kind: PathError,
    },
    /// The written files failed a check.
    #[error("the fetched files failed a check")]
    Tree(#[from] TreeError),
    /// A file or folder could not be written.
    #[error("cannot write {}", path.display())]
    Io {
        /// The file or folder.
        path: PathBuf,
        /// The underlying error.
        #[source]
        source: io::Error,
    },
}

/// A fetched repository's files, removed when this is dropped.
#[derive(Debug)]
pub struct Checkout {
    // Held for its drop, which removes the folder.
    #[allow(dead_code, reason = "read only by tests")]
    work: TempDir,
    dir: PathBuf,
    remote: Remote,
    commit: String,
    skipped: Vec<Skipped>,
}

impl Checkout {
    /// Returns a checkout of files motif wrote itself into `dir`, under the
    /// work folder `work`, as the repository `remote` holds them at
    /// `commit`.
    pub(crate) fn from_parts(
        work: TempDir,
        dir: PathBuf,
        remote: Remote,
        commit: String,
        skipped: Vec<Skipped>,
    ) -> Self {
        Self {
            work,
            dir,
            remote,
            commit,
            skipped,
        }
    }

    /// Returns the folder holding the repository's files. It is named after
    /// the repository, so a theme read from it is named as Omarchy names it.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Returns the repository's address.
    #[must_use]
    pub fn remote(&self) -> &Remote {
        &self.remote
    }

    /// Returns the commit that was fetched.
    #[must_use]
    pub fn commit(&self) -> &str {
        &self.commit
    }

    /// Returns the files that were left out.
    #[must_use]
    pub fn skipped(&self) -> &[Skipped] {
        &self.skipped
    }

    /// Reads the theme, recording the repository and commit as its
    /// provenance. Errors and warnings name files as [`name`](Self::name)
    /// does, never by their place in the cache.
    ///
    /// # Errors
    ///
    /// Returns a [`LoadError`] as [`source::load`] does.
    pub fn load(&self) -> Result<Loaded, LoadError> {
        let mut loaded = source::load(&self.dir).map_err(|err| self.rename_error(err))?;
        let provenance = &mut loaded.theme.provenance;
        provenance.url = Some(self.remote.as_str().to_owned());
        provenance.commit = Some(self.commit.clone());
        provenance.path = None;
        for warning in &mut loaded.warnings {
            warning.path = self.name(&warning.path);
        }
        Ok(loaded)
    }

    /// Returns the name to show for a path under [`dir`](Self::dir): its
    /// URL in the repository, such as
    /// `https://github.com/owner/repo/colors.toml`, or the repository's URL
    /// for the folder itself. The folder is removed when the checkout is
    /// dropped, so a message that outlives it must not name it. Other paths
    /// are returned unchanged.
    #[must_use]
    pub fn name(&self, path: &Path) -> PathBuf {
        match path.strip_prefix(&self.dir) {
            Ok(relative) if relative.as_os_str().is_empty() => PathBuf::from(self.remote.as_str()),
            Ok(relative) => PathBuf::from(format!("{}/{}", self.remote, relative.display())),
            Err(_) => path.to_owned(),
        }
    }

    fn rename_error(&self, err: LoadError) -> LoadError {
        let name = |path: PathBuf| self.name(&path);
        match err {
            LoadError::Read(read) => LoadError::Read(match read {
                ReadError::Symlink { path } => ReadError::Symlink { path: name(path) },
                ReadError::NotAFile { path } => ReadError::NotAFile { path: name(path) },
                ReadError::TooLarge { path, limit } => ReadError::TooLarge {
                    path: name(path),
                    limit,
                },
                ReadError::Io { path, source } => ReadError::Io {
                    path: name(path),
                    source,
                },
            }),
            LoadError::Unrecognized { path } => LoadError::Unrecognized { path: name(path) },
            LoadError::Omarchy { path, source } => LoadError::Omarchy {
                path: name(path),
                source,
            },
            LoadError::OmarchyAlacritty { path, source } => LoadError::OmarchyAlacritty {
                path: name(path),
                source,
            },
            LoadError::UnrecognizedFile { path } => {
                LoadError::UnrecognizedFile { path: name(path) }
            }
            LoadError::Scheme { path, source } => LoadError::Scheme {
                path: name(path),
                source,
            },
            LoadError::SeveralSchemes { path, files } => LoadError::SeveralSchemes {
                path: name(path),
                files,
            },
            LoadError::Unnamed { path } => LoadError::Unnamed { path: name(path) },
        }
    }

    /// Returns the work folder, for tests that check what was written.
    #[cfg(test)]
    fn work(&self) -> &Path {
        self.work.path()
    }
}

/// Fetches the default branch of `remote` into a new folder in `cache`.
///
/// # Errors
///
/// Returns a [`FetchError`] if git fails or the repository breaks a limit or
/// a rule. Nothing fetched is left in the cache.
pub fn fetch(remote: &Remote, cache: &Cache, limits: &Limits) -> Result<Checkout, FetchError> {
    let work = cache.work_dir().map_err(|source| FetchError::Cache {
        path: cache.root().to_owned(),
        source,
    })?;
    let git = git::Git::new(work.path(), remote, limits);
    git.clone(remote)?;
    let commit = git.head()?;
    let tree = work.path().join("tree");
    fs::create_dir(&tree).map_err(|source| FetchError::Io {
        path: tree.clone(),
        source,
    })?;
    let dir = tree.join(remote.name());
    let skipped = git.extract(&commit, &dir)?;
    check_tree(&dir, limits)?;

    // Only the files are needed from here on.
    let clone = work.path().join("git");
    fs::remove_dir_all(&clone).map_err(|source| FetchError::Io {
        path: clone,
        source,
    })?;
    Ok(Checkout {
        work,
        dir,
        remote: remote.clone(),
        commit,
        skipped,
    })
}

/// Returns the commit the default branch of `remote` points at, asking the
/// host without cloning. Comparing it with the commit of an earlier fetch
/// tells whether the repository changed since.
///
/// git runs as [`fetch`] runs it, under `limits`' timeout.
///
/// # Errors
///
/// Returns a [`FetchError`] if git fails or prints something unexpected.
pub fn head(remote: &Remote, cache: &Cache, limits: &Limits) -> Result<String, FetchError> {
    let work = cache.work_dir().map_err(|source| FetchError::Cache {
        path: cache.root().to_owned(),
        source,
    })?;
    git::Git::new(work.path(), remote, limits).remote_head(remote)
}

#[cfg(test)]
mod tests;
