//! motif's cache folder.
//!
//! The cache holds the catalog index, the repositories in
//! [`kept`](crate::kept), the work folders of fetches in progress, which are
//! removed when a fetch ends, and [entries](Cache::write_entry): small files
//! that spare work done before, such as what `motif browse` read of a theme
//! and the pictures it drew. Entries are named by a hash of what they were
//! made from, so a changed input is never answered with an old entry.
//!
//! The catalog and kept repositories are capped by the limits of the
//! download or fetch that wrote them. Entries are not, so [`Cache::evict`]
//! keeps the whole folder under a size limit by removing the entries used
//! longest ago. Reading an entry counts as using it.
//!
//! Everything read back from the cache is treated as untrusted, as if it
//! had been downloaded: entries are written whole or not at all, and each
//! reader checks what it reads.

use std::env;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use ring::digest::{Context, SHA256};
use tempfile::TempDir;

/// How old a fetch's work folder must be before another fetch removes it.
/// A fetch is bounded by its git timeouts, so a folder this old belongs to a
/// process that was killed.
const STALE: Duration = Duration::from_secs(60 * 60);

/// The prefix of a fetch's work folder.
const WORK_PREFIX: &str = "fetch-";

/// The folder that holds entries.
const ENTRIES: &str = "entries";

/// The prefix of an entry being written.
const PARTIAL_PREFIX: &str = ".partial-";

/// The size the cache is kept under by default: room for the pictures of
/// about a thousand themes.
pub const DEFAULT_LIMIT: u64 = 512 * 1024 * 1024;

/// motif's cache: the catalog index, kept repositories, entries and the
/// work folders of fetches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cache {
    root: PathBuf,
}

/// The name of an entry: a hash of its kind and of what it was made from,
/// with an extension that tells the kind of file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EntryKey {
    file: String,
}

impl EntryKey {
    /// Returns the key of the entry of kind `kind`, such as `peek`, made
    /// from `parts`, stored with the extension `extension`.
    ///
    /// Each part is hashed with its length, so no two lists of parts share
    /// a key by running into each other.
    ///
    /// # Panics
    ///
    /// Panics if `extension` is not a short run of ASCII letters and
    /// digits; extensions are constants in motif.
    #[must_use]
    pub fn new(kind: &str, parts: &[&[u8]], extension: &str) -> Self {
        assert!(
            !extension.is_empty()
                && extension.len() <= 8
                && extension.bytes().all(|b| b.is_ascii_alphanumeric()),
            "bad entry extension {extension:?}"
        );
        let mut context = Context::new(&SHA256);
        for part in std::iter::once(kind.as_bytes()).chain(parts.iter().copied()) {
            context.update(&(part.len() as u64).to_le_bytes());
            context.update(part);
        }
        let digest = context.finish();
        let mut file = String::with_capacity(72);
        for byte in digest.as_ref() {
            file.push(char::from(HEX[usize::from(byte >> 4)]));
            file.push(char::from(HEX[usize::from(byte & 0xf)]));
        }
        file.push('.');
        file.push_str(extension);
        Self { file }
    }

    /// Returns the entry's file name.
    #[must_use]
    pub fn file_name(&self) -> &str {
        &self.file
    }
}

const HEX: &[u8; 16] = b"0123456789abcdef";

