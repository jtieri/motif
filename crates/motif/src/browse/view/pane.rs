//! The selected theme's pane: its name and address, its picture, and the
//! panel of sections under it.
//!
//! ```text
//! ┌ Dracula ───────────────────────── dark · Omarchy catalog ◆ ┐
//! │ https://github.com/catlee/omarchy-dracula-theme            │
//! ├ Preview · our desktop in this theme ── p: author's picture ┤
//! │                 [picture, sized to fill]                   │
//! ├ Overview │ Colors │ Official versions │ Wallpapers │ Notes ┤
//! │ A dark theme made for Omarchy, shared in the catalog.      │
//! └ Tab next section · Shift ↑↓ scroll · f full screen ────────┘
//! ```
//!
//! The picture takes the shape of the preview at the pane's full width
//! when there is room, and the panel takes what is left, so the pane has
//! no empty gap at any size. The panel keeps at least a few rows, and in
//! full screen fewer, for a larger picture.

use std::time::Instant;

use ratatui::Frame;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState, Wrap};
use ratatui_image::Image;

use super::sections;
use super::{KNOWN, Shot, truncate};
use crate::browse::app::{App, Load, Picture, Progress, Section, Shown, Step, Viewing};
use crate::browse::words;

/// The rows the pane keeps for things other than the picture and the
/// panel: the address, the picture's bar and the section tabs.
const FIXED_ROWS: u16 = 3;

/// The fewest rows a picture is drawn in.
const MIN_PICTURE: u16 = 3;

/// The areas of the pane.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Plan {
    /// The whole pane, borders included.
    outer: Rect,
    /// The theme's address.
    link: Rect,
    /// The bar over the picture, borders included.
    picture_bar: Rect,
    /// The area the picture is drawn in.
    pub(super) picture: Rect,
    /// The bar of section tabs, borders included.
    tabs: Rect,
    /// The section shown.
    body: Rect,
}

/// Lays the pane out in `area`. A cell is `cell` pixels, which gives the
/// rows a picture of the preview's shape takes at the pane's width.
pub(super) fn plan(area: Rect, app: &App, cell: (u16, u16)) -> Plan {
    let mut plan = Plan {
        outer: area,
        ..Plan::default()
    };
    if app.selected().is_none() || area.width < 4 || area.height < 2 + FIXED_ROWS {
        return plan;
    }
    let inner = Rect::new(area.x + 1, area.y + 1, area.width - 2, area.height - 2);
    let free = inner.height - FIXED_ROWS;
    let min_body = if app.wide() {
        8
    } else {
        (free * 3 / 10).clamp(6, 14)
    }
    .min(free);
    let mut rows = preview_rows(inner.width, cell).min(free - min_body);
    if rows < MIN_PICTURE {
        rows = 0;
    }
    // Text keeps a column from the borders; the picture may reach them.
    let text = |y, height| Rect::new(inner.x + 1, y, inner.width.saturating_sub(2), height);
    let bar = |y| Rect::new(area.x, y, area.width, 1);
    plan.link = text(inner.y, 1);
    plan.picture_bar = bar(inner.y + 1);
    plan.picture = Rect::new(inner.x, inner.y + 2, inner.width, rows);
    plan.tabs = bar(inner.y + 2 + rows);
    plan.body = text(inner.y + 3 + rows, free - rows);
    plan
}

/// Returns the rows a picture of the preview's shape, 16 by 9, takes at
/// `width` cells of `cell` pixels.
fn preview_rows(width: u16, (cell_width, cell_height): (u16, u16)) -> u16 {
    let pixels = u32::from(width) * u32::from(cell_width) * 9;
    let rows = pixels.div_ceil(16 * u32::from(cell_height.max(1)));
    u16::try_from(rows).unwrap_or(u16::MAX)
}

