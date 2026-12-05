//! A theme's wallpapers: the images in its `backgrounds` folder.
//!
//! Only JPEG, PNG and WebP images are offered. Each is checked before it is
//! offered: its size, that its header is valid for the format its extension
//! names, and that its dimensions are within [`MAX_SIDE`] and
//! [`MAX_PIXELS`], so that a small file cannot claim an image too large to
//! decode. Before an image is copied it is also decoded in full, within
//! limits, by a decoder written in Rust, so that a damaged or malicious file
//! is refused before any other program reads it. The decoded pixels are
//! thrown away and the original bytes are copied.

use std::fmt;
use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};

use image::{ImageFormat, ImageReader};

use crate::file::{self, ReadError};
use crate::store::{self, Overwrite, WriteError};

/// The largest image accepted, in bytes. The largest wallpaper in the
/// Omarchy catalog is about 50 MB.
pub const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;

/// The longest side accepted, in pixels.
pub const MAX_SIDE: u32 = 16_384;

/// The most pixels accepted, enough for a 16K by 8K image.
pub const MAX_PIXELS: u64 = 16_384 * 8_192;

/// The most memory decoding one image may take, in bytes: enough for the
/// largest image [`MAX_PIXELS`] allows at 16 bits per channel with alpha.
pub const MAX_DECODE_BYTES: u64 = MAX_PIXELS * 8;

/// The most files looked at in a `backgrounds` folder.
pub const MAX_FILES: usize = 500;

/// The folder of a theme that holds its wallpapers.
pub const FOLDER: &str = "backgrounds";

/// The image formats accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    /// JPEG, as `.jpg` or `.jpeg`.
    Jpeg,
    /// PNG, as `.png`.
    Png,
    /// WebP, as `.webp`.
    Webp,
}

impl Format {
    /// Returns the format a file extension names, ignoring case.
    #[must_use]
    pub fn from_extension(extension: &str) -> Option<Self> {
        match extension.to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" => Some(Self::Jpeg),
            "png" => Some(Self::Png),
            "webp" => Some(Self::Webp),
            _ => None,
        }
    }

    /// Returns `"jpeg"`, `"png"` or `"webp"`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Jpeg => "jpeg",
            Self::Png => "png",
            Self::Webp => "webp",
        }
    }

    const fn image_format(self) -> ImageFormat {
        match self {
            Self::Jpeg => ImageFormat::Jpeg,
            Self::Png => ImageFormat::Png,
            Self::Webp => ImageFormat::WebP,
        }
    }
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A wallpaper that passed every check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    /// The file name, such as `1-ocean.jpg`.
    pub name: String,
    /// The file's path.
    pub path: PathBuf,
    /// The image format.
    pub format: Format,
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
    /// The file size in bytes.
    pub bytes: u64,
}

/// A file in the `backgrounds` folder that is not offered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejected {
    /// The file name, with characters that do not print safely replaced.
    pub name: String,
    /// Why it is not offered.
    pub reason: Reason,
}

impl fmt::Display for Rejected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.name, self.reason)
    }
}