/// What [`Cache::evict`] found and did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Evicted {
    /// The cache's size before, in bytes.
    pub before: u64,
    /// Its size after.
    pub after: u64,
    /// How many entries were removed.
    pub removed: usize,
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

    /// Returns the entry `key`, or `None` if there is none, it is larger
    /// than `limit` bytes or it cannot be read. Reading an entry marks it
    /// as used, so that [`evict`](Self::evict) keeps it longer.
    ///
    /// The contents are as untrusted as a download: check them before use.
    #[must_use]
    pub fn read_entry(&self, key: &EntryKey, limit: u64) -> Option<Vec<u8>> {
        let path = self.root.join(ENTRIES).join(key.file_name());
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
            .ok()?;
        let metadata = file.metadata().ok()?;
        if !metadata.is_file() || metadata.len() > limit {
            return None;
        }
        let mut bytes = Vec::with_capacity(usize::try_from(metadata.len()).unwrap_or(0));
        (&file).take(limit + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() as u64 > limit {
            return None;
        }
        // An entry whose time cannot be set is only evicted sooner.
        let _ = file.set_modified(SystemTime::now());
        Some(bytes)
    }

    /// Stores `bytes` as the entry `key`, replacing any entry by that key.
    /// The entry is written to a new file and then renamed into place, so
    /// a reader sees the old entry or the new one, never part of either.
    ///
    /// # Errors
    ///
    /// Returns an error if the cache cannot be written.
    pub fn write_entry(&self, key: &EntryKey, bytes: &[u8]) -> io::Result<()> {
        let dir = self.root.join(ENTRIES);
        self.create()?;
        DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
        let mut file = tempfile::Builder::new()
            .prefix(PARTIAL_PREFIX)
            .tempfile_in(&dir)?;
        file.write_all(bytes)?;
        file.persist(dir.join(key.file_name()))
            .map(drop)
            .map_err(|err| err.error)
    }

    /// Removes the entries used longest ago until the cache folder holds at
    /// most `limit` bytes, counting everything in it but the work folders
    /// of fetches in progress. Entries left half written by a process that
    /// was killed are removed too.
    ///
    /// The catalog and kept repositories are never removed: they are capped
    /// on their own, and fetching them again costs far more than an entry.
    ///
    /// # Errors
    ///
    /// Returns an error if the entries cannot be listed. An entry that
    /// cannot be removed is left for the next time.
    pub fn evict(&self, limit: u64) -> io::Result<Evicted> {
        let mut fixed = 0;
        for entry in read_dir_or_empty(&self.root)? {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name == ENTRIES || name.starts_with(WORK_PREFIX) {
                continue;
            }
            fixed += disk_size(&entry.path());
        }

        let now = SystemTime::now();
        let mut entries = Vec::new();
        let mut total = fixed;
        for entry in read_dir_or_empty(&self.root.join(ENTRIES))? {
            let Ok(metadata) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            let used = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let partial = entry
                .file_name()
                .to_string_lossy()
                .starts_with(PARTIAL_PREFIX);
            let stale = now.duration_since(used).is_ok_and(|age| age > STALE);
            if partial && stale && fs::remove_file(entry.path()).is_ok() {
                continue;
            }
            total += metadata.len();
            if metadata.is_file() && !partial {
                entries.push((used, metadata.len(), entry.path()));
            }
        }

        let before = total;
        let mut removed = 0;
        entries.sort_by_key(|(used, ..)| *used);
        for (_, size, path) in entries {
            if total <= limit {
                break;
            }
            if fs::remove_file(path).is_ok() {
                total -= size;
                removed += 1;
            }
        }
        Ok(Evicted {
            before,
            after: total,
            removed,
        })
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

/// Lists a folder, or nothing if it does not exist.
fn read_dir_or_empty(dir: &Path) -> io::Result<Vec<fs::DirEntry>> {
    match fs::read_dir(dir) {
        Ok(entries) => entries.collect(),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(err),
    }
}

/// Returns the size of the files at and under `path`, without following
/// symbolic links. What cannot be read counts as nothing.
fn disk_size(path: &Path) -> u64 {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return 0;
    };
    if !metadata.is_dir() {
        return metadata.len();
    }
    fs::read_dir(path).map_or(0, |entries| {
        entries
            .flatten()
            .map(|entry| disk_size(&entry.path()))
            .sum()
    })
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

    #[test]
    fn keys_differ_by_kind_parts_and_their_boundaries() {
        let key = |kind, parts: &[&[u8]]| EntryKey::new(kind, parts, "json");
        let a = key("peek", &[b"ab", b"c"]);
        assert_eq!(a, key("peek", &[b"ab", b"c"]));
        assert_ne!(a, key("peek", &[b"a", b"bc"]));
        assert_ne!(a, key("mockup", &[b"ab", b"c"]));
        assert_eq!(a.file_name().len(), 64 + 5);
        assert_eq!(Path::new(a.file_name()).extension().unwrap(), "json");
    }

    #[test]
    fn writes_and_reads_entries_within_a_limit() {
        let tmp = TempDir::new().unwrap();
        let cache = Cache::new(tmp.path().join("motif"));
        let key = EntryKey::new("test", &[b"one"], "bin");
        assert_eq!(cache.read_entry(&key, 100), None);
        cache.write_entry(&key, b"hello").unwrap();
        assert_eq!(cache.read_entry(&key, 100).as_deref(), Some(&b"hello"[..]));
        assert_eq!(cache.read_entry(&key, 4), None);
        cache.write_entry(&key, b"again").unwrap();
        assert_eq!(cache.read_entry(&key, 100).as_deref(), Some(&b"again"[..]));

        // A link in place of an entry is never followed.
        let other = EntryKey::new("test", &[b"two"], "bin");
        let entries = cache.root().join(ENTRIES);
        std::os::unix::fs::symlink(
            entries.join(key.file_name()),
            entries.join(other.file_name()),
        )
        .unwrap();
        assert_eq!(cache.read_entry(&other, 100), None);
        let mode = fs::metadata(entries.join(key.file_name()))
            .unwrap()
            .permissions();
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&mode) & 0o077, 0);
    }

    #[test]
    fn evicts_the_entries_used_longest_ago() {
        let tmp = TempDir::new().unwrap();
        let cache = Cache::new(tmp.path());
        fs::write(tmp.path().join("catalog.json"), [0; 100]).unwrap();
        fs::create_dir(tmp.path().join("fetch-busy")).unwrap();
        fs::write(tmp.path().join("fetch-busy/clone"), [0; 1000]).unwrap();
        let keys: Vec<EntryKey> = (0..4_u8)
            .map(|i| EntryKey::new("test", &[&[i]], "bin"))
            .collect();
        let old = SystemTime::now() - Duration::from_secs(1000);
        for (i, key) in (0_u64..).zip(&keys) {
            cache.write_entry(key, &[0; 50]).unwrap();
            let file = fs::File::options()
                .write(true)
                .open(tmp.path().join(ENTRIES).join(key.file_name()))
                .unwrap();
            file.set_modified(old + Duration::from_secs(i)).unwrap();
        }
        // Reading the oldest makes it the newest.
        assert!(cache.read_entry(&keys[0], 100).is_some());
        fs::write(tmp.path().join(ENTRIES).join(".partial-x"), [0; 7]).unwrap();

        let evicted = cache.evict(200).unwrap();
        assert_eq!(evicted.before, 100 + 4 * 50 + 7);
        assert_eq!(evicted.removed, 3);
        assert_eq!(evicted.after, 100 + 50 + 7);
        assert!(cache.read_entry(&keys[0], 100).is_some());
        assert!(keys[1..].iter().all(|k| cache.read_entry(k, 100).is_none()));
        assert!(tmp.path().join("catalog.json").exists());
        assert!(tmp.path().join("fetch-busy/clone").exists());

        // Nothing is removed under the limit, and an empty cache is fine.
        assert_eq!(cache.evict(1 << 20).unwrap().removed, 0);
        let empty = Cache::new(tmp.path().join("none"));
        assert_eq!(empty.evict(0).unwrap(), Evicted::default());
    }
}
