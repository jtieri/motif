//! Reading a listed theme to show it, downloading as little as possible.
//!
//! [`peek`] reads a theme's colors along with the two pictures a browser
//! shows beside them: the wallpaper a preview is drawn over and the author's
//! own screenshot. A repository is fetched as [`fetch`](crate::fetch::fetch) does,
//! with every safeguard, but under [`PEEK_LIMITS`], which leave out the large
//! files that make up most of a theme: its wallpapers. The one wallpaper and
//! the screenshot that are shown are then downloaded on their own, from the
//! commit that was fetched, and checked as `motif import` checks a
//! wallpaper. A picture that cannot be had is reported, never an error: the
//! colors are what matter.

use std::path::Path;
use std::time::Duration;

use crate::cache::Cache;
use crate::fetch::{self, Checkout, FetchError, Limits, Remote, SkipReason};
use crate::file::{self, ReadError};
use crate::http::{self, HttpError};
use crate::listing::Location;
use crate::source::{self, LoadError, Loaded};
use crate::wallpaper::{self, Format, MAX_IMAGE_BYTES, Reason};

/// The limits of a fetch for [`peek`]: files larger than 512 KiB, which are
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

/// A theme read to be shown.
#[derive(Debug)]
pub struct Peek {
    /// The theme and the problems found reading it.
    pub loaded: Loaded,
    /// The theme's first wallpaper, if it has one.
    pub wallpaper: Result<Option<Picture>, PictureError>,
    /// The author's screenshot of the theme, if it has one.
    pub screenshot: Result<Option<Picture>, PictureError>,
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
}

/// The error returned when a picture of a theme cannot be had.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PictureError {
    /// The theme's folder of wallpapers could not be listed.
    #[error(transparent)]
    Scan(#[from] wallpaper::WallpaperError),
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
}

/// Reads the theme at `location`, with its first wallpaper and its author's
/// screenshot. A repository is fetched into `cache` and removed again
/// before this returns.
///
/// # Errors
///
/// Returns a [`PeekError`] if the theme cannot be fetched or read. A
/// picture that cannot be had is reported in [`Peek`] instead.
pub fn peek(location: &Location, cache: &Cache) -> Result<Peek, PeekError> {
    match location {
        Location::Folder(dir) => Ok(Peek {
            loaded: source::load(dir)?,
            wallpaper: first_wallpaper(dir).and_then(|name| match name {
                Some(name) => read_local(dir, &name).map(Some),
                None => Ok(None),
            }),
            screenshot: screenshot_name(dir, &[]).and_then(|name| match name {
                Some(name) => read_local(dir, &name).map(Some),
                None => Ok(None),
            }),
        }),
        Location::File(path) => Ok(Peek {
            loaded: source::load_path(path)?,
            wallpaper: Ok(None),
            screenshot: Ok(None),
        }),
        Location::Remote(remote) => {
            let checkout =
                fetch::fetch(remote, cache, &PEEK_LIMITS).map_err(|source| PeekError::Fetch {
                    remote: remote.clone(),
                    source,
                })?;
            peek_checkout(&checkout)
        }
    }
}

fn peek_checkout(checkout: &Checkout) -> Result<Peek, PeekError> {
    let dir = checkout.dir();
    let loaded = checkout.load()?;
    let large: Vec<&str> = checkout
        .skipped()
        .iter()
        .filter(|s| s.reason == SkipReason::TooLarge)
        .map(|s| s.path.as_str())
        .collect();
    let picture = |name: Option<String>| -> Result<Option<Picture>, PictureError> {
        let Some(name) = name else {
            return Ok(None);
        };
        if large.contains(&name.as_str()) {
            download(checkout, &name).map(Some)
        } else {
            read_local(dir, &name).map(Some)
        }
    };
    let wallpaper = first_wallpaper_with(dir, &large).and_then(picture);
    let screenshot = screenshot_name(dir, &large).and_then(picture);
    Ok(Peek {
        loaded,
        wallpaper,
        screenshot,
    })
}

/// Returns the path in the theme of its first wallpaper by name, as `motif
/// preview` chooses it.
fn first_wallpaper(dir: &Path) -> Result<Option<String>, PictureError> {
    first_wallpaper_with(dir, &[])
}

/// Returns the first wallpaper by name among those in `dir` and the paths
/// in `absent`, files of the theme that were not fetched.
fn first_wallpaper_with(dir: &Path, absent: &[&str]) -> Result<Option<String>, PictureError> {
    let scan = wallpaper::scan(dir)?;
    let present = scan.images.into_iter().map(|image| image.name);
    let prefix = format!("{}/", wallpaper::FOLDER);
    let missing = absent.iter().filter_map(|path| {
        let name = path.strip_prefix(&prefix)?;
        let wanted = !name.contains('/') && !name.starts_with('.') && image_format(name).is_some();
        wanted.then(|| name.to_owned())
    });
    Ok(present
        .chain(missing)
        .min()
        .map(|name| format!("{prefix}{name}")))
}

/// Returns the path of the author's screenshot, if the theme has one.
fn screenshot_name(dir: &Path, absent: &[&str]) -> Result<Option<String>, PictureError> {
    for name in SCREENSHOTS {
        if absent.contains(&name) || file::is_regular_file(&dir.join(name))? {
            return Ok(Some(name.to_owned()));
        }
    }
    Ok(None)
}