/// Why a file is not offered as a wallpaper.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Reason {
    /// The extension is not one of an accepted format.
    Extension(String),
    /// The name has characters that do not print safely, or is not UTF-8.
    Name,
    /// The file is a symbolic link.
    Symlink,
    /// The file is not a regular file.
    NotAFile,
    /// The file is larger than [`MAX_IMAGE_BYTES`].
    TooLarge,
    /// The file is a Git LFS pointer, whose image motif does not download.
    LfsPointer,
    /// The header is not a valid header of the format the extension names.
    Corrupt(Format),
    /// The image cannot be decoded: its data is damaged, or decoding it
    /// would take more than [`MAX_DECODE_BYTES`].
    Undecodable {
        /// The format.
        format: Format,
        /// The decoder's message.
        message: String,
    },
    /// The image is larger than [`MAX_SIDE`] or [`MAX_PIXELS`].
    Dimensions {
        /// The width the header claims.
        width: u64,
        /// The height the header claims.
        height: u64,
    },
    /// The file could not be read.
    Unreadable(String),
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Extension(ext) if ext.is_empty() => f.write_str("has no image extension"),
            Self::Extension(ext) => write!(
                f,
                "{ext} images are not accepted; motif takes jpg, jpeg, png and webp"
            ),
            Self::Name => f.write_str("has a name that does not print safely"),
            Self::Symlink => f.write_str("is a symbolic link"),
            Self::NotAFile => f.write_str("is not a regular file"),
            Self::TooLarge => write!(f, "is larger than {MAX_IMAGE_BYTES} bytes"),
            Self::LfsPointer => {
                f.write_str("is stored with Git LFS, which motif does not download")
            }
            Self::Corrupt(format) => write!(f, "is not a valid {format} image"),
            Self::Undecodable { format, message } => {
                write!(f, "is a damaged {format} image: {message}")
            }
            Self::Dimensions { width, height } => write!(
                f,
                "claims {width}x{height} pixels, more than motif accepts ({MAX_SIDE} a side, {MAX_PIXELS} in all)"
            ),
            Self::Unreadable(message) => write!(f, "cannot be read: {message}"),
        }
    }
}

/// The wallpapers of a theme.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scan {
    /// The images offered, sorted by name.
    pub images: Vec<Image>,
    /// The files not offered, sorted by name.
    pub rejected: Vec<Rejected>,
}

/// The error returned when wallpapers cannot be listed or copied.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum WallpaperError {
    /// The `backgrounds` folder could not be read.
    #[error("cannot read {}", path.display())]
    Read {
        /// The folder.
        path: PathBuf,
        /// The underlying error.
        #[source]
        source: io::Error,
    },
    /// The `backgrounds` folder is a symbolic link.
    #[error("{} is a symbolic link", path.display())]
    Symlink {
        /// The folder.
        path: PathBuf,
    },
    /// The folder holds more files than [`MAX_FILES`].
    #[error("{} has more than {MAX_FILES} files", path.display())]
    TooManyFiles {
        /// The folder.
        path: PathBuf,
    },
    /// An image failed the full decode that runs before it is copied.
    #[error("{name} {reason}")]
    Undecodable {
        /// The image.
        name: String,
        /// Why it cannot be decoded.
        reason: Reason,
    },
    /// An image changed between being decoded and being copied.
    #[error("{name} changed while it was being copied")]
    Modified {
        /// The image.
        name: String,
    },
    /// An image changed after it was checked and no longer passes.
    #[error("{name} {reason}")]
    Changed {
        /// The image.
        name: String,
        /// The check it now fails.
        reason: Reason,
    },
    /// The destination folder could not be created.
    #[error("cannot create {}", path.display())]
    CreateDir {
        /// The folder.
        path: PathBuf,
        /// The underlying error.
        #[source]
        source: io::Error,
    },
    /// An image exists and overwriting was not allowed.
    #[error("{}: a wallpaper with this name exists; pass --force to replace it", path.display())]
    Exists {
        /// The existing file.
        path: PathBuf,
    },
    /// An image could not be written.
    #[error("cannot save a wallpaper")]
    Write(#[source] WriteError),
}

