//! Property tests for the scheme reader: any scheme written in any of the
//! forms the format allows reads back unchanged, and no input panics.

use std::fmt::Write as _;

use motif_core::tinted::{Scheme, System};
use motif_core::{Color, Mode, Options, Palette, Provenance};
use proptest::prelude::*;

/// How a generated scheme is written out.
#[derive(Debug, Clone)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent choice of the generator"
)]
struct Style {
    legacy: bool,
    hash: bool,
    uppercase: bool,
    lowercase_keys: bool,
    quote: Quote,
    flow: bool,
    comments: bool,
}

#[derive(Debug, Clone, Copy)]
enum Quote {
    Plain,
    Single,
    Double,
}

#[derive(Debug, Clone)]
struct Generated {
    system: System,
    explicit_system: bool,
    name: String,
    variant: Option<Mode>,
    colors: Vec<Color>,
    style: Style,
}

fn color() -> impl Strategy<Value = Color> {
    any::<(u8, u8, u8)>().prop_map(|(r, g, b)| Color::new(r, g, b))
}

fn style() -> impl Strategy<Value = Style> {
    (
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
        prop_oneof![Just(Quote::Plain), Just(Quote::Single), Just(Quote::Double)],
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(
            |(legacy, hash, uppercase, lowercase_keys, quote, flow, comments)| Style {
                legacy,
                hash,
                uppercase,
                lowercase_keys,
                quote,
                // Flow style has no comments inside, and the legacy format has
                // no nested palette to write in flow style.
                flow: flow && !legacy && !comments,
                comments,
            },
        )
}

prop_compose! {
    fn generated()(
        base24 in any::<bool>(),
        explicit_system in any::<bool>(),
        name in "[A-Za-z0-9][A-Za-z0-9 ,.()'\"éó&:#-]{0,40}",
        variant in prop::option::of(prop_oneof![Just(Mode::Dark), Just(Mode::Light)]),
        colors in prop::collection::vec(color(), 24),
        style in style(),
    ) -> Generated {
        let system = if base24 { System::Base24 } else { System::Base16 };
        Generated {
            system,
            explicit_system,
            name,
            variant,
            colors: colors[..system.color_count()].to_vec(),
            style,
        }
    }
}

/// Writes text as a double-quoted YAML scalar.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn color_value(color: Color, style: &Style) -> String {
    let mut hex = color.to_string();
    if !style.hash {
        hex.remove(0);
    }
    if style.uppercase {
        hex = hex.to_ascii_uppercase();
    }
    match style.quote {
        // A plain scalar cannot start with '#', which begins a comment.
        Quote::Plain if !style.hash => hex,
        Quote::Single => format!("'{hex}'"),
        _ => format!("\"{hex}\""),
    }
}

fn write(scheme: &Generated) -> String {
    let style = &scheme.style;
    let mut out = String::new();
    if style.comments {
        out.push_str("# A generated scheme.\n");
    }
    if scheme.explicit_system {
        let _ = writeln!(out, "system: {}", scheme.system);
    }
    let name_key = if style.legacy { "scheme" } else { "name" };
    let _ = writeln!(out, "{name_key}: {}", quoted(&scheme.name));
    if let Some(mode) = scheme.variant {
        let _ = writeln!(out, "variant: {mode}");
    }
    let entries: Vec<String> = scheme
        .colors
        .iter()
        .enumerate()
        .map(|(i, &color)| {
            let key = format!("base{i:02X}");
            let key = if style.lowercase_keys {
                key.to_ascii_lowercase()
            } else {
                key
            };
            format!("{key}: {}", color_value(color, style))
        })
        .collect();
    if style.legacy {
        for entry in entries {
            out.push_str(&entry);
            out.push_str(if style.comments { " # a color\n" } else { "\n" });
        }
    } else if style.flow {
        let _ = writeln!(out, "palette: {{{}}}", entries.join(", "));
    } else {
        out.push_str("palette:\n");
        for entry in entries {
            out.push_str("  ");
            out.push_str(&entry);
            out.push_str(if style.comments { " # a color\n" } else { "\n" });
        }
    }
    out
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn written_schemes_read_back(generated in generated()) {
        let text = write(&generated);
        let scheme = Scheme::parse(text.as_bytes())
            .map_err(|err| TestCaseError::fail(format!("{err}\n{text}")))?;
        prop_assert_eq!(scheme.system, generated.system);
        prop_assert_eq!(&scheme.name, generated.name.trim());
        prop_assert_eq!(scheme.colors(), generated.colors.as_slice());
        if let Some(mode) = generated.variant {
            prop_assert_eq!(scheme.mode(), mode);
        }

        let theme = scheme.to_theme(Provenance::local(generated.system.source_kind(), "x"));
        // A name with no ASCII letter or digit cannot name a palette file.
        if let Ok(palette) = Palette::from_theme(&theme, &Options::default()) {
            prop_assert!(palette.validate().is_valid());
        }
    }

    #[test]
    fn any_text_reads_or_fails_cleanly(text in "\\PC{0,400}") {
        let _ = Scheme::parse(text.as_bytes());
    }

    #[test]
    fn any_bytes_read_or_fail_cleanly(bytes in prop::collection::vec(any::<u8>(), 0..400)) {
        let _ = Scheme::parse(&bytes);
    }

    #[test]
    fn yaml_like_text_reads_or_fails_cleanly(
        text in "([a-z0-9]{0,6}(: |:|- |\\[|\\]|\\{|\\}|, |&a |\\*a |#|'|\"|\n|  |\t|---\n)){0,60}"
    ) {
        if let Ok(scheme) = Scheme::parse(text.as_bytes()) {
            prop_assert!(scheme.colors().len() == scheme.system.color_count());
        }
    }
}
