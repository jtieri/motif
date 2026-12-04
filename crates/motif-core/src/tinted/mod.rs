//! Base16 and Base24 schemes.
//!
//! [tinted-theming](https://github.com/tinted-theming) publishes several
//! hundred color schemes as small YAML files: a name and 16 colors,
//! `base00` to `base0F`, for Base16, or 24 for Base24. Their meaning is set
//! by the project's styling guidelines rather than by the colors' names:
//! `base00` is the background, `base08` the red, and so on.
//! [`Scheme::parse`] reads a file and [`Scheme::to_theme`] maps it onto a
//! [`Theme`](crate::Theme) by those guidelines.
//!
//! The files are read with a YAML parser, but only as the data a scheme
//! holds: one mapping of text fields and one `palette` of colors. Aliases,
//! more than one document, deep nesting and anything but small files are
//! refused before any of it is used.

mod convert;
mod scheme;
mod source;
mod yaml;

pub use scheme::{MAX_NAME_LEN, Scheme, SchemeError, SchemeErrorKind, System};
pub use source::TintedScheme;
pub use yaml::{MAX_DEPTH, MAX_NODES};

/// The largest scheme file motif reads, in bytes. The largest in
/// tinted-theming's collection is about 4 KB.
pub const MAX_SCHEME_SIZE: u64 = 64 * 1024;