/// Lists and checks the wallpapers in the theme folder `dir`.
///
/// Hidden files and folders inside `backgrounds` are ignored, as are
/// folders. A theme without a `backgrounds` folder has no wallpapers.
///
/// # Errors
///
/// Returns a [`WallpaperError`] if `backgrounds` is a symbolic link, cannot
/// be read or holds more than [`MAX_FILES`] entries.
pub fn scan(dir: &Path) -> Result<Scan, WallpaperError> {
    let folder = dir.join(FOLDER);
    match fs::symlink_metadata(&folder) {
        Ok(m) if m.is_symlink() => return Err(WallpaperError::Symlink { path: folder }),
        Ok(m) if m.is_dir() => {}
        Ok(_) => return Ok(Scan::default()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Scan::default()),
        Err(source) => {
            return Err(WallpaperError::Read {
                path: folder,
                source,
            });
        }
    }
    let read_error = |source| WallpaperError::Read {
        path: folder.clone(),
        source,
    };

    let mut scan = Scan::default();
    let mut count = 0;
    for entry in fs::read_dir(&folder).map_err(read_error)? {
        let entry = entry.map_err(read_error)?;
        count += 1;
        if count > MAX_FILES {
            return Err(WallpaperError::TooManyFiles { path: folder });
        }
        let raw = entry.file_name();
        let Some(name) = raw.to_str() else {
            scan.rejected.push(Rejected {
                name: printable(&raw.to_string_lossy()),
                reason: Reason::Name,
            });
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir()) {
            continue;
        }
        match inspect(name, &path) {
            Ok(image) => scan.images.push(image),
            Err(reason) => scan.rejected.push(Rejected {
                name: printable(name),
                reason,
            }),
        }
    }
    scan.images.sort_by(|a, b| a.name.cmp(&b.name));
    scan.rejected.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(scan)
}

/// Reads and checks one file.
fn inspect(name: &str, path: &Path) -> Result<Image, Reason> {
    let (bytes, format, width, height) = read_checked(name, path)?;
    Ok(Image {
        name: name.to_owned(),
        path: path.to_owned(),
        format,
        width,
        height,
        bytes: bytes.len() as u64,
    })
}

/// Reads a file and checks its name and contents, returning the bytes that
/// were checked.
fn read_checked(name: &str, path: &Path) -> Result<(Vec<u8>, Format, u32, u32), Reason> {
    let format = check_name(name)?;
    let bytes = file::read_capped(path, MAX_IMAGE_BYTES).map_err(|err| match err {
        ReadError::Symlink { .. } => Reason::Symlink,
        ReadError::NotAFile { .. } => Reason::NotAFile,
        ReadError::TooLarge { .. } => Reason::TooLarge,
        ReadError::Io { source, .. } => Reason::Unreadable(source.to_string()),
    })?;
    let (width, height) = check(format, &bytes)?;
    Ok((bytes, format, width, height))
}

/// Checks a wallpaper's file name, such as `1-ocean.jpg`, as [`scan`]
/// does, and returns the format its extension names.
///
/// # Errors
///
/// Returns [`Reason::Name`] for a name that does not print safely or is
/// too long, and [`Reason::Extension`] for one without an accepted
/// extension.
pub fn check_name(name: &str) -> Result<Format, Reason> {
    if name.chars().any(char::is_control) || name.len() > 255 {
        return Err(Reason::Name);
    }
    let extension = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    Format::from_extension(extension)
        .ok_or_else(|| Reason::Extension(extension.to_ascii_lowercase()))
}

/// Checks a wallpaper's name and contents, as [`scan`] checks each file,
/// for one that was downloaded rather than read from a folder. Returns its
/// format and dimensions.
///
/// # Errors
///
/// Returns the [`Reason`] the file would not be offered for.
pub fn check_file(name: &str, bytes: &[u8]) -> Result<(Format, u32, u32), Reason> {
    let format = check_name(name)?;
    if bytes.len() as u64 > MAX_IMAGE_BYTES {
        return Err(Reason::TooLarge);
    }
    let (width, height) = check(format, bytes)?;
    Ok((format, width, height))
}