fn image_format(name: &str) -> Option<Format> {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .and_then(Format::from_extension)
}

/// Reads and checks the image at `name` in the theme folder `dir`.
fn read_local(dir: &Path, name: &str) -> Result<Picture, PictureError> {
    let bytes = file::read_capped(&dir.join(name), MAX_IMAGE_BYTES)?;
    checked(name, bytes)
}

/// Downloads and checks the image at `name` in a fetched repository, from
/// the commit that was fetched.
fn download(checkout: &Checkout, name: &str) -> Result<Picture, PictureError> {
    let url = raw_url(checkout.remote(), checkout.commit(), name).ok_or_else(|| {
        PictureError::Unreachable {
            name: name.to_owned(),
            remote: checkout.remote().clone(),
        }
    })?;
    let bytes = http::get(&url, MAX_IMAGE_BYTES)
        .map_err(|source| PictureError::Download { url, source })?;
    checked(name, bytes)
}

fn checked(name: &str, bytes: Vec<u8>) -> Result<Picture, PictureError> {
    let check_error = |reason| PictureError::Check {
        name: name.to_owned(),
        reason,
    };
    let format = image_format(name).ok_or_else(|| check_error(Reason::Extension(String::new())))?;
    let (width, height) = wallpaper::check(format, &bytes).map_err(check_error)?;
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

    #[test]
    fn reads_a_local_theme_with_its_pictures() {
        let tmp = tempfile::TempDir::new().unwrap();
        let dir = tmp.path().join("demo");
        theme(&dir);
        fs::write(dir.join("backgrounds/2-b.png"), PNG).unwrap();
        fs::write(dir.join("backgrounds/1-a.png"), PNG).unwrap();
        fs::write(dir.join("preview.png"), PNG).unwrap();

        let peek = peek(&Location::Folder(dir), &Cache::new(tmp.path().join("c"))).unwrap();
        assert_eq!(peek.loaded.theme.name, "Demo");
        let wallpaper = peek.wallpaper.unwrap().unwrap();
        assert_eq!(wallpaper.name, "backgrounds/1-a.png");
        assert_eq!((wallpaper.width, wallpaper.height), (1, 1));
        assert_eq!(peek.screenshot.unwrap().unwrap().name, "preview.png");
    }

    #[test]
    fn reports_a_bad_picture_without_failing() {
        let tmp = tempfile::TempDir::new().unwrap();
        let dir = tmp.path().join("demo");
        theme(&dir);
        fs::write(dir.join("preview.png"), b"not a png").unwrap();

        let peek = peek(&Location::Folder(dir), &Cache::new(tmp.path().join("c"))).unwrap();
        assert!(peek.wallpaper.unwrap().is_none());
        assert!(matches!(
            peek.screenshot,
            Err(PictureError::Check {
                reason: Reason::Corrupt(Format::Png),
                ..
            })
        ));
    }

    #[test]
    fn chooses_the_first_wallpaper_among_fetched_and_large_ones() {
        let tmp = tempfile::TempDir::new().unwrap();
        theme(tmp.path());
        fs::write(tmp.path().join("backgrounds/b.png"), PNG).unwrap();
        let first = |absent: &[&str]| first_wallpaper_with(tmp.path(), absent).unwrap();
        assert_eq!(first(&[]).as_deref(), Some("backgrounds/b.png"));
        assert_eq!(
            first(&["backgrounds/a.jpg", "a.jpg", "backgrounds/x/0.png"]).as_deref(),
            Some("backgrounds/a.jpg")
        );
        assert_eq!(
            first(&["backgrounds/.0.png", "backgrounds/0.mp4"]).as_deref(),
            Some("backgrounds/b.png")
        );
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
    fn fetches_a_repository_without_its_large_files() {
        let tmp = tempfile::TempDir::new().unwrap();
        let repo = tmp.path().join("omarchy-demo-theme");
        theme(&repo);
        fs::write(repo.join("preview.png"), PNG).unwrap();
        let mut large = PNG.to_vec();
        large.resize(usize::try_from(PEEK_LIMITS.max_file_bytes).unwrap() + 1, 0);
        fs::write(repo.join("backgrounds/1-large.png"), &large).unwrap();
        fs::write(repo.join("backgrounds/2-small.png"), PNG).unwrap();
        git(&repo, &["init", "-q"]);
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-qm", "theme"]);

        let remote = Remote::local_for_tests(&repo);
        let cache = Cache::new(tmp.path().join("cache"));
        let checkout = fetch::fetch(&remote, &cache, &PEEK_LIMITS).unwrap();
        assert!(!checkout.dir().join("backgrounds/1-large.png").exists());
        let peek = peek_checkout(&checkout).unwrap();
        assert_eq!(peek.loaded.theme.name, "Demo");
        assert_eq!(peek.screenshot.unwrap().unwrap().name, "preview.png");
        // The first wallpaper was too large to fetch with the theme, and a
        // repository outside GitHub has no address for one file.
        assert!(matches!(
            peek.wallpaper,
            Err(PictureError::Unreachable { name, .. }) if name == "backgrounds/1-large.png"
        ));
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
