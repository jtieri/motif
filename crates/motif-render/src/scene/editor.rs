//! Neovim in kitty, colored as `mini.base16` colors it from the palette's
//! base16 slots (`nvim-base16.lua.tmpl`), with LazyVim's tab line and
//! lualine status line.

use motif_core::Color;

use super::highlight::{self, Group};
use super::term::{Pen, Term};
use crate::colors::Colors;
use crate::geom::Rect;
use crate::sample;
use crate::svg::Svg;

/// The width of the sign column, the line numbers and the space after.
const GUTTER: usize = 6;

/// nvim-web-devicons' color for Rust files, which no theme changes.
const RUST_ICON: Color = Color::new(0xde, 0xa5, 0x84);

pub(crate) fn draw(svg: &mut Svg, c: &Colors, body: Rect) {
    svg.comment("editor");
    let mut t = Term::new(svg, body);
    let rows = t.rows();
    if rows < 4 {
        return;
    }
    tab_line(&mut t, c);
    code(&mut t, c, rows - 3);
    status_line(&mut t, c, rows - 2);
}

/// Draws bufferline's tabs, the current buffer first.
fn tab_line(t: &mut Term<'_>, c: &Colors) {
    let b = |n| c.base16(n);
    t.fill(0, 0, t.cols(), b(0x01));
    let col = t.line(
        0,
        0,
        &[
            (" \u{e7a8} ", Pen::fg(RUST_ICON).on(b(0x00))),
            (
                sample::CODE_FILE.rsplit('/').next().unwrap_or_default(),
                Pen::fg(b(0x05)).on(b(0x00)).bold(),
            ),
            ("  ", Pen::fg(b(0x05)).on(b(0x00))),
        ],
    );
    t.line(
        0,
        col,
        &[
            (" \u{e7a8} ", Pen::fg(b(0x03))),
            (sample::OTHER_BUFFER, Pen::fg(b(0x03))),
        ],
    );
}

/// Draws the code below the tab line, with relative line numbers as
/// LazyVim sets them.
fn code(t: &mut Term<'_>, c: &Colors, code_rows: usize) {
    let b = |n| c.base16(n);
    let cols = t.cols();
    let lines: Vec<&str> = sample::CODE.lines().collect();
    for row in 0..code_rows {
        let screen_row = row + 1;
        let number = row + 1;
        t.fill(screen_row, 0, GUTTER, b(0x01));
        if number == sample::CURSOR_LINE {
            t.fill(screen_row, GUTTER, cols - GUTTER, b(0x01));
            t.print(screen_row, 1, &format!("{number:>3} "), Pen::fg(b(0x04)));
        } else if row < lines.len() {
            let distance = number.abs_diff(sample::CURSOR_LINE);
            t.print(screen_row, 1, &format!("{distance:>4}"), Pen::fg(b(0x03)));
        } else {
            t.print(screen_row, 1, "~", Pen::fg(b(0x03)));
        }
        let Some(text) = lines.get(row) else { continue };
        let mut col = GUTTER;
        for (group, run) in highlight::line(text) {
            let fg = match group {
                Group::Normal => b(0x05),
                Group::Comment => b(0x03),
                Group::Keyword => b(0x0e),
                Group::Function => b(0x0d),
                Group::Macro => b(0x08),
                Group::Type => b(0x0a),
                Group::String => b(0x0b),
                Group::Number => b(0x09),
                Group::Delimiter => b(0x0f),
            };
            col = t.print(screen_row, col, run, Pen::fg(fg));
        }
        if number == sample::CURSOR_LINE {
            t.cursor(screen_row, GUTTER + 4, c.cursor);
        }
    }
}

/// Draws lualine with LazyVim's sections and powerline separators.
fn status_line(t: &mut Term<'_>, c: &Colors, status: usize) {
    let b = |n| c.base16(n);
    let cols = t.cols();
    t.fill(status, 0, cols, b(0x01));
    let mode = Pen::fg(b(0x00)).on(b(0x0d)).bold();
    let col = t.line(
        status,
        0,
        &[
            (" NORMAL ", mode),
            ("\u{e0b0}", Pen::fg(b(0x0d)).on(b(0x02))),
            (" \u{e725} main ", Pen::fg(b(0x05)).on(b(0x02))),
            ("\u{e0b0}", Pen::fg(b(0x02)).on(b(0x01))),
        ],
    );
    let (dir, file) = sample::CODE_FILE
        .rsplit_once('/')
        .unwrap_or(("", sample::CODE_FILE));
    t.line(
        status,
        col,
        &[
            (" \u{e7a8} ", Pen::fg(RUST_ICON).on(b(0x01))),
            (&format!("{dir}/"), Pen::fg(b(0x04)).on(b(0x01))),
            (file, Pen::fg(b(0x05)).on(b(0x01)).bold()),
        ],
    );
    let clock = " \u{f43a} 13:31 ";
    let position = format!(" {:>2}:5  ", sample::CURSOR_LINE);
    let right = clock.chars().count() + position.chars().count() + 1;
    let col = cols.saturating_sub(right);
    t.line(
        status,
        col,
        &[
            ("\u{e0b2}", Pen::fg(b(0x02)).on(b(0x01))),
            (&position, Pen::fg(b(0x05)).on(b(0x02))),
            ("\u{e0b2}", Pen::fg(b(0x0d)).on(b(0x02))),
            (clock, mode),
        ],
    );
}
