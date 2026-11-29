//! btop in kitty, laid out as btop lays out its cpu, mem, net and proc
//! boxes and colored as `btop.theme.tmpl` colors them.

use motif_core::Color;

use super::graph::{self, Area, Grow};
use super::term::{CELL_H, CELL_W, Label, Labels, Pen, Span, Term, from_left, from_right};
use crate::colors::{Colors, gradient, mix};
use crate::geom::Rect;
use crate::sample;
use crate::svg::Svg;

/// A btop gradient: its start, middle and end.
type Gradient = (Color, Color, Color);

/// The colors of btop's theme, from the palette roles `btop.theme.tmpl`
/// gives them.
struct Theme {
    main_fg: Color,
    title: Color,
    hi_fg: Color,
    inactive_fg: Color,
    graph_text: Color,
    meter_bg: Color,
    proc_misc: Color,
    cpu_box: Color,
    mem_box: Color,
    net_box: Color,
    proc_box: Color,
    div_line: Color,
    temp: Gradient,
    cpu: Gradient,
    free: Gradient,
    cached: Gradient,
    available: Gradient,
    used: Gradient,
    download: Gradient,
    upload: Gradient,
    process: Gradient,
}

impl Theme {
    fn new(c: &Colors) -> Self {
        let a = |n: usize| c.accents[n - 1];
        Self {
            main_fg: c.on_surface,
            title: c.on_surface,
            hi_fg: a(2),
            inactive_fg: c.outline,
            graph_text: a(9),
            meter_bg: c.high,
            proc_misc: a(9),
            cpu_box: a(1),
            mem_box: c.success,
            net_box: a(7),
            proc_box: a(2),
            div_line: c.on_surface_dim,
            temp: (c.success, c.warning, c.error),
            cpu: (c.tertiary, a(5), a(3)),
            free: (a(1), a(3), a(2)),
            cached: (a(5), a(2), a(3)),
            available: (a(6), a(7), c.error),
            used: (c.success, c.tertiary, a(4)),
            download: (a(6), a(7), c.error),
            upload: (c.success, c.tertiary, a(4)),
            process: (a(5), a(3), a(1)),
        }
    }

    fn text(&self) -> Pen {
        Pen::fg(self.main_fg)
    }

    /// A box title: bold, in the title color.
    fn title<'a>(&self, text: &'a str) -> Vec<Span<'a>> {
        vec![(text, Pen::fg(self.title).bold())]
    }

    /// A box title whose first part is the key that toggles it.
    fn key<'a>(&self, key: &'a str, rest: &'a str) -> Vec<Span<'a>> {
        vec![
            (key, Pen::fg(self.hi_fg).bold()),
            (rest, Pen::fg(self.title).bold()),
        ]
    }

    /// A key hint for an action that has nothing to act on yet.
    fn hint<'a>(&self, key: &'a str, rest: &'a str) -> Vec<Span<'a>> {
        vec![
            (key, Pen::fg(self.hi_fg).bold()),
            (rest, Pen::fg(self.inactive_fg)),
        ]
    }
}

/// The cells a box covers, its edges included.
#[derive(Debug, Clone, Copy)]
struct Bounds {
    top: usize,
    left: usize,
    bottom: usize,
    right: usize,
}

impl Bounds {
    fn inner_rows(self) -> usize {
        self.bottom.saturating_sub(self.top + 1)
    }

    fn inner_cols(self) -> usize {
        self.right.saturating_sub(self.left + 1)
    }
}

