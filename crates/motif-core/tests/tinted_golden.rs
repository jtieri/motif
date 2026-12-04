//! Checks the themes and palettes made from a set of Base16 and Base24
//! schemes against the files under `fixtures/tinted/expected`.
//!
//! Run with `MOTIF_BLESS=1` to rewrite the files after an intended change.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use motif_core::tinted::TintedScheme;
use motif_core::{Color, Options, Palette, Source, SourceKind, Theme};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tinted")
}

/// Returns every fixture scheme, sorted by path.
fn schemes() -> Vec<PathBuf> {
    let mut files = Vec::new();
    for folder in ["schemes/base16", "schemes/base24", "cases"] {
        for entry in fs::read_dir(fixtures().join(folder)).expect("fixture folder") {
            files.push(entry.expect("fixture entry").path());
        }
    }
    files.sort();
    files
}

/// Lists a theme's fields, one per line.
fn dump(theme: &Theme) -> String {
    let mut out = String::new();
    let mut line = |key: &str, value: &dyn std::fmt::Display| {
        let _ = writeln!(out, "{key}\t{value}");
    };
    let optional = |color: Option<Color>| color.map_or_else(|| "-".to_owned(), |c| c.to_string());
    line("name", &theme.name);
    line("mode", &theme.mode);
    line("kind", &theme.provenance.kind);
    for (i, color) in theme.ansi.iter().enumerate() {
        line(&format!("color{i}"), color);
    }
    line("background", &theme.background.base);
    line("background.dark", &optional(theme.background.dark));
    line("background.darker", &optional(theme.background.darker));
    line("background.lighter", &optional(theme.background.lighter));
    line("foreground", &theme.foreground.base);
    line("foreground.dark", &optional(theme.foreground.dark));
    line("foreground.light", &optional(theme.foreground.light));
    line("foreground.bright", &optional(theme.foreground.bright));
    line("accent", &optional(theme.accent));
    line(
        "selection.foreground",
        &optional(theme.selection.foreground),
    );
    line(
        "selection.background",
        &optional(theme.selection.background),
    );
    line("muted", &optional(theme.muted));
    line("cursor", &optional(theme.cursor));
    for hue in &theme.hues {
        line(&format!("hue.{}", hue.name), &hue.color);
    }
    out
}

fn check(path: &Path, actual: &str, bless: bool) {
    if bless {
        fs::create_dir_all(path.parent().expect("parent")).expect("create folder");
        fs::write(path, actual).expect("write expected file");
    } else {
        let expected = fs::read_to_string(path).expect("expected file; run with MOTIF_BLESS=1");
        assert_eq!(actual, expected, "{}", path.display());
    }
}

#[test]
fn schemes_match_their_expected_files() {
    let bless = std::env::var_os("MOTIF_BLESS").is_some();
    let files = schemes();
    assert_eq!(files.len(), 12);
    for file in &files {
        let loaded = TintedScheme.load_file(file).expect("scheme loads");
        assert_eq!(loaded.warnings, [], "{}", file.display());
        let palette = Palette::from_theme(&loaded.theme, &Options::default()).expect("palette");
        let report = palette.validate();
        assert_eq!(report.problems, [], "{}", file.display());

        let stem = file.file_stem().expect("file name").to_string_lossy();
        let expected = fixtures().join("expected");
        check(
            &expected.join(format!("{stem}.tsv")),
            &dump(&loaded.theme),
            bless,
        );
        check(
            &expected.join(format!("{stem}.json")),
            &palette.to_json(),
            bless,
        );
    }
}

#[test]
fn reads_each_system_and_mode() {
    let theme = |path: &str| {
        TintedScheme
            .load_file(&fixtures().join(path))
            .expect("scheme loads")
            .theme
    };
    let dracula = theme("schemes/base24/dracula.yaml");
    assert_eq!(dracula.provenance.kind, SourceKind::Base24);
    assert_eq!(dracula.mode.as_str(), "dark");
    assert_eq!(dracula.ansi[9].to_string(), "#ff6e6e");
    assert_eq!(
        dracula
            .selection
            .background
            .map(|c| c.to_string())
            .as_deref(),
        Some("#44475a")
    );

    let latte = theme("schemes/base16/catppuccin-latte.yaml");
    assert_eq!(latte.provenance.kind, SourceKind::Base16);
    assert_eq!(latte.mode.as_str(), "light");
    assert_eq!(latte.ansi[9], latte.ansi[1]);

    assert_eq!(theme("cases/no-variant.yaml").mode.as_str(), "light");
    let legacy = theme("cases/legacy.yaml");
    assert_eq!(legacy.name, "Ayu Dark");
    assert_eq!(legacy.provenance.kind, SourceKind::Base16);
    assert_eq!(legacy.ansi[1].to_string(), "#f07178");
}
