//! Reading a listed theme to show it, downloading as little as possible.
//!
//! [`read`] reads a theme's colors and lists its pictures: its wallpapers
//! and the author's screenshot. A repository is fetched as
//! [`fetch`](crate::fetch::fetch) does, with every safeguard, but under
//! [`PEEK_LIMITS`], which leave out the large files that make up most of a
//! theme: its wallpapers. [`Read::picture`] then gets one picture when it is
//! wanted, from the files fetched or downloaded on its own from the commit
//! that was fetched, and checks it as `motif import` checks a wallpaper.
//!
//! A fetched theme's small files can be kept as a [`Snapshot`], from which
//! [`restore`] reads the theme again without the network.
//! [`fetch::head`] tells whether the repository has
//! moved on since.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::cache::Cache;
use crate::fetch::{self, Checkout, FetchError, Limits, Remote, SkipReason};
use crate::file::{self, ReadError};
use crate::http::{self, HttpError};
use crate::listing::Location;
use crate::source::{self, LoadError, Loaded};
use crate::wallpaper::{self, Format, MAX_IMAGE_BYTES, MAX_SIDE, Reason, Rejected};

/// The limits of a fetch for [`read`]: files larger than 512 KiB, which are
/// almost always images, are not downloaded, and the clone may take a
/// minute at most.
pub const PEEK_LIMITS: Limits = Limits {
    max_files: 5000,
    max_file_bytes: 512 * 1024,
    max_total_bytes: 64 * 1024 * 1024,
    max_repo_bytes: 96 * 1024 * 1024,
    max_depth: 16,
    max_path_len: 1024,
    timeout: Duration::from_secs(60),
};

/// The names of the author's screenshot, in the order they are looked for.
pub const SCREENSHOTS: [&str; 3] = ["preview.png", "preview.jpg", "preview.jpeg"];

/// How much of a wallpaper [`probe`] downloads to read its dimensions.
const PROBE_BYTES: u64 = 64 * 1024;

/// The most files a [`Snapshot`] holds.
const SNAPSHOT_FILES: usize = 64;

/// The largest file a [`Snapshot`] holds, in bytes.
const SNAPSHOT_FILE_BYTES: usize = 256 * 1024;

/// The most bytes of files a [`Snapshot`] holds in all.
const SNAPSHOT_BYTES: usize = 1024 * 1024;

/// The largest [`Snapshot`] read back, in bytes.
pub const MAX_SNAPSHOT_SIZE: u64 = 2 * 1024 * 1024;

/// The format of a [`Snapshot`]; one of another format is not read.
const SNAPSHOT_VERSION: u32 = 1;

/// A theme read to be shown, with its pictures listed but not yet read.
#[derive(Debug)]
pub struct Read {
    /// The theme and the problems found reading it.
    pub loaded: Loaded,
    /// The theme's wallpapers, sorted by name. The first is the one a
    /// preview is drawn over.
    pub wallpapers: Vec<Listed>,
    /// Files of the theme's wallpaper folder that are not offered, each
    /// with the reason.
    pub rejected: Vec<String>,
    /// The path in the theme of the author's screenshot, if it has one.
    pub screenshot: Option<String>,
    /// Files of the repository left out because they are symbolic links or
    /// submodules, which motif never follows.
    pub skipped: Vec<String>,
    files: Files,
}

/// Where a theme's pictures are read from.
#[derive(Debug)]
enum Files {
    /// A theme folder on this machine.
    Folder(PathBuf),
    /// A theme file, which has no pictures.
    None,
    /// A repository's files, of which the large ones were left out.
    Fetched(Checkout),
}

/// A picture a theme lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listed {
    /// The path in the theme, such as `backgrounds/1-sea.jpg`.
    pub name: String,
    /// The file's size in bytes, if it is known without downloading it.
    pub bytes: Option<u64>,
    /// The width and height in pixels, if they are known.
    pub size: Option<(u32, u32)>,
}

impl Listed {
    /// Returns the file name, without the folder.
    #[must_use]
    pub fn file_name(&self) -> &str {
        self.name.rsplit('/').next().unwrap_or(&self.name)
    }
}

