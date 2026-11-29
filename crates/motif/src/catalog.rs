//! `motif catalog`: lists the Omarchy theme catalog.

use std::io::{self, Write};
use std::time::Duration;

use motif_core::catalog::{Catalog, CatalogError, Entry};

use crate::locate::{self, LocateError};

/// How old the cached catalog may be before motif says so.
const OLD: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// List the themes in the Omarchy catalog.
///
/// Prints each theme's name and repository. The catalog is downloaded from
/// omarchy.org's repository the first time and kept in motif's cache;
/// --refresh downloads it again. Any name listed can be passed to
/// `motif import`.
#[derive(Debug, clap::Args)]
#[command(after_help = "\\
Examples:
  motif catalog
  motif catalog nord
  motif catalog --json | jq -r '.[].repo'")]
pub(crate) struct Args {
    /// List only themes whose name or repository contains QUERY, ignoring
    /// case.
    #[arg(value_name = "QUERY")]
    query: Option<String>,

    /// Download the catalog again.
    #[arg(long)]
    refresh: bool,

    /// Print a JSON list of objects with a name and a repo.
    #[arg(long)]
    json: bool,
}

/// The error returned when the catalog cannot be listed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ListError {
    #[error(transparent)]
    Locate(#[from] LocateError),
    #[error(transparent)]
    Catalog(#[from] CatalogError),
    #[error("cannot write to standard output")]
    Stdout(#[source] io::Error),
}

/// Runs `motif catalog`.
pub(crate) fn run(args: &Args) -> Result<(), ListError> {
    let catalog = Catalog::load(&locate::cache()?, args.refresh)?;
    if let Some(age) = catalog.age().filter(|age| *age > OLD) {
        let days = age.as_secs() / (24 * 60 * 60);
        crate::diagnostic(&format!(
            "motif: note: the catalog was downloaded {days} days ago; --refresh downloads it again"
        ));
    }
    if catalog.skipped() > 0 {
        crate::warning(&format_args!(
            "left out {} catalog entries without a name or an https:// repository",
            catalog.skipped()
        ));
    }
    let entries: Vec<&Entry> = match &args.query {
        Some(query) => catalog.search(query),
        None => catalog.entries().iter().collect(),
    };
    let text = if args.json {
        json(&entries)
    } else {
        table(&entries)
    };
    let mut stdout = io::stdout().lock();
    match stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
    {
        Err(err) if err.kind() != io::ErrorKind::BrokenPipe => Err(ListError::Stdout(err)),
        _ => Ok(()),
    }
}

/// Returns the entries as two aligned columns.
fn table(entries: &[&Entry]) -> String {
    let width = entries
        .iter()
        .map(|e| e.name.chars().count())
        .max()
        .unwrap_or(0);
    let mut out = String::new();
    for entry in entries {
        let pad = width - entry.name.chars().count();
        out.push_str(&entry.name);
        out.extend(std::iter::repeat_n(' ', pad + 2));
        out.push_str(entry.repo.as_str());
        out.push('\n');
    }
    out
}

/// Returns the entries as a JSON list.
fn json(entries: &[&Entry]) -> String {
    let list: Vec<serde_json::Value> = entries
        .iter()
        .map(|e| serde_json::json!({ "name": e.name, "repo": e.repo.as_str() }))
        .collect();
    let mut out = serde_json::to_string_pretty(&list).unwrap_or_default();
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aligns_the_table() {
        let catalog = Catalog::parse(
            br#"[{"name": "Ash", "repo": "https://github.com/a/ash"},
                 {"name": "Nord Frost", "repo": "https://github.com/b/nord"}]"#,
        )
        .unwrap();
        let entries: Vec<&Entry> = catalog.entries().iter().collect();
        assert_eq!(
            table(&entries),
            "Ash         https://github.com/a/ash\nNord Frost  https://github.com/b/nord\n"
        );
        let parsed: serde_json::Value = serde_json::from_str(&json(&entries)).unwrap();
        assert_eq!(parsed[1]["repo"], "https://github.com/b/nord");
        assert_eq!(table(&[]), "");
    }
}
