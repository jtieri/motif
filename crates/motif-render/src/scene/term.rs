//! A character grid for drawing terminal programs.

use std::fmt::Write as _;

use motif_core::Color;

use crate::geom::Rect;
use crate::svg::{Num, Svg, TextStyle};

/// kitty's `font_size 10.0`, in pixels at 96 DPI.
pub(crate) const FONT_SIZE: f32 = 13.33;
/// The advance of a JetBrains Mono cell, 0.6 em.
pub(crate) const CELL_W: f32 = 8.0;
/// The height of a cell, from JetBrains Mono's ascent and descent.
pub(crate) const CELL_H: f32 = 18.0;
/// The baseline's distance from the top of a cell.
const BASELINE: f32 = 13.5;

/// How a run of text is drawn.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Pen {
    pub(crate) fg: Color,
    pub(crate) bg: Option<Color>,
    pub(crate) bold: bool,
}

impl Pen {
    pub(crate) fn fg(fg: Color) -> Self {
        Self {
            fg,
            bg: None,
            bold: false,
        }
    }

    pub(crate) fn on(self, bg: Color) -> Self {
        Self {
            bg: Some(bg),
            ..self
        }
    }

    pub(crate) fn bold(self) -> Self {
        Self { bold: true, ..self }
    }
}

/// A run of text and how to draw it.
pub(crate) type Span<'a> = (&'a str, Pen);

/// A grid of cells over a rectangle of the scene.
#[derive(Debug)]
pub(crate) struct Term<'a> {
    svg: &'a mut Svg,
    origin: (f32, f32),
    cols: usize,
    rows: usize,
}

