//! Simplified Papirus icons.

use motif_core::Color;

use crate::colors::mix;
use crate::geom::Rect;
use crate::svg::{Anchor, Num, Svg, TextStyle};

/// Draws a Papirus folder in `color` filling `r`, a square: a darker back
/// with a tab, and the front in the folder color.
pub(crate) fn folder(svg: &mut Svg, r: Rect, color: Color) {
    let u = r.w / 16.0;
    let p = |x: f32, y: f32| format!("{} {}", Num(r.x + x * u), Num(r.y + y * u));
    let back = format!(
        "M{}L{}L{}L{}L{}L{}Z",
        p(0.5, 2.0),
        p(6.0, 2.0),
        p(7.5, 3.5),
        p(15.5, 3.5),
        p(15.5, 13.5),
        p(0.5, 13.5)
    );
    svg.path(&back, mix(color, Color::BLACK, 0.25), 1.0);
    let front = Rect::new(r.x + 0.5 * u, r.y + 5.0 * u, 15.0 * u, 8.5 * u);
    svg.rounded_rect(front, u * 0.75, color, 1.0);
    let lip = Rect::new(front.x, front.y, front.w, u * 0.75);
    svg.rect(lip, mix(color, Color::WHITE, 0.3));
}

/// Draws a document page filling `r`, a square.
pub(crate) fn page(svg: &mut Svg, r: Rect, mark: Color) {
    let u = r.w / 16.0;
    let p = |x: f32, y: f32| format!("{} {}", Num(r.x + x * u), Num(r.y + y * u));
    let sheet = format!(
        "M{}L{}L{}L{}L{}Z",
        p(2.5, 0.5),
        p(10.0, 0.5),
        p(13.5, 4.0),
        p(13.5, 15.5),
        p(2.5, 15.5)
    );
    svg.path(&sheet, Color::new(0xe4, 0xe4, 0xe4), 1.0);
    let fold = format!("M{}L{}L{}Z", p(10.0, 0.5), p(13.5, 4.0), p(10.0, 4.0));
    svg.path(&fold, Color::new(0xb4, 0xb4, 0xb4), 1.0);
    svg.rect(
        Rect::new(r.x + 4.5 * u, r.y + 9.0 * u, 7.0 * u, 3.0 * u),
        mark,
    );
}

/// Draws an application icon: a rounded tile in `color` with the
/// application's initial.
pub(crate) fn tile(svg: &mut Svg, r: Rect, color: Color, name: &str) {
    svg.rounded_rect(r, r.w * 0.22, color, 1.0);
    let initial: String = name.chars().take(1).collect();
    svg.text(
        r.x + r.w / 2.0,
        r.y + r.h * 0.7,
        TextStyle::new(r.h * 0.55, Color::WHITE)
            .bold()
            .anchor(Anchor::Middle),
        &initial,
    );
}
