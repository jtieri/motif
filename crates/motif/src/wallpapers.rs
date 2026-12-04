//! `motif wallpapers`: lists a theme's wallpapers.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::{self, Write};

use motif_core::wallpaper::{Scan, WallpaperError};

use crate::locate::{self, LocateError};

/// List a theme's wallpapers.
///
/// Prints the name, dimensions and size of each wallpaper `motif import
/// --wallpapers` can copy. Files it would not copy are listed on standard
/// error with the reason.
#[derive(Debug, clap::Args)]
#[command(after_help = "\\
Examples:
  motif wallpapers 'Tokyo Night'
  motif wallpapers --json owner/omarchy-nord-theme | jq -r '.images[].name'")]
pub(crate) struct Args {
    /// The theme: a folder, an https:// URL, owner/repo or a catalog name.
    #[arg(value_name = "THEME")]
    theme: OsString,

    /// Print JSON: the images, and the files left out with the reason.
    #[arg(long)]
    json: bool,
}

/// The error returned when the wallpapers cannot be listed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ListError {
    #[error(transparent)]
    Locate(#[from] LocateError),
    #[error(transparent)]
    Wallpaper(#[from] WallpaperError),
    #[error("cannot write to standard output")]
    Stdout(#[source] io::Error),
}

/// Runs `motif wallpapers`.
pub(crate) fn run(args: &Args) -> Result<(), ListError> {
    let located = locate::locate(&args.theme)?;
    let scan = located.wallpapers()?;
    let text = if args.json {
        json(&scan)
    } else {
        for rejected in &scan.rejected {
            crate::diagnostic(&format!("motif: note: {rejected}"));
        }
        table(&scan)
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

/// Returns one line per image: name, dimensions and size, aligned.
fn table(scan: &Scan) -> String {
    let rows: Vec<[String; 3]> = scan
        .images
        .iter()
        .map(|i| {
            [
                i.name.clone(),
                format!("{}x{}", i.width, i.height),
                size(i.bytes),
            ]
        })
        .collect();
    let width = |col: usize| {
        rows.iter()
            .map(|r| r[col].chars().count())
            .max()
            .unwrap_or(0)
    };
    let (name_width, dims_width, size_width) = (width(0), width(1), width(2));
    let mut out = String::new();
    for [name, dims, bytes] in &rows {
        let _ = writeln!(
            out,
            "{name:<name_width$}  {dims:>dims_width$}  {bytes:>size_width$}"
        );
    }
    out
}

/// Returns a size in the largest unit that keeps it at least 1, with one
/// decimal, as `ls -h` does.
pub(crate) fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut value = bytes;
    let mut unit = 0;
    while value >= 1024 * 1024 && unit < UNITS.len() - 2 {
        value /= 1024;
        unit += 1;
    }
    if value < 1024 {
        return format!("{value} {}", UNITS[unit]);
    }
    // Tenths of the next unit, rounded.
    let tenths = (value * 10 + 512) / 1024;
    format!("{}.{} {}", tenths / 10, tenths % 10, UNITS[unit + 1])
}

/// Returns the scan as JSON.
fn json(scan: &Scan) -> String {
    let images: Vec<serde_json::Value> = scan
        .images
        .iter()
        .map(|i| {
            serde_json::json!({
                "name": i.name,
                "format": i.format.as_str(),
                "width": i.width,
                "height": i.height,
                "bytes": i.bytes,
            })
        })
        .collect();
    let rejected: Vec<serde_json::Value> = scan
        .rejected
        .iter()
        .map(|r| serde_json::json!({ "name": r.name, "reason": r.reason.to_string() }))
        .collect();
    let mut out = serde_json::to_string_pretty(&serde_json::json!({
        "images": images,
        "rejected": rejected,
    }))
    .unwrap_or_default();
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prints_sizes_like_ls() {
        assert_eq!(size(0), "0 B");
        assert_eq!(size(1023), "1023 B");
        assert_eq!(size(1024), "1.0 KiB");
        assert_eq!(size(1536), "1.5 KiB");
        assert_eq!(size(25 * 1024 * 1024 + 300 * 1024), "25.3 MiB");
        assert_eq!(size(3 * 1024 * 1024 * 1024), "3.0 GiB");
    }
}
