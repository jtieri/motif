//! The size of a preview.

use std::fmt;
use std::str::FromStr;

/// The size of a preview in pixels.
///
/// Parses from and displays as `WIDTHxHEIGHT`. A size is between 320x180
/// and 7680x4320, with an aspect ratio between 4:3 and 12:5, the shapes of
/// screens from 4:3 to ultrawide that the scene's layout is made for.
///
/// # Examples
///
/// ```
/// use motif_render::Size;
///
/// let size: Size = "1920x1080".parse()?;
/// assert_eq!((size.width(), size.height()), (1920, 1080));
/// assert!("100x100".parse::<Size>().is_err());
/// # Ok::<(), motif_render::ParseSizeError>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Size {
    width: u32,
    height: u32,
}

impl Size {
    /// 1600x900, the size previews are designed at.
    pub const DEFAULT: Self = Self {
        width: 1600,
        height: 900,
    };

    const MIN: (u32, u32) = (320, 180);
    const MAX: (u32, u32) = (7680, 4320);

    /// Creates a size.
    ///
    /// # Errors
    ///
    /// Returns an error if the size is out of range or too narrow or too
    /// wide.
    pub fn new(width: u32, height: u32) -> Result<Self, ParseSizeError> {
        if width < Self::MIN.0
            || height < Self::MIN.1
            || width > Self::MAX.0
            || height > Self::MAX.1
        {
            return Err(ParseSizeError::OutOfRange);
        }
        // 4:3 <= width:height <= 12:5, without floating point.
        let (w, h) = (u64::from(width), u64::from(height));
        if 3 * w < 4 * h || 5 * w > 12 * h {
            return Err(ParseSizeError::Aspect);
        }
        Ok(Self { width, height })
    }

    /// Returns the width in pixels.
    pub fn width(self) -> u32 {
        self.width
    }

    /// Returns the height in pixels.
    pub fn height(self) -> u32 {
        self.height
    }
}

impl Default for Size {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl fmt::Display for Size {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}x{}", self.width, self.height)
    }
}

impl FromStr for Size {
    type Err = ParseSizeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (w, h) = s.split_once('x').ok_or(ParseSizeError::Syntax)?;
        let number = |s: &str| {
            if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
                return Err(ParseSizeError::Syntax);
            }
            s.parse::<u32>().map_err(|_| ParseSizeError::OutOfRange)
        };
        Self::new(number(w)?, number(h)?)
    }
}

/// The error returned when a size is not valid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ParseSizeError {
    /// The text is not in the form `WIDTHxHEIGHT`.
    #[error("expected a size in the form WIDTHxHEIGHT, such as 1600x900")]
    Syntax,
    /// The size is smaller than 320x180 or larger than 7680x4320.
    #[error("the size must be between 320x180 and 7680x4320")]
    OutOfRange,
    /// The aspect ratio is outside 4:3 to 12:5.
    #[error("the aspect ratio must be between 4:3 and 12:5")]
    Aspect,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sizes() {
        assert_eq!("1600x900".parse(), Ok(Size::DEFAULT));
        assert_eq!("800x600".parse::<Size>().map(Size::width), Ok(800));
        assert_eq!("2560x1080".parse::<Size>().map(Size::height), Ok(1080));
        assert_eq!(Size::DEFAULT.to_string(), "1600x900");
    }

    #[test]
    fn rejects_bad_sizes() {
        for (s, err) in [
            ("1600", ParseSizeError::Syntax),
            ("x900", ParseSizeError::Syntax),
            ("+1600x900", ParseSizeError::Syntax),
            ("1600 x 900", ParseSizeError::Syntax),
            ("99999999999x900", ParseSizeError::OutOfRange),
            ("100x50", ParseSizeError::OutOfRange),
            ("8000x4500", ParseSizeError::OutOfRange),
            ("1000x1000", ParseSizeError::Aspect),
            ("3440x1000", ParseSizeError::Aspect),
        ] {
            assert_eq!(s.parse::<Size>(), Err(err), "{s}");
        }
    }
}