/// An image file of a theme, checked but not decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// The file's path in the theme, such as `backgrounds/1-sea.jpg`.
    pub name: String,
    /// The image format.
    pub format: Format,
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
    /// The file's contents.
    pub bytes: Vec<u8>,
}

/// What it takes to read a fetched theme again without the network: the
/// repository and commit, the theme's small files, and what [`read`] found
/// out about its pictures.
///
/// A snapshot read back from storage is as untrusted as the repository it
/// came from: [`Snapshot::from_json`] checks every part of it, and
/// [`restore`] writes its files only after checking their paths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    version: u32,
    remote: String,
    commit: String,
    /// The theme's files other than pictures, by path.
    files: Vec<(String, String)>,
    wallpapers: Vec<Listed>,
    rejected: Vec<String>,
    screenshot: Option<String>,
    skipped: Vec<String>,
}

/// The error returned when a theme cannot be read.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PeekError {
    /// The repository could not be fetched.
    #[error("cannot fetch {remote}")]
    Fetch {
        /// The repository.
        remote: Remote,
        /// The underlying error.
        #[source]
        source: FetchError,
    },
    /// The theme could not be read.
    #[error(transparent)]
    Load(#[from] LoadError),
    /// The theme's wallpaper folder could not be listed.
    #[error(transparent)]
    Scan(#[from] wallpaper::WallpaperError),
    /// A snapshot could not be read or written back.
    #[error("a saved copy of the theme is unusable: {0}")]
    Snapshot(String),
}

/// The error returned when a picture of a theme cannot be had.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PictureError {
    /// The file could not be read.
    #[error(transparent)]
    Read(#[from] ReadError),
    /// The file could not be downloaded.
    #[error("cannot download {url}")]
    Download {
        /// Where it was downloaded from.
        url: String,
        /// The underlying error.
        #[source]
        source: HttpError,
    },
    /// The file failed a check.
    #[error("{name} {reason}")]
    Check {
        /// The file's path in the theme.
        name: String,
        /// The check it failed.
        reason: Reason,
    },
    /// The file was too large to fetch with the theme, and its host offers
    /// no way to download one file.
    #[error("{name} is too large to fetch on its own from {remote}")]
    Unreachable {
        /// The file's path in the theme.
        name: String,
        /// The repository.
        remote: Remote,
    },
    /// The theme lists no picture by that name.
    #[error("the theme has no picture {name}")]
    Unknown {
        /// The name asked for.
        name: String,
    },
}

/// Reads the theme at `location` and lists its pictures. A repository is
/// fetched into `cache`, and removed again when the [`Read`] is dropped.
///
/// # Errors
///
/// Returns a [`PeekError`] if the theme cannot be fetched or read.
pub fn read(location: &Location, cache: &Cache) -> Result<Read, PeekError> {
    match location {
        Location::Folder(dir) => {
            let loaded = source::load(dir)?;
            let scan = wallpaper::scan(dir)?;
            Ok(Read {
                loaded,
                wallpapers: scan
                    .images
                    .iter()
                    .map(|image| Listed {
                        name: format!("{}/{}", wallpaper::FOLDER, image.name),
                        bytes: Some(image.bytes),
                        size: Some((image.width, image.height)),
                    })
                    .collect(),
                rejected: scan.rejected.iter().map(ToString::to_string).collect(),
                screenshot: screenshot_name(dir, &[]).map_err(LoadError::Read)?,
                skipped: Vec::new(),
                files: Files::Folder(dir.clone()),
            })
        }
        Location::File(path) => Ok(Read {
            loaded: source::load_path(path)?,
            wallpapers: Vec::new(),
            rejected: Vec::new(),
            screenshot: None,
            skipped: Vec::new(),
            files: Files::None,
        }),
        Location::Remote(remote) => {
            let checkout =
                fetch::fetch(remote, cache, &PEEK_LIMITS).map_err(|source| PeekError::Fetch {
                    remote: remote.clone(),
                    source,
                })?;
            read_checkout(checkout)
        }
    }
}

fn read_checkout(checkout: Checkout) -> Result<Read, PeekError> {
    let loaded = checkout.load()?;
    let large: Vec<&str> = checkout
        .skipped()
        .iter()
        .filter(|s| s.reason == SkipReason::TooLarge)
        .map(|s| s.path.as_str())
        .collect();
    let scan = if checkout.dir().is_dir() {
        wallpaper::scan(checkout.dir())?
    } else {
        wallpaper::Scan::default()
    };
    let prefix = format!("{}/", wallpaper::FOLDER);
    let mut wallpapers: Vec<Listed> = scan
        .images
        .iter()
        .map(|image| Listed {
            name: format!("{prefix}{}", image.name),
            bytes: Some(image.bytes),
            size: Some((image.width, image.height)),
        })
        .collect();
    let mut rejected: Vec<String> = scan.rejected.iter().map(ToString::to_string).collect();
    for path in &large {
        let Some(name) = path.strip_prefix(&prefix) else {
            continue;
        };
        if name.contains('/') || name.starts_with('.') {
            continue;
        }
        match wallpaper::check_name(name) {
            Ok(_) => wallpapers.push(Listed {
                name: (*path).to_owned(),
                bytes: None,
                size: None,
            }),
            Err(reason) => rejected.push(
                Rejected {
                    name: name.to_owned(),
                    reason,
                }
                .to_string(),
            ),
        }
    }
    wallpapers.sort_by(|a, b| a.name.cmp(&b.name));
    let screenshot = screenshot_name(checkout.dir(), &large).map_err(LoadError::Read)?;
    let skipped = checkout
        .skipped()
        .iter()
        .filter(|s| s.reason != SkipReason::TooLarge)
        .map(ToString::to_string)
        .collect();
    Ok(Read {
        loaded,
        wallpapers,
        rejected,
        screenshot,
        skipped,
        files: Files::Fetched(checkout),
    })
}

impl Read {
    /// Returns the repository and commit the theme was fetched at, if it
    /// was fetched.
    #[must_use]
    pub fn origin(&self) -> Option<(&Remote, &str)> {
        match &self.files {
            Files::Fetched(checkout) => Some((checkout.remote(), checkout.commit())),
            _ => None,
        }
    }

    /// Reads and checks the theme's picture `name`, one of its
    /// [`wallpapers`](Self::wallpapers) or its
    /// [`screenshot`](Self::screenshot). A picture left out of a fetch is
    /// downloaded on its own from the commit that was fetched.
    ///
    /// # Errors
    ///
    /// Returns a [`PictureError`] if the theme lists no such picture, or it
    /// cannot be read, downloaded or checked.
    pub fn picture(&self, name: &str) -> Result<Picture, PictureError> {
        let listed = self.wallpapers.iter().any(|w| w.name == name)
            || self.screenshot.as_deref() == Some(name);
        if !listed {
            return Err(PictureError::Unknown {
                name: name.to_owned(),
            });
        }
        match &self.files {
            Files::Folder(dir) => read_file(dir, name),
            Files::None => Err(PictureError::Unknown {
                name: name.to_owned(),
            }),
            Files::Fetched(checkout) => {
                let path = checkout.dir().join(name);
                if file::is_regular_file(&path)? {
                    read_file(checkout.dir(), name)
                } else {
                    download(checkout.remote(), checkout.commit(), name)
                }
            }
        }
    }

    /// Returns a snapshot to read the theme again from without the
    /// network, or `None` if it was not fetched or its files are too many
    /// or too large to keep.
    #[must_use]
    pub fn snapshot(&self) -> Option<Snapshot> {
        let Files::Fetched(checkout) = &self.files else {
            return None;
        };
        let mut files = Vec::new();
        let mut total = 0;
        let mut pending = vec![checkout.dir().to_owned()];
        while let Some(dir) = pending.pop() {
            for entry in fs::read_dir(&dir).ok()? {
                let path = entry.ok()?.path();
                let metadata = fs::symlink_metadata(&path).ok()?;
                let relative = path.strip_prefix(checkout.dir()).ok()?.to_str()?.to_owned();
                if metadata.is_dir() {
                    if relative != wallpaper::FOLDER {
                        pending.push(path);
                    }
                    continue;
                }
                let is_picture = Path::new(&relative)
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| Format::from_extension(e).is_some());
                if is_picture {
                    continue;
                }
                let text = String::from_utf8(fs::read(&path).ok()?).ok()?;
                total += text.len();
                if files.len() == SNAPSHOT_FILES
                    || text.len() > SNAPSHOT_FILE_BYTES
                    || total > SNAPSHOT_BYTES
                {
                    return None;
                }
                files.push((relative, text));
            }
        }
        files.sort();
        Some(Snapshot {
            version: SNAPSHOT_VERSION,
            remote: checkout.remote().as_str().to_owned(),
            commit: checkout.commit().to_owned(),
            files,
            wallpapers: self.wallpapers.clone(),
            rejected: self.rejected.clone(),
            screenshot: self.screenshot.clone(),
            skipped: self.skipped.clone(),
        })
    }
}

