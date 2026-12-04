//! Imports themes from the copies of repositories motif keeps in its cache,
//! as the browser's Omarchy, Base16 and Base24 collections list them.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../motif-core/tests/fixtures")
}

/// Lays out a kept copy in the cache under `home` and returns its files
/// folder.
fn kept(home: &Path, name: &str, remote: &str) -> PathBuf {
    let copy = home.join(".cache/motif/sources").join(name);
    fs::create_dir_all(copy.join("files")).expect("kept copy");
    fs::write(copy.join("commit"), format!("{COMMIT}\n")).expect("commit");
    fs::write(copy.join("remote"), format!("{remote}\n")).expect("remote");
    copy.join("files")
}

/// Runs `motif import --dry-run` with a clean environment whose home is
/// `home`, and returns the palette's `meta.source`.
fn source(home: &Path, theme: &Path) -> serde_json::Value {
    let output: Output = Command::new(env!("CARGO_BIN_EXE_motif"))
        .args([
            &"import" as &dyn AsRef<std::ffi::OsStr>,
            &"--dry-run",
            &theme,
        ])
        .env_clear()
        .env("HOME", home)
        .output()
        .expect("motif runs");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let doc: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    doc["meta"]["source"].clone()
}

#[test]
fn records_the_repository_and_commit_of_an_omarchy_theme() {
    let tmp = TempDir::new().expect("temp dir");
    let files = kept(
        tmp.path(),
        "omarchy-themes",
        "https://github.com/omacom/omarchy",
    );
    let theme = files.join("catppuccin");
    fs::create_dir(&theme).expect("theme folder");
    fs::copy(
        fixtures().join("omarchy/themes/catppuccin/colors.toml"),
        theme.join("colors.toml"),
    )
    .expect("copy");
    let source = source(tmp.path(), &theme);
    assert_eq!(source["url"], "https://github.com/omacom/omarchy");
    assert_eq!(source["commit"], COMMIT);
    assert_eq!(source["kind"], "omarchy-colors");
}

#[test]
fn records_the_repository_and_commit_of_a_scheme() {
    let tmp = TempDir::new().expect("temp dir");
    let files = kept(
        tmp.path(),
        "tinted-schemes",
        "https://github.com/tinted-theming/schemes",
    );
    for (system, file) in [("base16", "ayu-dark.yaml"), ("base24", "dracula.yaml")] {
        fs::create_dir_all(files.join(system)).expect("system folder");
        let scheme = files.join(system).join(file);
        fs::copy(
            fixtures().join("tinted/schemes").join(system).join(file),
            &scheme,
        )
        .expect("copy");
        let source = source(tmp.path(), &scheme);
        assert_eq!(source["url"], "https://github.com/tinted-theming/schemes");
        assert_eq!(source["commit"], COMMIT);
        assert_eq!(source["kind"], system);
    }
}

#[test]
fn a_folder_outside_the_cache_records_no_repository() {
    let tmp = TempDir::new().expect("temp dir");
    let source = source(tmp.path(), &fixtures().join("omarchy/themes/catppuccin"));
    assert_eq!(source.get("url"), None);
    assert_eq!(source.get("commit"), None);
}
