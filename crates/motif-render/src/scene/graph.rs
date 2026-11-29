//! btop's braille graphs, drawn as dots rather than braille characters so
//! they look the same whatever fonts are installed.

use std::fmt::Write as _;

use motif_core::Color;

use super::term::Term;
use crate::svg::Num;

/// The side of a dot.
const DOT: f32 = 2.0;
/// Where the two columns of dots start, from the left of a cell.
const DOT_X: [f32; 2] = [1.0, 5.0];
/// Where the four rows of dots start, from the top of a cell.
const DOT_Y: [f32; 4] = [2.0, 6.0, 10.0, 14.0];

/// Which way a graph grows from its base.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Grow {
    /// From the bottom row up.
    Up,
    /// From the top row down, as btop draws the lower half of a split graph.
    Down,
}

/// The cells a graph covers.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Area {
    pub(crate) top: usize,
    pub(crate) left: usize,
    pub(crate) rows: usize,
    pub(crate) cols: usize,
}

/// Draws a filled braille graph over `area`, two samples to a cell, the
/// newest at the right. `sample(i)` returns the value `i` samples before
/// the newest, from 0 to 1; a value above 0 always shows at least one dot.
/// Each row of cells takes `color(t)`, where `t` is the row's height above
/// the base, from just above 0 to 1, as btop colors graphs along their
/// gradients.
pub(crate) fn braille(
    t: &mut Term<'_>,
    area: Area,
    grow: Grow,
    sample: impl Fn(usize) -> f32,
    color: impl Fn(f32) -> Color,
) {
    let area = Area {
        rows: area.rows.min(t.rows().saturating_sub(area.top)),
        cols: area.cols.min(t.cols().saturating_sub(area.left)),
        ..area
    };
    if area.rows == 0 || area.cols == 0 {
        return;
    }
    let dots = area.rows * 4;
    // One path for each row of cells, counted from the base.
    let mut paths = vec![String::new(); area.rows];
    for x in 0..area.cols * 2 {
        let value = sample(area.cols * 2 - 1 - x).clamp(0.0, 1.0);
        // The height is at most `dots`, a few dozen.
        #[allow(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss
        )]
        let height = (value * dots as f32).ceil() as usize;
        let col = area.left + x / 2;
        for dot in 0..height.min(dots) {
            let (level, sub) = (dot / 4, dot % 4);
            let (row, y) = match grow {
                Grow::Up => (area.top + area.rows - 1 - level, DOT_Y[3 - sub]),
                Grow::Down => (area.top + level, DOT_Y[sub]),
            };
            let cell = t.cells(row, col, 1);
            let _ = write!(
                paths[level],
                "M{} {}h{d}v{d}h-{d}z",
                Num(cell.x + DOT_X[x % 2]),
                Num(cell.y + y),
                d = Num(DOT),
            );
        }
    }
    for (level, d) in paths.iter().enumerate() {
        // `level` is less than `rows`, a few dozen.
        #[allow(clippy::cast_precision_loss)]
        let height = (level + 1) as f32 / area.rows as f32;
        t.fill_path(d, color(height));
    }
}
