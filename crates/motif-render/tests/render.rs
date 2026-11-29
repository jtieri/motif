//! Draws previews of the built-in Omarchy themes.

use std::io::Cursor;
use std::path::Path;

use motif_core::{Options, Palette, source};
use motif_render::fontdb::Database;
use motif_render::{Fonts, Limits, Size, Wallpaper, WallpaperError, render, svg};

fn palette(theme: &str) -> Palette {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../motif-core/tests/fixtures/omarchy/themes")
        .join(theme);
    let loaded = source::load(&dir).expect("theme loads");
    Palette::from_theme(&loaded.theme, &Options::default()).expect("palette")
}

/// Fonts that are the same on every machine: none at all.
fn no_fonts() -> Fonts {
    Fonts::from_database(Database::new())
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let low_byte = |v: u32| v.to_le_bytes()[0];
    let image = image::RgbImage::from_fn(width, height, |x, y| {
        image::Rgb([low_byte(x * 7), low_byte(y * 5), 128])
    });
    let mut out = Cursor::new(Vec::new());
    image
        .write_to(&mut out, image::ImageFormat::Png)
        .expect("encodes");
    out.into_inner()
}

#[test]
fn draws_a_dark_scene() {
    insta::assert_snapshot!(svg(
        &palette("catppuccin"),
        Size::DEFAULT,
        "JetBrainsMono Nerd Font"
    ));
}

#[test]
fn draws_a_light_scene() {
    insta::assert_snapshot!(svg(
        &palette("catppuccin-latte"),
        Size::DEFAULT,
        "JetBrainsMono Nerd Font"
    ));
}

#[test]
fn renders_the_same_image_every_time() {
    let p = palette("gruvbox");
    let wallpaper = Wallpaper::decode(&png(320, 200)).expect("decodes");
    for fonts in [no_fonts(), Fonts::system()] {
        let a = render(&p, Some(&wallpaper), Size::DEFAULT, &fonts).expect("renders");
        let b = render(&p, Some(&wallpaper), Size::DEFAULT, &fonts).expect("renders");
        assert_eq!((a.width(), a.height()), (1600, 900));
        assert!(a.pixels() == b.pixels(), "{fonts:?}");
        assert_eq!(a.to_png().expect("png"), b.to_png().expect("png"));
    }
}

#[test]
fn draws_the_wallpaper_behind_the_desktop() {
    let p = palette("nord");
    let fonts = no_fonts();
    let plain = render(&p, None, Size::DEFAULT, &fonts).expect("renders");
    let wallpaper = Wallpaper::decode(&png(64, 64)).expect("decodes");
    let with = render(&p, Some(&wallpaper), Size::DEFAULT, &fonts).expect("renders");
    assert!(plain.pixels() != with.pixels());
    // The bottom right corner is wallpaper in the second image and the
    // palette's background in the first.
    let corner = |pixels: &[u8]| pixels[pixels.len() - 4..].to_vec();
    let bg = p.palette.get("background").expect("background");
    assert_eq!(corner(plain.pixels()), [bg.r, bg.g, bg.b, 255]);
    assert_ne!(corner(with.pixels()), corner(plain.pixels()));
}

#[test]
fn renders_other_sizes() {
    let p = palette("tokyo-night");
    for size in ["800x600", "2560x1080", "320x180"] {
        let size: Size = size.parse().expect("size");
        let preview = render(&p, None, size, &no_fonts()).expect("renders");
        assert_eq!(
            (preview.width(), preview.height()),
            (size.width(), size.height())
        );
    }
}

#[test]
fn draws_hostile_theme_names_safely() {
    let mut p = palette("nord");
    p.meta.name = "</text><image href=\"file:///etc/passwd\"/>&amp;]]>\u{0}\u{1b}[31m'".to_owned();
    let doc = svg(&p, Size::DEFAULT, "JetBrainsMono Nerd Font");
    assert!(!doc.contains("<image"));
    assert!(!doc.contains('\u{0}') && !doc.contains('\u{1b}'));
    // The document still parses and draws.
    render(&p, None, Size::DEFAULT, &no_fonts()).expect("renders");
    render(&p, None, Size::DEFAULT, &Fonts::system()).expect("renders");
}

#[test]
fn refuses_wallpapers_over_the_limits() {
    let image = png(64, 40);
    let tight = Limits::new(32, 32, 1 << 20);
    assert!(matches!(
        Wallpaper::decode_with_limits(&image, tight),
        Err(WallpaperError::TooLarge {
            width: 64,
            height: 40,
            ..
        })
    ));
    let no_memory = Limits::new(100, 100, 1000);
    assert!(matches!(
        Wallpaper::decode_with_limits(&image, no_memory),
        Err(WallpaperError::Decode(_))
    ));
    assert!(Wallpaper::decode(&image).is_ok());
}

#[test]
fn refuses_decompression_bombs_from_the_header() {
    // A valid 1x1 PNG whose header claims 100000x100000 pixels.
    let mut bomb = png(1, 1);
    bomb[16..24].copy_from_slice(&[0, 1, 0x86, 0xa0, 0, 1, 0x86, 0xa0]);
    let crc = crc32(&bomb[12..29]);
    bomb[29..33].copy_from_slice(&crc.to_be_bytes());
    assert!(matches!(
        Wallpaper::decode(&bomb),
        Err(WallpaperError::TooLarge {
            width: 100_000,
            height: 100_000,
            ..
        })
    ));
}

#[test]
fn refuses_other_formats() {
    assert!(matches!(
        Wallpaper::decode(b"GIF89a\x01\x00\x01\x00"),
        Err(WallpaperError::Unsupported)
    ));
    assert!(matches!(
        Wallpaper::decode(b"not an image at all"),
        Err(WallpaperError::Unsupported)
    ));
    let mut truncated = png(64, 64);
    truncated.truncate(60);
    assert!(Wallpaper::decode(&truncated).is_err());
}

/// The CRC-32 PNG chunks end with.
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
