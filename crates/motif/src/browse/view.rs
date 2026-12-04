//! Drawing the browser.
//!
//! The browser's own text uses the terminal's default and ANSI colors, so
//! that it wears the theme the terminal is retinted with. Swatches use the
//! exact colors of the palette.

use motif_core::Color;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color as Ansi, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Borders, Clear, List, ListItem, ListState, Padding, Paragraph, Wrap,
};
use ratatui_image::Image;
use ratatui_image::protocol::Protocol;

use super::app::{App, Input, Listing, Load, Overlay, Picture, Shown};
use super::dialog::{Confirm, Dialog};
use super::keys::{DIALOG_HELP, HELP};
use crate::browse::filter::ModeFilter;

/// The palette roles shown as swatches, in rows: every role of the
/// palette, grouped as the schema groups them.
const ROLE_ROWS: [(&str, &[&str]); 7] = [
    (
        "surface",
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
        "text",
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
        "primary",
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
        "secondary",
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
        "tertiary",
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
        "status",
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
        "accents",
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

/// The mark of a theme the registry knows.
const KNOWN: &str = "◆";

/// The width of a mode in the list.
const MODE_WIDTH: usize = 5;

/// The width of the labels before swatches.
const LABEL: usize = 10;

/// The key hints on the bottom line, dropped from the end when they do not
/// fit.
const HINTS: &[&str] = &[
    "j/k move",
    "/ search",
    "m mode",
    "s source",
    "p picture",
    "t tint",
    "⏎ import",
    "? help",
    "q quit",
];

/// What the event loop keeps between frames.
#[derive(Debug, Default)]
pub(super) struct ViewState {
    list: ListState,
}

/// Where the last frame put things the event loop needs to know about.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Areas {
    /// The area the picture is drawn in.
    pub(super) picture: Rect,
    /// How many themes the list shows at once.
    pub(super) rows: u16,
}

/// The encoded picture of the selected theme: ready, on its way, or why it
/// cannot be shown.
pub(super) type Shot<'a> = Result<Option<&'a Protocol>, &'a str>;

/// Draws the browser with the selected theme's picture.
pub(super) fn draw(
    frame: &mut Frame<'_>,
    app: &App,
    state: &mut ViewState,
    picture: Shot<'_>,
) -> Areas {
    let [main, footer] =
        Layout::vertical([Constraint::Fill(1), Constraint::Length(1)]).areas(frame.area());
    let list_width = (main.width / 3).clamp(24, 44).min(main.width);
    let [list, detail] =
        Layout::horizontal([Constraint::Length(list_width), Constraint::Fill(1)]).areas(main);

    let rows = draw_list(frame, app, state, list);
    let picture_area = draw_detail(frame, app, detail, picture);
    draw_footer(frame, app, footer);

    match app.overlay() {
        Overlay::None => {}
        Overlay::Help => draw_help(frame),
        Overlay::Import(dialog) => draw_dialog(frame, dialog),
    }
    Areas {
        picture: picture_area,
        rows,
    }
}

fn draw_list(frame: &mut Frame<'_>, app: &App, state: &mut ViewState, area: Rect) -> u16 {
    let block = Block::new()
        .borders(Borders::RIGHT)
        .border_style(Style::new().dim());
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let [title, rows] = Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(inner);

    let shown = app.visible().len();
    let heading = if shown == app.total() {
        format!(" Themes {shown}")
    } else {
        format!(" Themes {shown} of {}", app.total())
    };
    frame.render_widget(Line::from(heading.bold()), title);

    let width = usize::from(rows.width);
    let items: Vec<ListItem<'_>> = app
        .visible()
        .iter()
        .map(|&id| ListItem::new(list_line(app, id, width)))
        .collect();
    let list = List::new(items).highlight_style(Style::new().add_modifier(Modifier::REVERSED));
    state.list.select((shown > 0).then_some(app.cursor()));
    frame.render_stateful_widget(list, rows, &mut state.list);
    rows.height
}

/// Returns a theme's row: a mark for its state, its name, and its mode
/// once known.
fn list_line(app: &App, id: usize, width: usize) -> Line<'static> {
    let item = app.item(id);
    let mark = match app.load(id) {
        Load::Idle | Load::Ready(_) => Span::raw(" "),
        Load::Loading => Span::raw("…").dim(),
        Load::Failed(_) => Span::raw("!").red(),
    };
    // A theme is read only when selected, so its mode may not be known.
    let mode = item.mode.map_or("?", |m| m.as_str());
    let known = if app.known(id).is_some() {
        Span::raw(KNOWN).blue()
    } else {
        Span::raw(" ")
    };
    let name_width = width.saturating_sub(MODE_WIDTH + 5);
    let name = truncate(&item.name, name_width);
    let pad = name_width.saturating_sub(name.chars().count());
    Line::from(vec![
        mark,
        Span::raw(name),
        Span::raw(" ".repeat(pad + 1)),
        known,
        Span::raw(format!(" {mode:>MODE_WIDTH$}")).dim(),
    ])
}