impl Snapshot {
    /// Returns the commit the snapshot was taken at.
    #[must_use]
    pub fn commit(&self) -> &str {
        &self.commit
    }

    /// Returns the repository the snapshot was taken of.
    #[must_use]
    pub fn remote(&self) -> &str {
        &self.remote
    }

    /// Returns the snapshot as JSON, to store.
    #[must_use]
    pub fn to_json(&self) -> Vec<u8> {
        // A snapshot holds only strings, numbers and lists.
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// Reads a snapshot stored by [`to_json`](Self::to_json), checking
    /// every part of it.
    ///
    /// # Errors
    ///
    /// Returns [`PeekError::Snapshot`] if the JSON is not a snapshot of
    /// this format, or breaks a limit or a rule.
    pub fn from_json(bytes: &[u8]) -> Result<Self, PeekError> {
        let bad = |what: &str| PeekError::Snapshot(what.to_owned());
        if bytes.len() as u64 > MAX_SNAPSHOT_SIZE {
            return Err(bad("it is too large"));
        }
        let snapshot: Self =
            serde_json::from_slice(bytes).map_err(|err| PeekError::Snapshot(err.to_string()))?;
        if snapshot.version != SNAPSHOT_VERSION {
            return Err(bad("it is of another format"));
        }
        parse_remote(&snapshot.remote).ok_or_else(|| bad("its repository is not valid"))?;
        let commit_ok =
            snapshot.commit.len() == 40 && snapshot.commit.bytes().all(|b| b.is_ascii_hexdigit());
        if !commit_ok {
            return Err(bad("its commit is not valid"));
        }
        let total: usize = snapshot.files.iter().map(|(_, text)| text.len()).sum();
        let files_ok = snapshot.files.len() <= SNAPSHOT_FILES
            && total <= SNAPSHOT_BYTES
            && snapshot.files.iter().all(|(path, text)| {
                text.len() <= SNAPSHOT_FILE_BYTES
                    && fetch::check_path(path.as_bytes(), &PEEK_LIMITS).is_ok()
                    && !path.starts_with(&format!("{}/", wallpaper::FOLDER))
            });
        if !files_ok {
            return Err(bad("its files break a limit"));
        }
        let wallpapers_ok = snapshot.wallpapers.len() <= wallpaper::MAX_FILES
            && snapshot.wallpapers.iter().all(|w| {
                w.name
                    .strip_prefix(&format!("{}/", wallpaper::FOLDER))
                    .is_some_and(|n| !n.contains('/') && wallpaper::check_name(n).is_ok())
                    && w.bytes.is_none_or(|b| b <= MAX_IMAGE_BYTES)
                    && w.size.is_none_or(|(x, y)| {
                        (1..=MAX_SIDE).contains(&x) && (1..=MAX_SIDE).contains(&y)
                    })
            });
        let screenshot_ok = snapshot
            .screenshot
            .as_deref()
            .is_none_or(|s| SCREENSHOTS.contains(&s));
        let notes_ok = snapshot.rejected.len() <= wallpaper::MAX_FILES
            && snapshot.skipped.len() <= PEEK_LIMITS.max_files
            && snapshot
                .rejected
                .iter()
                .chain(&snapshot.skipped)
                .all(|note| {
                    note.len() <= 2 * PEEK_LIMITS.max_path_len && !note.contains(char::is_control)
                });
        if !(wallpapers_ok && screenshot_ok && notes_ok) {
            return Err(bad("its list of pictures is not valid"));
        }
        Ok(snapshot)
    }
}

/// Reads a theme again from `snapshot`, without the network, as [`read`]
/// read it when the snapshot was taken. The files are written to a work
/// folder in `cache` that is removed when the [`Read`] is dropped.
///
/// # Errors
///
/// Returns a [`PeekError`] if the files cannot be written or the theme
/// cannot be read from them.
pub fn restore(snapshot: &Snapshot, cache: &Cache) -> Result<Read, PeekError> {
    let failed = |err: std::io::Error| PeekError::Snapshot(err.to_string());
    let remote = parse_remote(&snapshot.remote)
        .ok_or_else(|| PeekError::Snapshot("its repository is not valid".to_owned()))?;
    let work = cache.work_dir().map_err(failed)?;
    let dir = work.path().join("tree").join(remote.name());
    fs::create_dir_all(&dir).map_err(failed)?;
    for (path, text) in &snapshot.files {
        let path = fetch::check_path(path.as_bytes(), &PEEK_LIMITS)
            .map_err(|kind| PeekError::Snapshot(format!("a file's path {kind}")))?;
        let target = dir.join(path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(failed)?;
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o644)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&target)
            .map_err(failed)?;
        file.write_all(text.as_bytes()).map_err(failed)?;
    }
    fetch::check_tree(&dir, &PEEK_LIMITS).map_err(|err| PeekError::Snapshot(err.to_string()))?;
    let checkout = Checkout::from_parts(work, dir, remote, snapshot.commit.clone(), Vec::new());
    Ok(Read {
        loaded: checkout.load()?,
        wallpapers: snapshot.wallpapers.clone(),
        rejected: snapshot.rejected.clone(),
        screenshot: snapshot.screenshot.clone(),
        skipped: snapshot.skipped.clone(),
        files: Files::Fetched(checkout),
    })
}

