//! The rofi application launcher, as `applauncher.rasi` lays it out with the
//! shared tokens of `rofi-tokens.rasi`.

use super::icons;
use crate::colors::Colors;
use crate::geom::Rect;
use crate::sample::{self, AppIcon};
use crate::svg::{Svg, TextStyle};

/// `width: 600px`.
pub(crate) const WIDTH: f32 = 600.0;
/// The outer corner radius, `border-radius-lg`.
pub(crate) const RADIUS: f32 = 12.0;
const PADDING: f32 = 20.0;
/// rofi's `font`, JetBrains Mono at 11 points.
const FONT: f32 = 14.67;
/// Pango's `smaller`, for the generic names.
const SMALL: f32 = FONT / 1.2;
const INPUT_HEIGHT: f32 = 38.0;
const ROW_HEIGHT: f32 = 54.0;
const ROW_SPACING: f32 = 2.0;
const ICON: f32 = 32.0;

/// Returns the launcher's height with the sample applications listed.
#[allow(clippy::cast_precision_loss)]
pub(crate) fn height() -> f32 {
    let n = sample::APPS.len() as f32;
    PADDING + INPUT_HEIGHT + 10.0 + n * ROW_HEIGHT + (n - 1.0) * ROW_SPACING + PADDING
}

/// Draws the launcher's shadow and card. The card is translucent, so the
/// caller frosts the area under it first.
pub(crate) fn draw(svg: &mut Svg, c: &Colors, r: Rect) {
    svg.comment("launcher");
    // picom's shadow: shadow-radius 12, shadow-opacity 0.75.
    svg.shadow(r, RADIUS, 12.0, 0.75);
    svg.rounded_rect(r, RADIUS, c.surface, 0.9);
    svg.stroke_rect(r.inset(0.5), RADIUS - 0.5, c.on_surface, 1.0, 0.35);

    let inner = r.inset(PADDING);
    let (input, list) = inner.split_top(INPUT_HEIGHT);
    svg.rounded_rect(input, 10.0, c.low, 0.85);
    let baseline = input.y + input.h / 2.0 + FONT * 0.35;
    svg.text(
        input.x + 10.0,
        baseline,
        TextStyle::new(FONT, c.on_surface_variant).opacity(0.6),
        "Search",
    );

    let mut y = list.y + 10.0;
    for (i, &(name, generic, icon)) in sample::APPS.iter().enumerate() {
        let row = Rect::new(list.x, y, list.w, ROW_HEIGHT);
        if i == sample::APPS_SELECTED {
            svg.rounded_rect(row, 10.0, c.high, 0.6);
        }
        let icon_rect = Rect::new(row.x + 10.0, row.y + (ROW_HEIGHT - ICON) / 2.0, ICON, ICON);
        match icon {
            AppIcon::Folder => icons::folder(svg, icon_rect, c.folder),
            AppIcon::Tile(color) => icons::tile(svg, icon_rect, color, name),
        }
        let x = icon_rect.right() + 10.0;
        svg.text(x, row.y + 24.0, TextStyle::new(FONT, c.on_surface), name);
        svg.text(
            x,
            row.y + 41.0,
            TextStyle::new(SMALL, c.on_surface).opacity(0.5),
            generic,
        );
        y += ROW_HEIGHT + ROW_SPACING;
    }
}