fn draw_detail(frame: &mut Frame<'_>, app: &App, area: Rect, picture: Shot<'_>) -> Rect {
    let area = area.inner(ratatui::layout::Margin::new(1, 0));
    let Some(id) = app.selected() else {
        let text = if app.total() == 0 {
            "Listing themes…"
        } else {
            "No theme matches the search and filters. Esc clears them."
        };
        frame.render_widget(Paragraph::new(text).dim(), area);
        return Rect::default();
    };
    let load = app.load(id);
    let findings = match load {
        Load::Ready(shown) => findings(shown),
        _ => Vec::new(),
    };
    let finding_rows = u16::try_from(findings.len().min(6)).unwrap_or(6);
    let swatch_rows = if matches!(load, Load::Ready(_)) {
        10
    } else {
        0
    };
    let ports = match load {
        Load::Ready(shown) => port_lines(shown),
        _ => Vec::new(),
    };
    let port_rows = u16::try_from(ports.len()).unwrap_or(0);
    let [title, picture_area, swatches, port_area, notes] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(4),
        Constraint::Length(swatch_rows),
        Constraint::Length(port_rows),
        Constraint::Length(finding_rows),
    ])
    .areas(area);

    frame.render_widget(Paragraph::new(title_lines(app, id)), title);
    draw_picture(frame, app, id, picture_area, picture);
    if let Load::Ready(shown) = load {
        frame.render_widget(Paragraph::new(swatch_lines(shown)), swatches);
        frame.render_widget(Paragraph::new(ports), port_area);
        let mut lines = findings;
        if lines.len() > usize::from(finding_rows) {
            let more = lines.len() - usize::from(finding_rows) + 1;
            lines.truncate(usize::from(finding_rows) - 1);
            lines.push(Line::from(format!("  and {more} more").dim()));
        }
        frame.render_widget(Paragraph::new(lines), notes);
    }
    picture_area
}

fn title_lines(app: &App, id: usize) -> Vec<Line<'static>> {
    let item = app.item(id);
    let (name, mut facts) = match app.load(id) {
        Load::Ready(shown) => (
            shown.name.clone(),
            vec![shown.palette.meta.mode.to_string(), shown.kind.to_string()],
        ),
        _ => (item.name.clone(), Vec::new()),
    };
    facts.push(item.collection.to_owned());
    let mut first = vec![name.bold(), Span::raw("  "), facts.join(" · ").dim()];
    if let Some(variant) = app.known(id) {
        first.push(Span::raw(format!("  {KNOWN} {variant}")).blue());
    }
    vec![
        Line::from(first),
        Line::from(item.location.to_string().dim()),
    ]
}

fn draw_picture(frame: &mut Frame<'_>, app: &App, id: usize, area: Rect, picture: Shot<'_>) {
    let message: Line<'static> = match app.load(id) {
        Load::Idle | Load::Loading => match &app.item(id).location {
            motif_core::listing::Location::Remote(remote) => {
                format!("Fetching {}…", remote.path()).dim().into()
            }
            _ => "Reading the theme…".dim().into(),
        },
        Load::Failed(message) => message.clone().red().into(),
        Load::Ready(shown) => {
            let state = match app.picture() {
                Picture::Mockup => &shown.wallpaper,
                Picture::Screenshot => &shown.screenshot,
            };
            let picture = match picture {
                Ok(picture) => picture,
                Err(message) => {
                    let line = format!("cannot show the picture: {message}").red().into();
                    frame.render_widget(
                        Paragraph::new::<Line<'static>>(line).wrap(Wrap { trim: true }),
                        area,
                    );
                    return;
                }
            };
            match (app.picture(), state, picture) {
                (Picture::Mockup, _, _) if shown.mockup.is_err() => {
                    let message = shown.mockup.as_ref().err().cloned().unwrap_or_default();
                    format!("cannot draw the preview: {message}").red().into()
                }
                (Picture::Mockup, _, Some(protocol))
                | (Picture::Screenshot, Ok(Some(_)), Some(protocol)) => {
                    frame.render_widget(Image::new(protocol), area);
                    return;
                }
                (Picture::Screenshot, Ok(None), _) => {
                    "The theme has no screenshot by its author.".dim().into()
                }
                (Picture::Screenshot, Err(message), _) => message.clone().red().into(),
                _ => "Drawing the preview…".dim().into(),
            }
        }
    };
    frame.render_widget(Paragraph::new(message).wrap(Wrap { trim: true }), area);
}