/// Parses a snapshot's repository, which tests keep in a local folder.
fn parse_remote(url: &str) -> Option<Remote> {
    #[cfg(test)]
    if let Some(dir) = url.strip_prefix("file://") {
        return Some(Remote::local_for_tests(Path::new(dir)));
    }
    Remote::parse(url).ok()
}

/// Learns a wallpaper's size and dimensions without downloading it whole:
/// the size from the host, the dimensions from the start of the file.
/// Dimensions stored further in, as some JPEG files have them, stay
/// unknown.
///
/// # Errors
///
/// Returns a [`PictureError`] if the repository is not on GitHub or the
/// download fails.
pub fn probe(remote: &Remote, commit: &str, name: &str) -> Result<Listed, PictureError> {
    let url = raw_url(remote, commit, name).ok_or_else(|| PictureError::Unreachable {
        name: name.to_owned(),
        remote: remote.clone(),
    })?;
    let (start, total) = http::get_prefix(&url, PROBE_BYTES)
        .map_err(|source| PictureError::Download { url, source })?;
    let size = wallpaper::check_name(name.rsplit('/').next().unwrap_or(name))
        .ok()
        .and_then(|format| wallpaper::check(format, &start).ok());
    Ok(Listed {
        name: name.to_owned(),
        bytes: total.filter(|&t| t <= MAX_IMAGE_BYTES * 16),
        size,
    })
}