pub(crate) fn draw(svg: &mut Svg, c: &Colors, body: Rect) {
    svg.comment("btop");
    let mut t = Term::new(svg, body);
    let (rows, cols) = (t.rows(), t.cols());
    if rows < 8 || cols < 60 {
        return;
    }
    let th = Theme::new(c);

    // btop's proportions: the cpu box takes 32% of the height, at least 8
    // rows; mem takes 45% of the width below it and 60% of the height left,
    // net the rest, and proc the right side.
    let cpu_h = (rows * 32).div_ceil(100).max(8);
    cpu_box(
        &mut t,
        &th,
        Bounds {
            top: 0,
            left: 0,
            bottom: cpu_h - 1,
            right: cols - 1,
        },
    );
    let rest = rows - cpu_h;
    if rest < 6 {
        return;
    }
    let mem_w = cols * 45 / 100;
    let mem_h = rest * 6 / 10;
    mem_box(
        &mut t,
        &th,
        Bounds {
            top: cpu_h,
            left: 0,
            bottom: cpu_h + mem_h - 1,
            right: mem_w - 1,
        },
    );
    if rest - mem_h >= 3 {
        net_box(
            &mut t,
            &th,
            Bounds {
                top: cpu_h + mem_h,
                left: 0,
                bottom: rows - 1,
                right: mem_w - 1,
            },
        );
    }
    proc_box(
        &mut t,
        &th,
        Bounds {
            top: cpu_h,
            left: mem_w,
            bottom: rows - 1,
            right: cols - 1,
        },
    );
}

/// The cpu box: the usage graph, split and mirrored, and a box of
/// per-core figures on the right.
fn cpu_box(t: &mut Term<'_>, th: &Theme, b: Bounds) {
    let mut top = from_left(
        b.left + 3,
        vec![
            th.key("¹", "cpu"),
            th.key("m", "enu"),
            th.key("p", "reset *"),
        ],
    );
    let clock = sample::CLOCK;
    top.push(Label {
        col: (b.left + b.right + 1 - clock.chars().count()) / 2,
        spans: th.title(clock),
    });
    top.extend(from_right(
        b.right - 2,
        vec![vec![
            ("-", Pen::fg(th.hi_fg).bold()),
            (" 2000ms ", Pen::fg(th.title).bold()),
            ("+", Pen::fg(th.hi_fg).bold()),
        ]],
    ));
    t.frame(
        (b.top, b.left),
        (b.bottom, b.right),
        th.cpu_box,
        Labels {
            top,
            bottom: Vec::new(),
        },
    );

    let rows = b.inner_rows();
    let cores = sample::CPU_CORES.len();
    // Two rows of the inner box go to the total and the load average, the
    // rest to the cores, each 12 cells wide with a line between columns.
    let core_rows = rows.saturating_sub(4).max(1);
    let core_cols = cores.div_ceil(core_rows);
    let info_w = core_cols * 13 + 1;
    let info = Bounds {
        top: b.top + 1,
        left: b.right.saturating_sub(info_w),
        bottom: b.bottom - 1,
        right: b.right - 1,
    };
    let has_info = rows >= 3 && info.left > b.left + 20;
    let graph_right = if has_info { info.left - 1 } else { b.right };
    let graph = Area {
        top: b.top + 1,
        left: b.left + 1,
        rows,
        cols: graph_right - b.left - 1,
    };
    cpu_graph(t, th, graph);
    t.print(
        b.bottom - 1,
        b.left + 2,
        sample::UPTIME,
        Pen::fg(th.graph_text),
    );
    if has_info {
        cpu_info(t, th, info, core_rows);
    }
}

/// Draws the usage graph growing up from the middle, and below it the
/// same history growing down, as `cpu_invert_lower` draws it.
fn cpu_graph(t: &mut Term<'_>, th: &Theme, area: Area) {
    let history = |i: usize| sample::CPU_HISTORY[i % sample::CPU_HISTORY.len()];
    let upper = area.rows.div_ceil(2);
    let color = |h| gradient(th.cpu.0, th.cpu.1, th.cpu.2, h);
    graph::braille(
        t,
        Area {
            rows: upper,
            ..area
        },
        Grow::Up,
        history,
        color,
    );
    graph::braille(
        t,
        Area {
            top: area.top + upper,
            rows: area.rows - upper,
            ..area
        },
        Grow::Down,
        history,
        color,
    );
}

