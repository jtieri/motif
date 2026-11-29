//! Thunar with adw-gtk3 and the palette's overrides from
//! `gtk-overrides.css.tmpl`: the window, side pane and view backgrounds,
//! the accent selection and Papirus folders.

use motif_core::Color;

use super::icons;
use crate::colors::Colors;
use crate::geom::Rect;
use crate::sample::{self, Place};
use crate::svg::{Anchor, Svg, TextStyle};

/// The GTK font, JetBrains Mono at 11 points.
const FONT: f32 = 14.67;
const TOOLBAR: f32 = 38.0;
const SIDEBAR: f32 = 150.0;
const HEADER: f32 = 26.0;
const ROW: f32 = 22.0;
const STATUS: f32 = 26.0;
const ICON: f32 = 16.0;

/// Draws Thunar in `body`, each part at the window's picom `opacity`.
pub(crate) fn draw(svg: &mut Svg, c: &Colors, body: Rect, opacity: f32) {
    svg.comment("files");
    let (toolbar, rest) = body.split_top(TOOLBAR);
    let (rest, status) = rest.split_bottom(STATUS);
    let (side, view) = rest.split_left(SIDEBAR);
    svg.rounded_rect(toolbar, 0.0, c.background, opacity);
    svg.rounded_rect(status, 0.0, c.background, opacity);
    svg.rounded_rect(side, 0.0, c.low, opacity);
    svg.rounded_rect(view, 0.0, c.lowest, opacity);
    svg.begin_clip("files", body);
    tool_bar(svg, c, toolbar);
    side_pane(svg, c, side);
    list(svg, c, view);
    svg.text(
        status.x + 8.0,
        baseline(status),
        text(c.on_surface),
        sample::FILES_STATUS,
    );
    svg.end();
}

fn text(color: Color) -> TextStyle {
    TextStyle::new(FONT, color)
}

/// Returns the baseline that centers a line of text in `r`.
fn baseline(r: Rect) -> f32 {
    r.y + r.h / 2.0 + FONT * 0.35
}

/// Draws the toolbar: menu, back, forward, up and home, then the location.
fn tool_bar(svg: &mut Svg, c: &Colors, toolbar: Rect) {
    let y = baseline(toolbar);
    let mut x = toolbar.x + 16.0;
    for (glyph, color) in [
        ("\u{f142}", c.on_surface),
        ("\u{f060}", c.on_surface),
        ("\u{f061}", c.on_surface_dim),
        ("\u{f062}", c.on_surface),
        ("\u{f015}", c.on_surface),
    ] {
        svg.text(x, y, text(color).anchor(Anchor::Middle), glyph);
        x += 30.0;
    }
    icons::folder(
        svg,
        Rect::new(x - 6.0, toolbar.y + 11.0, ICON, ICON),
        c.folder,
    );
    svg.text(x + 16.0, y, text(c.on_surface), sample::FILES_PATH);
    svg.text(
        toolbar.right() - 18.0,
        y,
        text(c.on_surface).anchor(Anchor::Middle),
        "\u{f002}",
    );
}

/// Draws the side pane's places.
fn side_pane(svg: &mut Svg, c: &Colors, side: Rect) {
    let mut y = side.y + 6.0;
    svg.text(side.x + 8.0, y + 16.0, text(c.on_surface).bold(), "Places");
    y += ROW;
    for &(name, place) in sample::PLACES {
        if y + ROW > side.bottom() {
            break;
        }
        let icon = Rect::new(side.x + 14.0, y + 4.0, ICON, ICON);
        let glyph = match place {
            Place::Folder => {
                icons::folder(svg, icon, c.folder);
                None
            }
            Place::Drive => Some("\u{f0a0}"),
            Place::Home => Some("\u{f015}"),
            Place::Recent => Some("\u{f017}"),
            Place::Trash => Some("\u{f1f8}"),
        };
        if let Some(glyph) = glyph {
            svg.text(
                icon.x + ICON / 2.0,
                y + 17.0,
                text(c.on_surface).anchor(Anchor::Middle),
                glyph,
            );
        }
        svg.text(icon.right() + 8.0, y + 17.0, text(c.on_surface), name);
        y += ROW - 2.0;
    }
}

/// Draws the column headers and the files.
fn list(svg: &mut Svg, c: &Colors, view: Rect) {
    let columns = [
        ("Name", 0.0),
        ("Size", 0.40),
        ("Type", 0.55),
        ("Date Modified", 0.78),
    ];
    let header = Rect::new(view.x, view.y, view.w, HEADER);
    for (label, at) in columns {
        let x = view.x + 8.0 + view.w * at;
        svg.text(x, baseline(header), text(c.on_surface), label);
    }
    // The sort arrow at the end of the Name column.
    let arrow_x = view.x + view.w * columns[1].1 - 12.0;
    svg.text(
        arrow_x,
        baseline(header),
        text(c.on_surface).anchor(Anchor::End),
        "▲",
    );
    let mut y = header.bottom();
    for (i, &(name, size, kind, date)) in sample::FILES.iter().enumerate() {
        if y + ROW > view.bottom() {
            break;
        }
        let row = Rect::new(view.x, y, view.w, ROW);
        if i == sample::FILES_SELECTED {
            svg.rounded_rect(row, 0.0, c.primary, 0.3);
        }
        let icon = Rect::new(row.x + 8.0, row.y + 3.0, ICON, ICON);
        if kind == "Folder" {
            icons::folder(svg, icon, c.folder);
        } else {
            icons::page(svg, icon, c.on_surface_dim);
        }
        let y_text = baseline(row);
        let values = [name, size, kind, date];
        for (k, (value, (_, at))) in values.iter().zip(columns).enumerate() {
            let next = columns.get(k + 1).map_or(1.0, |&(_, next)| next);
            let mut x = view.x + 8.0 + view.w * at;
            let mut width = view.w * (next - at) - 12.0;
            if k == 0 {
                x = icon.right() + 8.0;
                width -= ICON + 8.0;
            }
            svg.text(x, y_text, text(c.on_surface), &fit(value, width));
        }
        y += ROW;
    }
}

/// Cuts `text` to fit `width` pixels, ending it with an ellipsis if cut.
fn fit(text: &str, width: f32) -> String {
    // JetBrains Mono's advance is 0.6 em.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let room = (width / (FONT * 0.6)).floor().max(0.0) as usize;
    if text.chars().count() <= room {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(room.saturating_sub(1)).collect();
    cut.push('…');
    cut
}
