//! Reading a scheme file into its fields and colors.

use std::fmt;

use super::yaml::{self, Document, MAX_DEPTH, MAX_NODES, Scalar, Value};
use crate::contrast::relative_luminance;
use crate::{Color, Mode};

/// The longest scheme name accepted, in characters.
pub const MAX_NAME_LEN: usize = 128;

/// The scheme system a file follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum System {
    /// Base16: 16 colors, `base00` to `base0F`.
    Base16,
    /// Base24: Base16's colors and 8 more, `base10` to `base17`.
    Base24,
}

impl System {
    /// Returns `"base16"` or `"base24"`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Base16 => "base16",
            Self::Base24 => "base24",
        }
    }

    /// Returns the number of colors in a scheme of this system.
    #[must_use]
    pub const fn color_count(self) -> usize {
        match self {
            Self::Base16 => 16,
            Self::Base24 => 24,
        }
    }
}

impl fmt::Display for System {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A Base16 or Base24 scheme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scheme {
    /// The scheme system.
    pub system: System,
    /// The scheme's name, such as `Gruvbox dark, hard`.
    pub name: String,
    /// The `slug` the file gives, as written.
    pub slug: Option<String>,
    /// The `author` the file gives, as written.
    pub author: Option<String>,
    /// The `variant` the file gives, as written. The specification uses
    /// `dark` and `light` but allows anything.
    pub variant: Option<String>,
    colors: Vec<Color>,
}

impl Scheme {
    /// Parses a scheme file.
    ///
    /// Both of tinted-theming's formats are read. The current one names the
    /// scheme with `name` and lists its colors under `palette`; the legacy
    /// one names it with `scheme` and lists the colors at the top level.
    /// Without a `system`, a scheme that sets any of `base10` to `base17`
    /// is Base24. Color values are six hex digits in either case, with or
    /// without a leading `#`, and keys are matched ignoring case. Fields and
    /// colors the system does not use are ignored.
    ///
    /// # Errors
    ///
    /// Returns a [`SchemeError`] if the file is not UTF-8 or not YAML of the
    /// expected shape, or if the name or a color is missing or invalid.
    pub fn parse(bytes: &[u8]) -> Result<Self, SchemeError> {
        let text =
            std::str::from_utf8(bytes).map_err(|_| SchemeError::new(SchemeErrorKind::NotUtf8))?;
        let document = yaml::parse(text)?;

        let entries: Vec<(Scalar, Scalar)> = match field(&document, "palette") {
            Some(Value::Mapping(entries)) => entries.clone(),
            Some(Value::Scalar(s)) if s.is_null() => Vec::new(),
            Some(Value::Scalar(Scalar { line, .. }) | Value::Other(line)) => {
                return Err(SchemeError::at(*line, SchemeErrorKind::PaletteShape));
            }
            // The legacy format keeps its colors at the top level.
            None => document
                .iter()
                .filter_map(|(key, value)| match value {
                    Value::Scalar(s) if slot(&key.text).is_some() => Some((key.clone(), s.clone())),
                    _ => None,
                })
                .collect(),
        };
        let slots = slots(&entries)?;

        let system = match text_field(&document, "system")? {
            Some(system) => match system.text.to_ascii_lowercase().as_str() {
                "base16" => System::Base16,
                "base24" => System::Base24,
                _ => {
                    return Err(SchemeError::at(
                        system.line,
                        SchemeErrorKind::UnknownSystem(system.text.clone()),
                    ));
                }
            },
            None if slots[16..].iter().any(Option::is_some) => System::Base24,
            None => System::Base16,
        };

        let name = match text_field(&document, "name")? {
            Some(name) => Some(name),
            None => text_field(&document, "scheme")?,
        };
        let name = name.ok_or_else(|| SchemeError::new(SchemeErrorKind::Missing("name".into())))?;
        let trimmed = name.text.trim();
        if trimmed.is_empty() {
            return Err(SchemeError::at(
                name.line,
                SchemeErrorKind::Missing("name".into()),
            ));
        }
        if trimmed.chars().any(char::is_control) || trimmed.chars().count() > MAX_NAME_LEN {
            return Err(SchemeError::at(name.line, SchemeErrorKind::BadName));
        }

        let mut colors = Vec::with_capacity(system.color_count());
        for (index, color) in slots.iter().take(system.color_count()).enumerate() {
            let color = color
                .ok_or_else(|| SchemeError::new(SchemeErrorKind::Missing(slot_name(index))))?;
            colors.push(color);
        }

        Ok(Self {
            system,
            name: trimmed.to_owned(),
            slug: optional_text(&document, "slug")?,
            author: optional_text(&document, "author")?,
            variant: optional_text(&document, "variant")?,
            colors,
        })
    }

