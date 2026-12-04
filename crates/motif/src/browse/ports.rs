//! What the registry says about a theme: whether it is a well-known one, and
//! the ports importing it would name.

use motif_core::Theme;
use motif_core::listing::{Item, Location};
use motif_core::registry::{Install, Match, PortKind, Registry};

/// A theme recognized as a registry variant, and the ports its palette
/// names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Known {
    /// The variant's name, such as `Gruvbox Dark`.
    pub(super) variant: String,
    /// How it was recognized, such as `its scheme gruvbox-dark`.
    pub(super) rule: String,
    /// The ports, in the registry's order.
    pub(super) ports: Vec<Port>,
}

/// One port of a recognized theme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Port {
    /// The program it themes, such as `Neovim`.
    pub(super) program: &'static str,
    /// The name the program knows it by.
    pub(super) name: String,
    /// What would have to be installed for it, or `None` when the program
    /// ships it.
    pub(super) install: Option<String>,
}

/// Returns the name of the registry variant a listed theme looks like, by
/// its name, its scheme file and its repository. Until the theme is read
/// its mode may be unknown, so this is a hint that [`of`] settles.
pub(super) fn recognize(item: &Item) -> Option<String> {
    let (scheme, repo) = match &item.location {
        Location::File(path) => (path.file_stem().and_then(|s| s.to_str()), None),
        Location::Remote(remote) => (None, Some(remote.as_str())),
        _ => (None, None),
    };
    Registry::builtin()
        .find_listed(&item.name, scheme, repo, item.mode)
        .map(|m| m.variant.name.clone())
}

/// Returns what the registry says about a theme that was read, as `motif
/// import` uses it.
pub(super) fn of(theme: &Theme) -> Option<Known> {
    Registry::builtin().find(theme).map(|m| from_match(&m))
}

fn from_match(m: &Match<'_>) -> Known {
    Known {
        variant: m.variant.name.clone(),
        rule: m.rule.to_string(),
        ports: m
            .variant
            .ports
            .iter()
            .map(|port| Port {
                program: program(port.kind),
                name: port.name.clone(),
                install: match &port.install {
                    Install::Builtin => None,
                    other => Some(other.to_string()),
                },
            })
            .collect(),
    }
}

/// Returns the program a kind of port themes, as people name it.
fn program(kind: PortKind) -> &'static str {
    match kind {
        PortKind::Nvim => "Neovim",
        PortKind::Zed => "Zed",
        PortKind::Gtk => "GTK",
        PortKind::Obsidian => "Obsidian",
        PortKind::Jetbrains => "JetBrains",
        PortKind::Cursor => "cursor",
        PortKind::Icons => "icons",
        PortKind::PapirusFolders => "Papirus folders",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, location: Location) -> Item {
        Item {
            name: name.to_owned(),
            collection: "test",
            location,
            mode: None,
        }
    }

    #[test]
    fn recognizes_listed_themes_by_scheme_and_name() {
        let scheme = item(
            "Gruvbox dark, hard",
            Location::File("/s/base16/gruvbox-dark-hard.yaml".into()),
        );
        assert_eq!(recognize(&scheme).as_deref(), Some("Gruvbox Dark Hard"));
        let named = item("Gruvbox", Location::Folder("/t/gruvbox".into()));
        assert_eq!(recognize(&named).as_deref(), Some("Gruvbox Dark"));
        let unknown = item("Abyssal Cartographer", Location::Folder("/t/x".into()));
        assert_eq!(recognize(&unknown), None);
    }

    #[test]
    fn lists_the_ports_of_a_theme_that_was_read() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../motif-core/tests/fixtures/omarchy/themes/gruvbox");
        let theme = motif_core::source::load(&dir).unwrap().theme;
        let ports = of(&theme).unwrap();
        assert_eq!(ports.variant, "Gruvbox Dark");
        let nvim = ports.ports.iter().find(|p| p.program == "Neovim").unwrap();
        assert_eq!(nvim.name, "gruvbox");
        assert!(nvim.install.as_deref().unwrap().contains("gruvbox.nvim"));
        let zed = ports.ports.iter().find(|p| p.program == "Zed").unwrap();
        assert_eq!(zed.install, None);
    }
}
