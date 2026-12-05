//! Repositories fetched once and kept in motif's cache.
//!
//! Some collections of themes live in one repository: tinted-theming's
//! schemes, or the themes Omarchy ships. A [`Kept`] repository is fetched
//! with every safeguard of [`fetch`](crate::fetch::fetch) the first time it
//! is wanted, and the part of it that is needed is kept in the cache, so
//! later runs read it without the network until it is refreshed. The kept
//! copy is replaced whole: a reader sees the old files or the new ones,
//! never a mix.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::cache::Cache;
use crate::fetch::{self, FetchError, Limits, Remote};

/// The folder in the cache that kept repositories live in.
const FOLDER: &str = "sources";

/// The file that records the commit a kept copy was fetched at.
const COMMIT: &str = "commit";

/// The file that records the repository a kept copy was fetched from.
const REMOTE: &str = "remote";

/// The folder that holds a kept copy's files.
const FILES: &str = "files";

/// A repository kept in the cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    /// The name of its folder in the cache, such as `tinted-schemes`.
    pub name: &'static str,
    /// Where it is fetched from.
    pub remote: Remote,
    /// The folder of the repository to keep, or all of it.
    pub subdir: Option<&'static str>,
    /// The limits of the fetch.
    pub limits: Limits,
}

/// A kept copy, ready to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copy {
    /// The folder holding the kept files.
    pub dir: PathBuf,
    /// The commit they were fetched at.
    pub commit: String,
}

/// The error returned when a repository cannot be kept.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum KeepError {
    /// The repository could not be fetched.
    #[error("cannot fetch {remote}")]
    Fetch {
        /// The repository.
        remote: Remote,
        /// The underlying error.
        #[source]
        source: FetchError,
    },
    /// The repository has no folder by the name to keep.
    #[error("{remote} has no folder {subdir}")]
    NoFolder {
        /// The repository.
        remote: Remote,
        /// The folder.
        subdir: String,
    },
    /// The cache could not be written.
    #[error("cannot write {}", path.display())]
    Io {
        /// The file or folder.
        path: PathBuf,
        /// The underlying error.
        #[source]
        source: io::Error,
    },
}

impl Kept {
    /// tinted-theming's Base16 and Base24 schemes, about 650 small files.
    #[must_use]
    pub fn tinted_schemes() -> Self {
        Self {
            name: "tinted-schemes",
            remote: remote("https://github.com/tinted-theming/schemes"),
            subdir: None,
            limits: Limits {
                max_files: 2000,
                max_file_bytes: 1024 * 1024,
                max_total_bytes: 64 * 1024 * 1024,
                max_repo_bytes: 64 * 1024 * 1024,
                timeout: Duration::from_secs(120),
                ..Limits::default()
            },
        }
    }

    /// The themes Omarchy ships, in the `themes` folder of its repository.
    ///
    /// The repository holds about 6000 files and 60 MB, nearly all of them
    /// besides the themes; files over 1 MiB, of which there are few, are not
    /// downloaded.
    #[must_use]
    pub fn omarchy_themes() -> Self {
        Self {
            name: "omarchy-themes",
            remote: remote("https://github.com/omacom/omarchy"),
            subdir: Some("themes"),
            limits: Limits {
                max_files: 12_000,
                max_file_bytes: 1024 * 1024,
                max_total_bytes: 256 * 1024 * 1024,
                max_repo_bytes: 256 * 1024 * 1024,
                timeout: Duration::from_secs(300),
                ..Limits::default()
            },
        }
    }

    /// Returns the kept copy, fetching it first if there is none, if it is
    /// incomplete, or if `refresh` is set.
    ///
    /// # Errors
    ///
    /// Returns a [`KeepError`] if the fetch fails, the folder to keep is
    /// missing, or the cache cannot be written.
    pub fn get(&self, cache: &Cache, refresh: bool) -> Result<Copy, KeepError> {
        let root = cache.root().join(FOLDER);
        let home = root.join(self.name);
        if !refresh && let Some(copy) = read_copy(&home, &self.remote) {
            return Ok(copy);
        }
        let fetch_error = |source| KeepError::Fetch {
            remote: self.remote.clone(),
            source,
        };
        let checkout = fetch::fetch(&self.remote, cache, &self.limits).map_err(fetch_error)?;
        let files = match self.subdir {
            Some(subdir) => checkout.dir().join(subdir),
            None => checkout.dir().to_owned(),
        };
        // The fetch writes only regular files and folders.
        if !files.is_dir() {
            return Err(KeepError::NoFolder {
                remote: self.remote.clone(),
                subdir: self.subdir.unwrap_or_default().to_owned(),
            });
        }

        let io_error = |path: &Path| {
            let path = path.to_owned();
            move |source| KeepError::Io { path, source }
        };
        fs::create_dir_all(&root).map_err(io_error(&root))?;
        let staging = tempfile::Builder::new()
            .prefix(&format!("{}.new-", self.name))
            .tempdir_in(&root)
            .map_err(io_error(&root))?;
        let commit = staging.path().join(COMMIT);
        fs::write(&commit, format!("{}\n", checkout.commit())).map_err(io_error(&commit))?;
        let remote = staging.path().join(REMOTE);
        fs::write(&remote, format!("{}\n", self.remote)).map_err(io_error(&remote))?;
        let kept = staging.path().join(FILES);
        fs::rename(&files, &kept).map_err(io_error(&kept))?;

        // Move the old copy aside, put the new one in its place, then
        // remove the old one.
        let old = tempfile::Builder::new()
            .prefix(&format!("{}.old-", self.name))
            .tempdir_in(&root)
            .map_err(io_error(&root))?;
        match fs::rename(&home, old.path().join(self.name)) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(io_error(&home)(err)),
        }
        let staged = staging.keep();
        fs::rename(&staged, &home).map_err(io_error(&home))?;
        drop(old);
        Ok(Copy {
            dir: home.join(FILES),
            commit: checkout.commit().to_owned(),
        })
    }
}

