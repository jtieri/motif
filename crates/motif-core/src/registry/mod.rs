//! The registry of well-known themes and their official ports.
//!
//! Many themes, such as Gruvbox or Rosé Pine, have their own Neovim plugin,
//! Zed theme, GTK theme and Obsidian theme. The registry lists them, one TOML
//! file per family under `registry/`, reviewed by hand and embedded in the
//! binary. A theme imported from any format is recognized by the explicit
//! rules of a [`Variant`] (see [`Registry::find`]), and the palette made from
//! it then names that variant's ports instead of the themes motif generates.
//!
//! Every port pins the upstream repository and commit its name was checked
//! at, and records what would have to be installed for it. motif never
//! installs anything itself.
//!
//! # Format
//!
//! A file names a family, the upstream source of each kind of port its
//! variants share, and the variants:
//!
//! ```toml
//! family = "Gruvbox"
//!
//! [ports.nvim]
//! repo = "ellisonleao/gruvbox.nvim"
//! commit = "48262cda6a8a921b159c8ec3e21b48ccd870b7b2"
//! file = "colors/{name}.lua"
//!
//! [ports.gtk]
//! repo = "Fausto-Korpsvart/Gruvbox-GTK-Theme"
//! commit = "578cd220b5ff6e86b078a6111d26bb20ec8c733f"
//! file = "themes/install.sh"
//! expect = ["THEME_NAME=Gruvbox"]
//! install = { aur = "gruvbox-gtk-theme-git" }
//!
//! [[variants]]
//! name = "Gruvbox Dark"
//! mode = "dark"
//! match.names = ["Gruvbox", "Gruvbox Dark"]
//! match.schemes = ["gruvbox-dark-medium"]
//! nvim = "gruvbox"
//! gtk = "Gruvbox-Dark"
//! ```
//!
//! A variant's port is its name, or a table with the name and any of
//! `repo`, `commit`, `file`, `expect` and `install` that differ from the
//! family's; an Obsidian port may also give `classes`. `{name}` in `file`
//! and `expect` stands for the port's name. `file` is the file at `commit`
//! that defines the name, and `expect` is text it must contain, for names
//! a file does not spell out by its path. `install` is one of `"builtin"`
//! (a theme Zed ships), `{ zed = ID }`, `{ jetbrains = ID }`,
//! `{ pacman = PACKAGE }`, `{ aur = PACKAGE }` or `{ build = OPTIONS }` (built
//! from the repository's install script with those options); a Neovim plugin and an
//! Obsidian theme follow from the port. The match rules are `names`,
//! `schemes` (Base16 and Base24 slugs) and `omarchy` (repository URLs).
//! Unknown keys are errors.

mod document;
mod matching;
#[cfg(test)]
mod network_tests;

use std::fmt;
use std::sync::OnceLock;

use serde::Serialize;

pub use self::document::{RegistryError, parse_file};
pub use self::matching::{Match, Rule, key};
use crate::palette::Palette;
use crate::{Mode, Theme};

/// The registry files embedded in motif, by file name.
pub const FILES: &[(&str, &str)] = &[
    ("ayu.toml", include_str!("../../registry/ayu.toml")),
    (
        "catppuccin.toml",
        include_str!("../../registry/catppuccin.toml"),
    ),
    ("dracula.toml", include_str!("../../registry/dracula.toml")),
    (
        "everforest.toml",
        include_str!("../../registry/everforest.toml"),
    ),
    ("github.toml", include_str!("../../registry/github.toml")),
    ("gruvbox.toml", include_str!("../../registry/gruvbox.toml")),
    (
        "kanagawa.toml",
        include_str!("../../registry/kanagawa.toml"),
    ),
    (
        "monokai-pro.toml",
        include_str!("../../registry/monokai-pro.toml"),
    ),
    (
        "nightfox.toml",
        include_str!("../../registry/nightfox.toml"),
    ),
    ("nord.toml", include_str!("../../registry/nord.toml")),
    ("one.toml", include_str!("../../registry/one.toml")),
    (
        "rose-pine.toml",
        include_str!("../../registry/rose-pine.toml"),
    ),
    (
        "solarized.toml",
        include_str!("../../registry/solarized.toml"),
    ),
    (
        "tokyo-night.toml",
        include_str!("../../registry/tokyo-night.toml"),
    ),
];

/// Themes and their ports, grouped by family.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registry {
    families: Vec<Family>,
}

/// A family of themes, such as Catppuccin, read from one registry file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Family {
    /// The family's name.
    pub name: String,
    /// The registry file it was read from.
    pub file: String,
    /// The family's themes.
    pub variants: Vec<Variant>,
}

/// One theme of a family, such as Catppuccin Mocha.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Variant {
    /// The theme's name.
    pub name: String,
    /// Whether the theme is dark or light. Only a theme of the same mode
    /// matches.
    #[serde(serialize_with = "crate::palette::display")]
    pub mode: Mode,
    /// How an imported theme is recognized as this one.
    #[serde(rename = "match")]
    pub rules: Rules,
    /// The theme's ports, in [`PortKind`] order.
    pub ports: Vec<Port>,
}

