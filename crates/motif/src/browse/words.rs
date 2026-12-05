//! The browser's words for things: collections, formats, color roles and
//! loader notes, put the way a person who does not know motif's insides
//! would put them.

use std::time::Duration;

use motif_core::SourceKind;
use motif_core::validate::ContrastWarning;

/// The contrast WCAG asks of text.
const TEXT: f64 = 4.5;

/// Returns how a collection is shown, from the name it is listed and
/// filtered by.
pub(super) fn collection(name: &str) -> &str {
    match name {
        "omarchy" => "Omarchy catalog",
        "builtin" => "Included with Omarchy",
        "base16" => "Base16 schemes",
        "base24" => "Base24 schemes",
        "local" => "Your folders",
        other => other,
    }
}

/// What each collection is, for the help screen.
pub(super) const COLLECTIONS: &[(&str, &str)] = &[
    (
        "Omarchy catalog",
        "themes people share on omarchy.org, each in its own GitHub repository",
    ),
    (
        "Included with Omarchy",
        "the themes that come with Omarchy itself",
    ),
    (
        "Base16 schemes",
        "color schemes from tinted-theming, a project that ports one set of 16 colors to many apps",
    ),
    (
        "Base24 schemes",
        "the same, with 24 colors for themes that need more",
    ),
    ("Your folders", "theme folders given on the command line"),
];

/// Returns what a theme was made as, after "a dark theme" or the like.
pub(super) fn kind(kind: SourceKind) -> &'static str {
    match kind {
        SourceKind::OmarchyColors => "made for Omarchy",
        SourceKind::OmarchyAlacritty => "made for Omarchy, in its older format",
        SourceKind::Base16 => "made as a Base16 color scheme",
        SourceKind::Base24 => "made as a Base24 color scheme",
        _ => "in a format motif reads",
    }
}

/// Returns, for a pair of colors whose contrast is low, what is drawn and
/// what it is drawn on, in a person's words.
fn pair(foreground: &str, background: &str) -> (&'static str, &'static str) {
    let on = match background {
        "surface" | "surface_container_lowest" | "surface_container_low" => "window backgrounds",
        "surface_container" | "surface_container_high" | "surface_container_highest" => {
            "panels and bars"
        }
        "background" => "the desktop background",
        "inverse_surface" => "pop-ups with reversed colors",
        "primary" | "primary_container" | "primary_fixed" => "the main accent color",
        "secondary" | "secondary_container" | "secondary_fixed" => "the second accent color",
        "tertiary" | "tertiary_container" | "tertiary_fixed" => "the third accent color",
        "error" | "error_container" => "error messages",
        _ => "its background",
    };
    let what = match foreground {
        "on_surface" | "on_background" | "inverse_on_surface" => "Text",
        "on_surface_variant" => "Secondary text, such as labels",
        "on_surface_dim" => "Dim text, such as code comments and hints",
        "outline" => "Window borders and dividers",
        "primary" | "inverse_primary" => "The main accent color (for selections and focus)",
        "secondary" => "The second accent color",
        "tertiary" => "The third accent color",
        "accent" => "The accent color",
        "error" => "The color for errors",
        "warning" => "The color for warnings",
        "success" => "The color for success",
        "surface_tint" => "The tint of raised surfaces",
        _ if foreground.starts_with("on_") => "Text",
        _ => "A color",
    };
    (what, on)
}

/// Says why a pair of colors may be hard to read, with the ratio and the
/// guideline as detail.
pub(super) fn contrast(warning: &ContrastWarning) -> String {
    let (what, on) = pair(warning.foreground, warning.background);
    let verb = if warning.minimum >= TEXT {
        "may be hard to read"
    } else {
        "may be hard to see"
    };
    format!(
        "{what} {verb} on {on}: contrast {:.1}:1, where the WCAG guideline asks for at least {}:1.",
        warning.ratio, warning.minimum
    )
}

