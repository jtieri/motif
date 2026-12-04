//! The Base16 and Base24 source.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use super::{MAX_SCHEME_SIZE, Scheme};
use crate::file::{self, ReadError};
use crate::source::{LoadError, Loaded, Source, Warning};
use crate::theme::{Provenance, SourceKind};

/// Reads tinted-theming's Base16 and Base24 schemes.
///
/// A scheme is a single YAML file, so this source reads a file named on its
/// own as well as a folder holding exactly one, such as a repository made
/// for one scheme. Both systems are read by this one source; the theme's
/// provenance says which a scheme follows.
#[derive(Debug, Clone, Copy, Default)]
pub struct TintedScheme;

impl Source for TintedScheme {
    /// Returns [`SourceKind::Base16`], the system Base24 extends.
    fn kind(&self) -> SourceKind {
        SourceKind::Base16
    }

    fn detect(&self, dir: &Path) -> Result<bool, ReadError> {
        Ok(!scheme_files(dir)?.is_empty())
    }

    fn load(&self, dir: &Path) -> Result<Loaded, LoadError> {
        let mut files = scheme_files(dir)?;
        match files.len() {
            0 => Err(LoadError::Unrecognized {
                path: dir.to_owned(),
            }),
            1 => self.load_file(&files.remove(0)),
            _ => Err(LoadError::SeveralSchemes {
                path: dir.to_owned(),
                files: files
                    .iter()
                    .filter_map(|f| f.file_name())
                    .map(|name| name.to_string_lossy().into_owned())
                    .collect(),
            }),
        }
    }

    fn detect_file(&self, path: &Path) -> bool {
        is_yaml(path.file_name().unwrap_or_default())
    }

    fn load_file(&self, path: &Path) -> Result<Loaded, LoadError> {
        let bytes = file::read_capped(path, MAX_SCHEME_SIZE)?;
        let scheme = Scheme::parse(&bytes).map_err(|source| LoadError::Scheme {
            path: path.to_owned(),
            source,
        })?;
        let mut warnings = Vec::new();
        if let Some(variant) = &scheme.variant
            && !variant.eq_ignore_ascii_case("dark")
            && !variant.eq_ignore_ascii_case("light")
        {
            warnings.push(Warning {
                path: path.to_owned(),
                line: None,
                message: format!(
                    "variant {variant:?} is neither dark nor light; the scheme is {} by its colors",
                    scheme.mode()
                ),
            });
        }
        let provenance = Provenance::local(scheme.system.source_kind(), path);
        Ok(Loaded {
            theme: scheme.to_theme(provenance),
            warnings,
        })
    }
}

/// Reports whether a file name has a `.yaml` or `.yml` extension and is not
/// hidden. tinted-theming's builders ignore hidden files.
fn is_yaml(name: &OsStr) -> bool {
    let path = Path::new(name);
    let hidden = name.as_encoded_bytes().starts_with(b".");
    let yaml = path
        .extension()
        .and_then(OsStr::to_str)
        .is_some_and(|e| e.eq_ignore_ascii_case("yaml") || e.eq_ignore_ascii_case("yml"));
    yaml && !hidden
}

