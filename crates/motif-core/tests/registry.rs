//! Checks which themes the registry recognizes.
//!
//! Omarchy's built-in themes and synthetic Base16 themes are always checked.
//! Two more checks run only when given a folder: `MOTIF_OMARCHY_CORPUS`
//! names the catalog's color files, as for `omarchy_corpus.rs`, and
//! `MOTIF_TINTED_SCHEMES` names a clone of tinted-theming/schemes, in which
//! every scheme the registry names must exist.

use std::fs;
use std::path::{Path, PathBuf};

use motif_core::omarchy::{OmarchyAlacritty, OmarchyColors, display_name};
use motif_core::registry::{Registry, Rule};
use motif_core::{Mode, Options, Palette, Provenance, Source, SourceKind, Theme};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/omarchy/themes")
        .join(name)
}

fn built_in(name: &str) -> Theme {
    OmarchyColors
        .load(&fixture(name))
        .expect("theme loads")
        .theme
}

/// Returns the name of the variant `theme` is recognized as.
fn found(theme: &Theme) -> Option<&'static str> {
    Registry::builtin()
        .find(theme)
        .map(|m| m.variant.name.as_str())
}

/// Returns a theme with the given name, mode and provenance, and any colors.
fn named(name: &str, mode: Mode, provenance: Provenance) -> Theme {
    Theme {
        name: name.to_owned(),
        mode,
        provenance,
        ..built_in("nord")
    }
}

fn scheme(stem: &str, name: &str, mode: Mode) -> Theme {
    let path = format!("schemes/base16/{stem}.yaml");
    named(name, mode, Provenance::local(SourceKind::Base16, path))
}

fn omarchy(name: &str, mode: Mode) -> Theme {
    named(
        name,
        mode,
        Provenance::local(SourceKind::OmarchyColors, "theme"),
    )
}

#[test]
fn recognizes_omarchy_built_ins() {
    let expected = [
        ("catppuccin", Some("Catppuccin Mocha")),
        ("catppuccin-latte", Some("Catppuccin Latte")),
        ("everforest", Some("Everforest Dark")),
        ("gruvbox", Some("Gruvbox Dark")),
        ("kanagawa", Some("Kanagawa Wave")),
        ("nord", Some("Nord")),
        ("ristretto", Some("Monokai Pro Ristretto")),
        ("rose-pine", Some("Rosé Pine Dawn")),
        ("tokyo-night", Some("Tokyo Night")),
    ];
    let mut dirs: Vec<String> = fs::read_dir(fixture(""))
        .expect("fixtures")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    dirs.sort();
    for dir in &dirs {
        let want = expected
            .iter()
            .find(|(name, _)| name == dir)
            .and_then(|(_, variant)| *variant);
        assert_eq!(found(&built_in(dir)), want, "{dir}");
    }
}

#[test]
fn every_rule_recognizes_its_variant() {
    for (_, variant) in Registry::builtin().variants() {
        for name in &variant.rules.names {
            let theme = omarchy(name, variant.mode);
            assert_eq!(found(&theme), Some(variant.name.as_str()), "{name}");
            // Omarchy names a theme from its folder.
            let folder = format!("omarchy-{}-theme", name.to_lowercase().replace(' ', "-"));
            let theme = omarchy(&display_name(&folder), variant.mode);
            assert_eq!(found(&theme), Some(variant.name.as_str()), "{folder}");
        }
        for slug in &variant.rules.schemes {
            let theme = scheme(slug, "Some Other Name", variant.mode);
            assert_eq!(found(&theme), Some(variant.name.as_str()), "{slug}");
        }
        for repo in &variant.rules.omarchy {
            let mut provenance = Provenance::local(SourceKind::OmarchyColors, "x");
            provenance.url = Some(format!("{repo}.git"));
            let theme = named("Unrelated", variant.mode, provenance);
            let m = Registry::builtin().find(&theme).expect("a match");
            assert_eq!(m.variant.name, variant.name);
            assert_eq!(m.rule, Rule::Omarchy(repo));
        }
    }
}