/// Returns the path of the author's screenshot, if the theme has one.
fn screenshot_name(dir: &Path, absent: &[&str]) -> Result<Option<String>, ReadError> {
    for name in SCREENSHOTS {
        if absent.contains(&name) || file::is_regular_file(&dir.join(name))? {
            return Ok(Some(name.to_owned()));
        }
    }
    Ok(None)
}

/// Reads the picture at `name` in the theme folder `dir`, such as
/// `backgrounds/1-sea.jpg`, and checks it as `motif import` checks a
/// wallpaper.
///
/// # Errors
///
/// Returns a [`PictureError`] if `name` is not a plain relative path, or
/// the file cannot be read or fails a check.
pub fn read_file(dir: &Path, name: &str) -> Result<Picture, PictureError> {
    if fetch::check_path(name.as_bytes(), &PEEK_LIMITS).is_err() {
        return Err(PictureError::Unknown {
            name: name.to_owned(),
        });
    }
    let bytes = file::read_capped(&dir.join(name), MAX_IMAGE_BYTES)?;
    checked(name, bytes)
}

/// Downloads the picture at `name` in `remote` at `commit`, such as
/// `backgrounds/1-sea.jpg`, and checks it as `motif import` checks a
/// wallpaper.
///
/// # Errors
///
/// Returns a [`PictureError`] if the repository is not on GitHub, or the
/// file cannot be downloaded or fails a check.
pub fn download(remote: &Remote, commit: &str, name: &str) -> Result<Picture, PictureError> {
    let url = raw_url(remote, commit, name).ok_or_else(|| PictureError::Unreachable {
        name: name.to_owned(),
        remote: remote.clone(),
    })?;
    let bytes = http::get(&url, MAX_IMAGE_BYTES)
        .map_err(|source| PictureError::Download { url, source })?;
    checked(name, bytes)
}