    /// Returns the colors, `base00` first: 16 for Base16 and 24 for Base24.
    #[must_use]
    pub fn colors(&self) -> &[Color] {
        &self.colors
    }

    /// Returns the color in slot `index`, where `0x0A` is `base0A`, or `None`
    /// if the system has no such slot.
    #[must_use]
    pub fn base(&self, index: usize) -> Option<Color> {
        self.colors.get(index).copied()
    }

    /// Returns the scheme's mode: its `variant` when that is `dark` or
    /// `light` in any case, and otherwise light if the default background
    /// (`base00`) is lighter than the default foreground (`base05`).
    #[must_use]
    pub fn mode(&self) -> Mode {
        match self
            .variant
            .as_deref()
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("dark") => Mode::Dark,
            Some("light") => Mode::Light,
            _ if relative_luminance(self.colors[0x00]) > relative_luminance(self.colors[0x05]) => {
                Mode::Light
            }
            _ => Mode::Dark,
        }
    }
}

/// Returns the name of slot `index`, such as `base0A`.
pub(crate) fn slot_name(index: usize) -> String {
    format!("base{index:02X}")
}

/// Returns the slot a key names, ignoring case: 0 for `base00` up to 23 for
/// `base17`.
fn slot(key: &str) -> Option<usize> {
    let digits = key
        .get(..4)
        .filter(|p| p.eq_ignore_ascii_case("base"))
        .and(key.get(4..))?;
    if digits.len() != 2 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let index = usize::from_str_radix(digits, 16).ok()?;
    (index < 24).then_some(index)
}

/// Reads the colors of a palette's entries into their slots.
fn slots(entries: &[(Scalar, Scalar)]) -> Result<[Option<Color>; 24], SchemeError> {
    let mut slots = [None; 24];
    for (key, value) in entries {
        let Some(index) = slot(&key.text) else {
            continue;
        };
        if slots[index].is_some() {
            return Err(SchemeError::at(
                key.line,
                SchemeErrorKind::DuplicateKey(slot_name(index)),
            ));
        }
        let digits = value.text.strip_prefix('#').unwrap_or(&value.text);
        let color = Color::from_hex6(digits).ok_or_else(|| {
            SchemeError::at(
                value.line,
                SchemeErrorKind::InvalidColor {
                    key: slot_name(index),
                    value: value.text.clone(),
                },
            )
        })?;
        slots[index] = Some(color);
    }
    Ok(slots)
}

/// Returns the value of a top-level key.
fn field<'a>(document: &'a Document, key: &str) -> Option<&'a Value> {
    document
        .iter()
        .find(|(k, _)| k.text == key)
        .map(|(_, value)| value)
}

/// Returns a top-level key's scalar, or `None` if it is absent or null.
fn text_field<'a>(document: &'a Document, key: &str) -> Result<Option<&'a Scalar>, SchemeError> {
    match field(document, key) {
        None => Ok(None),
        Some(Value::Scalar(s)) if s.is_null() => Ok(None),
        Some(Value::Scalar(s)) => Ok(Some(s)),
        Some(Value::Mapping(_)) => Err(SchemeError::new(SchemeErrorKind::NotText(key.into()))),
        Some(Value::Other(line)) => {
            Err(SchemeError::at(*line, SchemeErrorKind::NotText(key.into())))
        }
    }
}

fn optional_text(document: &Document, key: &str) -> Result<Option<String>, SchemeError> {
    Ok(text_field(document, key)?.map(|s| s.text.clone()))
}

/// The error returned when a scheme file cannot be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemeError {
    line: Option<usize>,
    kind: SchemeErrorKind,
}