/// Where a theme read from a kept copy came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    /// The repository.
    pub remote: Remote,
    /// The commit the copy was fetched at.
    pub commit: String,
    /// The path in the repository, such as `themes/nord`, or empty for
    /// the repository itself.
    pub path: String,
}

impl Origin {
    /// Returns the address of the file or folder on its host's website, at
    /// the commit, for a repository on GitHub; otherwise the repository's
    /// address.
    #[must_use]
    pub fn web_url(&self, is_file: bool) -> String {
        let url = self.remote.as_str();
        if self.path.is_empty() || !url.starts_with("https://github.com/") {
            return url.to_owned();
        }
        let kind = if is_file { "blob" } else { "tree" };
        format!("{url}/{kind}/{}/{}", self.commit, self.path)
    }
}

/// Returns the repository and commit of the kept copy `path` lies in, or
/// `None` if it lies in none.
///
/// A kept copy is recognized by its layout in the cache: `path` is under a
/// `files` folder whose parent, in a `sources` folder, records a valid
/// commit and repository.
#[must_use]
pub fn origin(path: &Path) -> Option<Origin> {
    let path = fs::canonicalize(path).ok()?;
    let files = path.ancestors().find(|a| {
        a.file_name().is_some_and(|n| n == FILES)
            && a.parent()
                .and_then(Path::parent)
                .and_then(Path::file_name)
                .is_some_and(|n| n == FOLDER)
    })?;
    let home = files.parent()?;
    let remote = fs::read_to_string(home.join(REMOTE)).ok()?;
    let remote = Remote::parse(remote.trim()).ok()?;
    let copy = read_copy(home, &remote)?;
    let subdir = home
        .file_name()
        .and_then(|name| KNOWN.iter().map(|kept| kept()).find(|k| name == k.name))
        .and_then(|kept| kept.subdir);
    let inside = path.strip_prefix(files).ok()?.to_str()?;
    let path = [subdir.unwrap_or_default(), inside]
        .iter()
        .filter(|part| !part.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join("/");
    Some(Origin {
        remote,
        commit: copy.commit,
        path,
    })
}

/// The repositories motif keeps.
const KNOWN: [fn() -> Kept; 2] = [Kept::tinted_schemes, Kept::omarchy_themes];

fn remote(url: &str) -> Remote {
    // The addresses above are constants that parse.
    Remote::parse(url).unwrap_or_else(|err| unreachable!("{url}: {err}"))
}

/// Reads the kept copy of `remote`, or returns `None` if it is missing,
/// incomplete or of another repository.
fn read_copy(home: &Path, remote: &Remote) -> Option<Copy> {
    let recorded = fs::read_to_string(home.join(REMOTE)).ok()?;
    if recorded.trim() != remote.as_str() {
        return None;
    }
    let commit = fs::read_to_string(home.join(COMMIT)).ok()?;
    let commit = commit.trim();
    let valid = commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit());
    let dir = home.join(FILES);
    let is_dir = fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir());
    (valid && is_dir).then(|| Copy {
        dir,
        commit: commit.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_addresses_parse() {
        assert_eq!(Kept::tinted_schemes().remote.name(), "schemes");
        assert_eq!(Kept::omarchy_themes().subdir, Some("themes"));
    }

    /// Runs git in `dir` with no configuration but an author.
    fn git(dir: &Path, args: &[&str]) {
        let status = std::process::Command::new("git")
            .current_dir(dir)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
            ])
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }

    #[test]
    fn keeps_a_folder_of_a_repository_until_refreshed() {
        let tmp = tempfile::TempDir::new().unwrap();
        let repo = tmp.path().join("repo");
        fs::create_dir_all(repo.join("themes/a")).unwrap();
        fs::write(repo.join("themes/a/colors.toml"), "one").unwrap();
        fs::write(repo.join("README"), "not kept").unwrap();
        git(&repo, &["init", "-q"]);
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-qm", "one"]);

        let kept = Kept {
            name: "test",
            remote: Remote::local_for_tests(&repo),
            subdir: Some("themes"),
            limits: Limits::default(),
        };
        let cache = Cache::new(tmp.path().join("cache"));
        let first = kept.get(&cache, false).unwrap();
        assert_eq!(
            fs::read_to_string(first.dir.join("a/colors.toml")).unwrap(),
            "one"
        );
        assert!(!first.dir.join("README").exists());
        assert_eq!(
            fs::read_to_string(first.dir.parent().unwrap().join(REMOTE)).unwrap(),
            format!("{}\n", kept.remote)
        );

        // A later run reads the kept copy without fetching.
        fs::write(repo.join("themes/a/colors.toml"), "two").unwrap();
        git(&repo, &["commit", "-qam", "two"]);
        assert_eq!(kept.get(&cache, false).unwrap(), first);

        let second = kept.get(&cache, true).unwrap();
        assert_ne!(second.commit, first.commit);
        assert_eq!(
            fs::read_to_string(second.dir.join("a/colors.toml")).unwrap(),
            "two"
        );
        // Nothing is left behind but the copy and the fetch's leftovers.
        let names: Vec<String> = fs::read_dir(cache.root().join(FOLDER))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["test"]);

        let missing = Kept {
            subdir: Some("nowhere"),
            ..kept
        };
        assert!(matches!(
            missing.get(&cache, true),
            Err(KeepError::NoFolder { .. })
        ));
    }

    #[test]
    fn finds_the_origin_of_a_path_in_a_kept_copy() {
        let tmp = tempfile::TempDir::new().unwrap();
        let home = tmp.path().join(FOLDER).join("test");
        fs::create_dir_all(home.join(FILES).join("a")).unwrap();
        let commit = "0123456789abcdef0123456789abcdef01234567";
        fs::write(home.join(COMMIT), format!("{commit}\n")).unwrap();
        assert_eq!(origin(&home.join(FILES).join("a")), None);
        fs::write(home.join(REMOTE), "https://github.com/a/b\n").unwrap();
        let found = origin(&home.join(FILES).join("a")).unwrap();
        assert_eq!(found.remote.as_str(), "https://github.com/a/b");
        assert_eq!(found.commit, commit);
        assert_eq!(found.path, "a");
        assert_eq!(
            found.web_url(false),
            format!("https://github.com/a/b/tree/{commit}/a")
        );
        assert_eq!(origin(&home.join(FILES)).unwrap().path, "");

        // A theme in the copy of Omarchy's themes folder lies in that
        // folder of the repository.
        let omarchy = tmp.path().join(FOLDER).join("omarchy-themes");
        fs::create_dir_all(omarchy.join(FILES).join("nord")).unwrap();
        fs::write(omarchy.join(COMMIT), format!("{commit}\n")).unwrap();
        fs::write(omarchy.join(REMOTE), "https://github.com/omacom/omarchy\n").unwrap();
        let nord = origin(&omarchy.join(FILES).join("nord")).unwrap();
        assert_eq!(nord.path, "themes/nord");
        assert_eq!(
            nord.web_url(false),
            format!("https://github.com/omacom/omarchy/tree/{commit}/themes/nord")
        );
        assert_eq!(origin(tmp.path()), None);
        fs::write(home.join(REMOTE), "http://insecure/a\n").unwrap();
        assert_eq!(origin(&home.join(FILES).join("a")), None);
    }

    #[test]
    fn reads_only_a_complete_copy() {
        let tmp = tempfile::TempDir::new().unwrap();
        let home = tmp.path();
        let remote = super::remote("https://github.com/a/b");
        assert_eq!(read_copy(home, &remote), None);
        fs::create_dir(home.join(FILES)).unwrap();
        fs::write(home.join(COMMIT), "not a commit\n").unwrap();
        fs::write(home.join(REMOTE), "https://github.com/a/b\n").unwrap();
        assert_eq!(read_copy(home, &remote), None);
        let commit = "0123456789abcdef0123456789abcdef01234567";
        fs::write(home.join(COMMIT), format!("{commit}\n")).unwrap();
        // A copy of another repository, or one kept before the repository
        // was recorded, is fetched again.
        assert_eq!(
            read_copy(home, &super::remote("https://github.com/a/c")),
            None
        );
        fs::remove_file(home.join(REMOTE)).unwrap();
        assert_eq!(read_copy(home, &remote), None);
        fs::write(home.join(REMOTE), "https://github.com/a/b\n").unwrap();
        assert_eq!(
            read_copy(home, &remote),
            Some(Copy {
                dir: home.join(FILES),
                commit: commit.to_owned(),
            })
        );
    }
}