/// Checks a picture as `motif import` checks a wallpaper: its file name,
/// then its contents.
fn checked(name: &str, bytes: Vec<u8>) -> Result<Picture, PictureError> {
    let file_name = name.rsplit('/').next().unwrap_or(name);
    let (format, width, height) =
        wallpaper::check_file(file_name, &bytes).map_err(|reason| PictureError::Check {
            name: name.to_owned(),
            reason,
        })?;
    Ok(Picture {
        name: name.to_owned(),
        format,
        width,
        height,
        bytes,
    })
}

/// Returns the address GitHub serves one file of a repository from, or
/// `None` for a repository hosted elsewhere.
///
/// The repository's path was checked when the remote was parsed, and the
/// file's path when it was fetched; each segment of the file's path is
/// percent-encoded all the same.
fn raw_url(remote: &Remote, commit: &str, path: &str) -> Option<String> {
    let rest = remote.as_str().strip_prefix("https://github.com/")?;
    let (owner, repo) = rest.split_once('/')?;
    let repo = repo.strip_suffix(".git").unwrap_or(repo);
    if repo.contains('/') || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let path: Vec<String> = path.split('/').map(percent_encode).collect();
    Some(format!(
        "https://raw.githubusercontent.com/{owner}/{repo}/{commit}/{}",
        path.join("/")
    ))
}