#[test]
fn recognizes_base16_schemes_by_their_names_too() {
    // A scheme fetched from a repository has no path to take its slug from.
    let mut theme = scheme("x", "Gruvbox dark, hard", Mode::Dark);
    theme.provenance.path = None;
    assert_eq!(found(&theme), Some("Gruvbox Dark Hard"));
    assert_eq!(
        found(&scheme(
            "catppuccin-frappe",
            "Catppuccin Frappe",
            Mode::Dark
        )),
        Some("Catppuccin Frappé")
    );
    let theme = scheme("rose-pine", "Rosé Pine", Mode::Dark);
    let m = Registry::builtin().find(&theme).expect("a match");
    assert_eq!(m.rule, Rule::Scheme("rose-pine"));
}

#[test]
fn leaves_near_misses_alone() {
    let names = [
        ("Gruvbox Material", Mode::Dark),
        ("Gruvbox Lady", Mode::Dark),
        ("Catppuccin Dark", Mode::Dark),
        ("Tokyo Day", Mode::Light),
        ("Tokyoled", Mode::Dark),
        ("Flat Dracula", Mode::Dark),
        ("Monokai", Mode::Dark),
        ("Ristretto Light", Mode::Light),
        ("Solarized Osaka", Mode::Dark),
        ("Rose of Dune", Mode::Dark),
        ("Evergarden", Mode::Dark),
        ("Nord", Mode::Light),
        ("Dracula", Mode::Light),
        ("Tokyo Night Storm", Mode::Light),
        ("Catppuccin Latte", Mode::Dark),
        ("Kanagawa Paper", Mode::Dark),
    ];
    for (name, mode) in names {
        assert_eq!(found(&omarchy(name, mode)), None, "{name} ({mode})");
    }
    let schemes = [
        ("tokyo-night-light", "Tokyo Night Light", Mode::Light),
        (
            "tokyo-night-terminal-dark",
            "Tokyo Night Terminal Dark",
            Mode::Dark,
        ),
        (
            "gruvbox-material-dark-medium",
            "Gruvbox Material Dark, Medium",
            Mode::Dark,
        ),
        ("gruvbox-dark-pale", "Gruvbox dark, pale", Mode::Dark),
        ("nord-light", "Nord Light", Mode::Light),
        ("monokai", "Monokai", Mode::Dark),
        ("onedark-dark", "OneDark Dark", Mode::Dark),
        ("everforest-dark-hard", "Everforest Dark Hard", Mode::Light),
    ];
    for (stem, name, mode) in schemes {
        assert_eq!(found(&scheme(stem, name, mode)), None, "{stem}");
    }
}

#[test]
fn a_repository_rule_comes_before_a_name() {
    let mut provenance = Provenance::local(SourceKind::OmarchyColors, "x");
    provenance.url = Some("https://github.com/guilhermetk/omarchy-rose-pine-dark".to_owned());
    let theme = named("Rose Pine", Mode::Dark, provenance);
    let m = Registry::builtin().find(&theme).expect("a match");
    assert!(matches!(m.rule, Rule::Omarchy(_)), "{:?}", m.rule);
}

#[test]
fn a_match_names_the_ports_in_the_palette() {
    let theme = built_in("catppuccin");
    let mut palette = Palette::from_theme(&theme, &Options::default()).expect("palette");
    let generated = palette.meta.scheme_names.clone();
    let m = Registry::builtin().find(&theme).expect("a match");
    m.variant.apply(&mut palette);

    let names = &palette.meta.scheme_names;
    assert_eq!(names.nvim_colorscheme, "catppuccin-mocha");
    assert_eq!(names.zed_dark_theme, "Catppuccin Mocha");
    assert_eq!(names.zed_light_theme, generated.zed_light_theme);
    assert_eq!(
        names.gtk_theme,
        "catppuccin-mocha-lavender-standard+default"
    );
    assert_eq!(names.jetbrains_scheme, "Catppuccin Mocha");
    assert_eq!(names.papirus_folder_color, "cat-mocha-mauve");
    assert_eq!(names.cursor_theme, generated.cursor_theme);
    assert_eq!(names.gtk_icon_theme, generated.gtk_icon_theme);
    assert_eq!(names.obsidian_theme.as_deref(), Some("Catppuccin"));
    assert_eq!(
        names.obsidian_classes.as_deref(),
        Some(&["ctp-mocha".to_owned(), "ctp-accent-mauve".to_owned()][..])
    );
    assert!(palette.validate().is_valid());

    let json: serde_json::Value = serde_json::from_str(&palette.to_json()).expect("JSON");
    assert_eq!(
        json["meta"]["scheme_names"]["obsidian_classes"][0],
        "ctp-mocha"
    );
    // The accent picker keeps the generated GTK theme: the accents are the
    // theme's own hue names, which Catppuccin's prebuilt themes do not use.
    assert_eq!(json["meta"]["accents"]["gtk_theme"], "adw-gtk3-dark");
}

