//! What the browser keeps in motif's cache between runs, so that a theme
//! seen before shows at once: a snapshot of each fetched theme's files, the
//! sizes learned of its wallpapers, and the pictures drawn or downloaded
//! for it.
//!
//! Every entry is named after what it was made from: a fetched theme's
//! repository and commit, the bytes of a picture read from this machine,
//! or for a preview the scene it draws and the wallpaper under it. A
//! changed theme therefore never meets an old entry. Entries are checked
//! when read, as anything downloaded is, and the cache is kept under
//! [`DEFAULT_LIMIT`] by removing the entries used longest ago.

use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};

use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageFormat, ImageReader};
use motif_core::cache::{Cache, DEFAULT_LIMIT, EntryKey};
use motif_core::fetch::Remote;
use motif_core::peek::{self, Listed, Snapshot};

/// The quality pictures are stored at. Pictures are shown at the size of
/// a terminal pane, where this cannot be told from the original.
const QUALITY: u8 = 88;

/// The largest picture read back, in bytes.
const MAX_PICTURE: u64 = 16 * 1024 * 1024;

/// The largest side of a picture read back, in pixels.
const MAX_SIDE: u32 = 4096;

/// The most memory decoding a picture read back may take.
const MAX_DECODE: u64 = 128 * 1024 * 1024;

/// The largest list of wallpaper sizes read back, in bytes.
const MAX_PROBES: u64 = 256 * 1024;

/// How many entries are written between two evictions.
const EVICT_EVERY: usize = 32;

/// The version of what is stored. Raising it leaves every older entry
/// unused, to be evicted in time.
const VERSION: &[u8] = b"motif browse 1";

/// The browser's entries in motif's cache.
#[derive(Debug)]
pub(super) struct Stash {
    cache: Cache,
    writes: AtomicUsize,
}

/// What a picture is, to name its entry by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Identity {
    /// A file of a repository at a commit, which never changes.
    Fetched {
        remote: String,
        commit: String,
        name: String,
    },
    /// A file on this machine, named by its contents.
    Local(EntryKey),
}

impl Identity {
    /// Returns the identity of a file of `remote` at `commit`.
    pub(super) fn fetched(remote: &Remote, commit: &str, name: &str) -> Self {
        Self::Fetched {
            remote: remote.as_str().to_owned(),
            commit: commit.to_owned(),
            name: name.to_owned(),
        }
    }

    /// Returns the identity of a file read from this machine.
    pub(super) fn local(bytes: &[u8]) -> Self {
        Self::Local(EntryKey::new("file", &[bytes], "id"))
    }

    /// Returns the identity as bytes, to name an entry made from it.
    fn as_bytes(&self) -> Vec<u8> {
        match self {
            Self::Fetched {
                remote,
                commit,
                name,
            } => {
                // Hashed part by part, so that no two identities run into
                // each other.
                let parts: [&[u8]; 3] = [remote.as_bytes(), commit.as_bytes(), name.as_bytes()];
                let key = EntryKey::new("fetched", &parts, "id");
                format!("fetched {}", key.file_name()).into_bytes()
            }
            Self::Local(key) => format!("local {}", key.file_name()).into_bytes(),
        }
    }
}

/// How a picture is shrunk before it is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fit {
    /// To cover a preview, for drawing one over it.
    Cover,
    /// To show on its own.
    Show,
}

impl Stash {
    /// Returns the browser's entries in `cache`.
    pub(super) fn new(cache: Cache) -> Self {
        Self {
            cache,
            writes: AtomicUsize::new(0),
        }
    }

    /// Removes the entries used longest ago if the cache is over its
    /// limit. Run when the browser starts, and every so often as it
    /// writes.
    pub(super) fn evict(&self) {
        let _ = self.cache.evict(DEFAULT_LIMIT);
    }

    /// Returns the snapshot of the theme in `remote`, if one was stored
    /// and passes its checks.
    pub(super) fn snapshot(&self, remote: &Remote) -> Option<Snapshot> {
        let bytes = self
            .cache
            .read_entry(&snapshot_key(remote), peek::MAX_SNAPSHOT_SIZE)?;
        let snapshot = Snapshot::from_json(&bytes).ok()?;
        (snapshot.remote() == remote.as_str()).then_some(snapshot)
    }