fn swatch_lines(shown: &Shown) -> Vec<Line<'static>> {
    let palette = &shown.palette;
    let ansi = |range: std::ops::Range<usize>| -> Vec<Color> {
        range
            .filter_map(|i| palette.ansi.get(&format!("color{i}")))
            .collect()
    };
    let mut lines = vec![
        swatch_row("ansi", &ansi(0..8), "███ "),
        swatch_row("", &ansi(8..16), "███ "),
    ];
    for (label, roles) in ROLE_ROWS {
        let colors: Vec<Color> = roles
            .iter()
            .filter_map(|r| palette.palette.get(r))
            .collect();
        lines.push(swatch_row(label, &colors, "██ "));
    }
    let wallpaper = match &shown.wallpaper {
        Ok(Some(name)) => Span::raw(format!("drawn over {name}")).dim(),
        Ok(None) => Span::raw("the theme has no wallpaper").dim(),
        Err(message) => Span::raw(format!("no wallpaper: {message}")).red(),
    };
    lines.push(Line::from(vec![
        Span::raw(format!("{:LABEL$}", "")),
        wallpaper,
    ]));
    lines
}

fn swatch_row(label: &str, colors: &[Color], block: &'static str) -> Line<'static> {
    let mut spans = vec![Span::raw(format!("{label:LABEL$}")).dim()];
    for color in colors {
        spans.push(Span::styled(
            block,
            Style::new().fg(Ansi::Rgb(color.r, color.g, color.b)),
        ));
    }
    Line::from(spans)
}

/// Returns what the registry says about the theme: which well-known theme
/// it is, and the ports importing it names, with what provides each.
fn port_lines(shown: &Shown) -> Vec<Line<'static>> {
    let Some(ports) = &shown.ports else {
        return Vec::new();
    };
    let mut lines = vec![Line::from(vec![
        Span::raw(format!("{KNOWN} ")).blue(),
        Span::raw(ports.variant.clone()).bold(),
        Span::raw(format!(", known by {}. Importing names:", ports.rule)),
    ])];
    let width =
        |text: fn(&super::ports::Port) -> usize| ports.ports.iter().map(text).max().unwrap_or(0);
    let (program_width, width) = (
        width(|p| p.program.chars().count()),
        width(|p| p.name.chars().count()),
    );
    for port in &ports.ports {
        let from = match &port.install {
            Some(install) => Span::raw(install.clone()).dim(),
            None => Span::raw("ships with the program").dim(),
        };
        lines.push(Line::from(vec![
            Span::raw(format!("  {:<program_width$}  ", port.program)),
            Span::raw(format!("{:<width$}  ", port.name)),
            from,
        ]));
    }
    lines.push(Line::from(
        "  motif installs none of these; other programs get motif's generated themes.".dim(),
    ));
    lines
}

/// Returns what reading the theme and checking its palette found.
fn findings(shown: &Shown) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    if shown.contrast.is_empty() {
        lines.push(Line::from(
            "Every checked pair of colors meets WCAG contrast.".dim(),
        ));
    } else {
        let count = shown.contrast.len();
        let pairs = if count == 1 { "pair is" } else { "pairs are" };
        lines.push(Line::from(
            format!("{count} {pairs} below WCAG contrast:").yellow(),
        ));
        for warning in &shown.contrast {
            lines.push(Line::from(format!(
                "  {} on {}  {:.2}:1, needs {}:1",
                warning.foreground, warning.background, warning.ratio, warning.minimum
            )));
        }
    }
    for warning in &shown.warnings {
        lines.push(Line::from(warning.clone().yellow()));
    }
    lines
}

fn draw_footer(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let left = footer_status(app);
    let used = left.width();
    let mut hints = String::new();
    for hint in HINTS {
        let wanted = hints.chars().count() + hint.chars().count() + 2;
        if used + wanted + 1 > usize::from(area.width) {
            break;
        }
        hints.push_str("  ");
        hints.push_str(hint);
    }
    let [left_area, right_area] = Layout::horizontal([
        Constraint::Fill(1),
        Constraint::Length(u16::try_from(hints.chars().count()).unwrap_or(0)),
    ])
    .areas(area);
    frame.render_widget(left, left_area);
    frame.render_widget(Line::from(hints.dim()), right_area);
}

