//! The Omarchy theme catalog listed on omarchy.org.
//!
//! The site lists community themes from a JSON file in its repository,
//! omacom-io/omarchy-site. motif downloads that file over HTTPS, checks each
//! entry and keeps a copy in its cache, so later commands work offline.

use std::cmp::Reverse;
use std::path::Path;
use std::time::{Duration, SystemTime};

use serde_json::Value;

use crate::cache::Cache;
use crate::fetch::Remote;
use crate::file::{self, ReadError};
use crate::http::{self, HttpError};
use crate::store::{self, Overwrite, WriteError};

/// Where the catalog index is downloaded from.
pub const INDEX_URL: &str =
    "https://raw.githubusercontent.com/omacom-io/omarchy-site/master/src/data/themes.json";

/// The largest index accepted, in bytes. It is about 32 KB today.
pub const MAX_INDEX_SIZE: u64 = 4 * 1024 * 1024;

/// The most entries read from the index.
pub const MAX_ENTRIES: usize = 10_000;

/// The longest theme name accepted, in characters.
const MAX_NAME_LEN: usize = 100;

/// How many close matches a failed lookup offers.
const CLOSEST: usize = 5;

/// A theme in the catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The name the site shows.
    pub name: String,
    /// The theme's repository.
    pub repo: Remote,
}

/// The catalog's themes, in the site's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalog {
    entries: Vec<Entry>,
    skipped: usize,
    fetched: Option<SystemTime>,
}

