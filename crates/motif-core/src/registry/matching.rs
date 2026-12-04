//! Recognizing an imported theme as a registry variant.

use std::collections::HashMap;
use std::fmt;
use std::path::Path;

use super::{Family, Registry, RegistryError, Variant};
use crate::{Mode, SourceKind, Theme};

/// A theme recognized as a registry variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match<'a> {
    /// The variant's family.
    pub family: &'a Family,
    /// The variant.
    pub variant: &'a Variant,
    /// The rule that recognized it.
    pub rule: Rule<'a>,
}

/// The rule that recognized a theme, with the value it matched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule<'a> {
    /// The Omarchy repository the theme was fetched from.
    Omarchy(&'a str),
    /// The Base16 or Base24 scheme the theme was read from.
    Scheme(&'a str),
    /// The theme's name.
    Name(&'a str),
}

impl fmt::Display for Rule<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Omarchy(repo) => write!(f, "its repository {repo}"),
            Self::Scheme(slug) => write!(f, "its scheme {slug}"),
            Self::Name(name) => write!(f, "its name {name:?}"),
        }
    }
}

/// Returns the form names are compared in: lowercase, with every run of
/// characters other than letters and digits turned into one hyphen and none
/// at either end.
///
/// # Examples
///
/// ```
/// use motif_core::registry::key;
///
/// assert_eq!(key("Gruvbox dark, medium"), "gruvbox-dark-medium");
/// assert_eq!(key("Rosé Pine"), "rosé-pine");
/// ```
#[must_use]
pub fn key(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_end_matches('-').len();
    out.truncate(trimmed);
    out
}

/// What a theme is recognized by.
struct Identity {
    mode: Option<Mode>,
    name: String,
    scheme: Option<String>,
    repo: Option<String>,
}

impl Identity {
    fn of(theme: &Theme) -> Self {
        let provenance = &theme.provenance;
        // A scheme is known by its file name, as tinted-theming names it,
        // and failing that by its name, which gives the same slug for
        // nearly every scheme.
        let scheme =
            matches!(provenance.kind, SourceKind::Base16 | SourceKind::Base24).then(|| {
                provenance
                    .path
                    .as_deref()
                    .and_then(Path::file_stem)
                    .and_then(|stem| stem.to_str())
                    .map_or_else(|| key(&theme.name), key)
            });
        let repo = provenance.url.as_deref().map(|url| {
            let url = url.trim_end_matches('/');
            url.strip_suffix(".git").unwrap_or(url).to_lowercase()
        });
        Self {
            mode: Some(theme.mode),
            name: key(&theme.name),
            scheme,
            repo,
        }
    }
}

pub(super) fn find<'a>(registry: &'a Registry, theme: &Theme) -> Option<Match<'a>> {
    find_identity(registry, &Identity::of(theme))
}

pub(super) fn find_listed<'a>(
    registry: &'a Registry,
    name: &str,
    scheme: Option<&str>,
    repo: Option<&str>,
    mode: Option<Mode>,
) -> Option<Match<'a>> {
    let id = Identity {
        mode,
        name: key(name),
        scheme: scheme.map(key),
        repo: repo.map(|url| {
            let url = url.trim_end_matches('/');
            url.strip_suffix(".git").unwrap_or(url).to_lowercase()
        }),
    };
    find_identity(registry, &id)
}

fn find_identity<'a>(registry: &'a Registry, id: &Identity) -> Option<Match<'a>> {
    let candidates = || {
        registry
            .variants()
            .filter(move |(_, variant)| id.mode.is_none_or(|mode| variant.mode == mode))
    };
    let found = |(family, variant), rule| Match {
        family,
        variant,
        rule,
    };

    if let Some(repo) = &id.repo {
        for candidate @ (_, variant) in candidates() {
            if let Some(r) = variant
                .rules
                .omarchy
                .iter()
                .find(|r| r.to_lowercase() == *repo)
            {
                return Some(found(candidate, Rule::Omarchy(r)));
            }
        }
    }
    if let Some(scheme) = &id.scheme {
        for candidate @ (_, variant) in candidates() {
            if let Some(s) = variant.rules.schemes.iter().find(|s| *s == scheme) {
                return Some(found(candidate, Rule::Scheme(s)));
            }
        }
    }
    for candidate @ (_, variant) in candidates() {
        if let Some(n) = variant.rules.names.iter().find(|n| key(n) == id.name) {
            return Some(found(candidate, Rule::Name(n)));
        }
    }
    None
}

