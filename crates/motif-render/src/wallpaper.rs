//! Decoding wallpapers within limits.

use std::io::Cursor;

use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, ImageReader};
use resvg::tiny_skia::{IntSize, Pixmap};

/// The largest wallpaper motif decodes.
///
/// The defaults allow any common wallpaper, including 8K images, while a
/// file whose header claims more is refused before anything is decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Limits {
    /// The largest width, in pixels.
    pub max_width: u32,
    /// The largest height, in pixels.
    pub max_height: u32,
    /// The most memory the decoder may allocate, in bytes.
    pub max_alloc: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_width: 16_384,
            max_height: 16_384,
            max_alloc: 512 * 1024 * 1024,
        }
    }
}

impl Limits {
    /// Creates limits of `max_width` by `max_height` pixels and `max_alloc`
    /// bytes.
    pub fn new(max_width: u32, max_height: u32, max_alloc: u64) -> Self {
        Self {
            max_width,
            max_height,
            max_alloc,
        }
    }
}

/// The longest side a decoded wallpaper is kept at. Previews are drawn at
/// most this wide, so anything larger is shrunk right after decoding.
const KEEP: u32 = 3840;

/// The error returned when a wallpaper cannot be decoded.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum WallpaperError {
    /// The data is not a PNG, JPEG or WebP image.
    #[error("not a PNG, JPEG or WebP image")]
    Unsupported,
    /// The image is larger than the limits allow.
    #[error(
        "the image is {width}x{height} pixels, larger than the {max_width}x{max_height} allowed"
    )]
    TooLarge {
        /// The image's width.
        width: u32,
        /// The image's height.
        height: u32,
        /// The largest width allowed.
        max_width: u32,
        /// The largest height allowed.
        max_height: u32,
    },
    /// The image is damaged, or decoding it would need more memory than
    /// the limits allow.
    #[error("cannot decode the image")]
    Decode(#[source] image::ImageError),
}

/// A decoded wallpaper.
#[derive(Debug, Clone)]
pub struct Wallpaper {
    image: DynamicImage,
}

impl Wallpaper {
    /// Decodes a PNG, JPEG or WebP image within the default [`Limits`].
    ///
    /// # Errors
    ///
    /// Returns an error if the data is not a PNG, JPEG or WebP image, if the image
    /// is larger than the limits, or if it cannot be decoded.
    pub fn decode(bytes: &[u8]) -> Result<Self, WallpaperError> {
        Self::decode_with_limits(bytes, Limits::default())
    }

    /// Decodes a PNG, JPEG or WebP image within `limits`.
    ///
    /// The image's size is read from its header and checked before any
    /// pixels are decoded, so a small file that claims to be huge is
    /// refused at once.
    ///
    /// # Errors
    ///
    /// As for [`Wallpaper::decode`].
    pub fn decode_with_limits(bytes: &[u8], limits: Limits) -> Result<Self, WallpaperError> {
        let reader = || -> Result<ImageReader<Cursor<&[u8]>>, WallpaperError> {
            let reader = ImageReader::new(Cursor::new(bytes))
                .with_guessed_format()
                .map_err(|err| WallpaperError::Decode(err.into()))?;
            if !matches!(
                reader.format(),
                Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)
            ) {
                return Err(WallpaperError::Unsupported);
            }
            Ok(reader)
        };

        let (width, height) = reader()?
            .into_dimensions()
            .map_err(WallpaperError::Decode)?;
        if width > limits.max_width || height > limits.max_height {
            return Err(WallpaperError::TooLarge {
                width,
                height,
                max_width: limits.max_width,
                max_height: limits.max_height,
            });
        }
        if width == 0 || height == 0 {
            return Err(WallpaperError::Unsupported);
        }

        // The decoder checks the limits again, and counts its memory.
        let mut decoder_limits = image::Limits::default();
        decoder_limits.max_image_width = Some(limits.max_width);
        decoder_limits.max_image_height = Some(limits.max_height);
        decoder_limits.max_alloc = Some(limits.max_alloc);
        let mut reader = reader()?;
        reader.limits(decoder_limits);
        let mut image = reader.decode().map_err(WallpaperError::Decode)?;
        if image.width() > KEEP || image.height() > KEEP {
            image = image.thumbnail(KEEP, KEEP);
        }
        Ok(Self { image })
    }

    /// Returns a wallpaper of an image already decoded, shrunk as
    /// [`decode`](Self::decode) shrinks one.
    pub fn from_image(image: DynamicImage) -> Self {
        if image.width() > KEEP || image.height() > KEEP {
            return Self {
                image: image.thumbnail(KEEP, KEEP),
            };
        }
        Self { image }
    }

    /// Returns the decoded image, after shrinking.
    pub fn image(&self) -> &DynamicImage {
        &self.image
    }

    /// Returns the width of the decoded image, after shrinking.
    pub fn width(&self) -> u32 {
        self.image.width()
    }

    /// Returns the height of the decoded image, after shrinking.
    pub fn height(&self) -> u32 {
        self.image.height()
    }

    /// Scales the wallpaper to cover a `width` by `height` screen, cutting
    /// off what overflows on either side, as feh's `--bg-fill` does.
    pub(crate) fn cover(&self, width: u32, height: u32) -> Option<Pixmap> {
        let (w, h) = (self.image.width(), self.image.height());
        // Crop to the screen's aspect ratio around the center.
        let (cw, ch) = if u64::from(w) * u64::from(height) > u64::from(h) * u64::from(width) {
            (scale(h, width, height).min(w), h)
        } else {
            (w, scale(w, height, width).min(h))
        };
        let cropped = self
            .image
            .crop_imm((w - cw) / 2, (h - ch) / 2, cw.max(1), ch.max(1));
        let fitted = if cw >= width {
            cropped.thumbnail_exact(width, height)
        } else {
            cropped.resize_exact(width, height, FilterType::Triangle)
        };
        let mut rgba = fitted.into_rgba8().into_raw();
        // tiny-skia stores premultiplied colors.
        for px in rgba.as_chunks_mut::<4>().0 {
            let a = u16::from(px[3]);
            for c in &mut px[..3] {
                *c = u8::try_from((u16::from(*c) * a + 127) / 255).unwrap_or(u8::MAX);
            }
        }
        Pixmap::from_vec(rgba, IntSize::from_wh(width, height)?)
    }
}

/// Returns `x * num / den`, rounded.
fn scale(x: u32, num: u32, den: u32) -> u32 {
    let v = (u64::from(x) * u64::from(num) + u64::from(den) / 2) / u64::from(den.max(1));
    u32::try_from(v).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../motif-core/tests/fixtures");

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!("{FIXTURES}/wallpapers/{name}")).expect("fixture")
    }

    #[test]
    fn decodes_each_format() {
        for (name, size) in [
            ("city.png", (64, 36)),
            ("dusk.jpg", (48, 27)),
            ("leaf.webp", (40, 24)),
            ("mist.webp", (40, 24)),
        ] {
            let wallpaper = Wallpaper::decode(&fixture(name)).expect(name);
            assert_eq!((wallpaper.width(), wallpaper.height()), size, "{name}");
        }
    }

    #[test]
    fn refuses_other_formats_and_damaged_images() {
        assert!(matches!(
            Wallpaper::decode(b"GIF89a\x01\x00\x01\x00"),
            Err(WallpaperError::Unsupported)
        ));
        let webp = fixture("mist.webp");
        assert!(matches!(
            Wallpaper::decode(&webp[..webp.len() / 2]),
            Err(WallpaperError::Decode(_))
        ));
    }
}