/// The result of looking a theme up by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup<'a> {
    /// Exactly one theme matches.
    Found(&'a Entry),
    /// More than one theme matches.
    Ambiguous(Vec<&'a Entry>),
    /// No theme matches; these are the closest names.
    Missing(Vec<&'a Entry>),
}

/// The error returned when the catalog cannot be loaded.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CatalogError {
    /// The index could not be downloaded.
    #[error("cannot download the catalog from {INDEX_URL}")]
    Fetch(#[source] HttpError),
    /// The cached index could not be read.
    #[error(transparent)]
    Read(#[from] ReadError),
    /// The index is not a list of themes.
    #[error("the catalog index is invalid: {reason}")]
    Invalid {
        /// What is wrong with it.
        reason: String,
    },
    /// The index could not be saved in the cache.
    #[error("cannot save the catalog")]
    Write(#[source] WriteError),
    /// The cache folder could not be created.
    #[error("cannot create the cache folder {}", path.display())]
    Cache {
        /// The folder.
        path: std::path::PathBuf,
        /// The underlying error.
        #[source]
        source: std::io::Error,
    },
}

impl Catalog {
    /// Reads an index: a JSON list of objects with a `name` and a `repo`.
    ///
    /// Entries without a plain name or an `https://` repository motif can
    /// fetch from are left out and counted in [`skipped`](Self::skipped).
    ///
    /// # Errors
    ///
    /// Returns [`CatalogError::Invalid`] if the index is not a JSON list or
    /// is too long.
    pub fn parse(bytes: &[u8]) -> Result<Self, CatalogError> {
        let invalid = |reason: &str| CatalogError::Invalid {
            reason: reason.to_owned(),
        };
        let value: Value =
            serde_json::from_slice(bytes).map_err(|err| invalid(&err.to_string()))?;
        let Value::Array(items) = value else {
            return Err(invalid("it is not a list"));
        };
        if items.len() > MAX_ENTRIES {
            return Err(invalid(&format!("it has more than {MAX_ENTRIES} entries")));
        }
        let total = items.len();
        let entries: Vec<Entry> = items.iter().filter_map(entry).collect();
        Ok(Self {
            skipped: total - entries.len(),
            entries,
            fetched: None,
        })
    }

    /// Loads the catalog from the cache, downloading it first if it is not
    /// cached, if the cached copy is invalid, or if `refresh` is set.
    ///
    /// # Errors
    ///
    /// Returns a [`CatalogError`] if the download, the check or the save
    /// fails.
    pub fn load(cache: &Cache, refresh: bool) -> Result<Self, CatalogError> {
        let path = cache.catalog_path();
        if !refresh && file::is_regular_file(&path)? {
            let bytes = file::read_capped(&path, MAX_INDEX_SIZE)?;
            if let Ok(mut catalog) = Self::parse(&bytes) {
                catalog.fetched = modified(&path);
                return Ok(catalog);
            }
        }
        let bytes = http::get(INDEX_URL, MAX_INDEX_SIZE).map_err(CatalogError::Fetch)?;
        let mut catalog = Self::parse(&bytes)?;
        cache.create().map_err(|source| CatalogError::Cache {
            path: cache.root().to_owned(),
            source,
        })?;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("catalog.json");
        store::write_atomic(cache.root(), name, &bytes, Overwrite::Allow)
            .map_err(CatalogError::Write)?;
        catalog.fetched = Some(SystemTime::now());
        Ok(catalog)
    }

    /// Returns the themes.
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Returns how many entries of the index were left out.
    #[must_use]
    pub fn skipped(&self) -> usize {
        self.skipped
    }

    /// Returns how long ago the index was downloaded, if known.
    #[must_use]
    pub fn age(&self) -> Option<Duration> {
        self.fetched
            .and_then(|t| SystemTime::now().duration_since(t).ok())
    }

    /// Returns the themes whose name or repository contains `query`,
    /// ignoring case.
    #[must_use]
    pub fn search(&self, query: &str) -> Vec<&Entry> {
        let query = query.to_lowercase();
        self.entries
            .iter()
            .filter(|e| {
                e.name.to_lowercase().contains(&query)
                    || e.repo.as_str().to_lowercase().contains(&query)
            })
            .collect()
    }

    /// Looks a theme up by its name, its repository's name, `owner/repo` or
    /// its URL, ignoring case.
    #[must_use]
    pub fn find(&self, query: &str) -> Lookup<'_> {
        let query = query.trim().trim_end_matches('/').to_lowercase();
        let matches: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|e| {
                [
                    e.name.as_str(),
                    e.repo.name(),
                    e.repo.path(),
                    e.repo.as_str(),
                ]
                .iter()
                .any(|key| key.to_lowercase() == query)
            })
            .collect();
        match matches.as_slice() {
            [one] => Lookup::Found(one),
            [] => Lookup::Missing(self.closest(&query)),
            _ => Lookup::Ambiguous(matches),
        }
    }

    /// Returns the themes whose names are closest to `query`: those that
    /// contain it first, then by edit distance.
    fn closest(&self, query: &str) -> Vec<&Entry> {
        let mut ranked: Vec<(bool, usize, &Entry)> = self
            .entries
            .iter()
            .map(|e| {
                let name = e.name.to_lowercase();
                let contains = name.contains(query) || e.repo.name().to_lowercase().contains(query);
                (contains, distance(&name, query), e)
            })
            .collect();
        ranked.sort_by_key(|&(contains, distance, _)| (Reverse(contains), distance));
        ranked
            .into_iter()
            .take(CLOSEST)
            .map(|(_, _, e)| e)
            .collect()
    }
}

/// Reads one entry of the index, or `None` if it is unusable.
fn entry(item: &Value) -> Option<Entry> {
    let name = item.get("name")?.as_str()?.trim();
    let plain = !name.is_empty()
        && name.chars().count() <= MAX_NAME_LEN
        && !name.chars().any(char::is_control);
    let repo = Remote::parse(item.get("repo")?.as_str()?).ok()?;
    plain.then(|| Entry {
        name: name.to_owned(),
        repo,
    })
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Returns the Levenshtein distance between two strings, by character.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut previous = row[0];
        row[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let substitution = previous + usize::from(ca != cb);
            previous = row[j + 1];
            row[j + 1] = substitution.min(row[j] + 1).min(previous + 1);
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    const INDEX: &str = r#"[
  {"repo": "https://github.com/a/omarchy-ash-theme", "image": "/x.webp", "name": "Ash"},
  {"repo": "https://github.com/b/omarchy-ashen-theme/", "name": "Ashen"},
  {"repo": "https://github.com/c/nord", "name": "Nord"},
  {"repo": "https://github.com/d/nord", "name": "Nord Frost"},
  {"repo": "http://github.com/e/insecure", "name": "Insecure"},
  {"repo": "https://github.com/f/ok", "name": "Bad\u001b[2J"},
  {"name": "No repo"},
  42
]"#;

    fn catalog() -> Catalog {
        Catalog::parse(INDEX.as_bytes()).unwrap()
    }

    #[test]
    fn reads_the_index_and_skips_unusable_entries() {
        let catalog = catalog();
        let names: Vec<&str> = catalog.entries().iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Ash", "Ashen", "Nord", "Nord Frost"]);
        assert_eq!(catalog.skipped(), 4);
        assert_eq!(
            catalog.entries()[1].repo.as_str(),
            "https://github.com/b/omarchy-ashen-theme"
        );
        assert_eq!(catalog.age(), None);
    }

    #[test]
    fn refuses_what_is_not_a_list() {
        for index in ["{}", "", "[", "\"x\""] {
            assert!(matches!(
                Catalog::parse(index.as_bytes()),
                Err(CatalogError::Invalid { .. })
            ));
        }
        let long = format!("[{}0]", "0,".repeat(MAX_ENTRIES));
        assert!(Catalog::parse(long.as_bytes()).is_err());
    }

    #[test]
    fn searches_names_and_repositories() {
        let catalog = catalog();
        let found =
            |q| -> Vec<String> { catalog.search(q).iter().map(|e| e.name.clone()).collect() };
        assert_eq!(found("ASH"), ["Ash", "Ashen"]);
        assert_eq!(found("d/nord"), ["Nord Frost"]);
        assert_eq!(found(""), ["Ash", "Ashen", "Nord", "Nord Frost"]);
    }

    #[test]
    fn finds_exact_matches_only() {
        let catalog = catalog();
        for query in [
            "ash",
            "omarchy-ash-theme",
            "A/omarchy-ash-theme",
            "https://github.com/a/omarchy-ash-theme/",
        ] {
            assert!(
                matches!(catalog.find(query), Lookup::Found(e) if e.name == "Ash"),
                "{query}"
            );
        }
        assert!(matches!(catalog.find("Nord Frost"), Lookup::Found(e) if e.name == "Nord Frost"));
        // "nord" is one theme's name and two repositories' name.
        assert!(matches!(catalog.find("nord"), Lookup::Ambiguous(v) if v.len() == 2));
        let Lookup::Missing(closest) = catalog.find("frost") else {
            panic!("frost is not a name");
        };
        assert_eq!(closest[0].name, "Nord Frost");
        let Lookup::Missing(closest) = catalog.find("ashn") else {
            panic!("ashn is not a name");
        };
        assert_eq!(closest[0].name, "Ash");
    }

    #[test]
    fn measures_edit_distance() {
        assert_eq!(distance("", ""), 0);
        assert_eq!(distance("ash", "ashen"), 2);
        assert_eq!(distance("kitten", "sitting"), 3);
        assert_eq!(distance("é", "e"), 1);
    }
}