/// Draws the pane and returns how far its section can scroll.
pub(super) fn draw(
    frame: &mut Frame<'_>,
    app: &App,
    plan: &Plan,
    picture: Shot<'_>,
    now: Instant,
) -> u16 {
    let Some(id) = app.selected() else {
        let text = if app.total() == 0 {
            "Listing themes…"
        } else {
            "No theme matches the search and filters. Esc clears them."
        };
        let area = plan.outer.inner(ratatui::layout::Margin::new(1, 0));
        frame.render_widget(Paragraph::new(text).dim(), area);
        return 0;
    };
    let shown = match app.load(id) {
        Load::Ready(shown) => Some(shown.as_ref()),
        _ => None,
    };
    let block = Block::bordered()
        .border_style(Style::new().dim())
        .title(Line::from(format!(" {} ", name(app, id, shown))).bold())
        .title(facts(app, id, shown).right_aligned());
    frame.render_widget(block, plan.outer);
    if plan.link.is_empty() {
        return 0;
    }

    let link = truncate(&link(app, id, shown), usize::from(plan.link.width));
    frame.render_widget(Line::from(link.underlined().dim()), plan.link);
    let (label, hint) = picture_labels(app, shown);
    divider(frame, plan.picture_bar, label, hint);
    draw_picture(frame, app, id, plan.picture, picture, now);
    divider(
        frame,
        plan.tabs,
        tabs(app, shown, plan.tabs.width),
        Vec::new(),
    );
    let max = draw_body(frame, app, id, shown, plan, now);
    let bottom = Rect::new(
        plan.outer.x + 1,
        plan.outer.bottom() - 1,
        plan.outer.width - 2,
        1,
    );
    let hints = hints(app, shown, max > 0, usize::from(bottom.width));
    frame.render_widget(hints.dim(), bottom);
    max
}

fn name(app: &App, id: usize, shown: Option<&Shown>) -> String {
    shown.map_or_else(|| app.item(id).name.clone(), |s| s.name.clone())
}

/// Returns the facts in the pane's top right: mode, collection and the
/// mark of a well-known theme.
fn facts(app: &App, id: usize, shown: Option<&Shown>) -> Line<'static> {
    let item = app.item(id);
    let mode = shown
        .map(|s| s.palette.meta.mode)
        .or(item.mode)
        .map(|m| format!("{m} · "))
        .unwrap_or_default();
    let mut spans = vec![Span::raw(format!(
        " {mode}{}",
        words::collection(item.collection)
    ))];
    if app.known(id).is_some() {
        spans.push(Span::raw(format!(" {KNOWN}")).blue());
    }
    spans.push(Span::raw(" "));
    Line::from(spans)
}

/// Returns the theme's address on the web, or its folder on this machine.
/// A theme's place in motif's cache is never shown: themes kept there are
/// shown by their address.
fn link(app: &App, id: usize, shown: Option<&Shown>) -> String {
    match shown {
        Some(shown) => match (&shown.source.link, &shown.source.path) {
            (Some(link), _) => link.clone(),
            (None, Some(path)) => path.display().to_string(),
            (None, None) => String::new(),
        },
        None => match &app.item(id).location {
            motif_core::listing::Location::Remote(remote) => remote.as_str().to_owned(),
            _ => String::new(),
        },
    }
}

/// Returns the keys for the pane, on its bottom border, leaving out from
/// the end those that do not fit in `width`. `scrolls` says whether the
/// section shown is longer than its room.
fn hints(app: &App, shown: Option<&Shown>, scrolls: bool, width: usize) -> Line<'static> {
    let mut hints = vec!["Tab next section"];
    if app.section() == Section::Wallpapers && shown.is_some_and(|s| !s.wallpapers.is_empty()) {
        hints.extend(["Shift ↑↓ choose", "Space tick", "v view"]);
    } else if scrolls {
        hints.push("Shift ↑↓ scroll");
    }
    hints.push(if app.wide() {
        "f back"
    } else {
        "f full screen"
    });
    let mut text = String::new();
    for hint in hints {
        let next = if text.is_empty() {
            format!(" {hint} ")
        } else {
            format!("· {hint} ")
        };
        if text.chars().count() + next.chars().count() > width {
            break;
        }
        text.push_str(&next);
    }
    Line::from(text)
}