    /// Stores the snapshot of a theme, replacing any older one.
    pub(super) fn put_snapshot(&self, remote: &Remote, snapshot: &Snapshot) {
        self.write(&snapshot_key(remote), &snapshot.to_json());
    }

    /// Returns the sizes learned of the wallpapers of `remote` at
    /// `commit`.
    pub(super) fn probes(&self, remote: &Remote, commit: &str) -> Vec<Listed> {
        let key = probes_key(remote, commit);
        let Some(bytes) = self.cache.read_entry(&key, MAX_PROBES) else {
            return Vec::new();
        };
        let listed: Vec<Listed> = serde_json::from_slice(&bytes).unwrap_or_default();
        // Only what fits a wallpaper is kept; the names are matched against
        // the theme's own list before use.
        listed
            .into_iter()
            .filter(|l| {
                l.bytes
                    .is_none_or(|b| b <= motif_core::wallpaper::MAX_IMAGE_BYTES)
                    && l.size.is_none_or(|(w, h)| {
                        (1..=motif_core::wallpaper::MAX_SIDE).contains(&w)
                            && (1..=motif_core::wallpaper::MAX_SIDE).contains(&h)
                    })
            })
            .collect()
    }

    /// Stores the sizes learned of the wallpapers of `remote` at `commit`.
    pub(super) fn put_probes(&self, remote: &Remote, commit: &str, listed: &[Listed]) {
        if let Ok(json) = serde_json::to_vec(listed) {
            self.write(&probes_key(remote, commit), &json);
        }
    }

    /// Returns the stored picture `identity`, shrunk to `fit`.
    pub(super) fn picture(&self, identity: &Identity, fit: Fit) -> Option<DynamicImage> {
        self.image(&picture_key(identity, fit))
    }

    /// Stores the picture `identity`, shrunk to `fit`.
    pub(super) fn put_picture(&self, identity: &Identity, fit: Fit, image: &DynamicImage) {
        self.put_image(&picture_key(identity, fit), image);
    }

    /// Returns the stored preview drawn from `scene` over `wallpaper`.
    pub(super) fn mockup(&self, scene: &str, wallpaper: Option<&Identity>) -> Option<DynamicImage> {
        self.image(&mockup_key(scene, wallpaper))
    }

    /// Stores the preview drawn from `scene` over `wallpaper`.
    pub(super) fn put_mockup(
        &self,
        scene: &str,
        wallpaper: Option<&Identity>,
        image: &DynamicImage,
    ) {
        self.put_image(&mockup_key(scene, wallpaper), image);
    }

    fn image(&self, key: &EntryKey) -> Option<DynamicImage> {
        let bytes = self.cache.read_entry(key, MAX_PICTURE)?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(MAX_SIDE);
        limits.max_image_height = Some(MAX_SIDE);
        limits.max_alloc = Some(MAX_DECODE);
        let mut reader = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Jpeg);
        reader.limits(limits);
        reader.decode().ok()
    }

    fn put_image(&self, key: &EntryKey, image: &DynamicImage) {
        let mut bytes = Vec::new();
        let rgb = image.to_rgb8();
        if JpegEncoder::new_with_quality(&mut bytes, QUALITY)
            .encode_image(&rgb)
            .is_ok()
        {
            self.write(key, &bytes);
        }
    }

    /// Writes an entry, evicting old ones every [`EVICT_EVERY`] writes. A
    /// failed write only means the work is done again next time.
    fn write(&self, key: &EntryKey, bytes: &[u8]) {
        let _ = self.cache.write_entry(key, bytes);
        if self.writes.fetch_add(1, Ordering::Relaxed) % EVICT_EVERY == EVICT_EVERY - 1 {
            self.evict();
        }
    }
}

fn snapshot_key(remote: &Remote) -> EntryKey {
    EntryKey::new("snapshot", &[VERSION, remote.as_str().as_bytes()], "json")
}