#[test]
fn a_light_zed_port_fills_the_light_slot() {
    let theme = built_in("rose-pine");
    let mut palette = Palette::from_theme(&theme, &Options::default()).expect("palette");
    Registry::builtin()
        .find(&theme)
        .expect("a match")
        .variant
        .apply(&mut palette);
    let names = &palette.meta.scheme_names;
    assert_eq!(names.zed_light_theme, "Rosé Pine Dawn");
    assert_eq!(names.zed_dark_theme, "Dotfiles");
    assert_eq!(names.obsidian_classes, None);
}

#[test]
fn an_unknown_theme_keeps_the_generated_ports() {
    let theme = built_in("lumon");
    assert_eq!(Registry::builtin().find(&theme), None);
    let json = Palette::from_theme(&theme, &Options::default())
        .expect("palette")
        .to_json();
    assert!(!json.contains("obsidian"));
}

/// The catalog themes the registry recognizes, by their corpus file, and
/// themes after a registered one that it must not take for it.
const CORPUS: &[(&str, Option<&str>)] = &[
    ("catlee_omarchy-dracula-theme", Some("Dracula")),
    ("guilhermetk_omarchy-rose-pine-dark", Some("Rosé Pine")),
    (
        "Memnoc_omarchy-rose-pine-moon-theme",
        Some("Rosé Pine Moon"),
    ),
    ("joaopinto15_omarchy-one-dark-theme", Some("One Dark")),
    ("sc0ttman_omarchy-one-dark-pro-theme", Some("One Dark")),
    ("Gazler_omarchy-solarized-theme", Some("Solarized Dark")),
    (
        "dfrico_omarchy-solarized-light-theme",
        Some("Solarized Light"),
    ),
    ("lexeko_omarchy-tokyo-day-theme", None),
    ("Luquatic_omarchy-catppuccin-dark", None),
    ("bjarneo_omarchy-monokai-theme", None),
    ("OldJobobo_omarchy-flat-dracula-theme", None),
    ("curbol_omarchy-gruvbox-material", None),
    ("Sinnohman_omarchy-gruvbox-lady-theme", None),
    ("motorsss_omarchy-solarizedosaka-theme", None),
    ("Justin-De-Sio_omarchy-tokyoled-theme", None),
    ("celsobenedetti_omarchy-evergarden", None),
    ("brokkoli71_omarchy-ristretto-light-theme", None),
];

/// Loads a corpus file as the theme Omarchy would install from its
/// repository: in a folder named after the repository, fetched from GitHub.
fn corpus_theme(file: &Path, scratch: &Path) -> Option<Theme> {
    let name = file.file_name()?.to_str()?;
    let (stem, format) = if let Some(stem) = name.strip_suffix(".colors.toml") {
        (stem, "colors.toml")
    } else {
        (name.strip_suffix(".alacritty.toml")?, "alacritty.toml")
    };
    let (owner, repo) = stem.split_once('_')?;
    let dir = scratch.join(repo);
    fs::create_dir_all(&dir).expect("theme folder");
    fs::copy(file, dir.join(format)).expect("copy");
    let light = file.with_file_name(format!("{stem}.light.mode"));
    if light.exists() {
        fs::write(dir.join("light.mode"), "").expect("light.mode");
    }
    let loaded = if format == "colors.toml" {
        OmarchyColors.load(&dir)
    } else {
        OmarchyAlacritty.load(&dir)
    };
    let mut theme = loaded.ok()?.theme;
    theme.provenance.url = Some(format!("https://github.com/{owner}/{repo}"));
    Some(theme)
}