impl<'a> Term<'a> {
    /// Lays a grid over `area`, starting at its top left corner.
    pub(crate) fn new(svg: &'a mut Svg, area: Rect) -> Self {
        // Both values are small and positive.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let (cols, rows) = (
            (area.w / CELL_W).floor().max(0.0) as usize,
            (area.h / CELL_H).floor().max(0.0) as usize,
        );
        Self {
            svg,
            origin: (area.x, area.y),
            cols,
            rows,
        }
    }

    pub(crate) fn cols(&self) -> usize {
        self.cols
    }

    pub(crate) fn rows(&self) -> usize {
        self.rows
    }

    /// Returns the rectangle covering `width` cells from `row`, `col`.
    #[allow(clippy::cast_precision_loss)]
    pub(crate) fn cells(&self, row: usize, col: usize, width: usize) -> Rect {
        Rect::new(
            self.origin.0 + col as f32 * CELL_W,
            self.origin.1 + row as f32 * CELL_H,
            width as f32 * CELL_W,
            CELL_H,
        )
    }

    /// Fills `width` cells from `row`, `col` with `bg`.
    pub(crate) fn fill(&mut self, row: usize, col: usize, width: usize, bg: Color) {
        if row >= self.rows || col >= self.cols {
            return;
        }
        let width = width.min(self.cols - col);
        let r = self.cells(row, col, width);
        self.svg.rect(r, bg);
    }

    /// Writes `text` from `row`, `col`, cut to fit the grid, and returns the
    /// column after it.
    pub(crate) fn print(&mut self, row: usize, col: usize, text: &str, pen: Pen) -> usize {
        if row >= self.rows || col >= self.cols {
            return col;
        }
        let room = self.cols - col;
        let text: String = text.chars().take(room).collect();
        let width = text.chars().count();
        if let Some(bg) = pen.bg {
            self.fill(row, col, width, bg);
        }
        let cell = self.cells(row, col, width);
        let mut style = TextStyle::new(FONT_SIZE, pen.fg);
        if pen.bold {
            style = style.bold();
        }
        self.svg.text(cell.x, cell.y + BASELINE, style, &text);
        col + width
    }

    /// Writes spans one after another from `row`, `col` and returns the
    /// column after the last.
    pub(crate) fn line(&mut self, row: usize, col: usize, spans: &[Span<'_>]) -> usize {
        spans
            .iter()
            .fold(col, |col, &(text, pen)| self.print(row, col, text, pen))
    }

    /// Writes `text` so that its last character is in the column before
    /// `end`.
    pub(crate) fn print_ending_at(&mut self, row: usize, end: usize, text: &str, pen: Pen) {
        let col = end.saturating_sub(text.chars().count());
        self.print(row, col, text, pen);
    }

    /// Fills a rectangle in scene coordinates, for marks smaller than a
    /// cell.
    pub(crate) fn square(&mut self, r: Rect, color: Color) {
        self.svg.rect(r, color);
    }

    /// Draws a vertical line through the middle of column `col`, from the
    /// middle of row `top` to the middle of row `bottom`, as `│` would.
    pub(crate) fn vline(&mut self, col: usize, top: usize, bottom: usize, color: Color) {
        let a = self.cells(top, col, 1);
        let b = self.cells(bottom, col, 1);
        let x = a.x + CELL_W / 2.0;
        self.svg
            .line((x, a.y + CELL_H / 2.0), (x, b.y + CELL_H / 2.0), color, 1.0);
    }

    /// Draws a block cursor.
    pub(crate) fn cursor(&mut self, row: usize, col: usize, color: Color) {
        self.fill(row, col, 1, color);
    }

    /// Draws a horizontal line through the middle of row `row`, across
    /// the cells from `left` to `right`, as a run of `─` would.
    pub(crate) fn hline(&mut self, row: usize, left: usize, right: usize, color: Color) {
        let a = self.cells(row, left, right.saturating_sub(left) + 1);
        let y = a.y + CELL_H / 2.0;
        self.svg.line((a.x, y), (a.right(), y), color, 1.0);
    }

    /// Fills a path in scene coordinates, for marks smaller than a cell.
    pub(crate) fn fill_path(&mut self, d: &str, color: Color) {
        if !d.is_empty() {
            self.svg.path(d, color, 1.0);
        }
    }

    /// Draws a box with rounded corners through the middle of the cells
    /// from `top`, `left` to `bottom`, `right`, as programs draw boxes with
    /// `╭─╮` characters.
    ///
    /// Labels interrupt the edges as btop draws its titles: `┐label┌` on
    /// the top edge and `┘label└` on the bottom one. A label that does not
    /// fit between the corners, or that would overlap a label given before
    /// it, is left out.
    #[allow(clippy::cast_precision_loss)]
    pub(crate) fn frame(
        &mut self,
        (top, left): (usize, usize),
        (bottom, right): (usize, usize),
        color: Color,
        labels: Labels<'_>,
    ) {
        let bottom = bottom.min(self.rows.saturating_sub(1));
        let right = right.min(self.cols.saturating_sub(1));
        if bottom <= top || right <= left + 2 {
            return;
        }
        let top_labels = fitting(labels.top, left, right);
        let bottom_labels = fitting(labels.bottom, left, right);

        let a = self.cells(top, left, 1);
        let b = self.cells(bottom, right, 1);
        let (x0, y0) = (a.x + CELL_W / 2.0, a.y + CELL_H / 2.0);
        let (x1, y1) = (b.x + CELL_W / 2.0, b.y + CELL_H / 2.0);
        let r = CELL_W / 2.0;
        let center = |col: usize| a.x + (col - left) as f32 * CELL_W + CELL_W / 2.0;
        let half = CELL_H / 2.0;

        // Clockwise from the bottom of the left edge. Each label on the top
        // edge turns the line down into its `┐` and starts it again from
        // its `┌`; the bottom edge, drawn right to left, turns up into each
        // label's `└` and starts again from its `┘`.
        let mut d = format!(
            "M{} {}V{}A{r} {r} 0 0 1 {} {}",
            Num(x0),
            Num(y1 - r),
            Num(y0 + r),
            Num(x0 + r),
            Num(y0),
            r = Num(r),
        );
        for label in &top_labels {
            let (open, close) = (label.col - 1, label.col + label.width());
            let _ = write!(
                d,
                "H{}V{}M{} {}V{}",
                Num(center(open)),
                Num(y0 + half),
                Num(center(close)),
                Num(y0 + half),
                Num(y0)
            );
        }
        let _ = write!(
            d,
            "H{xr}A{r} {r} 0 0 1 {x1} {yt}V{yb}A{r} {r} 0 0 1 {xr} {y1}",
            xr = Num(x1 - r),
            x1 = Num(x1),
            yt = Num(y0 + r),
            yb = Num(y1 - r),
            y1 = Num(y1),
            r = Num(r),
        );
        for label in bottom_labels.iter().rev() {
            let (open, close) = (label.col - 1, label.col + label.width());
            let _ = write!(
                d,
                "H{}V{}M{} {}V{}",
                Num(center(close)),
                Num(y1 - half),
                Num(center(open)),
                Num(y1 - half),
                Num(y1)
            );
        }
        let _ = write!(
            d,
            "H{}A{r} {r} 0 0 1 {} {}",
            Num(x0 + r),
            Num(x0),
            Num(y1 - r),
            r = Num(r),
        );
        self.svg.stroke_path(&d, color, 1.0);

        for label in &top_labels {
            self.line(top, label.col, &label.spans);
        }
        for label in &bottom_labels {
            self.line(bottom, label.col, &label.spans);
        }
    }
}

