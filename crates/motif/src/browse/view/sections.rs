//! What each section of the panel says about a theme that was read.

use motif_core::Color;
use ratatui::style::{Color as Ansi, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};

use super::{KNOWN, truncate};
use crate::browse::app::{App, Fresh, Shown};
use crate::browse::words;

/// The groups of swatches in the colors section: a label a person can read,
/// and the palette roles in it, as the schema groups them. Every role of
/// the palette is in one group.
const GROUPS: [(&str, &[&str]); 7] = [
    (
        "Backgrounds",
        &[
            "surface_container_lowest",
            "surface_container_low",
            "surface",
            "surface_container",
            "surface_container_high",
            "surface_container_highest",
            "surface_dim",
            "surface_bright",
            "surface_variant",
            "background",
            "surface_tint",
            "scrim",
            "shadow",
        ],
    ),
    (
        "Text and lines",
        &[
            "on_surface",
            "on_surface_variant",
            "on_surface_dim",
            "on_background",
            "outline",
            "outline_variant",
            "inverse_surface",
            "inverse_on_surface",
            "inverse_primary",
        ],
    ),
    (
        "Main accent",
        &[
            "primary",
            "on_primary",
            "primary_container",
            "on_primary_container",
            "primary_fixed",
            "primary_fixed_dim",
            "on_primary_fixed",
            "on_primary_fixed_variant",
        ],
    ),
    (
        "Second accent",
        &[
            "secondary",
            "on_secondary",
            "secondary_container",
            "on_secondary_container",
            "secondary_fixed",
            "secondary_fixed_dim",
            "on_secondary_fixed",
            "on_secondary_fixed_variant",
        ],
    ),
    (
        "Third accent",
        &[
            "tertiary",
            "on_tertiary",
            "tertiary_container",
            "on_tertiary_container",
            "tertiary_fixed",
            "tertiary_fixed_dim",
            "on_tertiary_fixed",
            "on_tertiary_fixed_variant",
        ],
    ),
    (
        "Errors and status",
        &[
            "error",
            "on_error",
            "error_container",
            "on_error_container",
            "warning",
            "success",
            "accent",
        ],
    ),
    (
        "Extra accents",
        &[
            "accent_1",
            "accent_2",
            "accent_3",
            "accent_4",
            "accent_5",
            "accent_6",
            "accent_7",
            "accent_8",
            "accent_9",
            "accent_10",
        ],
    ),
];

/// The width of the labels before swatches.
const LABEL: usize = 18;

/// Says what the theme is: its mode and where it comes from, whether it is
/// a well-known one, how readable it is, and its wallpapers.
pub(super) fn overview(app: &App, id: usize, shown: &Shown) -> Vec<Line<'static>> {
    let item = app.item(id);
    let mut lines = vec![Line::from(format!(
        "A {} theme {}, {}.",
        shown.palette.meta.mode,
        words::kind(shown.kind),
        from(item.collection)
    ))];
    if let Some(ports) = &shown.ports {
        let programs: Vec<&str> = ports.ports.iter().map(|p| p.program).collect();
        let versions = if programs.is_empty() {
            String::new()
        } else {
            format!(
                " Official versions of it exist for {}; see Official versions.",
                words::and_list(&programs)
            )
        };
        lines.push(Line::from(vec![
            Span::raw(format!("{KNOWN} ")).blue(),
            Span::raw(format!("A well-known theme: {}.{versions}", ports.variant)),
        ]));
    }
    lines.push(Line::default());
    lines.extend(source(shown));
    lines.push(Line::default());
    lines.extend(readability(shown));
    lines.push(Line::default());
    lines.push(Line::from(wallpaper_summary(shown)));
    let notes = note_count(shown);
    if notes > 0 {
        lines.push(Line::from(format!(
            "{}: see the Notes tab.",
            words::count(
                notes,
                "note from reading the theme",
                "notes from reading the theme"
            )
        )));
    }
    lines.push(Line::default());
    lines.push(Line::from(
        "Enter imports it: motif saves its palette and copies the wallpapers ticked in the \
         Wallpapers tab."
            .dim(),
    ));
    lines
}