#[test]
fn recognizes_catalog_themes() {
    let Some(corpus) = std::env::var_os("MOTIF_OMARCHY_CORPUS") else {
        return;
    };
    let corpus = PathBuf::from(corpus);
    let scratch = tempfile::tempdir().expect("scratch folder");
    let mut files: Vec<PathBuf> = fs::read_dir(&corpus)
        .expect("corpus")
        .map(|e| e.expect("entry").path())
        .collect();
    files.sort();
    let mut matched = Vec::new();
    let mut checked = 0;
    for (i, file) in files.iter().enumerate() {
        let Some(theme) = corpus_theme(file, &scratch.path().join(i.to_string())) else {
            continue;
        };
        checked += 1;
        let stem = file
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        let stem = stem.split('.').next().unwrap_or_default();
        let got = found(&theme);
        if let Some((_, want)) = CORPUS.iter().find(|(s, _)| *s == stem) {
            assert_eq!(got, *want, "{stem}");
        } else {
            assert_eq!(
                got, None,
                "{stem} is recognized; add it to CORPUS if that is right"
            );
        }
        if let Some(variant) = got {
            matched.push(format!("{stem} -> {variant}"));
        }
    }
    assert!(checked > 200, "only {checked} corpus themes loaded");
    let expected = CORPUS.iter().filter(|(_, v)| v.is_some()).count();
    assert_eq!(matched.len(), expected, "{matched:#?}");
    eprintln!(
        "{checked} catalog themes, {} recognized:\n{}",
        matched.len(),
        matched.join("\n")
    );
}

#[test]
fn every_scheme_exists_upstream() {
    let Some(schemes) = std::env::var_os("MOTIF_TINTED_SCHEMES") else {
        return;
    };
    let schemes = PathBuf::from(schemes);
    let mut count = 0;
    for (_, variant) in Registry::builtin().variants() {
        for slug in &variant.rules.schemes {
            count += 1;
            let file = format!("{slug}.yaml");
            assert!(
                schemes.join("base16").join(&file).is_file()
                    || schemes.join("base24").join(&file).is_file(),
                "{slug}: no such scheme"
            );
        }
    }
    eprintln!("{count} schemes found");

    // Every scheme in the clone is recognized as the registry says, both by
    // its file name and, as when fetched from a repository, by its name.
    let mut recognized = 0;
    for system in ["base16", "base24"] {
        let mut files: Vec<PathBuf> = fs::read_dir(schemes.join(system))
            .expect("schemes")
            .map(|e| e.expect("entry").path())
            .collect();
        files.sort();
        for file in files {
            let Some((name, mode)) = name_and_mode(&file) else {
                continue;
            };
            let stem = file.file_stem().and_then(|s| s.to_str()).expect("stem");
            let want = Registry::builtin()
                .variants()
                .find(|(_, v)| v.mode == mode && v.rules.schemes.iter().any(|s| s == stem))
                .map(|(_, v)| v.name.as_str());
            let mut theme = scheme(stem, &name, mode);
            assert_eq!(found(&theme), want, "{}", file.display());
            theme.provenance.path = None;
            assert_eq!(
                found(&theme),
                want,
                "{} by its name {name:?}",
                file.display()
            );
            recognized += usize::from(want.is_some());
        }
    }
    eprintln!("{recognized} scheme files recognized");
}

/// Reads a scheme's `name` and `variant` without a YAML parser.
fn name_and_mode(file: &Path) -> Option<(String, Mode)> {
    let text = fs::read_to_string(file).ok()?;
    let field = |key: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(key))
            .map(|value| value.trim().trim_matches('"').to_owned())
    };
    let mode = match field("variant:")?.as_str() {
        "dark" => Mode::Dark,
        "light" => Mode::Light,
        _ => return None,
    };
    Some((field("name:")?, mode))
}
