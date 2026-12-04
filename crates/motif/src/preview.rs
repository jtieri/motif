//! `motif preview`: draws a theme as a mockup of the desktop.

use std::fs;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};

use motif_core::file::{self, ReadError};
use motif_core::store::{self, Overwrite, WriteError};
use motif_core::wallpaper::{self as theme_wallpapers, MAX_IMAGE_BYTES};
use motif_core::{LoadError, Options, Palette, SlugError, source};
use motif_render::{Fonts, RenderError, Size, Wallpaper, WallpaperError};

/// Draw a theme as a mockup of the desktop.
///
/// Builds the palette `motif import` would save from the theme in PATH and
/// draws the desktop wearing it: polybar, i3 windows, Neovim, ncmpcpp and
/// btop in kitty, a file manager and rofi, over the theme's first
/// wallpaper. The preview is a PNG image.
#[derive(Debug, clap::Args)]
#[command(after_help = "\
Examples:
  motif preview ~/src/omarchy-nord-theme -o nord.png
  motif preview --size 1920x1080 --wallpaper ~/Pictures/sea.jpg ./nord -o nord.png
  motif preview ./nord -o - | kitten icat")]
pub(crate) struct Args {
    /// The theme folder, such as an Omarchy theme with a colors.toml, or a
    /// Base16 or Base24 scheme file.
    #[arg(value_name = "PATH")]
    path: PathBuf,

    /// The PNG file to write, or - for standard output.
    #[arg(short, long, value_name = "FILE")]
    output: PathBuf,

    /// The wallpaper to draw [default: the first image in the theme's
    /// backgrounds folder, else none]
    #[arg(long, value_name = "FILE")]
    wallpaper: Option<PathBuf>,

    /// The image's size, from 320x180 to 7680x4320 and from 4:3 to 12:5.
    #[arg(long, value_name = "WxH", default_value_t = Size::DEFAULT)]
    size: Size,

    /// Replace FILE if it exists.
    #[arg(long)]
    force: bool,
}

/// The error returned when a preview fails.
#[derive(Debug, thiserror::Error)]
pub(crate) enum PreviewError {
    #[error("cannot read {}", path.display())]
    Path {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{} is neither a folder nor a file", path.display())]
    NotAFolder { path: PathBuf },
    #[error(transparent)]
    Load(#[from] LoadError),
    #[error("cannot name the palette made from {}: {}", path.display(), error.kind())]
    Slug { path: PathBuf, error: SlugError },
    #[error("cannot list the theme's wallpapers")]
    Wallpapers(#[source] theme_wallpapers::WallpaperError),
    #[error("cannot read the wallpaper")]
    ReadWallpaper(#[source] ReadError),
    #[error("cannot decode the wallpaper {}", path.display())]
    Wallpaper {
        path: PathBuf,
        #[source]
        source: WallpaperError,
    },
    #[error("cannot draw the preview")]
    Render(#[source] RenderError),
    #[error("{} is not a file name", path.display())]
    BadOutput { path: PathBuf },
    #[error("{}: the file exists; pass --force to replace it", path.display())]
    Exists { path: PathBuf },
    #[error("cannot save the preview")]
    Write(#[source] WriteError),
    #[error("standard output is a terminal; redirect it or pass -o FILE")]
    Terminal,
    #[error("cannot write the preview to standard output")]
    Stdout(#[source] io::Error),
}

/// Runs `motif preview`.
pub(crate) fn run(args: &Args) -> Result<(), PreviewError> {
    let to_stdout = args.output.as_os_str() == "-";
    if to_stdout && io::stdout().is_terminal() {
        return Err(PreviewError::Terminal);
    }
    // Check the output before the slow part.
    let target = if to_stdout {
        None
    } else {
        Some(target(&args.output, args.force)?)
    };

    let theme = fs::canonicalize(&args.path).map_err(|source| PreviewError::Path {
        path: args.path.clone(),
        source,
    })?;
    if !theme.is_dir() && !theme.is_file() {
        return Err(PreviewError::NotAFolder { path: theme });
    }
    let loaded = source::load_path(&theme)?;
    let palette = Palette::from_theme(&loaded.theme, &Options::default()).map_err(|error| {
        PreviewError::Slug {
            path: theme.clone(),
            error,
        }
    })?;
    for warning in &loaded.warnings {
        crate::warning(warning);
    }

    let wallpaper = wallpaper(args.wallpaper.as_deref(), &theme)?;
    let fonts = Fonts::system();
    if let Some(fallback) = fonts.fallback() {
        crate::warning(fallback);
    }
    let preview = motif_render::render(&palette, wallpaper.as_ref(), args.size, &fonts)
        .map_err(PreviewError::Render)?;
    let png = preview.to_png().map_err(PreviewError::Render)?;

    let Some((dir, name)) = target else {
        return write_stdout(&png);
    };
    let overwrite = if args.force {
        Overwrite::Allow
    } else {
        Overwrite::Never
    };
    store::write_atomic(&dir, &name, &png, overwrite).map_err(|err| match err {
        WriteError::Exists { path } => PreviewError::Exists { path },
        other => PreviewError::Write(other),
    })?;
    Ok(())
}

/// Splits the output path into its folder and file name, and refuses an
/// existing file early unless `force` is given. The write itself refuses
/// one created in the meantime.
fn target(path: &Path, force: bool) -> Result<(PathBuf, String), PreviewError> {
    let bad = || PreviewError::BadOutput {
        path: path.to_owned(),
    };
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(bad)?
        .to_owned();
    let dir = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.to_owned(),
        _ => PathBuf::from("."),
    };
    if !force && fs::symlink_metadata(path).is_ok() {
        return Err(PreviewError::Exists {
            path: path.to_owned(),
        });
    }
    Ok((dir, name))
}

/// Reads the wallpaper named on the command line, or else the theme's
/// first, or returns `None` when the theme has none.
fn wallpaper(chosen: Option<&Path>, theme: &Path) -> Result<Option<Wallpaper>, PreviewError> {
    // A file the user names may be a link; a theme's files may not.
    let path = if let Some(path) = chosen {
        fs::canonicalize(path).map_err(|source| PreviewError::Path {
            path: path.to_owned(),
            source,
        })?
    } else if theme.is_dir() {
        let scan = theme_wallpapers::scan(theme).map_err(PreviewError::Wallpapers)?;
        let Some(image) = scan.images.into_iter().next() else {
            return Ok(None);
        };
        image.path
    } else {
        return Ok(None);
    };
    let bytes = file::read_capped(&path, MAX_IMAGE_BYTES).map_err(PreviewError::ReadWallpaper)?;
    let wallpaper =
        Wallpaper::decode(&bytes).map_err(|source| PreviewError::Wallpaper { path, source })?;
    Ok(Some(wallpaper))
}

/// Writes the image to standard output. A reader that stops early is not
/// an error.
fn write_stdout(png: &[u8]) -> Result<(), PreviewError> {
    let mut stdout = io::stdout().lock();
    match stdout.write_all(png).and_then(|()| stdout.flush()) {
        Err(err) if err.kind() != io::ErrorKind::BrokenPipe => Err(PreviewError::Stdout(err)),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_output_paths() {
        let (dir, name) = target(Path::new("/nonexistent/a.png"), false).unwrap();
        assert_eq!(
            (dir, name.as_str()),
            (PathBuf::from("/nonexistent"), "a.png")
        );
        let (dir, _) = target(Path::new("a.png"), false).unwrap();
        assert_eq!(dir, PathBuf::from("."));
        assert!(matches!(
            target(Path::new("/"), false),
            Err(PreviewError::BadOutput { .. })
        ));
    }
}
