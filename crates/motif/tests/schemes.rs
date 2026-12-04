//! Runs `motif import` and `motif preview` on Base16 and Base24 schemes.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

fn scheme(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../motif-core/tests/fixtures/tinted")
        .join(path)
}

/// Runs motif with a clean environment whose home is `home`.
fn motif(home: &Path, args: &[&dyn AsRef<std::ffi::OsStr>]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_motif"))
        .args(args)
        .env_clear()
        .env("HOME", home)
        .output()
        .expect("motif runs")
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).expect("UTF-8 stderr")
}

#[test]
fn imports_a_scheme_file() {
    let tmp = TempDir::new().expect("temp dir");
    let file = scheme("schemes/base24/dracula.yaml");
    fs::create_dir_all(tmp.path().join(".config/matugen/palettes")).expect("palette folder");
    let output = motif(tmp.path(), &[&"import", &file]);
    assert!(output.status.success(), "{}", stderr(&output));
    let saved = tmp.path().join(".config/matugen/palettes/dracula.json");
    assert!(stderr(&output).starts_with(&format!("motif: saved {}", saved.display())));
    let doc: serde_json::Value =
        serde_json::from_slice(&fs::read(&saved).expect("palette")).expect("JSON");
    assert_eq!(doc["meta"]["name"], "Dracula");
    assert_eq!(
        doc["meta"]["source"],
        serde_json::json!({ "kind": "base24" })
    );
    assert_eq!(doc["ansi"]["color9"], "#ff6e6e");
    assert_eq!(doc["palette"]["primary"], "#bd93f9");
    assert!(doc["meta"].get("wallpaper").is_none());

    // A scheme has no wallpapers to copy.
    let output = motif(
        tmp.path(),
        &[&"import", &"--dry-run", &"--wallpapers", &"all", &file],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(!tmp.path().join("Pictures").exists());
}

#[test]
fn imports_a_folder_holding_one_scheme() {
    let tmp = TempDir::new().expect("temp dir");
    let dir = tmp.path().join("base16-ayu-scheme");
    fs::create_dir(&dir).expect("folder");
    fs::copy(scheme("cases/legacy.yaml"), dir.join("ayu-dark.yaml")).expect("copy");
    fs::write(dir.join("README.md"), "# Ayu\n").expect("readme");
    let output = motif(tmp.path(), &[&"import", &"--dry-run", &"-q", &dir]);
    assert!(output.status.success(), "{}", stderr(&output));
    let doc: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(doc["meta"]["slug"], "ayu-dark");
    assert_eq!(doc["meta"]["source"]["kind"], "base16");

    fs::copy(scheme("cases/no-variant.yaml"), dir.join("paper.yml")).expect("copy");
    let output = motif(tmp.path(), &[&"import", &"--dry-run", &dir]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stderr(&output),
        format!(
            "motif: {} holds more than one scheme: ayu-dark.yaml, paper.yml\n",
            dir.display()
        )
    );
}

#[test]
fn reports_a_malformed_scheme() {
    let tmp = TempDir::new().expect("temp dir");
    let file = tmp.path().join("broken.yaml");
    for (text, cause) in [
        (
            "name: x\npalette: [1, 2]\n",
            "line 2: palette is not a mapping of colors",
        ),
        ("name: x\nname: y\n", "line 2: name is set more than once"),
        ("a: &x 1\nb: *x\n", "line 2: YAML aliases are not accepted"),
        ("name: \"x\n", "line 1: the YAML is invalid: "),
        (
            "system: base32\nname: x\n",
            "line 1: system \"base32\" is neither base16 nor base24",
        ),
    ] {
        fs::write(&file, text).expect("write");
        let output = motif(tmp.path(), &[&"import", &"--dry-run", &file]);
        assert_eq!(output.status.code(), Some(1), "{text}");
        let err = stderr(&output);
        let prefix = format!(
            "motif: {} is not a valid Base16 or Base24 scheme: {cause}",
            file.display()
        );
        assert!(err.starts_with(&prefix), "{err}");
        assert_eq!(output.stdout, b"");
    }

    fs::write(tmp.path().join("notes.txt"), "base00: 000000\n").expect("write");
    let output = motif(
        tmp.path(),
        &[&"import", &"--dry-run", &tmp.path().join("notes.txt")],
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).ends_with("notes.txt is not a theme file motif can read\n"));
}

#[test]
fn previews_a_scheme_file() {
    let tmp = TempDir::new().expect("temp dir");
    let out = tmp.path().join("ayu.png");
    let output = motif(
        tmp.path(),
        &[
            &"preview",
            &"--size",
            &"320x180",
            &scheme("schemes/base24/ayu-light.yaml"),
            &"-o",
            &out,
        ],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(fs::read(&out).expect("preview").starts_with(b"\x89PNG"));
}