/// Returns the scheme files directly in `dir`, sorted. Folders are skipped;
/// a symbolic link with a scheme's name is an error.
fn scheme_files(dir: &Path) -> Result<Vec<PathBuf>, ReadError> {
    let io_error = |source| ReadError::Io {
        path: dir.to_owned(),
        source,
    };
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).map_err(io_error)? {
        let entry = entry.map_err(io_error)?;
        if !is_yaml(&entry.file_name()) {
            continue;
        }
        let path = entry.path();
        if file::is_regular_file(&path)? {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Mode;
    use tempfile::TempDir;

    const SCHEME: &str = "system: base16\nname: Tiny\nvariant: dark\npalette:\n  \
        base00: '000000'\n  base01: '111111'\n  base02: '222222'\n  base03: '333333'\n  \
        base04: '444444'\n  base05: '555555'\n  base06: '666666'\n  base07: '777777'\n  \
        base08: '880000'\n  base09: '884400'\n  base0A: '888800'\n  base0B: '008800'\n  \
        base0C: '008888'\n  base0D: '000088'\n  base0E: '880088'\n  base0F: '442200'\n";

    #[test]
    fn loads_a_file() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("tiny.yaml");
        fs::write(&path, SCHEME).unwrap();
        assert!(TintedScheme.detect_file(&path));
        let loaded = TintedScheme.load_file(&path).unwrap();
        assert_eq!(loaded.theme.name, "Tiny");
        assert_eq!(loaded.theme.provenance.kind, SourceKind::Base16);
        assert_eq!(
            loaded.theme.provenance.path.as_deref(),
            Some(path.as_path())
        );
        assert_eq!(loaded.warnings, []);
        assert_eq!(crate::source::load_path(&path).unwrap(), loaded);
    }

    #[test]
    fn loads_a_folder_with_one_scheme() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path();
        assert!(!TintedScheme.detect(dir).unwrap());
        fs::write(dir.join(".hidden.yaml"), "not: a scheme").unwrap();
        fs::write(dir.join("README.md"), "# Tiny").unwrap();
        fs::create_dir(dir.join("dir.yaml")).unwrap();
        assert!(!TintedScheme.detect(dir).unwrap());
        fs::write(dir.join("tiny.YML"), SCHEME).unwrap();
        assert!(TintedScheme.detect(dir).unwrap());
        let loaded = crate::source::load(dir).unwrap();
        assert_eq!(loaded.theme.name, "Tiny");

        fs::write(dir.join("other.yaml"), SCHEME).unwrap();
        let err = crate::source::load(dir).unwrap_err();
        assert!(
            matches!(&err, LoadError::SeveralSchemes { files, .. } if files == &["other.yaml", "tiny.YML"])
        );
        assert!(
            err.to_string()
                .ends_with("holds more than one scheme: other.yaml, tiny.YML")
        );
    }

    #[test]
    fn prefers_an_omarchy_theme() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path();
        fs::write(dir.join("scheme.yaml"), SCHEME).unwrap();
        fs::write(
            dir.join("colors.toml"),
            "background = \"#ffffff\"\nforeground = \"#000000\"\n",
        )
        .unwrap();
        let err = crate::source::load(dir).unwrap_err();
        assert!(matches!(err, LoadError::Omarchy { .. }));
    }

    #[test]
    fn refuses_unsafe_files() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path();
        fs::write(dir.join("real"), SCHEME).unwrap();
        std::os::unix::fs::symlink("real", dir.join("link.yaml")).unwrap();
        assert!(matches!(
            TintedScheme.detect(dir),
            Err(ReadError::Symlink { .. })
        ));
        assert!(matches!(
            TintedScheme.load_file(&dir.join("link.yaml")),
            Err(LoadError::Read(ReadError::Symlink { .. }))
        ));
        fs::remove_file(dir.join("link.yaml")).unwrap();

        let large = format!("{SCHEME}{}", "# padding\n".repeat(7000));
        fs::write(dir.join("large.yaml"), large).unwrap();
        assert!(matches!(
            TintedScheme.load(dir),
            Err(LoadError::Read(ReadError::TooLarge { .. }))
        ));
    }

    #[test]
    fn reports_a_malformed_scheme() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("bad.yaml");
        fs::write(&path, SCHEME.replace("'884400'", "'88440'")).unwrap();
        let err = TintedScheme.load_file(&path).unwrap_err();
        assert!(matches!(err, LoadError::Scheme { .. }));
        let cause = std::error::Error::source(&err).unwrap().to_string();
        assert_eq!(
            cause,
            "line 14: base09 = \"88440\" is not a color of six hex digits"
        );
    }

    #[test]
    fn warns_about_an_unknown_variant() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("odd.yaml");
        fs::write(&path, SCHEME.replace("variant: dark", "variant: dusk")).unwrap();
        let loaded = TintedScheme.load_file(&path).unwrap();
        assert_eq!(loaded.theme.mode, Mode::Dark);
        assert_eq!(loaded.warnings.len(), 1);
        assert!(loaded.warnings[0].message.starts_with("variant \"dusk\""));
    }

    #[test]
    fn refuses_a_file_of_another_format() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("colors.toml");
        fs::write(&path, "background = \"#000000\"\n").unwrap();
        assert!(matches!(
            crate::source::load_path(&path),
            Err(LoadError::UnrecognizedFile { .. })
        ));
    }
}
