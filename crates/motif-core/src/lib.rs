//! Theme sources, the neutral theme model and its conversion into palettes.

pub mod cache;
pub mod catalog;
mod color;
pub mod contrast;
pub mod fetch;
pub mod file;
mod http;
pub mod kept;
pub mod listing;
pub mod neovim;
pub mod omarchy;
pub mod palette;
pub mod peek;
pub mod registry;
pub mod slug;
pub mod source;
pub mod store;
mod theme;
pub mod tinted;
pub mod validate;
pub mod wallpaper;

pub use color::{Color, ParseColorError};
pub use palette::{Options, Palette, Semantic};
pub use slug::{Slug, SlugError, SlugErrorKind};
pub use source::{LoadError, Loaded, Source, Warning};
pub use theme::{
    Assets, Background, Foreground, Mode, NamedColor, NeovimSpec, Provenance, Selection,
    SourceKind, Theme,
};
