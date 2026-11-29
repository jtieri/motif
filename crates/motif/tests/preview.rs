//! Runs `motif preview` as a user would.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use tempfile::TempDir;

fn theme(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../motif-core/tests/fixtures/omarchy/themes")
        .join(name)
}

/// Runs motif with a clean environment whose home is `home`.
fn motif(home: &Path, args: &[&dyn AsRef<std::ffi::OsStr>]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_motif"))
        .args(args)
        .env_clear()
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home)
        .stdin(Stdio::null())
        .output()
        .expect("motif runs")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Returns a PNG's width and height from its header.
fn dimensions(png: &[u8]) -> (u32, u32) {
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n", "not a PNG");
    let be = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().expect("4 bytes"));
    (be(16), be(20))
}

/// A small PNG wallpaper.
fn wallpaper(width: u32, height: u32) -> Vec<u8> {
    // A PNG of one gray row repeated: signature, IHDR, IDAT, IEND, encoded
    // without a library by storing the data uncompressed.
    let mut raw = Vec::new();
    for _ in 0..height {
        raw.push(0);
        raw.extend(std::iter::repeat_n(0x80, width as usize * 3));
    }
    let mut zlib = vec![0x78, 0x01];
    for (i, block) in raw.chunks(65_535).enumerate() {
        let last = (i + 1) * 65_535 >= raw.len();
        zlib.push(u8::from(last));
        let len = u16::try_from(block.len()).expect("block");
        zlib.extend(len.to_le_bytes());
        zlib.extend((!len).to_le_bytes());
        zlib.extend(block);
    }
    zlib.extend(adler32(&raw).to_be_bytes());

    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend(width.to_be_bytes());
    ihdr.extend(height.to_be_bytes());
    ihdr.extend([8, 2, 0, 0, 0]);
    chunk(&mut png, *b"IHDR", &ihdr);
    chunk(&mut png, *b"IDAT", &zlib);
    chunk(&mut png, *b"IEND", &[]);
    png
}

