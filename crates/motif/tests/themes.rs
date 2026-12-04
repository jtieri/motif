//! Runs `motif import`, `motif wallpapers` and `motif catalog` with themes
//! named in each way motif accepts, without touching the network: the
//! catalog is placed in the cache beforehand, and addresses motif refuses
//! are refused before anything is fetched.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

/// A home folder with the configuration, cache and pictures folders in it.
struct Home {
    tmp: TempDir,
}

impl Home {
    fn new() -> Self {
        let home = Self {
            tmp: TempDir::new().expect("temp dir"),
        };
        fs::create_dir_all(home.palettes()).expect("palette folder");
        home
    }

    fn path(&self) -> &Path {
        self.tmp.path()
    }

    fn palettes(&self) -> PathBuf {
        self.path().join(".config/matugen/palettes")
    }

    fn wallpapers(&self) -> PathBuf {
        self.path().join("Pictures/wallpapers")
    }

    /// Runs motif with only HOME set.
    fn motif(&self, args: &[&dyn AsRef<std::ffi::OsStr>]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_motif"))
            .args(args)
            .env_clear()
            .env("HOME", self.path())
            .output()
            .expect("motif runs")
    }

    /// Makes a theme folder with two wallpapers and some files that are not.
    fn theme(&self) -> PathBuf {
        let dir = self.path().join("src/omarchy-paper-theme");
        let backgrounds = dir.join("backgrounds");
        fs::create_dir_all(&backgrounds).expect("folders");
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../motif-core/tests/fixtures/omarchy/themes/tokyo-night/colors.toml"),
            dir.join("colors.toml"),
        )
        .expect("colors.toml");
        fs::write(backgrounds.join("1-city.png"), image("city.png")).expect("png");
        fs::write(backgrounds.join("2-rain.png"), image("rain.png")).expect("png");
        fs::write(backgrounds.join("3-bomb.png"), png(90_000, 90_000)).expect("png");
        fs::write(backgrounds.join("4-anim.webp"), b"RIFF....WEBP").expect("webp");
        fs::write(backgrounds.join("5-leaf.webp"), image("leaf.webp")).expect("webp");
        dir
    }

    /// Places a catalog in the cache.
    fn catalog(&self) {
        let cache = self.path().join(".cache/motif");
        fs::create_dir_all(&cache).expect("cache");
        fs::write(
            cache.join("catalog.json"),
            r#"[
  {"name": "Nord", "repo": "https://github.com/a/omarchy-nord-theme"},
  {"name": "Nord Frost", "repo": "https://github.com/b/omarchy-nord-frost-theme"},
  {"name": "Twin", "repo": "https://github.com/c/twin"},
  {"name": "Twins", "repo": "https://github.com/d/twin"}
]"#,
        )
        .expect("catalog");
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("UTF-8 stdout")
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).expect("UTF-8 stderr")
}

/// Returns one of the small images in motif-core's fixtures.
fn image(name: &str) -> Vec<u8> {
    fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../motif-core/tests/fixtures/wallpapers")
            .join(name),
    )
    .expect("fixture image")
}

/// Returns a PNG header claiming the given size, with a valid checksum.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut chunk = b"IHDR".to_vec();
    chunk.extend_from_slice(&width.to_be_bytes());
    chunk.extend_from_slice(&height.to_be_bytes());
    chunk.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut crc = !0_u32;
    for &byte in &chunk {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    let mut bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0d".to_vec();
    bytes.extend_from_slice(&chunk);
    bytes.extend_from_slice(&(!crc).to_be_bytes());
    bytes
}