/// Draws the box with the processor's name and clock, the total and each
/// core's usage and temperature, and the load average.
fn cpu_info(t: &mut Term<'_>, th: &Theme, b: Bounds, core_rows: usize) {
    let (name, clock) = sample::CPU_NAME;
    let mut top = from_left(b.left + 2, vec![th.title(name)]);
    top.extend(from_right(b.right - 1, vec![th.title(clock)]));
    t.frame(
        (b.top, b.left),
        (b.bottom, b.right),
        th.div_line,
        Labels {
            top,
            bottom: Vec::new(),
        },
    );

    let (x0, w) = (b.left + 1, b.inner_cols());
    let usage_pen = |v: f32| Pen::fg(gradient(th.cpu.0, th.cpu.1, th.cpu.2, v));
    let temp_pen = |degrees: u32| {
        // Temperatures are colored from 0 to 100 degrees.
        #[allow(clippy::cast_precision_loss)]
        let share = degrees.min(100) as f32 / 100.0;
        Pen::fg(gradient(th.temp.0, th.temp.1, th.temp.2, share))
    };

    let mut row = b.top + 1;
    let (total, total_temp) = sample::CPU_TOTAL;
    let col = t.print(row, x0, "CPU ", th.text().bold());
    let meter_w = w.saturating_sub(4 + 5 + 6);
    meter(t, th, row, col, meter_w, total, th.cpu);
    let col = t.print(
        row,
        col + meter_w,
        &format!("{:>5}", percent(total)),
        usage_pen(total),
    );
    t.print(
        row,
        col,
        &format!("{:>6}", celsius(total_temp)),
        temp_pen(total_temp),
    );

    row += 1;
    let bottom = (row + core_rows).min(b.bottom - 1);
    for (i, &(usage, degrees)) in sample::CPU_CORES.iter().enumerate() {
        let (line, column) = (row + i % core_rows, i / core_rows);
        if line >= bottom {
            continue;
        }
        let x = x0 + column * 13;
        if x + 12 > b.right {
            break;
        }
        let col = t.print(line, x, &format!("C{i}"), th.text());
        let col = t.print(
            line,
            col,
            &format!("{:>5}", percent(usage)),
            usage_pen(usage),
        );
        t.print(
            line,
            col,
            &format!(" {}", celsius(degrees)),
            temp_pen(degrees),
        );
        if column > 0 && i % core_rows == 0 {
            divider(t, x - 1, row, bottom - 1, th.div_line);
        }
    }

    if bottom < b.bottom {
        let load = format!("Load avg: {}", sample::LOAD_AVERAGE);
        t.print_ending_at(b.bottom - 1, b.right, &load, th.text());
    }
}

/// The mem box: memory on the left and disks on the right.
fn mem_box(t: &mut Term<'_>, th: &Theme, b: Bounds) {
    let divider_col = b.left + 1 + b.inner_cols() / 2;
    let mut top = from_left(b.left + 3, vec![th.key("²", "mem")]);
    top.extend(from_left(divider_col + 2, vec![th.title("disks")]));
    top.extend(from_right(b.right - 2, vec![th.key("i", "o")]));
    t.frame(
        (b.top, b.left),
        (b.bottom, b.right),
        th.mem_box,
        Labels {
            top,
            bottom: Vec::new(),
        },
    );
    t.vline(divider_col, b.top, b.bottom, th.div_line);
    memory(t, th, b, divider_col);
    disks(t, th, b, divider_col);
}