/// Checks that `bytes` start with a valid header of `format` and returns the
/// dimensions it gives.
///
/// # Errors
///
/// Returns [`Reason::LfsPointer`] for a Git LFS pointer, [`Reason::Corrupt`]
/// for an invalid header and [`Reason::Dimensions`] for an image that is
/// empty or too large.
pub fn check(format: Format, bytes: &[u8]) -> Result<(u32, u32), Reason> {
    if bytes.starts_with(b"version https://git-lfs.github.com/spec/") {
        return Err(Reason::LfsPointer);
    }
    let (width, height) = match format {
        Format::Png => png_size(bytes),
        Format::Jpeg => jpeg_size(bytes),
        Format::Webp => webp_size(bytes),
    }
    .ok_or(Reason::Corrupt(format))?;
    let too_large = width == 0
        || height == 0
        || width > u64::from(MAX_SIDE)
        || height > u64::from(MAX_SIDE)
        || width * height > MAX_PIXELS;
    if too_large {
        return Err(Reason::Dimensions { width, height });
    }
    // Both sides are at most MAX_SIDE, so they fit.
    Ok((
        u32::try_from(width).unwrap_or(MAX_SIDE),
        u32::try_from(height).unwrap_or(MAX_SIDE),
    ))
}

/// Reads a PNG's dimensions from its `IHDR` chunk, which must come first,
/// have a valid checksum and give a bit depth and color type that go
/// together.
fn png_size(bytes: &[u8]) -> Option<(u64, u64)> {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    let rest = bytes.strip_prefix(SIGNATURE)?;
    let chunk = rest.get(..25)?;
    if chunk[..8] != *b"\x00\x00\x00\x0dIHDR" {
        return None;
    }
    let data = &chunk[8..21];
    let crc = u32::from_be_bytes(chunk[21..25].try_into().ok()?);
    if crc32(&chunk[4..21]) != crc {
        return None;
    }
    let width = u32::from_be_bytes(data[0..4].try_into().ok()?);
    let height = u32::from_be_bytes(data[4..8].try_into().ok()?);
    let (depth, color) = (data[8], data[9]);
    let valid = match color {
        0 => matches!(depth, 1 | 2 | 4 | 8 | 16),
        3 => matches!(depth, 1 | 2 | 4 | 8),
        2 | 4 | 6 => matches!(depth, 8 | 16),
        _ => false,
    };
    // Compression, filter and interlace methods.
    let methods = data[10] == 0 && data[11] == 0 && data[12] <= 1;
    (valid && methods).then_some((u64::from(width), u64::from(height)))
}

/// Reads a JPEG's dimensions from its first start-of-frame marker.
fn jpeg_size(bytes: &[u8]) -> Option<(u64, u64)> {
    if imagesize::image_type(bytes).ok()? != imagesize::ImageType::Jpeg {
        return None;
    }
    let size = imagesize::blob_size(bytes).ok()?;
    Some((
        u64::try_from(size.width).ok()?,
        u64::try_from(size.height).ok()?,
    ))
}

/// Reads a WebP's dimensions from its first chunk, which is `VP8 `, `VP8L`
/// or `VP8X`.
fn webp_size(bytes: &[u8]) -> Option<(u64, u64)> {
    if imagesize::image_type(bytes).ok()? != imagesize::ImageType::Webp {
        return None;
    }
    let size = imagesize::blob_size(bytes).ok()?;
    Some((
        u64::try_from(size.width).ok()?,
        u64::try_from(size.height).ok()?,
    ))
}

/// Decodes an image in full and checks that it has the dimensions its
/// header gave. The pixels are not kept.
///
/// The decoders are the [`image`] crate's, written in Rust, and run with
/// limits of [`MAX_SIDE`] on each side and [`MAX_DECODE_BYTES`] of memory.
/// Run [`check`] first: it refuses an image that is too large from its
/// header alone.
///
/// # Errors
///
/// Returns [`Reason::Undecodable`] if the data is damaged or the limits are
/// reached, and [`Reason::Corrupt`] if the decoded image is not the size its
/// header claims.
pub fn decode(format: Format, bytes: &[u8], (width, height): (u32, u32)) -> Result<(), Reason> {
    let undecodable = |err: image::ImageError| Reason::Undecodable {
        format,
        message: err.to_string(),
    };
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format.image_format());
    reader.limits(limits);
    let image = reader.decode().map_err(undecodable)?;
    if (image.width(), image.height()) != (width, height) {
        return Err(Reason::Corrupt(format));
    }
    Ok(())
}