#[test]
fn copies_all_wallpapers_and_sets_the_first() {
    let home = Home::new();
    let theme = home.theme();
    let output = home.motif(&[&"import", &"--wallpapers", &"all", &theme]);
    assert!(output.status.success(), "{}", stderr(&output));
    let folder = home.wallpapers().join("paper");
    let err = stderr(&output);
    assert!(err.contains(&format!(
        "motif: copied 3 wallpapers into {}\n",
        folder.display()
    )));
    assert!(err.contains("motif: warning: not copying 3-bomb.png: claims 90000x90000 pixels"));
    assert!(err.contains("motif: warning: not copying 4-anim.webp: is not a valid webp image"));
    assert_eq!(
        fs::read(folder.join("2-rain.png")).expect("copied"),
        image("rain.png")
    );
    assert_eq!(
        fs::read(folder.join("5-leaf.webp")).expect("copied"),
        image("leaf.webp")
    );
    assert!(!folder.join("3-bomb.png").exists());

    let saved = fs::read_to_string(home.palettes().join("paper.json")).expect("palette");
    let doc: serde_json::Value = serde_json::from_str(&saved).expect("JSON");
    assert_eq!(doc["meta"]["wallpaper"], "paper/1-city.png");
    // meta.wallpaper sits where the dotfiles' own palettes put it.
    assert!(saved.find("\"wallpaper\"") > saved.find("\"scheme_names\""));
    assert!(saved.find("\"wallpaper\"") < saved.find("\"accents\""));
}

#[test]
fn copies_chosen_wallpapers_without_overwriting() {
    let home = Home::new();
    let theme = home.theme();
    let args: [&dyn AsRef<std::ffi::OsStr>; 6] = [
        &"import",
        &"--wallpapers",
        &"2-rain",
        &"--wallpaper",
        &"2-rain.png",
        &theme,
    ];
    let output = home.motif(&args);
    assert!(output.status.success(), "{}", stderr(&output));
    let folder = home.wallpapers().join("paper");
    assert_eq!(fs::read_dir(&folder).expect("folder").count(), 1);
    let doc: serde_json::Value =
        serde_json::from_slice(&fs::read(home.palettes().join("paper.json")).expect("palette"))
            .expect("JSON");
    assert_eq!(doc["meta"]["wallpaper"], "paper/2-rain.png");

    // A second import with a new slug would overwrite only the wallpaper.
    fs::write(folder.join("2-rain.png"), "mine").expect("write");
    fs::remove_file(home.palettes().join("paper.json")).expect("remove");
    let output = home.motif(&args);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("a wallpaper with this name exists; pass --force"));
    assert_eq!(fs::read(folder.join("2-rain.png")).expect("kept"), b"mine");
    assert!(
        !home.palettes().join("paper.json").exists(),
        "nothing saved"
    );
}

#[test]
fn refuses_wallpapers_it_cannot_copy() {
    let home = Home::new();
    let theme = home.theme();
    for (choice, message) in [
        (
            "3-bomb.png",
            "the wallpaper 3-bomb.png is not copied because it claims",
        ),
        (
            "missing.jpg",
            "the theme has no wallpaper \"missing.jpg\"; it has 1-city.png, 2-rain.png, 5-leaf.webp",
        ),
    ] {
        let output = home.motif(&[&"import", &"--wallpapers", &choice, &theme]);
        assert_eq!(output.status.code(), Some(1), "{choice}");
        assert!(stderr(&output).contains(message), "{}", stderr(&output));
    }
    let output = home.motif(&[
        &"import",
        &"--wallpapers",
        &"1-city.png",
        &"--wallpaper",
        &"2-rain.png",
        &theme,
    ]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("--wallpaper 2-rain.png is not one of"));

    // --wallpaper needs --wallpapers.
    let output = home.motif(&[&"import", &"--wallpaper", &"1-city.png", &theme]);
    assert_eq!(output.status.code(), Some(2));
    assert!(!home.wallpapers().exists());
    assert_eq!(fs::read_dir(home.palettes()).expect("folder").count(), 0);
}

#[test]
fn copies_nothing_when_a_wallpaper_does_not_decode() {
    let home = Home::new();
    let theme = home.theme();
    // A valid header with no image behind it passes the listing's checks.
    fs::write(theme.join("backgrounds/6-hollow.png"), png(64, 36)).expect("png");
    let output = home.motif(&[&"wallpapers", &theme]);
    assert!(stdout(&output).contains("6-hollow.png"));

    let output = home.motif(&[&"import", &"--wallpapers", &"all", &theme]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).starts_with("motif: 6-hollow.png is a damaged png image: "),
        "{}",
        stderr(&output)
    );
    assert!(!home.wallpapers().exists());
    assert_eq!(fs::read_dir(home.palettes()).expect("folder").count(), 0);
}