fn footer_status(app: &App) -> Line<'static> {
    let filter = app.filter();
    if app.input() == Input::Search {
        return Line::from(vec![
            Span::raw("/").bold(),
            Span::raw(format!("{}▏", filter.query)),
        ]);
    }
    let mut spans: Vec<Span<'static>> = Vec::new();
    for collection in app.collections() {
        match &collection.state {
            Listing::Pending => {
                spans.push(format!("listing {}… ", collection.name).dim());
            }
            Listing::Failed(message) => {
                spans.push(format!("{}: {message} ", collection.name).red());
            }
            Listing::Done(_) => {}
        }
    }
    if !filter.query.is_empty() {
        spans.push(Span::raw(format!("/{} ", filter.query)));
    }
    if filter.mode != ModeFilter::Any {
        spans.push(Span::raw(format!("mode: {} ", filter.mode.as_str())));
    }
    if let Some(collection) = filter.collection {
        spans.push(Span::raw(format!("source: {collection} ")));
    }
    if !app.tint() {
        spans.push("tint off ".dim());
    }
    Line::from(spans)
}

fn draw_help(frame: &mut Frame<'_>) {
    let width = HELP.iter().map(|(k, _)| k.len()).max().unwrap_or(0);
    let mut lines: Vec<Line<'static>> = HELP
        .iter()
        .map(|(keys, what)| Line::from(vec![format!("{keys:width$}  ").bold(), Span::raw(*what)]))
        .collect();
    lines.push(Line::default());
    lines.push(Line::from(
        "A ? stands for a mode not known until the theme is read; such a theme shows only under all modes."
            .dim(),
    ));
    lines.push(Line::from(
        format!("{KNOWN} marks a theme the registry knows, whose import names its own ports.")
            .dim(),
    ));
    lines.push(Line::from("Any key closes this.".dim()));
    popup(frame, " Keys ", lines, 84);
}

fn draw_dialog(frame: &mut Frame<'_>, dialog: &Dialog) {
    let (title, lines) = match dialog {
        Dialog::Preparing { name } => (
            format!(" Import {name} "),
            vec![
                Line::from("Fetching the whole theme to see its wallpapers…"),
                Line::default(),
                Line::from("Esc cancels.".dim()),
            ],
        ),
        Dialog::Confirm(confirm) => (format!(" Import {} ", confirm.name), confirm_lines(confirm)),
        Dialog::Working { name } => (
            format!(" Import {name} "),
            vec![Line::from("Writing the palette and wallpapers…")],
        ),
        Dialog::Done { lines } => {
            let mut out: Vec<Line<'static>> = lines.iter().map(|l| Line::from(l.clone())).collect();
            out.push(Line::default());
            out.push(Line::from("Any key closes this.".dim()));
            (" Imported ".to_owned(), out)
        }
        Dialog::Failed { message } => (
            " Import failed ".to_owned(),
            vec![
                Line::from(message.clone().red()),
                Line::default(),
                Line::from("Any key closes this.".dim()),
            ],
        ),
    };
    popup(frame, &title, lines, 90);
}

fn confirm_lines(confirm: &Confirm) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    match &confirm.palette {
        Some(path) => {
            lines.push(Line::from(vec![
                Span::raw("Palette     "),
                Span::raw(path.display().to_string()).bold(),
            ]));
            if confirm.exists {
                let note = if confirm.overwrite {
                    "            exists and will be replaced".yellow()
                } else {
                    "            exists; f allows replacing it".red()
                };
                lines.push(Line::from(note));
            }
        }
        None => lines.push(Line::from(
            "Neither XDG_CONFIG_HOME nor HOME is an absolute path; nothing can be saved.".red(),
        )),
    }
    if confirm.choices.is_empty() {
        lines.push(Line::from(
            "Wallpapers  none the wallpaper picker can use".dim(),
        ));
    } else {
        let folder = confirm.wallpaper_dir.as_ref().map_or_else(
            || "nowhere: XDG_PICTURES_DIR and HOME are unset".to_owned(),
            |d| d.display().to_string(),
        );
        lines.push(Line::from(vec![
            Span::raw("Wallpapers  "),
            Span::raw(folder).bold(),
        ]));
        let width = confirm
            .choices
            .iter()
            .map(|c| c.name.chars().count())
            .max()
            .unwrap_or(0);
        for (i, choice) in confirm.choices.iter().enumerate() {
            let check = if choice.checked { "[x]" } else { "[ ]" };
            let line = format!("  {check} {:width$}  {}", choice.name, choice.detail);
            let style = if i == confirm.cursor {
                Style::new().add_modifier(Modifier::REVERSED)
            } else {
                Style::new()
            };
            lines.push(Line::styled(line, style));
        }
        lines.push(Line::from(
            "            the first checked is set with the palette".dim(),
        ));
    }
    for rejected in &confirm.rejected {
        lines.push(Line::from(format!("  not offered: {rejected}").dim()));
    }
    lines.push(Line::default());
    let width = DIALOG_HELP.iter().map(|(k, _)| k.len()).max().unwrap_or(0);
    for (keys, what) in DIALOG_HELP {
        lines.push(Line::from(format!("{keys:width$}  {what}").dim()));
    }
    lines
}