/// Computes the CRC-32 PNG uses.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0_u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Copies `images` into the folder `dest`, creating it, and returns the
/// paths written.
///
/// Every image is read, checked again and [decoded](decode) before any is
/// written, so that one bad image leaves nothing behind. Each is then read
/// once more and written atomically, if its bytes are still the ones
/// decoded. With [`Overwrite::Never`] nothing is written if any image exists
/// already.
///
/// # Errors
///
/// Returns a [`WallpaperError`] if an image exists and `overwrite` is
/// [`Overwrite::Never`], if an image no longer passes its checks or cannot be
/// decoded, if it changes while being copied, or if a write fails.
pub fn install(
    images: &[&Image],
    dest: &Path,
    overwrite: Overwrite,
) -> Result<Vec<PathBuf>, WallpaperError> {
    if overwrite == Overwrite::Never {
        for image in images {
            let path = dest.join(&image.name);
            if fs::symlink_metadata(&path).is_ok() {
                return Err(WallpaperError::Exists { path });
            }
        }
    }

    // Only one image is held in memory at a time, so the bytes decoded are
    // remembered by a hash with a key chosen at random, which a file cannot
    // be crafted to collide with.
    let hasher = RandomState::new();
    let mut decoded = Vec::with_capacity(images.len());
    for image in images {
        let bytes = reread(image)?;
        decode(image.format, &bytes, (image.width, image.height)).map_err(|reason| {
            WallpaperError::Undecodable {
                name: image.name.clone(),
                reason,
            }
        })?;
        decoded.push(hasher.hash_one(&bytes));
    }

    fs::create_dir_all(dest).map_err(|source| WallpaperError::CreateDir {
        path: dest.to_owned(),
        source,
    })?;
    let mut written = Vec::with_capacity(images.len());
    for (image, hash) in images.iter().zip(decoded) {
        let bytes = reread(image)?;
        if hasher.hash_one(&bytes) != hash {
            return Err(WallpaperError::Modified {
                name: image.name.clone(),
            });
        }
        let path =
            store::write_atomic(dest, &image.name, &bytes, overwrite).map_err(|err| match err {
                WriteError::Exists { path } => WallpaperError::Exists { path },
                other => WallpaperError::Write(other),
            })?;
        written.push(path);
    }
    Ok(written)
}

/// Reads an image again and checks that it still passes the checks it
/// passed when it was listed.
fn reread(image: &Image) -> Result<Vec<u8>, WallpaperError> {
    let changed = |reason| WallpaperError::Changed {
        name: image.name.clone(),
        reason,
    };
    let (bytes, format, width, height) = read_checked(&image.name, &image.path).map_err(changed)?;
    if (format, width, height) != (image.format, image.width, image.height) {
        return Err(changed(Reason::Corrupt(format)));
    }
    Ok(bytes)
}