/// The rules that recognize a theme. Each is an exact comparison; colors
/// are never compared.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Rules {
    /// Names the theme may have, compared by [`key`]: case, spaces and
    /// punctuation are ignored.
    pub names: Vec<String>,
    /// Slugs of the Base16 or Base24 scheme, such as `gruvbox-dark-medium`.
    pub schemes: Vec<String>,
    /// Repositories of Omarchy themes, as `https://` URLs.
    pub omarchy: Vec<String>,
}

/// A program a port themes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PortKind {
    /// A Neovim colorscheme, given to `:colorscheme`.
    Nvim,
    /// A Zed theme.
    Zed,
    /// A GTK theme.
    Gtk,
    /// An Obsidian community theme.
    Obsidian,
    /// A JetBrains editor color scheme.
    Jetbrains,
    /// An X cursor theme.
    Cursor,
    /// An icon theme.
    Icons,
    /// A Papirus folder color, set with `papirus-folders -C`.
    PapirusFolders,
}

impl PortKind {
    /// Every kind, in order.
    pub const ALL: [Self; 8] = [
        Self::Nvim,
        Self::Zed,
        Self::Gtk,
        Self::Obsidian,
        Self::Jetbrains,
        Self::Cursor,
        Self::Icons,
        Self::PapirusFolders,
    ];

    /// Returns the kind's key in registry files, such as `nvim`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Nvim => "nvim",
            Self::Zed => "zed",
            Self::Gtk => "gtk",
            Self::Obsidian => "obsidian",
            Self::Jetbrains => "jetbrains",
            Self::Cursor => "cursor",
            Self::Icons => "icons",
            Self::PapirusFolders => "papirus_folders",
        }
    }
}

impl fmt::Display for PortKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A theme for one program, and where its name comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Port {
    /// The program it themes.
    pub kind: PortKind,
    /// The name the program knows it by, such as `gruvbox` for Neovim.
    pub name: String,
    /// The CSS classes an Obsidian theme needs, such as `ctp-mocha`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub classes: Vec<String>,
    /// Where the name was checked.
    pub upstream: Upstream,
    /// What provides the port.
    pub install: Install,
}

/// The upstream file that shows a port's name exists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Upstream {
    /// The GitHub repository, as `owner/repo`.
    pub repo: String,
    /// The commit the name was checked at.
    pub commit: String,
    /// The file in the repository that defines the name.
    pub file: String,
    /// Text the file contains, which shows the name is defined there.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub expect: Vec<String>,
}

impl Upstream {
    /// Returns the file's URL at the pinned commit.
    #[must_use]
    pub fn url(&self) -> String {
        format!(
            "https://raw.githubusercontent.com/{}/{}/{}",
            self.repo, self.commit, self.file
        )
    }
}

/// What provides a port. motif records this and never installs anything.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(tag = "from", content = "name", rename_all = "snake_case")]
pub enum Install {
    /// Nothing: Zed ships the theme.
    Builtin,
    /// A Neovim plugin, as `owner/repo`.
    NeovimPlugin(String),
    /// A Zed extension, by its ID.
    ZedExtension(String),
    /// An Obsidian community theme, by its name.
    ObsidianTheme(String),
    /// A JetBrains Marketplace plugin, by its ID.
    JetbrainsPlugin(String),
    /// An Arch Linux package.
    Pacman(String),
    /// A package in the Arch User Repository.
    Aur(String),
    /// A build from the port's upstream repository, by its install script
    /// with these options.
    Build(String),
}

impl fmt::Display for Install {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Builtin => f.write_str("Zed itself"),
            Self::NeovimPlugin(repo) => write!(f, "the Neovim plugin {repo}"),
            Self::ZedExtension(id) => write!(f, "the Zed extension {id}"),
            Self::ObsidianTheme(name) => write!(f, "the Obsidian community theme {name}"),
            Self::JetbrainsPlugin(id) => write!(f, "the JetBrains plugin {id}"),
            Self::Pacman(name) => write!(f, "the package {name}"),
            Self::Aur(name) => write!(f, "the AUR package {name}"),
            Self::Build(options) => write!(f, "a build of its repository with {options}"),
        }
    }
}