/// Returns what a theme file is, from its path, for notes about it.
fn file(path: &str) -> (&str, &'static str) {
    let base = path.rsplit('/').next().unwrap_or(path);
    let what = match base {
        "colors.toml" => "the theme's colors",
        "alacritty.toml" => "the theme's terminal colors",
        "neovim.lua" => "the theme's Neovim settings",
        "icons.theme" => "the theme's icon setting",
        _ if std::path::Path::new(base)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("yaml") || e.eq_ignore_ascii_case("yml")) =>
        {
            "the scheme file"
        }
        _ => "a file of the theme",
    };
    (base, what)
}

/// Rewords a note from reading a theme, such as `neovim.lua: sets the
/// colorscheme with code…`, naming what the file is and what the note
/// means for the person.
pub(super) fn loader_note(note: &str) -> String {
    // A note reads `path[:line]: message`; the path may hold colons too,
    // but never ": ".
    let Some((place, message)) = note.split_once(": ") else {
        return note.to_owned();
    };
    let (path, line) = match place.rsplit_once(':') {
        Some((path, line)) if line.bytes().all(|b| b.is_ascii_digit()) => (path, Some(line)),
        _ => (place, None),
    };
    let (base, what) = file(path);
    let at = line.map_or_else(String::new, |line| format!(", line {line}"));
    let mut sentence = format!("{base} ({what}{at}): {message}");
    if !sentence.ends_with('.') {
        sentence.push('.');
    }
    if base == "neovim.lua" {
        sentence.push_str(
            " motif cannot tell which Neovim color scheme the theme means, so Neovim may get \
             the version motif makes instead.",
        );
    }
    sentence
}

/// Returns a size in bytes as people read it, such as `4.2 MB`.
pub(super) fn bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["bytes", "KB", "MB", "GB"];
    #[allow(clippy::cast_precision_loss, reason = "shown to one decimal")]
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} bytes")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// Returns a duration as a number of seconds, such as `1.4 s`.
pub(super) fn seconds(duration: Duration) -> String {
    format!("{:.1} s", duration.as_secs_f64())
}

/// Returns `count` and the noun, singular or plural.
pub(super) fn count(count: usize, one: &str, many: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {many}")
    }
}

/// Joins words as a list in prose: `a`, `a and b`, `a, b and c`.
pub(super) fn and_list(words: &[&str]) -> String {
    match words {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_contrast_for_people() {
        let warning = ContrastWarning {
            foreground: "outline",
            background: "surface",
            ratio: 2.46,
            minimum: 3.0,
        };
        assert_eq!(
            contrast(&warning),
            "Window borders and dividers may be hard to see on window backgrounds: \
             contrast 2.5:1, where the WCAG guideline asks for at least 3:1."
        );
        let text = ContrastWarning {
            foreground: "on_primary",
            background: "primary",
            ratio: 3.1,
            minimum: 4.5,
        };
        assert!(contrast(&text).starts_with("Text may be hard to read on the main accent color"));
    }

    #[test]
    fn checks_every_pair_motif_checks_has_words() {
        for (foreground, background, _) in motif_core::validate::PAIRS {
            let (what, on) = pair(foreground, background);
            assert_ne!(what, "A color", "{foreground}");
            assert_ne!(on, "its background", "{background}");
        }
    }

    #[test]
    fn rewords_loader_notes() {
        assert_eq!(
            loader_note(
                "https://github.com/a/b/neovim.lua: sets the colorscheme with code rather than a name; motif reads only literal values"
            ),
            "neovim.lua (the theme's Neovim settings): sets the colorscheme with code rather \
             than a name; motif reads only literal values. motif cannot tell which Neovim color \
             scheme the theme means, so Neovim may get the version motif makes instead."
        );
        assert_eq!(
            loader_note("/t/colors.toml:3: accent has unsupported characters; Omarchy ignores it"),
            "colors.toml (the theme's colors, line 3): accent has unsupported characters; \
             Omarchy ignores it."
        );
        assert_eq!(loader_note("odd"), "odd");
    }

    #[test]
    fn shows_sizes_and_lists() {
        assert_eq!(bytes(999), "999 bytes");
        assert_eq!(bytes(4_200_000), "4.2 MB");
        assert_eq!(count(1, "wallpaper", "wallpapers"), "1 wallpaper");
        assert_eq!(and_list(&["a", "b", "c"]), "a, b and c");
        assert_eq!(seconds(Duration::from_millis(1440)), "1.4 s");
    }
}