/// Draws `lines` in a box in the middle of the screen, at most
/// `max_width` wide.
fn popup(frame: &mut Frame<'_>, title: &str, lines: Vec<Line<'static>>, max_width: u16) {
    let area = frame.area();
    let width = max_width
        .min(area.width.saturating_sub(4))
        .max(20)
        .min(area.width);
    let inner = usize::from(width.saturating_sub(4)).max(1);
    let rows: usize = lines.iter().map(|l| l.width().div_ceil(inner).max(1)).sum();
    let height = u16::try_from(rows + 4).unwrap_or(u16::MAX).min(area.height);
    let [_, row, _] = Layout::vertical([
        Constraint::Fill(1),
        Constraint::Length(height),
        Constraint::Fill(1),
    ])
    .areas(area);
    let [_, popup, _] = Layout::horizontal([
        Constraint::Fill(1),
        Constraint::Length(width),
        Constraint::Fill(1),
    ])
    .areas(row);
    frame.render_widget(Clear, popup);
    let block = Block::bordered()
        .title(Line::from(title.to_owned()).bold())
        .padding(Padding::uniform(1));
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        popup,
    );
}

/// Returns `text` cut to at most `width` characters, ending in `…` when
/// cut.
fn truncate(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(width.saturating_sub(1)).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use motif_core::Mode;
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Buffer;
    use ratatui_image::Resize;
    use ratatui_image::picker::Picker;

    use super::super::app::tests::{app, shown};
    use super::super::app::{Action, Message};
    use super::super::dialog::tests::confirm;
    use super::*;

    fn render(app: &App, picture: Shot<'_>) -> Terminal<TestBackend> {
        let mut terminal = Terminal::new(TestBackend::new(100, 34)).unwrap();
        let mut state = ViewState::default();
        terminal
            .draw(|frame| {
                draw(frame, app, &mut state, picture);
            })
            .unwrap();
        terminal
    }

    fn screen(app: &App) -> String {
        render(app, Ok(None)).backend().to_string()
    }

    fn ready(app: &mut App, id: usize) {
        let mut shown = shown(Mode::Dark);
        shown.name = app.item(id).name.clone();
        shown.wallpaper = Ok(Some("backgrounds/1-sea.jpg".to_owned()));
        app.receive(Message::Loaded {
            id,
            result: Ok(shown),
        });
    }

    use ratatui::Terminal;

    #[test]
    fn draws_a_theme_being_fetched() {
        insta::assert_snapshot!(screen(&app()));
    }

    #[test]
    fn draws_a_theme_that_was_read() {
        let mut app = app();
        app.handle(Action::Move(1));
        ready(&mut app, 1);
        insta::assert_snapshot!(screen(&app));
    }

    #[test]
    fn draws_the_swatches_in_the_palette_colors() {
        let mut app = app();
        ready(&mut app, 0);
        let terminal = render(&app, Ok(None));
        let buffer: &Buffer = terminal.backend().buffer();
        let Load::Ready(shown) = app.load(0) else {
            panic!("the theme was read");
        };
        let red = shown.palette.ansi.get("color1").unwrap();
        let found = buffer
            .content()
            .iter()
            .any(|cell| cell.symbol() == "█" && cell.fg == Ansi::Rgb(red.r, red.g, red.b));
        assert!(found, "no swatch in color1");
    }

    #[test]
    fn draws_a_theme_that_failed() {
        let mut app = app();
        app.receive(Message::Loaded {
            id: 0,
            result: Err("cannot fetch https://github.com/someone/omarchy-ash-theme: git clone failed: repository not found".to_owned()),
        });
        insta::assert_snapshot!(screen(&app));
    }

    #[test]
    fn draws_a_search() {
        let mut app = app();
        app.handle(Action::Search);
        for c in "nord".chars() {
            app.handle(Action::Type(c));
        }
        app.handle(Action::CycleMode);
        insta::assert_snapshot!(screen(&app));
    }

    #[test]
    fn draws_an_empty_result() {
        let mut app = app();
        app.handle(Action::Search);
        app.handle(Action::Type('z'));
        app.handle(Action::Accept);
        app.handle(Action::CycleMode);
        insta::assert_snapshot!(screen(&app));
    }

    #[test]
    fn draws_the_help() {
        let mut app = app();
        app.handle(Action::Help);
        insta::assert_snapshot!(screen(&app));
    }

    #[test]
    fn draws_the_import_confirmation() {
        let mut app = app();
        ready(&mut app, 0);
        app.handle(Action::Import);
        let mut existing = confirm();
        existing.exists = true;
        existing.rejected = vec!["clip.mp4: has no image extension".to_owned()];
        app.receive(Message::Import(Dialog::Confirm(existing)));
        insta::assert_snapshot!(screen(&app));
    }

    #[test]
    fn draws_the_import_result() {
        let mut app = app();
        app.handle(Action::Import);
        app.receive(Message::Import(Dialog::Done {
            lines: vec![
                "Saved /home/me/.config/matugen/palettes/ash.json.".to_owned(),
                "Copied 1 wallpaper into /home/me/Pictures/wallpapers/ash.".to_owned(),
                "To keep it on every machine, run:".to_owned(),
                "  dots capture /home/me/.config/matugen/palettes/ash.json".to_owned(),
                "  dots push".to_owned(),
            ],
        }));
        insta::assert_snapshot!(screen(&app));
    }

    #[test]
    fn draws_the_picture_with_half_blocks() {
        let mut app = app();
        ready(&mut app, 0);
        let mut image = image::RgbaImage::new(200, 120);
        for pixel in image.pixels_mut() {
            *pixel = image::Rgba([0x12, 0x34, 0x56, 0xff]);
        }
        let protocol = Picker::halfblocks()
            .new_protocol(
                image::DynamicImage::ImageRgba8(image),
                ratatui::layout::Size::new(20, 6),
                Resize::Fit(None),
            )
            .unwrap();
        let terminal = render(&app, Ok(Some(&protocol)));
        let painted = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .filter(|cell| cell.fg == Ansi::Rgb(0x12, 0x34, 0x56))
            .count();
        assert!(painted >= 100, "the picture was not drawn: {painted} cells");
    }

    /// Moves through a list as long as the catalog and Base16 together,
    /// drawing each step, and prints the time per step. Run with
    /// `cargo test --release -- --ignored --nocapture measures`.
    #[test]
    #[ignore = "measures time; run by hand"]
    fn measures_moving_through_a_long_list() {
        let mut app = App::new(&["omarchy"], false);
        let items = (0..1000)
            .map(|i| super::super::filter::tests::item(&format!("Theme {i}"), "omarchy", None))
            .collect();
        app.receive(Message::Listed {
            collection: "omarchy",
            result: Ok(items),
        });
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        let mut state = ViewState::default();
        let start = std::time::Instant::now();
        for _ in 0..1000 {
            app.handle(Action::Move(1));
            terminal
                .draw(|frame| {
                    draw(frame, &app, &mut state, Ok(None));
                })
                .unwrap();
        }
        let per_step = start.elapsed() / 1000;
        let start = std::time::Instant::now();
        app.handle(Action::Search);
        for c in "theme 99".chars() {
            app.handle(Action::Type(c));
        }
        let search = start.elapsed() / 8;
        println!("one step with a frame: {per_step:?}; one search keystroke: {search:?}");
    }

    #[test]
    fn truncates_long_names() {
        assert_eq!(truncate("Nord", 10), "Nord");
        assert_eq!(truncate("Abyssal Cartographer", 8), "Abyssal…");
        assert_eq!(truncate("x", 0), "…");
    }

    #[test]
    fn swatches_cover_every_role() {
        let mut roles: Vec<&str> = ROLE_ROWS
            .iter()
            .flat_map(|(_, r)| r.iter().copied())
            .collect();
        roles.sort_unstable();
        let mut all = motif_core::palette::ROLES.to_vec();
        all.sort_unstable();
        assert_eq!(roles, all);
    }
}