/// Replaces characters that could rewrite a terminal line.
fn printable(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use tempfile::TempDir;

    /// Returns a PNG header claiming the given size, with a valid checksum.
    pub(crate) fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0d".to_vec();
        let mut chunk = b"IHDR".to_vec();
        chunk.extend_from_slice(&width.to_be_bytes());
        chunk.extend_from_slice(&height.to_be_bytes());
        chunk.extend_from_slice(&[8, 6, 0, 0, 0]);
        let crc = crc32(&chunk);
        bytes.extend_from_slice(&chunk);
        bytes.extend_from_slice(&crc.to_be_bytes());
        bytes.extend_from_slice(b"\x00\x00\x00\x00IEND\xaeB`\x82");
        bytes
    }

    /// Returns the start of a baseline JPEG of the given size.
    pub(crate) fn jpeg(width: u16, height: u16) -> Vec<u8> {
        let mut bytes =
            b"\xff\xd8\xff\xe0\x00\x10JFIF\x00\x01\x01\x00\x00\x01\x00\x01\x00\x00".to_vec();
        bytes.extend_from_slice(b"\xff\xc0\x00\x11\x08");
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&[3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1, 0xff, 0xd9]);
        bytes
    }

    /// Real images, 64x36, 48x27, 40x24 and 40x24 pixels.
    pub(crate) const PNG: &[u8] = include_bytes!("../tests/fixtures/wallpapers/city.png");
    pub(crate) const JPEG: &[u8] = include_bytes!("../tests/fixtures/wallpapers/dusk.jpg");
    pub(crate) const WEBP_LOSSLESS: &[u8] =
        include_bytes!("../tests/fixtures/wallpapers/leaf.webp");
    pub(crate) const WEBP_LOSSY: &[u8] = include_bytes!("../tests/fixtures/wallpapers/mist.webp");

    /// Returns the header of an extended WebP claiming the given size.
    fn webp_header(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = b"RIFF".to_vec();
        bytes.extend_from_slice(&22_u32.to_le_bytes());
        bytes.extend_from_slice(b"WEBPVP8X");
        bytes.extend_from_slice(&10_u32.to_le_bytes());
        bytes.extend_from_slice(&[0; 4]);
        bytes.extend_from_slice(&(width - 1).to_le_bytes()[..3]);
        bytes.extend_from_slice(&(height - 1).to_le_bytes()[..3]);
        bytes
    }

    /// Checks and decodes an image as install does.
    fn check_and_decode(format: Format, bytes: &[u8]) -> Result<(u32, u32), Reason> {
        let size = check(format, bytes)?;
        decode(format, bytes, size)?;
        Ok(size)
    }

    #[test]
    fn decodes_valid_images() {
        assert_eq!(check_and_decode(Format::Png, PNG), Ok((64, 36)));
        assert_eq!(check_and_decode(Format::Jpeg, JPEG), Ok((48, 27)));
        assert_eq!(check_and_decode(Format::Webp, WEBP_LOSSLESS), Ok((40, 24)));
        assert_eq!(check_and_decode(Format::Webp, WEBP_LOSSY), Ok((40, 24)));
    }

    #[test]
    fn refuses_damaged_data_behind_a_valid_header() {
        let undecodable = |format, bytes: &[u8]| {
            matches!(
                check_and_decode(format, bytes),
                Err(Reason::Undecodable { format: f, .. }) if f == format
            )
        };
        // Headers alone pass the cheap check but have no image data.
        assert!(check(Format::Png, &png(64, 36)).is_ok());
        assert!(undecodable(Format::Png, &png(64, 36)));
        assert!(check(Format::Jpeg, &jpeg(48, 27)).is_ok());
        assert!(undecodable(Format::Jpeg, &jpeg(48, 27)));

        assert!(check(Format::Webp, &webp_header(64, 36)).is_ok());
        assert!(undecodable(Format::Webp, &webp_header(64, 36)));

        // A cut-off image keeps its header. The JPEG decoder fills in a
        // truncated scan, as most viewers do, so only the others fail.
        for (format, valid) in [
            (Format::Png, PNG),
            (Format::Webp, WEBP_LOSSLESS),
            (Format::Webp, WEBP_LOSSY),
        ] {
            let truncated = &valid[..valid.len() * 3 / 4];
            assert_eq!(check(format, truncated), check(format, valid), "{format}");
            assert!(undecodable(format, truncated), "{format}");
        }
        let truncated = &JPEG[..JPEG.len() * 3 / 4];
        assert_eq!(check_and_decode(Format::Jpeg, truncated), Ok((48, 27)));
    }

    #[test]
    fn refuses_a_webp_claiming_huge_dimensions() {
        assert_eq!(
            check(Format::Webp, &webp_header(1920, 1080)),
            Ok((1920, 1080))
        );
        assert!(matches!(
            check(Format::Webp, &webp_header(100_000, 100_000)),
            Err(Reason::Dimensions {
                width: 100_000,
                height: 100_000
            })
        ));
        // A size the header check allows still fails to decode without data,
        // and fails quickly, before memory for its pixels is taken.
        let start = std::time::Instant::now();
        assert!(matches!(
            check_and_decode(Format::Webp, &webp_header(16_000, 8_000)),
            Err(Reason::Undecodable { .. })
        ));
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
        assert_eq!(
            check(Format::Webp, &png(10, 10)),
            Err(Reason::Corrupt(Format::Webp))
        );
    }

    #[test]
    fn checks_headers_and_dimensions() {
        assert_eq!(check(Format::Png, &png(1920, 1080)), Ok((1920, 1080)));
        assert_eq!(check(Format::Jpeg, &jpeg(3840, 2160)), Ok((3840, 2160)));
        assert_eq!(
            check(Format::Png, &png(100_000, 100_000)),
            Err(Reason::Dimensions {
                width: 100_000,
                height: 100_000
            })
        );
        assert!(matches!(
            check(Format::Png, &png(16_384, 16_384)),
            Err(Reason::Dimensions { .. })
        ));
        assert!(matches!(
            check(Format::Png, &png(0, 10)),
            Err(Reason::Dimensions { .. })
        ));
        assert_eq!(
            check(Format::Png, &jpeg(10, 10)),
            Err(Reason::Corrupt(Format::Png))
        );
        assert_eq!(
            check(Format::Jpeg, &png(10, 10)),
            Err(Reason::Corrupt(Format::Jpeg))
        );
        let mut bad_crc = png(10, 10);
        bad_crc[20] ^= 1;
        assert_eq!(
            check(Format::Png, &bad_crc),
            Err(Reason::Corrupt(Format::Png))
        );
        assert_eq!(
            check(Format::Png, b"\x89PNG"),
            Err(Reason::Corrupt(Format::Png))
        );
        assert_eq!(
            check(Format::Jpeg, b"\xff\xd8\xff"),
            Err(Reason::Corrupt(Format::Jpeg))
        );
        assert_eq!(
            check(
                Format::Png,
                b"version https://git-lfs.github.com/spec/v1\noid sha256:00\nsize 1\n"
            ),
            Err(Reason::LfsPointer)
        );
    }

    #[test]
    fn computes_the_png_checksum() {
        assert_eq!(crc32(b"IEND"), 0xAE42_6082);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn scans_a_backgrounds_folder() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path();
        let bg = dir.join(FOLDER);
        fs::create_dir_all(bg.join("sub")).unwrap();
        fs::write(bg.join("2-b.PNG"), png(640, 480)).unwrap();
        fs::write(bg.join("1-a.jpg"), jpeg(800, 600)).unwrap();
        fs::write(bg.join("3.webp"), b"RIFF").unwrap();
        fs::write(bg.join("4.jpeg"), b"not a jpeg").unwrap();
        fs::write(bg.join("6.webp"), WEBP_LOSSLESS).unwrap();
        fs::write(bg.join("7.gif"), b"GIF89a").unwrap();
        fs::write(bg.join(".gitkeep"), b"").unwrap();
        fs::write(bg.join("bad\nname.png"), png(1, 1)).unwrap();
        std::os::unix::fs::symlink("/etc/passwd", bg.join("5.png")).unwrap();
        let scan = scan(dir).unwrap();
        let names: Vec<&str> = scan.images.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["1-a.jpg", "2-b.PNG", "6.webp"]);
        assert_eq!(scan.images[1].width, 640);
        assert_eq!(scan.images[2].format, Format::Webp);
        assert_eq!((scan.images[2].width, scan.images[2].height), (40, 24));
        let rejected: Vec<String> = scan.rejected.iter().map(ToString::to_string).collect();
        assert_eq!(
            rejected,
            [
                "3.webp: is not a valid webp image",
                "4.jpeg: is not a valid jpeg image",
                "5.png: is a symbolic link",
                "7.gif: gif images are not accepted; motif takes jpg, jpeg, png and webp",
                "bad?name.png: has a name that does not print safely",
            ]
        );
    }

    #[test]
    fn has_no_wallpapers_without_the_folder() {
        let tmp = TempDir::new().unwrap();
        assert_eq!(scan(tmp.path()).unwrap(), Scan::default());
        std::os::unix::fs::symlink("/", tmp.path().join(FOLDER)).unwrap();
        assert!(matches!(
            scan(tmp.path()),
            Err(WallpaperError::Symlink { .. })
        ));
    }

    #[test]
    fn installs_original_bytes_without_overwriting() {
        let tmp = TempDir::new().unwrap();
        let bg = tmp.path().join("theme").join(FOLDER);
        fs::create_dir_all(&bg).unwrap();
        let mut original = PNG.to_vec();
        original.extend_from_slice(b"trailing data is kept");
        fs::write(bg.join("a.png"), &original).unwrap();
        let scan = scan(&tmp.path().join("theme")).unwrap();
        let images: Vec<&Image> = scan.images.iter().collect();
        let dest = tmp.path().join("wallpapers").join("slug");
        let written = install(&images, &dest, Overwrite::Never).unwrap();
        assert_eq!(written, [dest.join("a.png")]);
        assert_eq!(fs::read(dest.join("a.png")).unwrap(), original);

        assert!(matches!(
            install(&images, &dest, Overwrite::Never),
            Err(WallpaperError::Exists { .. })
        ));
        install(&images, &dest, Overwrite::Allow).unwrap();

        fs::write(bg.join("a.png"), png(20, 20)).unwrap();
        assert!(matches!(
            install(&images, &dest, Overwrite::Allow),
            Err(WallpaperError::Changed { .. })
        ));
        assert_eq!(fs::read(dest.join("a.png")).unwrap(), original);
    }

    #[test]
    fn installs_webp_images() {
        let tmp = TempDir::new().unwrap();
        let bg = tmp.path().join("theme").join(FOLDER);
        fs::create_dir_all(&bg).unwrap();
        fs::write(bg.join("leaf.webp"), WEBP_LOSSLESS).unwrap();
        fs::write(bg.join("mist.WEBP"), WEBP_LOSSY).unwrap();
        let scan = scan(&tmp.path().join("theme")).unwrap();
        assert_eq!(scan.rejected, []);
        let images: Vec<&Image> = scan.images.iter().collect();
        let dest = tmp.path().join("wallpapers").join("slug");
        install(&images, &dest, Overwrite::Never).unwrap();
        assert_eq!(fs::read(dest.join("leaf.webp")).unwrap(), WEBP_LOSSLESS);
        assert_eq!(fs::read(dest.join("mist.WEBP")).unwrap(), WEBP_LOSSY);
    }

    #[test]
    fn installs_nothing_when_an_image_does_not_decode() {
        let tmp = TempDir::new().unwrap();
        let bg = tmp.path().join("theme").join(FOLDER);
        fs::create_dir_all(&bg).unwrap();
        fs::write(bg.join("1-good.png"), PNG).unwrap();
        fs::write(bg.join("2-good.jpg"), JPEG).unwrap();
        // A valid header with nothing behind it is offered, but not copied.
        fs::write(bg.join("3-empty.png"), png(64, 36)).unwrap();
        let scan = scan(&tmp.path().join("theme")).unwrap();
        assert_eq!(scan.images.len(), 3);
        let images: Vec<&Image> = scan.images.iter().collect();
        let dest = tmp.path().join("wallpapers").join("slug");
        let err = install(&images, &dest, Overwrite::Never).unwrap_err();
        assert!(matches!(
            &err,
            WallpaperError::Undecodable { name, reason: Reason::Undecodable { format: Format::Png, .. } }
                if name == "3-empty.png"
        ));
        assert!(
            err.to_string()
                .starts_with("3-empty.png is a damaged png image: ")
        );
        assert!(!dest.exists());
    }
}