/// Returns where a collection's themes come from, after "A dark theme".
fn from(collection: &str) -> String {
    match collection {
        "omarchy" => "shared in the Omarchy catalog".to_owned(),
        "builtin" => "included with Omarchy".to_owned(),
        "base16" | "base24" => format!("from tinted-theming's {}", words::collection(collection)),
        "local" => "from a folder on this machine".to_owned(),
        other => format!("from {other}"),
    }
}

/// Says where the theme comes from and whether what is shown is current.
fn source(shown: &Shown) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let source = &shown.source;
    match (&source.link, &source.path) {
        (Some(link), _) => lines.push(Line::from(vec![
            Span::raw("Source: "),
            Span::raw(link.clone()).underlined(),
        ])),
        (None, Some(path)) => lines.push(Line::from(format!("Folder: {}", path.display()))),
        (None, None) => {}
    }
    if let Some(commit) = &source.commit {
        let short: String = commit.chars().take(7).collect();
        lines.push(Line::from(format!("Version shown: commit {short}").dim()));
    }
    let fresh = match &shown.how.fresh {
        Fresh::Local | Fresh::Downloaded => None,
        Fresh::Saved => Some("Shown from the copy motif saved; checking for changes…".dim()),
        Fresh::Checked => Some("Shown from the copy motif saved, which is up to date.".dim()),
        Fresh::Unchecked(why) => Some(
            format!("Shown from the copy motif saved; motif could not check for changes: {why}")
                .yellow(),
        ),
        Fresh::Updated => {
            Some("The theme changed since motif last saw it, so it was downloaded again.".yellow())
        }
    };
    lines.extend(fresh.map(Line::from));
    lines
}

/// Says which colors may be hard to read, and why it matters.
fn readability(shown: &Shown) -> Vec<Line<'static>> {
    if shown.contrast.is_empty() {
        return vec![Line::from(vec![
            Span::raw("✓ ").green(),
            Span::raw("Readability: every pair of colors motif checks is easy to tell apart."),
        ])];
    }
    let mut lines = vec![Line::from(vec![
        Span::raw("⚠ ").yellow(),
        Span::raw(format!(
            "Readability: {} may be hard to read or see. Low contrast strains the eyes and \
             can hide text and borders.",
            words::count(shown.contrast.len(), "thing", "things")
        )),
    ])];
    for warning in &shown.contrast {
        lines.push(Line::from(vec![
            Span::raw("  ⚠ ").yellow(),
            Span::raw(words::contrast(warning)),
        ]));
    }
    lines
}

/// Says how many wallpapers the theme has and how large they are.
fn wallpaper_summary(shown: &Shown) -> String {
    if shown.wallpapers.is_empty() {
        return match shown.kind {
            motif_core::SourceKind::Base16 | motif_core::SourceKind::Base24 => {
                "Wallpapers: none; color schemes come without them, so the preview is drawn \
                 over the theme's background color."
                    .to_owned()
            }
            _ => "Wallpapers: none.".to_owned(),
        };
    }
    format!(
        "Wallpapers: {} ({}); see the Wallpapers tab.",
        shown.wallpapers.len(),
        wallpaper_total(shown)
    )
}

/// Returns the size of the theme's wallpapers together, as far as it is
/// known.
fn wallpaper_total(shown: &Shown) -> String {
    let known: u64 = shown.wallpapers.iter().filter_map(|w| w.bytes).sum();
    let unknown = shown.wallpapers.iter().any(|w| w.bytes.is_none());
    match (unknown, known) {
        (false, _) => words::bytes(known),
        (true, 0) => "sizes being checked".to_owned(),
        (true, _) => format!("at least {}; sizes being checked", words::bytes(known)),
    }
}