#[test]
fn copies_no_wallpapers_when_the_palette_cannot_be_saved() {
    let home = Home::new();
    let theme = home.theme();
    fs::remove_dir(home.palettes()).expect("remove");
    let output = home.motif(&[&"import", &"--wallpapers", &"all", &theme]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).ends_with("matugen/palettes is not a folder\n"));
    assert!(!home.wallpapers().exists());
}

#[test]
fn dry_run_copies_no_wallpapers() {
    let home = Home::new();
    let theme = home.theme();
    let output = home.motif(&[&"import", &"--dry-run", &"--wallpapers", &"all", &theme]);
    assert!(output.status.success());
    let doc: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(doc["meta"]["wallpaper"], "paper/1-city.png");
    assert!(!home.wallpapers().exists());
}

#[test]
fn lists_wallpapers() {
    let home = Home::new();
    let theme = home.theme();
    let output = home.motif(&[&"wallpapers", &theme]);
    assert!(output.status.success());
    assert_eq!(
        stdout(&output),
        "1-city.png   64x36  126 B\n2-rain.png   80x45  159 B\n5-leaf.webp  40x24   86 B\n"
    );
    assert!(stderr(&output).contains("motif: note: 3-bomb.png: claims 90000x90000"));

    let output = home.motif(&[&"wallpapers", &"--json", &theme]);
    let doc: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(doc["images"][1]["width"], 80);
    assert_eq!(doc["rejected"][1]["name"], "4-anim.webp");
}

#[test]
fn refuses_addresses_other_than_https() {
    let home = Home::new();
    for (address, reason) in [
        (
            "http://github.com/a/b",
            "only https:// addresses are fetched",
        ),
        ("file:///etc", "only https:// addresses are fetched"),
        (
            "ssh://git@github.com/a/b",
            "only https:// addresses are fetched",
        ),
        (
            "https://user:token@github.com/a/b",
            "addresses with a user name or password are refused",
        ),
        (
            "https://github.com:22/a/b",
            "addresses with a port are refused",
        ),
        (
            "https://192.168.1.1/a/b",
            "the host must be a plain DNS name such as github.com",
        ),
        (
            "ext::sh -c touch% /tmp/x://",
            "only https:// addresses are fetched",
        ),
    ] {
        let output = home.motif(&[&"import", &address]);
        assert_eq!(output.status.code(), Some(1), "{address}");
        assert_eq!(
            stderr(&output),
            format!("motif: cannot fetch {address:?}: {reason}\n"),
            "{address}"
        );
    }
    assert!(!home.path().join(".cache").exists(), "nothing was fetched");
}

#[test]
fn lists_and_searches_the_cached_catalog() {
    let home = Home::new();
    home.catalog();
    let output = home.motif(&[&"catalog", &"NORD"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        stdout(&output),
        "Nord        https://github.com/a/omarchy-nord-theme\n\
         Nord Frost  https://github.com/b/omarchy-nord-frost-theme\n"
    );
    assert_eq!(stderr(&output), "");

    let output = home.motif(&[&"catalog", &"--json"]);
    let doc: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(doc.as_array().map(Vec::len), Some(4));
    assert_eq!(doc[3]["repo"], "https://github.com/d/twin");
}

#[test]
fn explains_a_name_it_cannot_find() {
    let home = Home::new();
    home.catalog();
    let output = home.motif(&[&"import", &"nrod"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).starts_with(
            "motif: no folder, repository or catalog theme is named \"nrod\"; \
             the closest catalog themes are Nord (a/omarchy-nord-theme), "
        ),
        "{}",
        stderr(&output)
    );
    let output = home.motif(&[&"import", &"twin"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stderr(&output),
        "motif: \"twin\" names more than one catalog theme: Twin (c/twin), Twins (d/twin); \
         pass the repository instead\n"
    );
    // A missing path is a path, never a catalog name.
    let output = home.motif(&[&"import", &"./nord"]);
    assert!(stderr(&output).starts_with("motif: cannot read ./nord: "));
}
