//! Reading and checking one registry file, in the format described in
//! [the module documentation](super).

use std::collections::BTreeMap;
use std::fmt;

use serde::Deserialize;
use serde::de::{self, Deserializer, MapAccess, Visitor};

use super::{Family, Install, Port, PortKind, Rules, Upstream, Variant};
use crate::Mode;
use crate::fetch::Remote;

/// The error returned when a registry file is invalid.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{file}: {message}")]
pub struct RegistryError {
    /// The registry file.
    pub file: String,
    /// What is wrong.
    pub message: String,
}

impl RegistryError {
    pub(super) fn new(file: &str, message: impl Into<String>) -> Self {
        Self {
            file: file.to_owned(),
            message: message.into(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FamilyDoc {
    family: String,
    #[serde(default)]
    ports: BTreeMap<KindDoc, SourceDoc>,
    variants: Vec<VariantDoc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
enum KindDoc {
    Nvim,
    Zed,
    Gtk,
    Obsidian,
    Jetbrains,
    Cursor,
    Icons,
    PapirusFolders,
}

impl From<KindDoc> for PortKind {
    fn from(kind: KindDoc) -> Self {
        match kind {
            KindDoc::Nvim => Self::Nvim,
            KindDoc::Zed => Self::Zed,
            KindDoc::Gtk => Self::Gtk,
            KindDoc::Obsidian => Self::Obsidian,
            KindDoc::Jetbrains => Self::Jetbrains,
            KindDoc::Cursor => Self::Cursor,
            KindDoc::Icons => Self::Icons,
            KindDoc::PapirusFolders => Self::PapirusFolders,
        }
    }
}

/// Where a port's name is checked, and what provides it. In a family's
/// `[ports]` every key is a default for its variants.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceDoc {
    repo: Option<String>,
    commit: Option<String>,
    file: Option<String>,
    expect: Option<Vec<String>>,
    install: Option<InstallDoc>,
}

/// The ways of providing a port that a file spells out. A Neovim plugin and
/// an Obsidian theme follow from the port itself.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum InstallDoc {
    Builtin,
    Zed(String),
    Jetbrains(String),
    Pacman(String),
    Aur(String),
    Build(String),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct VariantDoc {
    name: String,
    mode: ModeDoc,
    #[serde(rename = "match")]
    rules: RulesDoc,
    nvim: Option<PortDoc>,
    zed: Option<PortDoc>,
    gtk: Option<PortDoc>,
    obsidian: Option<PortDoc>,
    jetbrains: Option<PortDoc>,
    cursor: Option<PortDoc>,
    icons: Option<PortDoc>,
    papirus_folders: Option<PortDoc>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ModeDoc {
    Dark,
    Light,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RulesDoc {
    #[serde(default)]
    names: Vec<String>,
    #[serde(default)]
    schemes: Vec<String>,
    #[serde(default)]
    omarchy: Vec<String>,
}

/// A variant's port: its name alone, or a table.
#[derive(Debug, Default)]
struct PortDoc {
    name: String,
    classes: Vec<String>,
    source: SourceDoc,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PortTable {
    name: String,
    #[serde(default)]
    classes: Vec<String>,
    repo: Option<String>,
    commit: Option<String>,
    file: Option<String>,
    expect: Option<Vec<String>>,
    install: Option<InstallDoc>,
}

impl<'de> Deserialize<'de> for PortDoc {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct PortVisitor;

        impl<'de> Visitor<'de> for PortVisitor {
            type Value = PortDoc;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a port name or a table with a name")
            }

            fn visit_str<E: de::Error>(self, name: &str) -> Result<PortDoc, E> {
                Ok(PortDoc {
                    name: name.to_owned(),
                    ..PortDoc::default()
                })
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<PortDoc, A::Error> {
                let table = PortTable::deserialize(de::value::MapAccessDeserializer::new(map))?;
                Ok(PortDoc {
                    name: table.name,
                    classes: table.classes,
                    source: SourceDoc {
                        repo: table.repo,
                        commit: table.commit,
                        file: table.file,
                        expect: table.expect,
                        install: table.install,
                    },
                })
            }
        }

        deserializer.deserialize_any(PortVisitor)
    }
}

/// Reads one registry file and checks everything that does not depend on
/// the other files.
///
/// # Errors
///
/// Returns a [`RegistryError`] naming `file` and what is wrong with it.
pub fn parse_file(file: &str, text: &str) -> Result<Family, RegistryError> {
    let doc: FamilyDoc = toml::from_str(text).map_err(|err| {
        let message = match err.span() {
            Some(span) => {
                let line = text.get(..span.start).unwrap_or(text).matches('\n').count() + 1;
                format!("line {line}: {}", err.message())
            }
            None => err.message().to_owned(),
        };
        RegistryError::new(file, message)
    })?;
    let fail = |message: String| RegistryError::new(file, message);

    if doc.family.trim().is_empty() {
        return Err(fail("the family has no name".to_owned()));
    }
    if doc.variants.is_empty() {
        return Err(fail("the family has no variants".to_owned()));
    }
    let mut variants = Vec::with_capacity(doc.variants.len());
    let mut used = Vec::new();
    for variant in doc.variants {
        let name = variant.name.clone();
        let converted = convert_variant(variant, &doc.ports, &mut used)
            .map_err(|message| fail(format!("{name}: {message}")))?;
        variants.push(converted);
    }
    if let Some(unused) = doc.ports.keys().find(|kind| !used.contains(*kind)) {
        return Err(fail(format!(
            "ports.{} is used by no variant",
            PortKind::from(*unused)
        )));
    }
    Ok(Family {
        name: doc.family,
        file: file.to_owned(),
        variants,
    })
}

fn convert_variant(
    doc: VariantDoc,
    defaults: &BTreeMap<KindDoc, SourceDoc>,
    used: &mut Vec<KindDoc>,
) -> Result<Variant, String> {
    check_text("the variant name", &doc.name)?;
    let mode = match doc.mode {
        ModeDoc::Dark => Mode::Dark,
        ModeDoc::Light => Mode::Light,
    };
    let rules = convert_rules(doc.rules)?;

    let given = [
        (KindDoc::Nvim, doc.nvim),
        (KindDoc::Zed, doc.zed),
        (KindDoc::Gtk, doc.gtk),
        (KindDoc::Obsidian, doc.obsidian),
        (KindDoc::Jetbrains, doc.jetbrains),
        (KindDoc::Cursor, doc.cursor),
        (KindDoc::Icons, doc.icons),
        (KindDoc::PapirusFolders, doc.papirus_folders),
    ];
    let mut ports = Vec::new();
    for (kind, port) in given {
        let Some(port) = port else { continue };
        if !used.contains(&kind) {
            used.push(kind);
        }
        let family = defaults.get(&kind).cloned().unwrap_or_default();
        let port = convert_port(kind.into(), port, family)
            .map_err(|message| format!("{}: {message}", PortKind::from(kind)))?;
        ports.push(port);
    }
    if ports.is_empty() {
        return Err("names no ports".to_owned());
    }
    Ok(Variant {
        name: doc.name,
        mode,
        rules,
        ports,
    })
}

fn convert_rules(doc: RulesDoc) -> Result<Rules, String> {
    if doc.names.is_empty() && doc.schemes.is_empty() && doc.omarchy.is_empty() {
        return Err("has no match rules".to_owned());
    }
    for name in &doc.names {
        if super::key(name).is_empty() {
            return Err(format!("the name {name:?} has no letters or digits"));
        }
    }
    for scheme in &doc.schemes {
        if super::key(scheme) != *scheme {
            return Err(format!(
                "the scheme {scheme:?} is not a slug of lowercase letters, digits and hyphens"
            ));
        }
    }
    let mut omarchy = Vec::with_capacity(doc.omarchy.len());
    for repo in doc.omarchy {
        if !repo.starts_with("https://") {
            return Err(format!(
                "the Omarchy repository {repo:?} is not an https:// URL"
            ));
        }
        let remote = Remote::parse(&repo)
            .map_err(|err| format!("the Omarchy repository {repo:?} is invalid: {err}"))?;
        if remote.as_str() != repo {
            return Err(format!(
                "write the Omarchy repository {repo:?} as {}",
                remote.as_str()
            ));
        }
        omarchy.push(repo);
    }
    Ok(Rules {
        names: doc.names,
        schemes: doc.schemes,
        omarchy,
    })
}

fn convert_port(kind: PortKind, doc: PortDoc, family: SourceDoc) -> Result<Port, String> {
    check_text("the name", &doc.name)?;
    let source = SourceDoc {
        repo: doc.source.repo.or(family.repo),
        commit: doc.source.commit.or(family.commit),
        file: doc.source.file.or(family.file),
        expect: doc.source.expect.or(family.expect),
        install: doc.source.install.or(family.install),
    };
    let repo = source.repo.ok_or("has no repo")?;
    check_repo(&repo)?;
    let commit = source.commit.ok_or("has no commit")?;
    if commit.len() != 40
        || !commit
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return Err(format!(
            "the commit {commit:?} is not 40 lowercase hexadecimal digits"
        ));
    }
    let file = fill(&source.file.ok_or("has no file")?, &doc.name);
    check_file(&file)?;
    let expect: Vec<String> = source
        .expect
        .unwrap_or_default()
        .iter()
        .map(|text| fill(text, &doc.name))
        .collect();
    if expect.iter().any(String::is_empty) {
        return Err("expects empty text".to_owned());
    }

    if !doc.classes.is_empty() && kind != PortKind::Obsidian {
        return Err("only an Obsidian theme has classes".to_owned());
    }
    for class in &doc.classes {
        if class.is_empty()
            || !class
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(format!("the class {class:?} is not a CSS class name"));
        }
    }

    let install = match (kind, source.install) {
        (PortKind::Nvim, None) => Install::NeovimPlugin(repo.clone()),
        (PortKind::Obsidian, None) => Install::ObsidianTheme(doc.name.clone()),
        (PortKind::Nvim | PortKind::Obsidian, Some(_)) => {
            return Err("install follows from the port and is not given".to_owned());
        }
        (_, None) => return Err("has no install".to_owned()),
        (PortKind::Zed, Some(InstallDoc::Builtin)) => Install::Builtin,
        (_, Some(InstallDoc::Builtin)) => {
            return Err("only Zed has built-in themes in the registry".to_owned());
        }
        (PortKind::Zed, Some(InstallDoc::Zed(id))) => Install::ZedExtension(id),
        (_, Some(InstallDoc::Zed(_))) => {
            return Err("a Zed extension installs only Zed themes".to_owned());
        }
        (PortKind::Jetbrains, Some(InstallDoc::Jetbrains(id))) => Install::JetbrainsPlugin(id),
        (_, Some(InstallDoc::Jetbrains(_))) => {
            return Err("a JetBrains plugin installs only JetBrains schemes".to_owned());
        }
        (PortKind::Zed | PortKind::Jetbrains, Some(_)) => {
            return Err("comes from its program's own extensions".to_owned());
        }
        (_, Some(InstallDoc::Pacman(name))) => Install::Pacman(name),
        (_, Some(InstallDoc::Aur(name))) => Install::Aur(name),
        (_, Some(InstallDoc::Build(options))) => {
            check_options(&options)?;
            Install::Build(options)
        }
    };
    if let Install::ZedExtension(id)
    | Install::JetbrainsPlugin(id)
    | Install::Pacman(id)
    | Install::Aur(id) = &install
    {
        check_package(id)?;
    }

    Ok(Port {
        kind,
        name: doc.name,
        classes: doc.classes,
        upstream: Upstream {
            repo,
            commit,
            file,
            expect,
        },
        install,
    })
}

/// Replaces `{name}` with the port's name.
fn fill(template: &str, name: &str) -> String {
    template.replace("{name}", name)
}

/// Checks a display name or port name. Port names end up in shell scripts
/// and configuration files that the dotfiles render, so quotes,
/// backslashes, dollar signs, backticks and control characters are refused.
fn check_text(what: &str, text: &str) -> Result<(), String> {
    if text.trim().is_empty() || text.trim() != text {
        return Err(format!("{what} {text:?} is empty or has spaces at an end"));
    }
    if let Some(c) = text
        .chars()
        .find(|c| c.is_control() || matches!(c, '"' | '\'' | '\\' | '$' | '`'))
    {
        return Err(format!("{what} {text:?} contains {c:?}"));
    }
    Ok(())
}

/// Checks a GitHub `owner/repo`.
fn check_repo(repo: &str) -> Result<(), String> {
    let valid = Remote::is_shorthand(repo)
        && Remote::parse(repo).is_ok_and(|r| r.path().trim_start_matches('/') == repo);
    if valid {
        Ok(())
    } else {
        Err(format!("the repo {repo:?} is not a GitHub owner/repo"))
    }
}

/// Checks a path in a repository: relative, plain segments, no `{`.
fn check_file(file: &str) -> Result<(), String> {
    let valid = !file.is_empty()
        && !file.contains(['{', '}', '\\'])
        && file
            .split('/')
            .all(|segment| !segment.is_empty() && segment != "." && segment != "..");
    if valid {
        Ok(())
    } else {
        Err(format!(
            "the file {file:?} is not a relative path in the repository"
        ))
    }
}

/// Checks the options of a build: words of letters, digits and `-_.=`.
fn check_options(options: &str) -> Result<(), String> {
    let valid = !options.trim().is_empty()
        && options
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'-' | b'_' | b'.' | b'='));
    if valid {
        Ok(())
    } else {
        Err(format!("the build options {options:?} are not plain words"))
    }
}

/// Checks a package or extension ID.
fn check_package(id: &str) -> Result<(), String> {
    let valid = !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+' | b'@'));
    if valid {
        Ok(())
    } else {
        Err(format!("the package {id:?} is not a package name"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

    fn parse(text: &str) -> Result<Family, String> {
        parse_file("test.toml", text).map_err(|err| err.message)
    }

    fn minimal(extra_port: &str, extra_variant: &str) -> String {
        format!(
            r#"
family = "Test"

[ports.nvim]
repo = "owner/test.nvim"
commit = "{COMMIT}"
file = "colors/{{name}}.lua"
{extra_port}

[[variants]]
name = "Test Dark"
mode = "dark"
match.names = ["Test"]
nvim = "test"
{extra_variant}
"#
        )
    }

    #[test]
    fn reads_a_minimal_family() {
        let family = parse(&minimal("", "")).unwrap();
        assert_eq!(family.name, "Test");
        let port = &family.variants[0].ports[0];
        assert_eq!(port.kind, PortKind::Nvim);
        assert_eq!(port.upstream.file, "colors/test.lua");
        assert_eq!(
            port.install,
            Install::NeovimPlugin("owner/test.nvim".into())
        );
    }

    #[test]
    fn a_variant_overrides_the_family_source() {
        let family = parse(&minimal("", "").replace(
            r#"nvim = "test""#,
            r#"nvim = { name = "test", file = "colors/x.vim" }"#,
        ))
        .unwrap();
        assert_eq!(family.variants[0].ports[0].upstream.file, "colors/x.vim");
    }

    #[test]
    fn rejects_unknown_keys_everywhere() {
        for (port, variant) in [
            ("colour = 1", ""),
            ("", "colour = 1"),
            ("", "match.colours = [\"x\"]"),
        ] {
            let err = parse(&minimal(port, variant)).unwrap_err();
            assert!(err.contains("unknown field"), "{err}");
        }
        let top = minimal("", "").replace("family = \"Test\"", "family = \"Test\"\nextra = 1");
        let err = parse(&top).unwrap_err();
        assert!(err.contains("unknown field"), "{err}");
        let port = minimal("", "").replace(
            r#"nvim = "test""#,
            r#"nvim = { name = "test", colour = 1 }"#,
        );
        let err = parse(&port).unwrap_err();
        assert!(err.contains("unknown field"), "{err}");
        let err = parse(&minimal("", "").replace("[ports.nvim]", "[ports.vim]")).unwrap_err();
        assert!(err.contains("unknown variant"), "{err}");
    }

    #[test]
    fn rejects_malformed_sources() {
        let cases = [
            (COMMIT, "abc", "40 lowercase"),
            (COMMIT, &COMMIT.to_uppercase(), "40 lowercase"),
            (
                "owner/test.nvim",
                "https://github.com/owner/test.nvim",
                "not a GitHub owner/repo",
            ),
            ("owner/test.nvim", "owner/../x", "not a GitHub owner/repo"),
            ("colors/{name}.lua", "../colors/{name}.lua", "relative path"),
            ("colors/{name}.lua", "/colors/{name}.lua", "relative path"),
            ("colors/{name}.lua", "colors/{flavor}.lua", "relative path"),
        ];
        for (from, to, message) in cases {
            let err = parse(&minimal("", "").replacen(from, to, 1)).unwrap_err();
            assert!(err.contains(message), "{from} -> {to}: {err}");
        }
    }

    #[test]
    fn rejects_a_family_source_no_variant_uses() {
        let err = parse(&minimal("[ports.gtk]\nrepo = \"owner/gtk\"", "")).unwrap_err();
        assert_eq!(err, "ports.gtk is used by no variant");
    }

    #[test]
    fn checks_install() {
        let gtk = |install: &str| {
            minimal(
                "",
                &format!(
                    "gtk = {{ name = \"Test-Dark\", repo = \"owner/gtk\", commit = \"{COMMIT}\", file = \"index.theme\"{install} }}"
                ),
            )
        };
        assert!(parse(&gtk("")).unwrap_err().contains("has no install"));
        let family = parse(&gtk(", install = { aur = \"test-gtk-theme\" }")).unwrap();
        assert_eq!(
            family.variants[0].ports[1].install,
            Install::Aur("test-gtk-theme".into())
        );
        assert!(
            parse(&gtk(", install = \"builtin\""))
                .unwrap_err()
                .contains("only Zed")
        );
        assert!(
            parse(&gtk(", install = { zed = \"x\" }"))
                .unwrap_err()
                .contains("Zed extension")
        );
        let family = parse(&gtk(", install = { build = \"--tweaks storm\" }")).unwrap();
        assert_eq!(
            family.variants[0].ports[1].install,
            Install::Build("--tweaks storm".into())
        );
        assert!(
            parse(&gtk(", install = { build = \"x; rm\" }"))
                .unwrap_err()
                .contains("plain words")
        );
        assert!(
            parse(&gtk(", install = { aur = \"a b\" }"))
                .unwrap_err()
                .contains("package name")
        );
        let nvim = minimal("install = { aur = \"x\" }", "");
        assert!(parse(&nvim).unwrap_err().contains("follows from the port"));
    }

    #[test]
    fn checks_names_and_classes() {
        let named =
            |name: &str| minimal("", "").replace(r#"nvim = "test""#, &format!("nvim = {name}"));
        assert!(
            parse(&named(r#"'a"b'"#))
                .unwrap_err()
                .contains("contains '\"'")
        );
        assert!(
            parse(&named(r#""a$(b)""#))
                .unwrap_err()
                .contains("contains '$'")
        );
        assert!(parse(&named(r#"" a""#)).unwrap_err().contains("spaces"));
        let classes = named(r#"{ name = "test", classes = ["x"] }"#);
        assert!(
            parse(&classes)
                .unwrap_err()
                .contains("only an Obsidian theme")
        );
    }

    #[test]
    fn checks_rules() {
        let rules = |rules: &str| minimal("", "").replace(r#"match.names = ["Test"]"#, rules);
        assert!(
            parse(&rules("match = {}"))
                .unwrap_err()
                .contains("no match rules")
        );
        assert!(
            parse(&rules(r#"match.names = ["--"]"#))
                .unwrap_err()
                .contains("no letters")
        );
        assert!(
            parse(&rules(r#"match.schemes = ["Test Dark"]"#))
                .unwrap_err()
                .contains("not a slug")
        );
        assert!(
            parse(&rules(r#"match.omarchy = ["owner/repo"]"#))
                .unwrap_err()
                .contains("not an https:// URL")
        );
        assert!(
            parse(&rules(
                r#"match.omarchy = ["https://GitHub.com/owner/repo/"]"#
            ))
            .unwrap_err()
            .contains("write the Omarchy repository")
        );
        assert!(
            parse(&rules(
                r#"match.omarchy = ["https://github.com/owner/repo"]"#
            ))
            .is_ok()
        );
    }

    #[test]
    fn rejects_a_variant_without_ports() {
        let text = minimal("", "").replace("nvim = \"test\"", "");
        assert!(parse(&text).unwrap_err().contains("names no ports"));
    }
}
