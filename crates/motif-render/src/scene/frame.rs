//! i3 windows: a pixel border in the focus color around a translucent body.

use motif_core::Color;

use crate::colors::Colors;
use crate::geom::Rect;
use crate::svg::Svg;

/// `new_window pixel 4`.
pub(crate) const BORDER: f32 = 4.0;

/// Whether a window has the focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Focus {
    Focused,
    Unfocused,
}

/// Draws a window's border and fills its body with `fill` at `opacity`,
/// the window's picom opacity. Returns the body.
///
/// The border colors follow `client.focused` (the accent) and
/// `client.unfocused` (`on_surface_dim`) in the i3 config.
pub(crate) fn window(
    svg: &mut Svg,
    c: &Colors,
    r: Rect,
    focus: Focus,
    fill: Color,
    opacity: f32,
) -> Rect {
    let border = match focus {
        Focus::Focused => c.accent,
        Focus::Unfocused => c.on_surface_dim,
    };
    let body = r.inset(BORDER);
    svg.rounded_rect(body, 0.0, fill, opacity);
    svg.stroke_rect(r.inset(BORDER / 2.0), 0.0, border, BORDER, 1.0);
    body
}