/// Percent-encodes every byte of `segment` but the unreserved characters of
/// RFC 3986.
fn percent_encode(segment: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// A 1x1 PNG.
    const PNG: &[u8] = &[
        0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', 0, 0, 0, 13, b'I', b'H', b'D', b'R', 0,
        0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89, 0, 0, 0, 13, b'I', b'D', b'A',
        b'T', 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0, 0x1f, 0, 0x05, 0, 0x01, 0xff, 0x89, 0x99,
        0x3d, 0x1d, 0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82,
    ];

    fn theme(dir: &Path) {
        fs::create_dir_all(dir.join("backgrounds")).unwrap();
        fs::write(
            dir.join("colors.toml"),
            include_str!("../tests/fixtures/omarchy/themes/catppuccin/colors.toml"),
        )
        .unwrap();
    }

    fn names(listed: &[Listed]) -> Vec<&str> {
        listed.iter().map(|l| l.name.as_str()).collect()
    }

    #[test]
    fn reads_a_local_theme_and_lists_its_pictures() {
        let tmp = tempfile::TempDir::new().unwrap();
        let dir = tmp.path().join("demo");
        theme(&dir);
        fs::write(dir.join("backgrounds/2-b.png"), PNG).unwrap();
        fs::write(dir.join("backgrounds/1-a.png"), PNG).unwrap();
        fs::write(dir.join("backgrounds/clip.mp4"), b"video").unwrap();
        fs::write(dir.join("preview.png"), PNG).unwrap();

        let read = read(&Location::Folder(dir), &Cache::new(tmp.path().join("c"))).unwrap();
        assert_eq!(read.loaded.theme.name, "Demo");
        assert_eq!(
            names(&read.wallpapers),
            ["backgrounds/1-a.png", "backgrounds/2-b.png"]
        );
        assert_eq!(read.wallpapers[0].bytes, Some(PNG.len() as u64));
        assert_eq!(read.wallpapers[0].size, Some((1, 1)));
        assert_eq!(read.rejected.len(), 1);
        assert_eq!(read.screenshot.as_deref(), Some("preview.png"));
        assert_eq!(read.origin(), None);
        assert_eq!(read.snapshot(), None);
        let picture = read.picture("backgrounds/1-a.png").unwrap();
        assert_eq!((picture.width, picture.height), (1, 1));
        assert!(matches!(
            read.picture("colors.toml"),
            Err(PictureError::Unknown { .. })
        ));
    }

    #[test]
    fn reports_a_bad_picture_when_it_is_read() {
        let tmp = tempfile::TempDir::new().unwrap();
        let dir = tmp.path().join("demo");
        theme(&dir);
        fs::write(dir.join("preview.png"), b"not a png").unwrap();

        let read = read(&Location::Folder(dir), &Cache::new(tmp.path().join("c"))).unwrap();
        assert_eq!(read.wallpapers, []);
        assert!(matches!(
            read.picture("preview.png"),
            Err(PictureError::Check {
                reason: Reason::Corrupt(Format::Png),
                ..
            })
        ));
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

    /// Builds a theme repository with a wallpaper too large for a peek.
    fn repository(tmp: &Path) -> PathBuf {
        let repo = tmp.join("omarchy-demo-theme");
        theme(&repo);
        fs::write(repo.join("preview.png"), PNG).unwrap();
        fs::write(repo.join("neovim.lua"), "return {}\n").unwrap();
        let mut large = PNG.to_vec();
        large.resize(usize::try_from(PEEK_LIMITS.max_file_bytes).unwrap() + 1, 0);
        fs::write(repo.join("backgrounds/1-large.png"), &large).unwrap();
        fs::write(repo.join("backgrounds/2-small.png"), PNG).unwrap();
        fs::write(repo.join("backgrounds/3-clip.mp4"), &large).unwrap();
        git(&repo, &["init", "-q"]);
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-qm", "theme"]);
        repo
    }

    #[test]
    fn fetches_a_repository_without_its_large_files() {
        let tmp = tempfile::TempDir::new().unwrap();
        let repo = repository(tmp.path());
        let remote = Remote::local_for_tests(&repo);
        let cache = Cache::new(tmp.path().join("cache"));
        let checkout = fetch::fetch(&remote, &cache, &PEEK_LIMITS).unwrap();
        assert!(!checkout.dir().join("backgrounds/1-large.png").exists());
        let read = read_checkout(checkout).unwrap();
        assert_eq!(read.loaded.theme.name, "Demo");
        assert_eq!(read.screenshot.as_deref(), Some("preview.png"));
        assert_eq!(
            names(&read.wallpapers),
            ["backgrounds/1-large.png", "backgrounds/2-small.png"]
        );
        // The large one's size is not known, and the video is not offered.
        assert_eq!(read.wallpapers[0].bytes, None);
        assert_eq!(
            read.rejected,
            ["3-clip.mp4: mp4 images are not accepted; motif takes jpg, jpeg, png and webp"]
        );
        assert!(read.picture("preview.png").is_ok());
        // A repository outside GitHub has no address for one file.
        assert!(matches!(
            read.picture("backgrounds/1-large.png"),
            Err(PictureError::Unreachable { name, .. }) if name == "backgrounds/1-large.png"
        ));
    }

    #[test]
    fn restores_a_theme_from_a_snapshot_without_the_network() {
        let tmp = tempfile::TempDir::new().unwrap();
        let repo = repository(tmp.path());
        let remote = Remote::local_for_tests(&repo);
        let cache = Cache::new(tmp.path().join("cache"));
        let first = read(&Location::Remote(remote), &cache).unwrap();
        let snapshot = first.snapshot().unwrap();
        let files: Vec<&str> = snapshot.files.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(files, ["colors.toml", "neovim.lua"]);

        // The repository is gone; the snapshot is enough.
        fs::remove_dir_all(&repo).unwrap();
        let stored = Snapshot::from_json(&snapshot.to_json()).unwrap();
        assert_eq!(stored, snapshot);
        let again = restore(&stored, &cache).unwrap();
        assert_eq!(again.loaded.theme, first.loaded.theme);
        assert_eq!(again.wallpapers, first.wallpapers);
        assert_eq!(again.screenshot, first.screenshot);
        assert_eq!(again.origin(), first.origin());
        drop((first, again));
        // Only the cache's own folders are left.
        let left: Vec<_> = fs::read_dir(cache.root()).unwrap().collect();
        assert!(left.is_empty(), "{left:?}");
    }

    #[test]
    fn refuses_a_snapshot_that_breaks_a_rule() {
        let valid = Snapshot {
            version: SNAPSHOT_VERSION,
            remote: "https://github.com/a/b".to_owned(),
            commit: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            files: vec![("colors.toml".to_owned(), "x".to_owned())],
            wallpapers: vec![Listed {
                name: "backgrounds/1.png".to_owned(),
                bytes: Some(10),
                size: Some((1, 1)),
            }],
            rejected: Vec::new(),
            screenshot: Some("preview.png".to_owned()),
            skipped: Vec::new(),
        };
        assert!(Snapshot::from_json(&valid.to_json()).is_ok());
        let broken = [
            Snapshot {
                version: 2,
                ..valid.clone()
            },
            Snapshot {
                remote: "http://github.com/a/b".to_owned(),
                ..valid.clone()
            },
            Snapshot {
                commit: "HEAD".to_owned(),
                ..valid.clone()
            },
            Snapshot {
                files: vec![("../escape".to_owned(), String::new())],
                ..valid.clone()
            },
            Snapshot {
                files: vec![("/etc/passwd".to_owned(), String::new())],
                ..valid.clone()
            },
            Snapshot {
                files: vec![("a".to_owned(), "x".repeat(SNAPSHOT_FILE_BYTES + 1))],
                ..valid.clone()
            },
            Snapshot {
                wallpapers: vec![Listed {
                    name: "../1.png".to_owned(),
                    bytes: None,
                    size: None,
                }],
                ..valid.clone()
            },
            Snapshot {
                wallpapers: vec![Listed {
                    name: "backgrounds/1.png".to_owned(),
                    bytes: None,
                    size: Some((0, 1)),
                }],
                ..valid.clone()
            },
            Snapshot {
                screenshot: Some("colors.toml".to_owned()),
                ..valid.clone()
            },
            Snapshot {
                rejected: vec!["\u{1b}[2J".to_owned()],
                ..valid.clone()
            },
        ];
        for snapshot in broken {
            assert!(
                Snapshot::from_json(&snapshot.to_json()).is_err(),
                "{snapshot:?}"
            );
        }
        assert!(Snapshot::from_json(b"{}").is_err());
        assert!(Snapshot::from_json(b"not json").is_err());
    }

    #[test]
    fn builds_github_download_addresses() {
        let remote: Remote = "owner/omarchy-x-theme.git".parse().unwrap();
        let commit = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(
            raw_url(&remote, commit, "backgrounds/1 sea&sky.jpg").as_deref(),
            Some(
                "https://raw.githubusercontent.com/owner/omarchy-x-theme/0123456789abcdef0123456789abcdef01234567/backgrounds/1%20sea%26sky.jpg"
            )
        );
        let elsewhere: Remote = "https://gitlab.com/owner/repo".parse().unwrap();
        assert_eq!(raw_url(&elsewhere, commit, "preview.png"), None);
        let nested: Remote = "https://github.com/a/b/c".parse().unwrap();
        assert_eq!(raw_url(&nested, commit, "preview.png"), None);
        assert_eq!(raw_url(&remote, "HEAD/../x", "preview.png"), None);
    }
}