/// Draws each memory figure with a one-row graph of its share, as
/// `mem_graphs` draws them, as far as the rows go.
fn memory(t: &mut Term<'_>, th: &Theme, b: Bounds, end: usize) {
    let x0 = b.left + 1;
    let gradients = [th.used, th.available, th.cached, th.free];
    let mut row = b.top + 1;
    for (i, &(label, value, share)) in sample::MEMORY.iter().enumerate() {
        let graph = i.checked_sub(1).and_then(|g| gradients.get(g));
        let need = if graph.is_some() { 2 } else { 1 };
        if row + need > b.bottom {
            break;
        }
        t.print(row, x0, label, th.text());
        t.print_ending_at(row, end, value, th.text());
        if let Some(&(start, mid, stop)) = graph {
            let color = gradient(start, mid, stop, share);
            let area = Area {
                top: row + 1,
                left: x0,
                rows: 1,
                cols: (end - x0).saturating_sub(5),
            };
            graph::braille(t, area, Grow::Up, |_| share, |_| color);
            t.print_ending_at(row + 1, end, &percent(share), th.text());
        }
        row += need;
    }
}

/// Draws each disk's size and a meter of the space used.
fn disks(t: &mut Term<'_>, th: &Theme, b: Bounds, divider_col: usize) {
    let (x0, end) = (divider_col + 1, b.right);
    let w = end - x0;
    for (i, &(name, size, used, share)) in sample::DISKS.iter().enumerate() {
        let row = b.top + 1 + 2 * i;
        if row + 2 > b.bottom {
            break;
        }
        t.print(row, x0, name, th.text());
        t.print_ending_at(row, end, size, th.text());
        let col = t.print(
            row + 1,
            x0,
            &format!("Used:{:>4} ", percent(share)),
            th.text(),
        );
        // The amount used goes after the meter when there is room for both.
        let room = end - col;
        let amount = used.chars().count() + 1;
        let meter_w = if room >= amount + 4 {
            room - amount
        } else {
            room
        };
        meter(t, th, row + 1, col, meter_w.min(w), share, th.used);
        if meter_w < room {
            t.print_ending_at(row + 1, end, used, th.text());
        }
    }
}

/// The net box: download and upload graphs, and their figures in a box on
/// the right.
fn net_box(t: &mut Term<'_>, th: &Theme, b: Bounds) {
    let mut top = from_left(b.left + 3, vec![th.key("³", "net")]);
    top.extend(from_right(
        b.right - 2,
        vec![
            th.key("s", "ync"),
            th.key("a", "uto"),
            th.key("z", "ero"),
            vec![
                ("<b", Pen::fg(th.hi_fg).bold()),
                (" eth0 ", Pen::fg(th.title).bold()),
                ("n>", Pen::fg(th.hi_fg).bold()),
            ],
        ],
    ));
    t.frame(
        (b.top, b.left),
        (b.bottom, b.right),
        th.net_box,
        Labels {
            top,
            bottom: Vec::new(),
        },
    );

    let speeds = Bounds {
        top: b.top + 1,
        left: b.right.saturating_sub(27),
        bottom: b.bottom - 1,
        right: b.right - 1,
    };
    let has_speeds = speeds.bottom >= speeds.top + 2 && speeds.left > b.left + 8;
    let graph_right = if has_speeds { speeds.left } else { b.right };

    let rows = b.inner_rows();
    let (down, up) = sample::NET_HISTORY;
    let upper = rows.div_ceil(2);
    let area = Area {
        top: b.top + 1,
        left: b.left + 1,
        rows: upper,
        cols: graph_right - b.left - 1,
    };
    let (d, u) = (th.download, th.upload);
    graph::braille(
        t,
        area,
        Grow::Up,
        |i| down[i % down.len()],
        |h| gradient(d.0, d.1, d.2, h),
    );
    let area = Area {
        top: area.top + upper,
        rows: rows - upper,
        ..area
    };
    graph::braille(
        t,
        area,
        Grow::Down,
        |i| up[i % up.len()],
        |h| gradient(u.0, u.1, u.2, h),
    );
    let scale = Pen::fg(th.graph_text);
    t.print(b.top + 1, b.left + 1, sample::NET_SCALE, scale);
    t.print(b.bottom - 1, b.left + 1, sample::NET_SCALE, scale);

    if has_speeds {
        speed_box(t, th, speeds);
    }
}