/// Checks that no rule recognizes two variants of the same mode, and that
/// no two variants share a name.
pub(super) fn check_unique(registry: &Registry) -> Result<(), RegistryError> {
    let mut seen: HashMap<(&str, String, Mode), (&str, &str)> = HashMap::new();
    let mut names: HashMap<&str, &str> = HashMap::new();
    for (family, variant) in registry.variants() {
        if let Some(file) = names.insert(&variant.name, &family.file) {
            return Err(RegistryError::new(
                &family.file,
                format!("{}: the name is also used in {file}", variant.name),
            ));
        }
        let rules = variant
            .rules
            .names
            .iter()
            .map(|n| ("name", key(n)))
            .chain(variant.rules.schemes.iter().map(|s| ("scheme", s.clone())))
            .chain(
                variant
                    .rules
                    .omarchy
                    .iter()
                    .map(|r| ("repository", r.to_lowercase())),
            );
        for (kind, value) in rules {
            let owner = (family.file.as_str(), variant.name.as_str());
            if let Some((file, other)) = seen.insert((kind, value.clone(), variant.mode), owner) {
                return Err(RegistryError::new(
                    &family.file,
                    format!(
                        "{}: the {kind} {value:?} also matches {other} in {file}",
                        variant.name
                    ),
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_ignore_case_and_punctuation() {
        assert_eq!(key("Tokyo Night"), "tokyo-night");
        assert_eq!(key("  tokyo_night!! "), "tokyo-night");
        assert_eq!(key("Monokai Pro (CE)"), "monokai-pro-ce");
        assert_eq!(key("ÉTÉ"), "été");
        assert_eq!(key("--"), "");
    }

    fn family(file: &str, variants: &str) -> String {
        format!(
            r#"
family = "{file}"

[ports.nvim]
repo = "owner/repo"
commit = "0123456789abcdef0123456789abcdef01234567"
file = "colors/{{name}}.lua"

{variants}
"#
        )
    }

    fn variant(name: &str, mode: &str, rules: &str) -> String {
        format!(
            "[[variants]]\nname = \"{name}\"\nmode = \"{mode}\"\nmatch = {{ {rules} }}\nnvim = \"x\"\n"
        )
    }

    #[test]
    fn a_rule_may_repeat_across_modes_only() {
        let both = family(
            "a",
            &(variant("A Dark", "dark", r#"names = ["A"]"#)
                + &variant("A Light", "light", r#"names = ["a"]"#)),
        );
        assert!(Registry::parse(&[("a.toml", &both)]).is_ok());

        let same_name = family("b", &variant("B", "dark", r#"names = ["A!"]"#));
        let err = Registry::parse(&[("a.toml", &both), ("b.toml", &same_name)]).unwrap_err();
        assert_eq!(
            err.to_string(),
            r#"b.toml: B: the name "a" also matches A Dark in a.toml"#
        );

        let first = family("c", &variant("C", "light", r#"schemes = ["c"]"#));
        let second = family("d", &variant("D", "light", r#"schemes = ["c"]"#));
        assert!(Registry::parse(&[("c.toml", &first), ("d.toml", &second)]).is_err());

        let twin = family("e", &variant("A Dark", "dark", r#"names = ["E"]"#));
        let err = Registry::parse(&[("a.toml", &both), ("e.toml", &twin)]).unwrap_err();
        assert!(err.to_string().contains("also used in a.toml"), "{err}");
    }
}
