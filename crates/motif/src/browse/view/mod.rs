//! Drawing the browser.
//!
//! The browser's own text uses the terminal's default and ANSI colors, so
//! that it wears the theme the terminal is retinted with. Swatches use the
//! exact colors of the palette.
//!
//! The window holds the list of themes on the left and the selected
//! theme's pane on the right, or the pane alone in full screen. The pane
//! shows the theme's name and address, its picture, and under it a panel
//! of sections. [`areas`] lays a frame out from the window's size and the
//! state alone, so that the picture can be encoded for the area it will be
//! drawn in before the frame is drawn.

mod overlay;
mod pane;
mod sections;

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, List, ListItem, ListState};
use ratatui_image::protocol::Protocol;

use super::app::{App, Input, Listing, Load, Overlay};
use super::filter::ModeFilter;
use super::words;

/// The mark of a theme the registry knows.
const KNOWN: &str = "◆";

/// The width of a mode in the list.
const MODE_WIDTH: usize = 5;

/// The key hints on the bottom line, dropped from the end when they do not
/// fit.
const HINTS: &[&str] = &[
    "j/k move",
    "/ search",
    "m mode",
    "s source",
    "f full screen",
    "t tint",
    "⏎ import",
    "? help",
    "q quit",
];

/// What the event loop keeps between frames.
#[derive(Debug)]
pub(super) struct ViewState {
    list: ListState,
    /// The size of a cell in pixels, to give the picture its shape.
    cell: (u16, u16),
}

impl ViewState {
    /// Returns the state of a terminal whose cells are `cell` pixels.
    pub(super) fn new(cell: (u16, u16)) -> Self {
        Self {
            list: ListState::default(),
            cell: (cell.0.max(1), cell.1.max(1)),
        }
    }
}

impl Default for ViewState {
    fn default() -> Self {
        Self::new((10, 20))
    }
}

/// Where a frame puts the things the event loop needs to know about.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Areas {
    /// The area the picture is drawn in.
    pub(super) picture: Rect,
    /// How many themes the list shows at once.
    pub(super) rows: u16,
}

/// How far what was drawn can scroll.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Scrolls {
    /// The section shown.
    pub(super) section: u16,
    /// The help.
    pub(super) help: u16,
}

/// The encoded picture of the selected theme: ready, on its way, or why it
/// cannot be shown.
pub(super) type Shot<'a> = Result<Option<&'a Protocol>, &'a str>;

/// Returns where the next frame puts things, from the window's area and
/// the state alone.
pub(super) fn areas(area: Rect, app: &App, state: &ViewState) -> Areas {
    let plan = plan(area, app, state.cell);
    Areas {
        picture: plan.pane.picture,
        rows: plan.list.height.saturating_sub(1),
    }
}

/// Draws the browser with the selected theme's picture, which must be the
/// one for the picture area [`areas`] gives, and returns how far what was
/// drawn can scroll. `now` is the time loading is measured to.
pub(super) fn draw(
    frame: &mut Frame<'_>,
    app: &App,
    state: &mut ViewState,
    picture: Shot<'_>,
    now: std::time::Instant,
) -> Scrolls {
    let plan = plan(frame.area(), app, state.cell);
    if !plan.list.is_empty() {
        draw_list(frame, app, state, plan.list);
    }
    let section = pane::draw(frame, app, &plan.pane, picture, now);
    draw_footer(frame, app, plan.footer);

    let help = match app.overlay() {
        Overlay::None => 0,
        Overlay::Help => overlay::help(frame, app.help_scroll()),
        Overlay::Import(dialog) => {
            overlay::dialog(frame, dialog);
            0
        }
    };
    Scrolls { section, help }
}

/// The areas of a frame.
#[derive(Debug, Clone, Copy, Default)]
struct Plan {
    list: Rect,
    footer: Rect,
    pane: pane::Plan,
}

fn plan(area: Rect, app: &App, cell: (u16, u16)) -> Plan {
    let [main, footer] = Layout::vertical([Constraint::Fill(1), Constraint::Length(1)]).areas(area);
    let (list, pane) = if app.wide() {
        (Rect::default(), main)
    } else {
        let list_width = (main.width / 3).clamp(24, 44).min(main.width);
        let [list, pane] =
            Layout::horizontal([Constraint::Length(list_width), Constraint::Fill(1)]).areas(main);
        (list, pane)
    };
    Plan {
        list,
        footer,
        pane: pane::plan(pane, app, cell),
    }
}

fn draw_list(frame: &mut Frame<'_>, app: &App, state: &mut ViewState, area: Rect) {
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
}

/// Returns a theme's row: a mark for its state, its name, and its mode
/// once known.
fn list_line(app: &App, id: usize, width: usize) -> Line<'static> {
    let item = app.item(id);
    let mark = match app.load(id) {
        Load::Idle | Load::Ready(_) => Span::raw(" "),
        Load::Loading(_) => Span::raw("…").dim(),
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

fn draw_footer(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let left = footer_status(app);
    let used = left.width();
    let mut hints = String::new();
    for &hint in HINTS {
        let hint = if app.wide() && hint == "f full screen" {
            "f back"
        } else {
            hint
        };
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
        let label = words::collection(collection.name);
        match &collection.state {
            Listing::Pending => spans.push(format!("listing {label}… ").dim()),
            Listing::Failed(message) => spans.push(format!("{label}: {message} ").red()),
            Listing::Done(_) => {}
        }
    }
    if !filter.query.is_empty() {
        spans.push(Span::raw(format!("/{} ", filter.query)));
    }
    if filter.mode != ModeFilter::Any {
        spans.push(Span::raw(format!(
            "showing {} themes ",
            filter.mode.as_str()
        )));
    }
    if let Some(collection) = filter.collection {
        spans.push(Span::raw(format!(
            "source: {} ",
            words::collection(collection)
        )));
    }
    if !app.tint() {
        spans.push("tint off ".dim());
    }
    Line::from(spans)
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
mod tests;