impl SchemeError {
    pub(crate) fn new(kind: SchemeErrorKind) -> Self {
        Self { line: None, kind }
    }

    /// Returns an error at a 1-based line; line 0 stands for none.
    pub(crate) fn at(line: usize, kind: SchemeErrorKind) -> Self {
        Self {
            line: (line > 0).then_some(line),
            kind,
        }
    }

    /// Returns the 1-based line of the problem, if it has one.
    #[must_use]
    pub fn line(&self) -> Option<usize> {
        self.line
    }

    /// Returns what is wrong.
    #[must_use]
    pub fn kind(&self) -> &SchemeErrorKind {
        &self.kind
    }
}

impl fmt::Display for SchemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(line) = self.line {
            write!(f, "line {line}: ")?;
        }
        write!(f, "{}", self.kind)
    }
}

impl std::error::Error for SchemeError {}

/// What is wrong with a scheme file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum SchemeErrorKind {
    /// The file is not UTF-8.
    #[error("the file is not UTF-8")]
    NotUtf8,
    /// The file is not valid YAML.
    #[error("the YAML is invalid: {0}")]
    Syntax(String),
    /// The top level of the file is not a mapping.
    #[error("the top level is not a mapping of keys to values")]
    NotAMapping,
    /// The file holds more than one YAML document.
    #[error("the file holds more than one YAML document")]
    SeveralDocuments,
    /// The file uses a YAML alias.
    #[error("YAML aliases are not accepted")]
    Alias,
    /// A key is a collection rather than a scalar.
    #[error("a key is a list or mapping")]
    ComplexKey,
    /// Collections nest deeper than the limit.
    #[error("lists and mappings nest more than {MAX_DEPTH} deep")]
    TooDeep,
    /// The file has more values than the limit.
    #[error("the file has more than {MAX_NODES} values")]
    TooManyNodes,
    /// A key appears twice in one mapping.
    #[error("{0} is set more than once")]
    DuplicateKey(String),
    /// A field that must be text is a list or mapping.
    #[error("{0} is not text")]
    NotText(String),
    /// `palette` is not a mapping.
    #[error("palette is not a mapping of colors")]
    PaletteShape,
    /// `system` names a system other than Base16 or Base24.
    #[error("system {0:?} is neither base16 nor base24")]
    UnknownSystem(String),
    /// The name or a color is missing.
    #[error("{0} is missing")]
    Missing(String),
    /// The name has a control character or is too long.
    #[error("the name has a control character or is longer than {MAX_NAME_LEN} characters")]
    BadName,
    /// A color is not six hex digits.
    #[error("{key} = {value:?} is not a color of six hex digits")]
    InvalidColor {
        /// The color's slot, such as `base0A`.
        key: String,
        /// The value as written.
        value: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write as _;

    const AYU: &str = "\
system: \"base16\"
name: \"Ayu Dark\"
author: \"Khue Nguyen\"
variant: \"dark\"
palette:
  base00: \"#0f1419\"
  base01: \"#131721\"
  base02: \"#272d38\"
  base03: \"#3e4b59\"
  base04: \"#bfbdb6\"
  base05: \"#e6e1cf\"
  base06: \"#e6e1cf\"
  base07: \"#f3f4f5\"
  base08: \"#f07178\"
  base09: \"#ff8f40\"
  base0A: \"#ffb454\"
  base0B: \"#b8cc52\"
  base0C: \"#95e6cb\"
  base0D: \"#59c2ff\"
  base0E: \"#d2a6ff\"
  base0F: \"#e6b673\"
";

    /// Ayu Dark in the legacy format, as the specification shows it.
    const AYU_LEGACY: &str = "\
scheme: \"Ayu Dark\"
slug: ayu-dark
author: \"Khue Nguyen <Z5483Y@gmail.com>\"
base00: \"0f1419\" # ---- dark
base01: \"131721\" # ---
base02: \"272d38\" # --
base03: \"3e4b59\" # -
base04: \"bfbdb6\" # +
base05: \"e6e1cf\" # ++
base06: \"e6e1cf\" # +++
base07: \"f3f4f5\" # ++++ light
base08: \"f07178\" # red
base09: \"ff8f40\" # orange
base0A: \"ffb454\" # yellow
base0B: \"b8cc52\" # green
base0C: \"95e6cb\" # cyan
base0D: \"59c2ff\" # blue
base0E: \"d2a6ff\" # purple
base0F: \"e6b673\" # brown
";

    fn base24(scheme: &str) -> String {
        let mut text = scheme.replace("base16", "base24");
        for i in 0x10..0x18 {
            let _ = writeln!(text, "  base{i:02X}: \"#{i:02x}{i:02x}{i:02x}\"");
        }
        text
    }

    fn kind(text: &str) -> SchemeErrorKind {
        Scheme::parse(text.as_bytes()).unwrap_err().kind().clone()
    }

    #[test]
    fn reads_the_current_format() {
        let scheme = Scheme::parse(AYU.as_bytes()).unwrap();
        assert_eq!(scheme.system, System::Base16);
        assert_eq!(scheme.name, "Ayu Dark");
        assert_eq!(scheme.author.as_deref(), Some("Khue Nguyen"));
        assert_eq!(scheme.variant.as_deref(), Some("dark"));
        assert_eq!(scheme.slug, None);
        assert_eq!(scheme.colors().len(), 16);
        assert_eq!(scheme.base(0x0A), "#ffb454".parse().ok());
        assert_eq!(scheme.base(0x10), None);
        assert_eq!(scheme.mode(), Mode::Dark);
    }

    #[test]
    fn reads_the_legacy_format() {
        let legacy = Scheme::parse(AYU_LEGACY.as_bytes()).unwrap();
        let current = Scheme::parse(AYU.as_bytes()).unwrap();
        assert_eq!(legacy.colors(), current.colors());
        assert_eq!(legacy.name, "Ayu Dark");
        assert_eq!(legacy.slug.as_deref(), Some("ayu-dark"));
        assert_eq!(legacy.system, System::Base16);
        assert_eq!(legacy.mode(), Mode::Dark);
    }

    #[test]
    fn reads_base24_and_infers_the_system() {
        let scheme = Scheme::parse(base24(AYU).as_bytes()).unwrap();
        assert_eq!(scheme.system, System::Base24);
        assert_eq!(scheme.base(0x17), "#171717".parse().ok());

        let inferred = base24(AYU).replace("system: \"base24\"\n", "");
        assert_eq!(
            Scheme::parse(inferred.as_bytes()).unwrap().system,
            System::Base24
        );
        let partial = format!("{AYU}  base12: \"#ff0000\"\n").replace("system: \"base16\"\n", "");
        assert_eq!(kind(&partial), SchemeErrorKind::Missing("base10".into()));
        // A Base16 scheme ignores Base24's colors.
        let extra = format!("{AYU}  base12: \"#ff0000\"\n");
        assert_eq!(Scheme::parse(extra.as_bytes()).unwrap().colors().len(), 16);
    }

    #[test]
    fn accepts_value_and_key_variations() {
        let varied = AYU
            .replace("\"#0f1419\"", "0F1419")
            .replace("\"#131721\"", "'131721'")
            .replace("base0A", "base0a")
            .replace('\n', "\r\n");
        let scheme = Scheme::parse(varied.as_bytes()).unwrap();
        assert_eq!(
            scheme.colors(),
            Scheme::parse(AYU.as_bytes()).unwrap().colors()
        );
        let bom = format!("\u{feff}{AYU}");
        assert!(Scheme::parse(bom.as_bytes()).is_ok());
    }

    #[test]
    fn decides_the_mode() {
        let light = AYU.replace("dark\"", "light\"");
        assert_eq!(Scheme::parse(light.as_bytes()).unwrap().mode(), Mode::Light);
        let upper = AYU.replace("dark\"", "Light\"");
        assert_eq!(Scheme::parse(upper.as_bytes()).unwrap().mode(), Mode::Light);
        let none = AYU.replace("variant: \"dark\"\n", "");
        assert_eq!(Scheme::parse(none.as_bytes()).unwrap().mode(), Mode::Dark);
        let swapped = none
            .replace("#0f1419", "#tmp")
            .replace("#e6e1cf\"\n  base06", "#0f1419\"\n  base06")
            .replace("#tmp", "#e6e1cf");
        let scheme = Scheme::parse(swapped.as_bytes()).unwrap();
        assert_eq!(scheme.mode(), Mode::Light);
        let odd = swapped.replace("author", "variant: amoled\nauthor");
        assert_eq!(Scheme::parse(odd.as_bytes()).unwrap().mode(), Mode::Light);
    }

    #[test]
    fn reports_missing_and_invalid_fields() {
        assert_eq!(
            kind(&AYU.replace("name: \"Ayu Dark\"\n", "")),
            SchemeErrorKind::Missing("name".into())
        );
        assert_eq!(
            kind(&AYU.replace("\"Ayu Dark\"", "\"  \"")),
            SchemeErrorKind::Missing("name".into())
        );
        assert_eq!(
            kind(&AYU.replace("\"Ayu Dark\"", "\"a\\tb\"")),
            SchemeErrorKind::BadName
        );
        assert_eq!(
            kind(&AYU.replace("\"Ayu Dark\"", &"x".repeat(MAX_NAME_LEN + 1))),
            SchemeErrorKind::BadName
        );
        assert_eq!(
            kind(&AYU.replace("\"Ayu Dark\"", "[Ayu]")),
            SchemeErrorKind::NotText("name".into())
        );
        assert_eq!(
            kind(&AYU.replace("  base0C: \"#95e6cb\"\n", "")),
            SchemeErrorKind::Missing("base0C".into())
        );
        let err = Scheme::parse(AYU.replace("#95e6cb", "#95e6cg").as_bytes()).unwrap_err();
        assert_eq!(
            err.kind(),
            &SchemeErrorKind::InvalidColor {
                key: "base0C".into(),
                value: "#95e6cg".into()
            }
        );
        assert_eq!(err.line(), Some(18));
        assert_eq!(
            err.to_string(),
            "line 18: base0C = \"#95e6cg\" is not a color of six hex digits"
        );
        for bad in ["#fff", "#95e6cb00", "rgb(1,2,3)", "", "~"] {
            let text = AYU.replace("\"#95e6cb\"", &format!("\"{bad}\""));
            assert!(
                matches!(kind(&text), SchemeErrorKind::InvalidColor { .. }),
                "{bad:?}"
            );
        }
        assert_eq!(
            kind(&AYU.replace("base16", "tinted8")),
            SchemeErrorKind::UnknownSystem("tinted8".into())
        );
        assert_eq!(
            kind(&AYU.replace("base0B", "BASE0b").replace("base0C", "base0b")),
            SchemeErrorKind::DuplicateKey("base0B".into())
        );
    }

    #[test]
    fn reports_a_palette_of_the_wrong_shape() {
        assert_eq!(
            kind("name: x\npalette: [a, b]\n"),
            SchemeErrorKind::PaletteShape
        );
        assert_eq!(
            kind("name: x\npalette: red\n"),
            SchemeErrorKind::PaletteShape
        );
        assert_eq!(
            kind("name: x\npalette:\n  base00: [a]\n"),
            SchemeErrorKind::PaletteShape
        );
        assert_eq!(
            kind("name: x\npalette:\n"),
            SchemeErrorKind::Missing("base00".into())
        );
        assert_eq!(kind("name: x\n"), SchemeErrorKind::Missing("base00".into()));
    }

    #[test]
    fn refuses_text_that_is_not_utf8() {
        let mut bytes = AYU.as_bytes().to_vec();
        bytes.extend_from_slice(b"# \xff\n");
        assert_eq!(
            Scheme::parse(&bytes).unwrap_err().kind(),
            &SchemeErrorKind::NotUtf8
        );
    }

    #[test]
    fn names_slots() {
        assert_eq!(slot_name(0x0A), "base0A");
        assert_eq!(slot_name(0x17), "base17");
        assert_eq!(slot("base0f"), Some(0x0F));
        assert_eq!(slot("BASE17"), Some(0x17));
        for key in [
            "base18", "base1", "base000", "base+1", "bass00", "", "baseé0",
        ] {
            assert_eq!(slot(key), None, "{key:?}");
        }
    }
}
