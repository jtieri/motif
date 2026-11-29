//! Preview images of a theme drawn as a mockup of the desktop.
//!
//! A preview shows the dotfiles' desktop wearing a palette: polybar, i3
//! windows with their gaps and borders, Neovim, ncmpcpp and btop in kitty,
//! a file manager and the rofi launcher, over the theme's wallpaper. Each
//! program takes the palette roles its matugen template gives it, so the
//! preview shows what applying the palette would look like.
//!
//! The scene is drawn as SVG and rasterized with resvg. Rendering reads
//! nothing but the fonts in [`Fonts`] and the [`Wallpaper`] it is given,
//! and the same palette, wallpaper, size and fonts always give the same
//! image.
//!
//! ```no_run
//! use motif_render::{Fonts, Size, render};
//! # fn palette() -> motif_core::Palette { unimplemented!() }
//!
//! let fonts = Fonts::system();
//! let preview = render(&palette(), None, Size::DEFAULT, &fonts)?;
//! std::fs::write("preview.png", preview.to_png()?)?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod colors;
mod fonts;
mod geom;
mod raster;
mod sample;
mod scene;
mod size;
mod svg;
mod wallpaper;

use motif_core::{Color, Palette};
use resvg::tiny_skia::{self, Pixmap, Transform};
use resvg::usvg;

pub use fonts::{FAMILY, Fallback, Fonts};
/// The font database [`Fonts::from_database`] takes.
pub use resvg::usvg::fontdb;
pub use size::{ParseSizeError, Size};
pub use wallpaper::{Limits, Wallpaper, WallpaperError};

use scene::Layout;

/// The width of the scene, in scene pixels. Every preview is drawn at this
/// width and scaled to its size, so a larger preview shows the same
/// desktop in more detail rather than more of it.
const SCENE_WIDTH: f32 = 1600.0;

/// The error returned when a preview cannot be drawn.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum RenderError {
    /// The scene did not parse as SVG, which is a bug in motif.
    #[error("the preview scene is not valid SVG, which is a bug in motif")]
    Scene(#[source] usvg::Error),
    /// There was no memory for the image.
    #[error("cannot allocate a {width}x{height} image")]
    Allocation {
        /// The image's width.
        width: u32,
        /// The image's height.
        height: u32,
    },
    /// The image could not be encoded as PNG.
    #[error("cannot encode the preview as PNG: {0}")]
    Encode(String),
}

/// A rendered preview.
#[derive(Debug, Clone)]
pub struct Preview {
    pixmap: Pixmap,
}

impl Preview {
    /// Returns the width in pixels.
    pub fn width(&self) -> u32 {
        self.pixmap.width()
    }

    /// Returns the height in pixels.
    pub fn height(&self) -> u32 {
        self.pixmap.height()
    }

    /// Returns the pixels as RGBA with premultiplied alpha, row by row.
    /// Every pixel is opaque, so the colors are the same either way.
    pub fn pixels(&self) -> &[u8] {
        self.pixmap.data()
    }

    /// Encodes the preview as PNG.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError::Encode`] if encoding fails.
    pub fn to_png(&self) -> Result<Vec<u8>, RenderError> {
        self.pixmap
            .encode_png()
            .map_err(|err| RenderError::Encode(err.to_string()))
    }
}

/// Draws `palette` as a mockup of the desktop over `wallpaper`, or over the
/// palette's background without one.
///
/// # Errors
///
/// Returns an error if the image cannot be allocated or, through a bug in
/// motif, the scene cannot be drawn.
pub fn render(
    palette: &Palette,
    wallpaper: Option<&Wallpaper>,
    size: Size,
    fonts: &Fonts,
) -> Result<Preview, RenderError> {
    let (width, height) = (size.width(), size.height());
    let layout = layout(size);
    #[allow(clippy::cast_precision_loss)]
    let scale = width as f32 / SCENE_WIDTH;

    let mut pixmap = if let Some(wallpaper) = wallpaper {
        wallpaper
            .cover(width, height)
            .ok_or(RenderError::Allocation { width, height })?
    } else {
        let mut pixmap =
            Pixmap::new(width, height).ok_or(RenderError::Allocation { width, height })?;
        let bg = palette.palette.get("background").unwrap_or(Color::BLACK);
        pixmap.fill(tiny_skia::Color::from_rgba8(bg.r, bg.g, bg.b, 255));
        pixmap
    };

    let options = options(fonts);
    for layer in scene::layers(palette, &layout, fonts.family()) {
        raster::frost(&mut pixmap, &layer.frost, scale);
        let tree = usvg::Tree::from_str(&layer.svg, &options).map_err(RenderError::Scene)?;
        resvg::render(
            &tree,
            Transform::from_scale(scale, scale),
            &mut pixmap.as_mut(),
        );
    }
    Ok(Preview { pixmap })
}

/// Returns the scene for `palette` as one SVG document in scene pixels,
/// drawn in `font_family`, without the wallpaper or the blur behind
/// translucent windows.
///
/// The document is for inspecting and testing the scene; [`render`] draws
/// the preview itself.
pub fn svg(palette: &Palette, size: Size, font_family: &str) -> String {
    scene::document(palette, &layout(size), font_family)
}

/// Lays out the scene: always [`SCENE_WIDTH`] wide, and as tall as the
/// size's aspect ratio makes it.
fn layout(size: Size) -> Layout {
    #[allow(clippy::cast_precision_loss)]
    let height = (SCENE_WIDTH * size.height() as f32 / size.width() as f32).round();
    Layout::new(SCENE_WIDTH, height)
}

/// Returns resvg's options: the fonts given, and no way for the document
/// to load anything else.
fn options(fonts: &Fonts) -> usvg::Options<'static> {
    usvg::Options {
        font_family: fonts.family().to_owned(),
        fontdb: fonts.database(),
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..usvg::Options::default()
    }
}
