//! Imports Omarchy catalog themes over the network, as a user would.
//!
//! Runs only when `MOTIF_NETWORK_TEST` is set, and is meant to run in a
//! sandbox whose HOME is a scratch folder: it downloads the catalog and
//! clones each theme chosen, one at a time, and imports it with all its
//! wallpapers into HOME.
//!
//! `MOTIF_NETWORK_TEST` chooses the themes: `sample` for a few that cover
//! both Omarchy formats, light and dark themes, a Lua spec and
//! wallpapers, or `all` for the whole catalog. With `sample` every import
//! must succeed; with `all` a theme may fail, but only with exit status 1
//! and a message. `MOTIF_NETWORK_REPORT` names a file to write one line per
//! theme to: name, repository, status, attempts, seconds and the last line
//! motif printed. A failure that looks like the network's is tried again,
//! up to three attempts.

use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::time::Instant;

/// Themes that cover the formats and features motif reads.
const SAMPLE: &[&str] = &["Ash", "Aetheria", "Drac", "Forest Green", "Solarized Light"];

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").expect("HOME is set"))
}

fn motif(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_motif"))
        .args(args)
        .output()
        .expect("motif runs")
}

/// Runs motif, trying twice more after a failure that looks like the
/// network's rather than motif's, and returns the last output and the
/// number of attempts.
fn with_retries(args: &[&str]) -> (Output, u32) {
    let mut attempts = 1;
    loop {
        let output = motif(args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let network = [
            "timeout",
            "took longer",
            "cannot download",
            "Could not resolve",
            "unable to access",
        ]
        .iter()
        .any(|sign| stderr.contains(sign));
        if output.status.success() || !network || attempts == 3 {
            return (output, attempts);
        }
        attempts += 1;
        std::thread::sleep(std::time::Duration::from_secs(10));
    }
}

#[test]
fn imports_catalog_themes() {
    let Some(which) = std::env::var_os("MOTIF_NETWORK_TEST") else {
        return;
    };
    let all = which == "all";
    let output_dir = home().join("palettes");
    fs::create_dir_all(&output_dir).expect("palette folder");
    let output_dir = output_dir.to_str().expect("UTF-8 HOME").to_owned();

    let listed = with_retries(&["catalog", "--refresh", "--json"]).0;
    assert!(listed.status.success(), "{listed:?}");
    let catalog: serde_json::Value = serde_json::from_slice(&listed.stdout).expect("JSON");
    let entries: Vec<(String, String)> = catalog
        .as_array()
        .expect("a list")
        .iter()
        .map(|e| {
            (
                e["name"].as_str().expect("name").to_owned(),
                e["repo"].as_str().expect("repo").to_owned(),
            )
        })
        .filter(|(name, _)| all || SAMPLE.contains(&name.as_str()))
        .collect();
    if !all {
        assert_eq!(entries.len(), SAMPLE.len(), "every sample theme is listed");
    }

    let mut report = String::new();
    let mut failures = Vec::new();
    for (name, repo) in &entries {
        let start = Instant::now();
        let (output, attempts) = with_retries(&[
            "import",
            "--force",
            "--wallpapers",
            "all",
            "--output-dir",
            &output_dir,
            repo,
        ]);
        let seconds = start.elapsed().as_secs_f64();
        let stderr = String::from_utf8_lossy(&output.stderr);
        let status = output.status.code();
        let last = stderr
            .lines()
            .rfind(|l| !l.starts_with("motif: note:"))
            .unwrap_or("");
        let _ = writeln!(
            report,
            "{name}\t{repo}\t{}\t{attempts}\t{seconds:.1}\t{last}",
            status.map_or("signal".to_owned(), |c| c.to_string())
        );
        let clean = match status {
            Some(0) => true,
            Some(1) => all && stderr.starts_with("motif: ") && !stderr.contains("panicked"),
            _ => false,
        };
        if !clean {
            failures.push(format!("{name}: {status:?}: {stderr}"));
        }
    }
    if let Some(path) = std::env::var_os("MOTIF_NETWORK_REPORT") {
        fs::write(path, &report).expect("report");
    }
    assert_eq!(failures, Vec::<String>::new());
}