impl Registry {
    /// Returns the registry embedded in motif.
    ///
    /// # Panics
    ///
    /// Panics if an embedded file is invalid, which the tests rule out.
    #[must_use]
    pub fn builtin() -> &'static Self {
        static REGISTRY: OnceLock<Registry> = OnceLock::new();
        REGISTRY.get_or_init(|| {
            Self::parse(FILES)
                .unwrap_or_else(|err| panic!("the embedded registry is invalid: {err}"))
        })
    }

    /// Reads registry files, given as file names and contents, and checks
    /// them together.
    ///
    /// # Errors
    ///
    /// Returns a [`RegistryError`] naming the file and what is wrong: a key
    /// the format does not have, a missing or malformed value, or a rule
    /// that more than one theme shares.
    pub fn parse(files: &[(&str, &str)]) -> Result<Self, RegistryError> {
        let families = files
            .iter()
            .map(|(name, text)| parse_file(name, text))
            .collect::<Result<Vec<_>, _>>()?;
        let registry = Self { families };
        matching::check_unique(&registry)?;
        Ok(registry)
    }

    /// Returns the families, in file name order.
    #[must_use]
    pub fn families(&self) -> &[Family] {
        &self.families
    }

    /// Returns every variant with its family.
    pub fn variants(&self) -> impl Iterator<Item = (&Family, &Variant)> {
        self.families
            .iter()
            .flat_map(|family| family.variants.iter().map(move |v| (family, v)))
    }

    /// Returns the variants whose name, family or match rules contain
    /// `query`, ignoring case.
    #[must_use]
    pub fn search(&self, query: &str) -> Vec<(&Family, &Variant)> {
        let query = query.to_lowercase();
        let has = |s: &str| s.to_lowercase().contains(&query);
        self.variants()
            .filter(|(family, variant)| {
                has(&family.name)
                    || has(&variant.name)
                    || variant.rules.names.iter().any(|n| has(n))
                    || variant.rules.schemes.iter().any(|s| has(s))
                    || variant.rules.omarchy.iter().any(|r| has(r))
            })
            .collect()
    }

    /// Finds the variant `theme` is.
    ///
    /// The theme's mode must be the variant's. Of the rules, an Omarchy
    /// repository is tried first, then a scheme slug, then a name; the
    /// registry allows each of these to recognize only one variant per mode,
    /// so the answer never depends on file order.
    #[must_use]
    pub fn find(&self, theme: &Theme) -> Option<Match<'_>> {
        matching::find(self, theme)
    }

    /// Recognizes a theme that has not been read, by what a listing knows
    /// of it: its name, the slug of its scheme file, its repository and,
    /// if known, its mode. The rules are tried as [`find`](Self::find)
    /// tries them; without a mode, the first variant of either mode that a
    /// rule recognizes is returned, so the answer may change once the
    /// theme is read.
    #[must_use]
    pub fn find_listed(
        &self,
        name: &str,
        scheme: Option<&str>,
        repo: Option<&str>,
        mode: Option<Mode>,
    ) -> Option<Match<'_>> {
        matching::find_listed(self, name, scheme, repo, mode)
    }
}

impl Variant {
    /// Returns the port for `kind`, if the variant has one.
    #[must_use]
    pub fn port(&self, kind: PortKind) -> Option<&Port> {
        self.ports.iter().find(|p| p.kind == kind)
    }

    /// Names the variant's ports in the palette's `meta.scheme_names`.
    ///
    /// A program the variant has no port for keeps the theme motif
    /// generates. A Zed port fills the slot for the variant's mode; the other
    /// slot keeps the generated theme, which follows the palette.
    pub fn apply(&self, palette: &mut Palette) {
        let names = &mut palette.meta.scheme_names;
        for port in &self.ports {
            let name = port.name.clone();
            match port.kind {
                PortKind::Nvim => names.nvim_colorscheme = name,
                PortKind::Zed => match self.mode {
                    Mode::Dark => names.zed_dark_theme = name,
                    Mode::Light => names.zed_light_theme = name,
                },
                PortKind::Gtk => names.gtk_theme = name,
                PortKind::Obsidian => {
                    names.obsidian_theme = Some(name);
                    names.obsidian_classes =
                        (!port.classes.is_empty()).then(|| port.classes.clone());
                }
                PortKind::Jetbrains => names.jetbrains_scheme = name,
                PortKind::Cursor => names.cursor_theme = name,
                PortKind::Icons => names.gtk_icon_theme = name,
                PortKind::PapirusFolders => names.papirus_folder_color = name,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::*;

    #[test]
    fn the_embedded_registry_is_valid() {
        let registry = Registry::parse(FILES).unwrap_or_else(|err| panic!("{err}"));
        assert_eq!(registry.families().len(), FILES.len());
        assert!(registry.variants().count() >= 50);
    }

    #[test]
    fn every_registry_file_is_embedded() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("registry");
        let mut on_disk: Vec<String> = fs::read_dir(dir)
            .expect("registry folder")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        on_disk.sort();
        let embedded: Vec<&str> = FILES.iter().map(|(name, _)| *name).collect();
        assert_eq!(on_disk, embedded, "list each file in FILES, in name order");
    }

    #[test]
    fn searches_names_and_rules() {
        let registry = Registry::builtin();
        let names = |query| -> Vec<&str> {
            registry
                .search(query)
                .into_iter()
                .map(|(_, v)| v.name.as_str())
                .collect()
        };
        assert_eq!(names("MOCHA"), ["Catppuccin Mocha"]);
        assert_eq!(names("ristretto"), ["Monokai Pro Ristretto"]);
        assert_eq!(names("rose-pine-moon"), ["Rosé Pine Moon"]);
        assert_eq!(names("no such theme").len(), 0);
        assert_eq!(names("Kanagawa").len(), 3);
    }
}