/// Draws the download figures from the top of the box and the upload ones
/// from the bottom, as many as fit.
fn speed_box(t: &mut Term<'_>, th: &Theme, b: Bounds) {
    t.frame(
        (b.top, b.left),
        (b.bottom, b.right),
        th.div_line,
        Labels {
            top: from_left(b.left + 2, vec![th.title("download")]),
            bottom: from_left(b.left + 2, vec![th.title("upload")]),
        },
    );
    let each = (b.inner_rows() / 2).min(sample::NET_DOWNLOAD.len());
    let line = |t: &mut Term<'_>, row: usize, arrow: &str, (label, value): (&str, &str)| {
        t.print(row, b.left + 1, &format!("{arrow} {label}"), th.text());
        t.print_ending_at(row, b.right, value, th.text());
    };
    for (i, &figure) in sample::NET_DOWNLOAD.iter().take(each).enumerate() {
        line(t, b.top + 1 + i, "▼", figure);
    }
    for (i, &figure) in sample::NET_UPLOAD.iter().take(each).enumerate() {
        line(t, b.bottom - each + i, "▲", figure);
    }
}

/// The proc box: the process list with its column header, and the key
/// hints along the bottom edge.
fn proc_box(t: &mut Term<'_>, th: &Theme, b: Bounds) {
    let mut top = from_left(b.left + 3, vec![th.key("⁴", "proc"), th.key("f", "ilter")]);
    top.extend(from_right(
        b.right - 2,
        vec![
            vec![
                ("per-", Pen::fg(th.title).bold()),
                ("c", Pen::fg(th.hi_fg).bold()),
                ("ore", Pen::fg(th.title).bold()),
            ],
            th.key("r", "everse"),
            vec![
                ("tr", Pen::fg(th.title).bold()),
                ("e", Pen::fg(th.hi_fg).bold()),
                ("e", Pen::fg(th.title).bold()),
            ],
            vec![
                ("<", Pen::fg(th.hi_fg).bold()),
                (" memory ", Pen::fg(th.title).bold()),
                (">", Pen::fg(th.hi_fg).bold()),
            ],
        ],
    ));
    // The count comes first, so that it stays when the hints run into it.
    let count = format!("0/{}", sample::PROCESS_COUNT);
    let mut bottom = from_right(b.right - 2, vec![th.title(&count)]);
    bottom.extend(from_left(
        b.left + 2,
        vec![
            vec![
                ("↑", Pen::fg(th.hi_fg).bold()),
                (" select ", Pen::fg(th.title).bold()),
                ("↓", Pen::fg(th.hi_fg).bold()),
            ],
            vec![
                ("info ", Pen::fg(th.inactive_fg)),
                ("↵", Pen::fg(th.hi_fg).bold()),
            ],
            th.hint("t", "erminate"),
            th.hint("k", "ill"),
            th.hint("s", "ignals"),
            th.hint("N", "ice"),
        ],
    ));
    t.frame(
        (b.top, b.left),
        (b.bottom, b.right),
        th.proc_box,
        Labels { top, bottom },
    );
    processes(t, th, b);
}