/// Shows the palette's colors as swatches, a row for each group, with
/// labels that say what the colors are for.
pub(super) fn colors(shown: &Shown, width: usize) -> Vec<Line<'static>> {
    let palette = &shown.palette;
    let ansi = |range: std::ops::Range<usize>| -> Vec<Color> {
        range
            .filter_map(|i| palette.ansi.get(&format!("color{i}")))
            .collect()
    };
    let mut lines = vec![
        Line::from("The colors motif would save, in the groups apps use them by.".dim()),
        Line::default(),
    ];
    let mut group = |label: &str, colors: &[Color], block: &'static str| {
        let swatches = colors.len() * block.chars().count();
        let mut spans = Vec::new();
        if LABEL + swatches <= width {
            spans.push(Span::raw(format!("{label:LABEL$}")).dim());
        } else {
            lines.push(Line::from(Span::raw(label.to_owned()).dim()));
        }
        for color in colors {
            spans.push(Span::styled(
                block,
                Style::new().fg(Ansi::Rgb(color.r, color.g, color.b)),
            ));
        }
        lines.push(Line::from(spans));
    };
    group("Terminal colors", &ansi(0..8), "███ ");
    group("Terminal, bright", &ansi(8..16), "███ ");
    for (label, roles) in GROUPS {
        let colors: Vec<Color> = roles
            .iter()
            .filter_map(|r| palette.palette.get(r))
            .collect();
        group(label, &colors, "██ ");
    }
    lines
}

/// Explains the official versions of the theme for other apps, and lists
/// them.
pub(super) fn versions(shown: &Shown) -> Vec<Line<'static>> {
    let Some(ports) = &shown.ports else {
        return vec![
            Line::from(
                "motif knows of no official versions of this theme for other apps. Importing it \
                 makes motif's own version for every app motif themes.",
            ),
            Line::default(),
            Line::from(
                format!(
                    "Themes marked {KNOWN} in the list are well known, with official versions \
                     for apps such as Neovim and Zed."
                )
                .dim(),
            ),
        ];
    };
    let mut lines = vec![
        Line::from(vec![
            Span::raw(format!("{KNOWN} ")).blue(),
            Span::raw(format!(
                "{} is a well-known theme, recognized by {}. Its makers publish official \
                 versions of it for these apps.",
                ports.variant, ports.rule
            )),
        ]),
        Line::from(
            "When you import it, motif sets each of these apps to use its official version by \
             the name below, and makes its own version for every other app. motif installs \
             none of them; under each name is where it comes from.",
        ),
        Line::default(),
    ];
    let width = ports
        .ports
        .iter()
        .map(|p| p.program.chars().count())
        .max()
        .unwrap_or(0);
    for port in &ports.ports {
        lines.push(Line::from(vec![
            Span::raw(format!("  {:<width$}  ", port.program)).bold(),
            Span::raw(port.name.clone()),
        ]));
        let from = match &port.install {
            Some(install) => format!("from {install}"),
            None => "comes with the app".to_owned(),
        };
        lines.push(Line::from(format!("  {:width$}  {from}", "").dim()));
    }
    lines
}