fn probes_key(remote: &Remote, commit: &str) -> EntryKey {
    EntryKey::new(
        "probes",
        &[VERSION, remote.as_str().as_bytes(), commit.as_bytes()],
        "json",
    )
}

fn picture_key(identity: &Identity, fit: Fit) -> EntryKey {
    let fit: &[u8] = match fit {
        Fit::Cover => b"cover",
        Fit::Show => b"show",
    };
    EntryKey::new("picture", &[VERSION, fit, &identity.as_bytes()], "jpg")
}

/// Names a preview by the scene drawn, which changes with the palette and
/// with any change to how motif draws it, by the wallpaper under it and by
/// motif's version.
fn mockup_key(scene: &str, wallpaper: Option<&Identity>) -> EntryKey {
    let wallpaper = wallpaper.map(Identity::as_bytes).unwrap_or_default();
    EntryKey::new(
        "mockup",
        &[
            VERSION,
            env!("CARGO_PKG_VERSION").as_bytes(),
            scene.as_bytes(),
            &wallpaper,
        ],
        "jpg",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stash() -> (tempfile::TempDir, Stash) {
        let tmp = tempfile::TempDir::new().unwrap();
        let stash = Stash::new(Cache::new(tmp.path().join("motif")));
        (tmp, stash)
    }

    #[test]
    fn keeps_pictures_by_what_they_are() {
        let (_tmp, stash) = stash();
        let remote: Remote = "someone/omarchy-x-theme".parse().unwrap();
        let commit = "0123456789abcdef0123456789abcdef01234567";
        let one = Identity::fetched(&remote, commit, "backgrounds/1.jpg");
        let image = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            64,
            36,
            image::Rgb([200, 30, 30]),
        ));
        assert!(stash.picture(&one, Fit::Cover).is_none());
        stash.put_picture(&one, Fit::Cover, &image);
        let back = stash.picture(&one, Fit::Cover).unwrap();
        assert_eq!((back.width(), back.height()), (64, 36));
        // Another fit, file, commit or file contents is another picture.
        assert!(stash.picture(&one, Fit::Show).is_none());
        let other = Identity::fetched(&remote, commit, "backgrounds/2.jpg");
        assert!(stash.picture(&other, Fit::Cover).is_none());
        assert_ne!(Identity::local(b"a"), Identity::local(b"b"));
        assert_eq!(Identity::local(b"a"), Identity::local(b"a"));

        // A preview is named by its scene and the wallpaper under it.
        stash.put_mockup("<svg/>", Some(&one), &image);
        assert!(stash.mockup("<svg/>", Some(&one)).is_some());
        assert!(stash.mockup("<svg></svg>", Some(&one)).is_none());
        assert!(stash.mockup("<svg/>", None).is_none());
    }

    #[test]
    fn reads_back_only_what_passes_its_checks() {
        let (_tmp, stash) = stash();
        let remote: Remote = "someone/omarchy-x-theme".parse().unwrap();
        let commit = "0123456789abcdef0123456789abcdef01234567";
        // A damaged picture is not one.
        let identity = Identity::fetched(&remote, commit, "preview.png");
        stash.write(&picture_key(&identity, Fit::Show), b"not a jpeg");
        assert!(stash.picture(&identity, Fit::Show).is_none());
        // Sizes no wallpaper has are dropped.
        let listed = [
            Listed {
                name: "backgrounds/1.jpg".to_owned(),
                bytes: Some(10),
                size: Some((10, 10)),
            },
            Listed {
                name: "backgrounds/2.jpg".to_owned(),
                bytes: Some(u64::MAX),
                size: None,
            },
        ];
        stash.put_probes(&remote, commit, &listed);
        assert_eq!(stash.probes(&remote, commit), listed[..1]);
        stash.write(&probes_key(&remote, commit), b"[{\"name\": 1}]");
        assert_eq!(stash.probes(&remote, commit), []);
        // A missing or malformed snapshot is no snapshot.
        assert!(stash.snapshot(&remote).is_none());
        stash.write(&snapshot_key(&remote), b"{}");
        assert!(stash.snapshot(&remote).is_none());
    }
}