fn chunk(png: &mut Vec<u8>, kind: [u8; 4], data: &[u8]) {
    png.extend(u32::try_from(data.len()).expect("len").to_be_bytes());
    let start = png.len();
    png.extend(kind);
    png.extend(data);
    let crc = crc32(&png[start..]);
    png.extend(crc.to_be_bytes());
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in bytes {
        a = (a + u32::from(x)) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

/// Copies a built-in theme into `dir` with the given backgrounds.
fn theme_with_backgrounds(dir: &Path, files: &[(&str, &[u8])]) -> PathBuf {
    let theme_dir = dir.join("theme");
    fs::create_dir_all(theme_dir.join("backgrounds")).expect("folders");
    fs::copy(
        theme("nord").join("colors.toml"),
        theme_dir.join("colors.toml"),
    )
    .expect("copy");
    for (name, bytes) in files {
        fs::write(theme_dir.join("backgrounds").join(name), bytes).expect("write");
    }
    theme_dir
}

#[test]
fn writes_a_preview() {
    let tmp = TempDir::new().expect("temp dir");
    let out = tmp.path().join("nord.png");
    let output = motif(tmp.path(), &[&"preview", &theme("nord"), &"-o", &out]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(dimensions(&fs::read(&out).expect("written")), (1600, 900));
    let leftovers: Vec<_> = fs::read_dir(tmp.path())
        .expect("list")
        .map(|e| e.expect("entry").file_name())
        .filter(|name| name.to_string_lossy().starts_with(".motif-"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[test]
fn refuses_to_overwrite_without_force() {
    let tmp = TempDir::new().expect("temp dir");
    let out = tmp.path().join("nord.png");
    fs::write(&out, b"keep me").expect("write");
    let output = motif(tmp.path(), &[&"preview", &theme("nord"), &"-o", &out]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("the file exists; pass --force"),
        "{}",
        stderr(&output)
    );
    assert_eq!(fs::read(&out).expect("read"), b"keep me");

    let output = motif(
        tmp.path(),
        &[&"preview", &theme("nord"), &"-o", &out, &"--force"],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(dimensions(&fs::read(&out).expect("read")), (1600, 900));
}

#[test]
fn writes_to_standard_output() {
    let tmp = TempDir::new().expect("temp dir");
    let output = motif(
        tmp.path(),
        &[
            &"preview",
            &theme("rose-pine"),
            &"-o",
            &"-",
            &"--size",
            &"800x450",
        ],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(dimensions(&output.stdout), (800, 450));
}

#[test]
fn rejects_bad_sizes_as_usage_errors() {
    let tmp = TempDir::new().expect("temp dir");
    for size in ["800", "100x100", "1000x1000"] {
        let output = motif(
            tmp.path(),
            &[&"preview", &theme("nord"), &"-o", &"-", &"--size", &size],
        );
        assert_eq!(output.status.code(), Some(2), "{size}");
        assert!(stderr(&output).contains("--size"), "{}", stderr(&output));
    }
}

#[test]
fn uses_the_theme_wallpaper_or_the_one_given() {
    let tmp = TempDir::new().expect("temp dir");
    let plain = motif(tmp.path(), &[&"preview", &theme("nord"), &"-o", &"-"]);
    assert!(plain.status.success(), "{}", stderr(&plain));

    let image = wallpaper(64, 36);
    let dir = theme_with_backgrounds(tmp.path(), &[("1-gray.png", &image)]);
    let from_theme = motif(tmp.path(), &[&"preview", &dir, &"-o", &"-"]);
    assert!(from_theme.status.success(), "{}", stderr(&from_theme));
    assert!(from_theme.stdout != plain.stdout);

    let file = tmp.path().join("chosen.png");
    fs::write(&file, wallpaper(32, 18)).expect("write");
    let chosen = motif(
        tmp.path(),
        &[
            &"preview",
            &theme("nord"),
            &"-o",
            &"-",
            &"--wallpaper",
            &file,
        ],
    );
    assert!(chosen.status.success(), "{}", stderr(&chosen));
    assert!(chosen.stdout != plain.stdout);
}

#[test]
fn skips_linked_backgrounds() {
    let tmp = TempDir::new().expect("temp dir");
    let outside = tmp.path().join("outside.png");
    fs::write(&outside, wallpaper(16, 9)).expect("write");
    let dir = theme_with_backgrounds(tmp.path(), &[]);
    let plain = motif(tmp.path(), &[&"preview", &dir, &"-o", &"-"]);
    assert!(plain.status.success(), "{}", stderr(&plain));
    symlink(&outside, dir.join("backgrounds/1-link.png")).expect("link");
    let linked = motif(tmp.path(), &[&"preview", &dir, &"-o", &"-"]);
    assert!(linked.status.success(), "{}", stderr(&linked));
    assert!(linked.stdout == plain.stdout, "the link was followed");
}

#[test]
fn reports_a_wallpaper_too_large_to_decode() {
    let tmp = TempDir::new().expect("temp dir");
    // A header claiming 20000x20000 pixels before almost no image data.
    let mut bomb = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend(20_000u32.to_be_bytes());
    ihdr.extend(20_000u32.to_be_bytes());
    ihdr.extend([8, 2, 0, 0, 0]);
    chunk(&mut bomb, *b"IHDR", &ihdr);
    chunk(
        &mut bomb,
        *b"IDAT",
        &[0x78, 0x01, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01],
    );
    chunk(&mut bomb, *b"IEND", &[]);
    let file = tmp.path().join("bomb.png");
    fs::write(&file, bomb).expect("write");

    let output = motif(
        tmp.path(),
        &[
            &"preview",
            &theme("nord"),
            &"-o",
            &"-",
            &"--wallpaper",
            &file,
        ],
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).contains("larger than the 16384x16384 allowed"),
        "{}",
        stderr(&output)
    );
    assert_eq!(output.stdout.len(), 0);
}

#[test]
fn reports_a_missing_theme() {
    let tmp = TempDir::new().expect("temp dir");
    let output = motif(
        tmp.path(),
        &[&"preview", &tmp.path().join("missing"), &"-o", &"-"],
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).starts_with("motif: cannot read"),
        "{}",
        stderr(&output)
    );
}