/// Returns the label of the picture shown, and a hint for the other.
fn picture_labels(app: &App, shown: Option<&Shown>) -> (Vec<Span<'static>>, Vec<Span<'static>>) {
    let has_screenshot = shown.is_some_and(|s| matches!(s.screenshot, Ok(Some(_))));
    match app.picture() {
        Picture::Mockup => {
            let hint = if has_screenshot {
                vec![Span::raw(" p: the author's picture ")]
            } else {
                Vec::new()
            };
            (
                vec![
                    Span::raw(" Preview ").bold(),
                    Span::raw("· our desktop in this theme "),
                ],
                hint,
            )
        }
        Picture::Screenshot => {
            let file = shown
                .and_then(|s| s.screenshot.as_ref().ok().cloned().flatten())
                .map(|name| format!("({name}) "))
                .unwrap_or_default();
            (
                vec![Span::raw(" The author's picture ").bold(), Span::raw(file)],
                vec![Span::raw(" p: our desktop ")],
            )
        }
        Picture::Wallpaper(index) => {
            let wallpapers = shown.map_or(&[][..], |s| &s.wallpapers[..]);
            let name = wallpapers.get(index).map_or("", |w| w.file_name());
            (
                vec![
                    Span::raw(format!(" Wallpaper {} of {} ", index + 1, wallpapers.len())).bold(),
                    Span::raw(format!("· {name} ")),
                ],
                vec![Span::raw(" v: back to the preview ")],
            )
        }
    }
}

/// Draws a bar across the pane, joined to its borders, with `left` near
/// its start and `right` near its end when both fit.
fn divider(frame: &mut Frame<'_>, row: Rect, left: Vec<Span<'static>>, right: Vec<Span<'static>>) {
    let width = usize::from(row.width);
    if width < 4 {
        return;
    }
    let border = Style::new().add_modifier(Modifier::DIM);
    let rule = format!("├{}┤", "─".repeat(width - 2));
    frame.buffer_mut().set_string(row.x, row.y, rule, border);
    let inside = Rect::new(row.x + 1, row.y, row.width - 2, 1);
    // The labels are drawn at full strength over the dim rule.
    let left = Line::from(left).style(Style::new().not_dim());
    let right = Line::from(right).style(Style::new().not_dim());
    frame.render_widget(&left, inside);
    if left.width() + right.width() + 2 <= usize::from(inside.width) {
        frame.render_widget(right.right_aligned(), inside);
    }
}

/// Returns the tabs of the sections, the one shown marked, in as little
/// room as `width` needs: with the full names and counts, then shorter,
/// then without counts, and when even that does not fit, the section
/// shown alone.
fn tabs(app: &App, shown: Option<&Shown>, width: u16) -> Vec<Span<'static>> {
    let count = |section| match (section, shown) {
        (Section::Wallpapers, Some(s)) if !s.wallpapers.is_empty() => {
            format!(" {}", s.wallpapers.len())
        }
        (Section::Notes, Some(s)) if sections::note_count(s) > 0 => {
            format!(" {}", sections::note_count(s))
        }
        _ => String::new(),
    };
    let label = |section, short: bool, counted: bool| -> String {
        let name = match section {
            Section::Overview => "Overview",
            Section::Colors => "Colors",
            Section::Versions if short => "Versions",
            Section::Versions => "Official versions",
            Section::Wallpapers => "Wallpapers",
            Section::Notes => "Notes",
        };
        let count = if counted {
            count(section)
        } else {
            String::new()
        };
        format!(" {name}{count} ")
    };
    let room = usize::from(width).saturating_sub(4);
    for (short, counted) in [(false, true), (true, true), (true, false)] {
        let labels: Vec<String> = Section::ALL
            .iter()
            .map(|&s| label(s, short, counted))
            .collect();
        let needed: usize = labels.iter().map(|l| l.chars().count() + 1).sum();
        if needed <= room {
            let mut spans = Vec::new();
            for (section, text) in Section::ALL.iter().zip(labels) {
                if !spans.is_empty() {
                    spans.push(Span::raw("│").dim());
                }
                spans.push(tab(text, *section == app.section()));
            }
            return spans;
        }
    }
    let at = Section::ALL
        .iter()
        .position(|&s| s == app.section())
        .unwrap_or(0);
    vec![
        Span::raw(" ‹").dim(),
        tab(label(app.section(), true, true), true),
        Span::raw(format!("{}/{} › ", at + 1, Section::ALL.len())).dim(),
    ]
}

