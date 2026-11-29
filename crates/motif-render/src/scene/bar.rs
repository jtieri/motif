//! Polybar's single layout: workspaces, the clock and system modules.
//!
//! Colors follow `shared.ini`: the focused workspace in `primary` on
//! `surface_container_lowest`, module icons in `accent`, values in
//! `on_surface` and the separator in `on_surface_dim`, all on an opaque
//! `surface` bar.

use crate::colors::Colors;
use crate::geom::Rect;
use crate::sample;
use crate::svg::{Anchor, Svg, TextStyle, font_family_list};

/// `height = 24pt`.
pub(crate) const HEIGHT: f32 = 32.0;
/// `font-0`, JetBrains Mono at 10 points.
const FONT: f32 = 13.33;
/// `font-3`, the icon font, at 12 points.
const ICON_FONT: f32 = 16.0;
/// A space in `font-0`, the unit of polybar's padding and margins.
const SPACE: f32 = 8.0;
/// The width of a CJK workspace name, one em.
const CJK: f32 = FONT;
/// The advance of a Nerd Font icon in the proportional Nerd Font.
const ICON: f32 = 14.0;

pub(crate) fn draw(svg: &mut Svg, c: &Colors, r: Rect, family: &str) {
    svg.comment("bar");
    svg.rect(r, c.surface);
    let baseline = r.y + r.h / 2.0 + FONT * 0.35;

    // Workspaces, flush with the left edge (padding-left = 0).
    let cjk_family = format!("'Noto Sans CJK JP', {}", font_family_list(family));
    let mut x = r.x;
    for (i, name) in sample::WORKSPACES.iter().enumerate() {
        let w = SPACE + CJK + SPACE;
        let (bg, fg) = if i == sample::WORKSPACE_FOCUSED {
            (c.primary, c.lowest)
        } else {
            (c.surface, c.on_surface)
        };
        svg.rect(Rect::new(x, r.y, w, r.h), bg);
        svg.text_in(
            &cjk_family,
            x + w / 2.0,
            baseline,
            TextStyle::new(FONT, fg).anchor(Anchor::Middle),
            name,
        );
        x += w;
    }

    svg.text(
        r.x + r.w / 2.0,
        baseline,
        TextStyle::new(FONT, c.on_surface).anchor(Anchor::Middle),
        sample::CLOCK,
    );

    // The right modules, laid out from the right edge (padding-right = 1,
    // module-margin = 1 on each side of every module).
    let mut x = r.right() - SPACE;
    for icon in sample::BAR_ICONS.iter().rev() {
        x -= SPACE;
        svg.text(
            x,
            baseline,
            TextStyle::new(FONT, c.accent).anchor(Anchor::End),
            icon,
        );
        x -= ICON + SPACE;
    }
    x -= SPACE;
    svg.text(
        x,
        baseline,
        TextStyle::new(FONT, c.on_surface_dim).anchor(Anchor::End),
        "│",
    );
    x -= SPACE + SPACE;
    for (icon, value) in sample::BAR_STATS.iter().rev() {
        x -= SPACE;
        svg.text(
            x,
            baseline,
            TextStyle::new(FONT, c.on_surface).anchor(Anchor::End),
            value,
        );
        #[allow(clippy::cast_precision_loss)]
        let value_width = value.chars().count() as f32 * SPACE;
        x -= value_width + SPACE;
        svg.text(
            x,
            baseline + 1.0,
            TextStyle::new(ICON_FONT, c.accent).anchor(Anchor::End),
            icon,
        );
        x -= ICON + SPACE;
    }
}
