//! Imports every scheme in a clone of tinted-theming/schemes.
//!
//! Runs only when `MOTIF_TINTED_CORPUS` names the clone. Every `.yaml` and
//! `.yml` file in its `base16` and `base24` folders must load as a scheme of
//! that system and map onto a valid palette.

use std::fs;
use std::path::{Path, PathBuf};

use motif_core::tinted::TintedScheme;
use motif_core::{Options, Palette, Source, SourceKind};

fn schemes(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .expect("scheme folder")
        .map(|entry| entry.expect("scheme entry").path())
        .filter(|path| TintedScheme.detect_file(path))
        .collect();
    files.sort();
    files
}

#[test]
fn corpus_imports_and_validates() {
    let Some(corpus) = std::env::var_os("MOTIF_TINTED_CORPUS") else {
        return;
    };
    let corpus = Path::new(&corpus);
    let mut failures = Vec::new();
    let mut count = 0;
    for (folder, kind) in [
        ("base16", SourceKind::Base16),
        ("base24", SourceKind::Base24),
    ] {
        let files = schemes(&corpus.join(folder));
        assert!(!files.is_empty(), "no schemes in {folder}");
        for file in &files {
            count += 1;
            let loaded = match TintedScheme.load_file(file) {
                Ok(loaded) => loaded,
                Err(err) => {
                    failures.push(format!("{}: {err}", file.display()));
                    continue;
                }
            };
            if loaded.theme.provenance.kind != kind {
                failures.push(format!(
                    "{}: read as {}",
                    file.display(),
                    loaded.theme.provenance.kind
                ));
            }
            if !loaded.warnings.is_empty() {
                failures.push(format!("{}: {:?}", file.display(), loaded.warnings));
            }
            match Palette::from_theme(&loaded.theme, &Options::default()) {
                Ok(palette) => {
                    let report = palette.validate();
                    if !report.is_valid() {
                        failures.push(format!("{}: {:?}", file.display(), report.problems));
                    }
                }
                Err(err) => failures.push(format!("{}: {err}", file.display())),
            }
        }
    }
    println!("{count} schemes read");
    assert_eq!(failures, Vec::<String>::new());
}