fn tab(text: String, current: bool) -> Span<'static> {
    if current {
        Span::styled(
            text,
            Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD),
        )
    } else {
        Span::raw(text)
    }
}

/// Says what a step of reading a theme is doing.
fn step(app: &App, id: usize, step: Step) -> String {
    match step {
        Step::Reading => "Reading the theme".to_owned(),
        Step::Restoring => "Opening the copy motif saved last time".to_owned(),
        Step::Downloading => match &app.item(id).location {
            motif_core::listing::Location::Remote(remote) => {
                let host = remote
                    .as_str()
                    .strip_prefix("https://")
                    .and_then(|rest| rest.split('/').next())
                    .unwrap_or("its repository");
                format!("Downloading the theme from {host}")
            }
            _ => "Downloading the theme".to_owned(),
        },
        Step::Wallpaper => "Getting its wallpaper".to_owned(),
        Step::Drawing => "Drawing the preview".to_owned(),
        Step::Screenshot => "Getting the author's picture".to_owned(),
    }
}

/// Says what reading a theme is doing and how long it has taken.
pub(super) fn progress(app: &App, id: usize, progress: &Progress, now: Instant) -> String {
    let elapsed = now.saturating_duration_since(progress.since);
    format!(
        "{}… {}",
        step(app, id, progress.step),
        words::seconds(elapsed)
    )
}

fn draw_picture(
    frame: &mut Frame<'_>,
    app: &App,
    id: usize,
    area: Rect,
    picture: Shot<'_>,
    now: Instant,
) {
    if area.is_empty() {
        return;
    }
    let message: Line<'static> = match app.load(id) {
        Load::Idle => return,
        Load::Loading(state) => progress(app, id, state, now).dim().into(),
        Load::Failed(message) => format!("motif could not read this theme: {message}")
            .red()
            .into(),
        Load::Ready(shown) => match picture_message(app, id, shown, picture) {
            Ok(protocol) => {
                let size = protocol.size();
                let width = size.width.min(area.width);
                let height = size.height.min(area.height);
                let centered = Rect::new(
                    area.x + (area.width - width) / 2,
                    area.y + (area.height - height) / 2,
                    width,
                    height,
                );
                frame.render_widget(Image::new(protocol), centered);
                return;
            }
            Err(message) => message,
        },
    };
    let paragraph = Paragraph::new(message)
        .alignment(Alignment::Center)
        .wrap(Wrap { trim: true });
    let lines = u16::try_from(paragraph.line_count(area.width)).unwrap_or(1);
    let top = area.y + area.height.saturating_sub(lines) / 2;
    let rect = Rect::new(area.x, top, area.width, area.bottom() - top);
    frame.render_widget(paragraph, rect);
}