/// Draws the column header and as many processes as fit, faded toward the
/// bottom as `proc_gradient` fades them.
fn processes(t: &mut Term<'_>, th: &Theme, b: Bounds) {
    const PID: usize = 7;
    const PROGRAM: usize = 9;
    let x0 = b.left + 1;
    let end = b.right;
    // From the right: Cpu%, a mini graph of it when there is room, MemB and
    // User; Command takes what is left.
    let columns = |graph: bool| {
        let cpu = end - 5;
        let graph_col = if graph { cpu - 6 } else { cpu };
        let mem_end = graph_col - 1;
        let user = mem_end - 5 - 6;
        let command = x0 + PID + 1 + PROGRAM + 1;
        (
            graph_col,
            mem_end,
            user,
            command,
            user.saturating_sub(command + 1),
        )
    };
    if b.inner_cols() < 40 || b.inner_rows() < 2 {
        return;
    }
    let graph = columns(true).4 >= 12;
    let (graph_col, mem_end, user_col, command_col, command_w) = columns(graph);

    let header = Pen::fg(th.title).bold();
    let row = b.top + 1;
    t.print_ending_at(row, x0 + PID, "Pid:", header);
    t.print(row, x0 + PID + 1, "Program:", header);
    t.print(row, command_col, "Command:", header);
    t.print(row, user_col, "User:", header);
    t.print_ending_at(row, mem_end, "MemB", header);
    t.print_ending_at(row, end, "Cpu%", header);

    let rows = b.inner_rows() - 1;
    for (i, p) in sample::PROCESSES.iter().take(rows).enumerate() {
        let row = b.top + 2 + i;
        // How far down the list the row is, from 0 to just under 1.
        #[allow(clippy::cast_precision_loss)]
        let depth = i as f32 / rows as f32;
        let text = Pen::fg(mix(th.main_fg, th.inactive_fg, depth));
        let level = |percent: f32| {
            let v = percent.min(100.0) + 100.0 - depth * 100.0;
            let (start, mid, stop) = th.process;
            Pen::fg(if v < 100.0 {
                mix(th.inactive_fg, start, v / 100.0)
            } else {
                gradient(start, mid, stop, (v - 100.0) / 100.0)
            })
        };
        let program: String = p.program.chars().take(PROGRAM).collect();
        let command: String = p.command.chars().take(command_w).collect();
        t.print_ending_at(row, x0 + PID, &p.pid.to_string(), text);
        t.print(row, x0 + PID + 1, &program, level(p.cpu));
        t.print(row, command_col, &command, text);
        t.print(row, user_col, p.user, text);
        t.print_ending_at(row, mem_end, p.memory, level(p.memory_share * 100.0));
        if graph {
            let area = Area {
                top: row,
                left: graph_col,
                rows: 1,
                cols: 5,
            };
            let share = (p.cpu / 100.0).max(0.01);
            graph::braille(t, area, Grow::Up, |_| share, |_| th.proc_misc);
        }
        t.print_ending_at(row, end, &format!("{:.1}", p.cpu), level(p.cpu));
    }
}

/// Draws a btop meter of `width` cells: filled cells take their color from
/// the gradient at their place along the meter, the rest are `meter_bg`.
#[allow(clippy::cast_precision_loss)]
fn meter(
    t: &mut Term<'_>,
    th: &Theme,
    row: usize,
    col: usize,
    width: usize,
    fill: f32,
    (start, mid, end): Gradient,
) {
    let width = width.min(t.cols().saturating_sub(col));
    let filled = (fill * width as f32).round();
    for i in 0..width {
        let color = if (i as f32) < filled {
            gradient(start, mid, end, i as f32 / width.max(1) as f32)
        } else {
            th.meter_bg
        };
        // btop draws meters with "■", a square in the middle of the cell.
        let cell = t.cells(row, col + i, 1);
        let side = CELL_W - 2.0;
        t.square(
            Rect::new(cell.x + 1.0, cell.y + (CELL_H - side) / 2.0, side, side),
            color,
        );
    }
}

/// Draws a line down the middle of column `col` across whole rows, as a
/// column of `│` would.
fn divider(t: &mut Term<'_>, col: usize, top: usize, bottom: usize, color: Color) {
    let a = t.cells(top, col, 1);
    let b = t.cells(bottom, col, 1);
    t.square(
        Rect::new(a.x + CELL_W / 2.0 - 0.5, a.y, 1.0, b.bottom() - a.y),
        color,
    );
}

fn percent(fill: f32) -> String {
    format!("{}%", (fill * 100.0).round())
}

fn celsius(degrees: u32) -> String {
    format!("{degrees}°C")
}