/// Labels cut into the top and bottom edges of a [`Term::frame`].
#[derive(Debug, Default)]
pub(crate) struct Labels<'a> {
    pub(crate) top: Vec<Label<'a>>,
    pub(crate) bottom: Vec<Label<'a>>,
}

/// A run of spans on the edge of a box, starting at column `col`.
#[derive(Debug, Clone)]
pub(crate) struct Label<'a> {
    pub(crate) col: usize,
    pub(crate) spans: Vec<Span<'a>>,
}

impl Label<'_> {
    /// Returns the label's width in cells.
    pub(crate) fn width(&self) -> usize {
        self.spans
            .iter()
            .map(|(text, _)| text.chars().count())
            .sum()
    }
}

/// Places labels one after another from column `col`, with their brackets
/// touching, as btop places a box's titles: `┐cpu┌┐menu┌`.
pub(crate) fn from_left(mut col: usize, labels: Vec<Vec<Span<'_>>>) -> Vec<Label<'_>> {
    labels
        .into_iter()
        .map(|spans| {
            let label = Label { col, spans };
            col += label.width() + 2;
            label
        })
        .collect()
}

/// Places labels one after another so that the last ends in the column
/// before `end`.
pub(crate) fn from_right<'a>(mut end: usize, labels: Vec<Vec<Span<'a>>>) -> Vec<Label<'a>> {
    let mut placed: Vec<Label<'a>> = labels
        .into_iter()
        .rev()
        .map_while(|spans| {
            let mut label = Label { col: 0, spans };
            label.col = end.checked_sub(label.width())?;
            end = label.col.checked_sub(2)?;
            Some(label)
        })
        .collect();
    placed.reverse();
    placed
}

/// Returns the labels whose brackets fit between the corners at `left` and
/// `right`, sorted from left to right. Labels are taken in the order given,
/// and one that would overlap a label taken before it is left out.
fn fitting<'a>(labels: Vec<Label<'a>>, left: usize, right: usize) -> Vec<Label<'a>> {
    // Each label's cells from its opening bracket to its closing one.
    let span = |label: &Label<'_>| (label.col - 1, label.col + label.width());
    let mut taken: Vec<Label<'a>> = Vec::new();
    for label in labels {
        if label.width() == 0 || label.col < left + 2 || label.col + label.width() >= right {
            continue;
        }
        let (open, close) = span(&label);
        if taken.iter().all(|other| {
            let (a, b) = span(other);
            close < a || b < open
        }) {
            taken.push(label);
        }
    }
    taken.sort_by_key(|label| label.col);
    taken
}