/// Returns the picture to draw, or what to say in its place.
fn picture_message<'a>(
    app: &App,
    id: usize,
    shown: &Shown,
    picture: Shot<'a>,
) -> Result<&'a ratatui_image::protocol::Protocol, Line<'static>> {
    let waiting = || -> Line<'static> { "Fitting the picture to the window…".dim().into() };
    let unable = |message: &str| -> Line<'static> {
        format!("This terminal cannot show the picture: {message}")
            .red()
            .into()
    };
    let shot = match picture {
        Ok(shot) => shot,
        Err(message) => return Err(unable(message)),
    };
    match app.picture() {
        Picture::Mockup => match &shown.mockup {
            Err(message) => Err(format!("motif could not draw the preview: {message}")
                .red()
                .into()),
            Ok(()) => shot.ok_or_else(waiting),
        },
        Picture::Screenshot => match &shown.screenshot {
            Ok(None) => Err("The theme's author did not include a picture of it."
                .dim()
                .into()),
            Err(message) => Err(format!("The author's picture cannot be shown: {message}")
                .red()
                .into()),
            Ok(Some(_)) => shot.ok_or_else(waiting),
        },
        Picture::Wallpaper(index) => match app.viewing(id, index) {
            Some(Viewing::Loading) | None => Err("Getting the wallpaper…".dim().into()),
            Some(Viewing::Failed(message)) => {
                Err(format!("This wallpaper cannot be shown: {message}")
                    .red()
                    .into())
            }
            Some(Viewing::Ready) => shot.ok_or_else(waiting),
        },
    }
}

/// Draws the section shown and returns how far it can scroll.
fn draw_body(
    frame: &mut Frame<'_>,
    app: &App,
    id: usize,
    shown: Option<&Shown>,
    plan: &Plan,
    now: Instant,
) -> u16 {
    let body = plan.body;
    if body.is_empty() {
        return 0;
    }
    let Some(shown) = shown else {
        // The picture's area says what is happening, when there is one.
        let line: Line<'static> = match app.load(id) {
            Load::Loading(state) if plan.picture.is_empty() => {
                progress(app, id, state, now).dim().into()
            }
            Load::Failed(message) if plan.picture.is_empty() => {
                format!("motif could not read this theme: {message}")
                    .red()
                    .into()
            }
            Load::Idle | Load::Loading(_) => {
                "What the theme is, its colors and its wallpapers show here once it is read."
                    .dim()
                    .into()
            }
            _ => Line::default(),
        };
        frame.render_widget(Paragraph::new(line).wrap(Wrap { trim: true }), body);
        return 0;
    };
    let width = usize::from(body.width);
    let (lines, cursor_line) = match app.section() {
        Section::Overview => (sections::overview(app, id, shown), None),
        Section::Colors => (sections::colors(shown, width), None),
        Section::Versions => (sections::versions(shown), None),
        Section::Wallpapers => {
            let (lines, at) = sections::wallpapers(app, id, shown, width);
            (lines, Some(at))
        }
        Section::Notes => (sections::notes(shown), None),
    };
    let paragraph = Paragraph::new(lines).wrap(Wrap { trim: false });
    let total = u16::try_from(paragraph.line_count(body.width)).unwrap_or(u16::MAX);
    let max = total.saturating_sub(body.height);
    let scroll = match cursor_line {
        // The wallpaper chosen is kept in view.
        Some(at) => {
            let at = u16::try_from(at).unwrap_or(u16::MAX);
            at.saturating_sub(body.height.saturating_sub(2)).min(max)
        }
        None => app.scroll().min(max),
    };
    frame.render_widget(paragraph.scroll((scroll, 0)), body);
    if max > 0 {
        let track = Rect::new(plan.outer.right() - 1, body.y, 1, body.height);
        let mut state = ScrollbarState::new(usize::from(max) + 1)
            .position(usize::from(scroll))
            .viewport_content_length(usize::from(body.height));
        frame.render_stateful_widget(
            Scrollbar::new(ScrollbarOrientation::VerticalRight)
                .begin_symbol(None)
                .end_symbol(None)
                .track_symbol(Some("│"))
                .thumb_symbol("┃"),
            track,
            &mut state,
        );
    }
    max
}