/// Lists the theme's wallpapers with their sizes, ticks and the one chosen,
/// and returns the lines with the line the chosen one is on once wrapped
/// at `width`.
pub(super) fn wallpapers(
    app: &App,
    id: usize,
    shown: &Shown,
    width: usize,
) -> (Vec<Line<'static>>, usize) {
    if shown.wallpapers.is_empty() {
        return (vec![Line::from(wallpaper_summary(shown))], 0);
    }
    let ticked = app.ticked(id);
    let mut lines = vec![
        Line::from(format!(
            "{} ({}). Ticked ones are copied when you import, and the first of them becomes \
             your wallpaper.",
            words::count(shown.wallpapers.len(), "wallpaper", "wallpapers"),
            wallpaper_total(shown)
        )),
        Line::default(),
    ];
    let header = Paragraph::new(lines.clone()).wrap(Wrap { trim: false });
    let header_rows = header.line_count(u16::try_from(width).unwrap_or(u16::MAX).max(1));
    let name_width = shown
        .wallpapers
        .iter()
        .map(|w| w.file_name().chars().count())
        .max()
        .unwrap_or(0)
        .min(width.saturating_sub(34).max(12));
    let cursor = app.wallpaper_cursor();
    for (i, wallpaper) in shown.wallpapers.iter().enumerate() {
        let mark = if i == cursor { "›" } else { " " };
        let check = if ticked.contains(wallpaper.file_name()) {
            "[x]"
        } else {
            "[ ]"
        };
        let size = wallpaper
            .size
            .map_or_else(String::new, |(w, h)| format!("{w}×{h}"));
        let bytes = wallpaper
            .bytes
            .map_or_else(|| "size being checked".to_owned(), words::bytes);
        let note = if i == 0 { "  under the preview" } else { "" };
        let name = truncate(wallpaper.file_name(), name_width);
        let text = format!("{mark} {check} {name:<name_width$}  {size:>9}  {bytes:>9}{note}");
        let line = Line::from(truncate(&text, width));
        lines.push(if i == cursor { line.bold() } else { line });
    }
    if !shown.rejected.is_empty() {
        lines.push(Line::default());
        lines.push(Line::from("Not offered, so never copied:".dim()));
        for rejected in &shown.rejected {
            lines.push(Line::from(format!("  {rejected}").dim()));
        }
    }
    (lines, header_rows + cursor)
}

/// Lists what reading the theme found, worded for a person, after how it
/// was read.
pub(super) fn notes(shown: &Shown) -> Vec<Line<'static>> {
    let mut lines = vec![Line::from(how(shown).dim()), Line::default()];
    let found = found(shown);
    if found.is_empty() {
        lines.push(Line::from("Nothing to note: the theme read cleanly."));
    }
    for note in found {
        lines.push(Line::from(vec![Span::raw("• ").yellow(), Span::raw(note)]));
    }
    lines
}

/// Returns how many notes reading the theme left.
pub(super) fn note_count(shown: &Shown) -> usize {
    found(shown).len()
}

/// Says how the theme was read and how long it took.
fn how(shown: &Shown) -> String {
    let took = words::seconds(shown.how.took);
    match shown.how.fresh {
        Fresh::Local => format!("Read from this machine in {took}."),
        Fresh::Downloaded | Fresh::Updated => format!("Downloaded and read in {took}."),
        Fresh::Saved | Fresh::Checked | Fresh::Unchecked(_) => {
            format!("Read from the copy motif saved in {took}.")
        }
    }
}

/// Returns the notes from reading the theme, as sentences.
fn found(shown: &Shown) -> Vec<String> {
    let mut notes: Vec<String> = shown
        .warnings
        .iter()
        .map(|w| words::loader_note(w))
        .collect();
    if let Err(why) = &shown.mockup {
        notes.push(format!("motif could not draw the preview: {why}."));
    }
    if let Err(why) = &shown.wallpaper {
        notes.push(format!(
            "The wallpaper could not be used, so the preview is drawn over the theme's \
             background color: {why}."
        ));
    }
    if let Err(why) = &shown.screenshot {
        notes.push(format!("The author's picture cannot be shown: {why}."));
    }
    for skipped in &shown.skipped {
        notes.push(format!(
            "Left out of the download, as motif never follows links or fetches other \
             repositories: {skipped}."
        ));
    }
    if !shown.rejected.is_empty() {
        notes.push(format!(
            "{} in the wallpaper folder will not be copied; the Wallpapers tab says why.",
            words::count(shown.rejected.len(), "file", "files")
        ));
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_cover_every_role() {
        let mut roles: Vec<&str> = GROUPS.iter().flat_map(|(_, r)| r.iter().copied()).collect();
        roles.sort_unstable();
        let mut all = motif_core::palette::ROLES.to_vec();
        all.sort_unstable();
        assert_eq!(roles, all);
    }
}
