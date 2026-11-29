//! ncmpcpp in kitty, as the dotfiles' `ncmpcpp/config` sets it up: the
//! alternative header, the playlist in columns and the progress bar.
//!
//! ncmpcpp's colors are terminal color names, which kitty draws in the
//! palette's terminal colors.

use motif_core::Color;

use super::term::{Pen, Term};
use crate::colors::Colors;
use crate::geom::Rect;
use crate::sample::{self, Song};
use crate::svg::Svg;

/// The rows above the songs: two of header, a separator, the playlist's
/// title, a line, the column titles and a line.
const SONGS_TOP: usize = 7;
/// The rows below the songs: the progress bar and the status bar.
const BOTTOM_ROWS: usize = 2;

/// The colors the config names, as kitty draws them.
struct Theme {
    header: Color,
    volume: Color,
    flags: Color,
    separator: Color,
    main: Color,
    progress: Color,
    /// The colors of the header formats' `$4` (yellow) and `$7` (cyan).
    yellow: Color,
    cyan: Color,
    /// The column colors of the default `song_columns_list_format`.
    columns: [Color; 5],
}

impl Theme {
    fn new(c: &Colors) -> Self {
        let [_, _, green, yellow, blue, magenta, cyan, white, ..] = c.ansi;
        Self {
            header: blue,
            volume: magenta,
            flags: magenta,
            separator: blue,
            main: blue,
            progress: magenta,
            yellow,
            cyan,
            columns: [blue, green, white, cyan, magenta],
        }
    }
}

/// A column of the playlist.
struct Column {
    title: &'static str,
    width: Width,
    value: fn(&Song) -> &str,
}

/// A column's width: a share of what the fixed columns leave, or a number
/// of cells.
#[derive(Clone, Copy)]
enum Width {
    Percent(usize),
    Fixed(usize),
}

/// The default `song_columns_list_format`, which the config keeps:
/// `(20)[]{a} (6f)[green]{NE} (50)[white]{t|f:Title} (20)[cyan]{b} (7f)[magenta]{l}`.
const COLUMNS: [Column; 5] = [
    Column {
        title: "Artist",
        width: Width::Percent(20),
        value: |s| s.artist,
    },
    Column {
        title: "Track",
        width: Width::Fixed(6),
        value: |s| s.track,
    },
    Column {
        title: "Title",
        width: Width::Percent(50),
        value: |s| s.title,
    },
    Column {
        title: "Album",
        width: Width::Percent(20),
        value: |s| s.album,
    },
    Column {
        title: "Time",
        width: Width::Fixed(7),
        value: |s| s.time,
    },
];

pub(crate) fn draw(svg: &mut Svg, c: &Colors, body: Rect) {
    svg.comment("player");
    let mut t = Term::new(svg, body);
    let (rows, cols) = (t.rows(), t.cols());
    if rows < SONGS_TOP + BOTTOM_ROWS || cols < 50 {
        return;
    }
    let th = Theme::new(c);
    header(&mut t, &th);
    t.hline(2, 0, cols - 1, th.separator);

    let title = playlist_title(sample::PLAYLIST);
    let col = cols.saturating_sub(title.chars().count()) / 2;
    t.print(3, col, &title, Pen::fg(th.header));
    t.hline(4, 0, cols - 1, th.main);
    songs(&mut t, &th);
    progress(&mut t, &th);
}

/// Draws the alternative header: the time and state on the left, the song
/// in the middle as the two header line formats give it, and the volume
/// and flags on the right.
fn header(t: &mut Term<'_>, th: &Theme) {
    let cols = t.cols();
    let song = sample::PLAYLIST[sample::PLAYING];
    let (elapsed, _) = sample::ELAPSED;
    let header = Pen::fg(th.header);

    let time = format!("{elapsed}/{} ({} kbps)", song.time, sample::BITRATE);
    t.print(0, 0, &time, header);
    t.print(1, 0, "[playing]", header);

    // `$b{%t}$/b`, then `{$4$b%a$/b$9}{ - $7%b$9}{ ($4%y$9)}`.
    let centered = |width: usize| cols.saturating_sub(width) / 2;
    t.print(
        0,
        centered(song.title.chars().count()),
        song.title,
        header.bold(),
    );
    let spans = [
        (song.artist, Pen::fg(th.yellow).bold()),
        (" - ", header),
        (song.album, Pen::fg(th.cyan)),
        (" (", header),
        (song.year, Pen::fg(th.yellow)),
        (")", header),
    ];
    let width = spans.iter().map(|(s, _)| s.chars().count()).sum();
    t.line(1, centered(width), &spans);

    let volume = format!("Vol: {}%", sample::VOLUME);
    t.print_ending_at(0, cols, &volume, Pen::fg(th.volume));
    t.print_ending_at(1, cols, sample::PLAYER_FLAGS, Pen::fg(th.flags).bold());
}

/// Draws the column titles and as many songs as fit, the song playing in
/// bold. There is no cursor: ncmpcpp hides it after a few seconds without
/// input.
fn songs(t: &mut Term<'_>, th: &Theme) {
    let cols = t.cols();
    let widths = column_widths(cols);
    let mut col = 0;
    for (column, width) in COLUMNS.iter().zip(widths) {
        t.print(SONGS_TOP - 2, col, column.title, Pen::fg(th.main));
        col += width;
    }
    t.hline(SONGS_TOP - 1, 0, cols - 1, th.main);

    let rows = t.rows() - BOTTOM_ROWS - SONGS_TOP;
    for (i, song) in sample::PLAYLIST.iter().take(rows).enumerate() {
        let row = SONGS_TOP + i;
        let mut col = 0;
        for ((column, width), color) in COLUMNS.iter().zip(widths).zip(th.columns) {
            let text: String = (column.value)(song)
                .chars()
                .take(width.saturating_sub(1))
                .collect();
            let pen = if i == sample::PLAYING {
                Pen::fg(color).bold()
            } else {
                Pen::fg(color)
            };
            t.print(row, col, &text, pen);
            col += width;
        }
    }
}

/// Returns the widths of [`COLUMNS`] in `cols` cells. The percentages
/// share out what the fixed columns leave in proportion, as ncmpcpp
/// stretches them to fill the line.
fn column_widths(cols: usize) -> [usize; 5] {
    let fixed: usize = COLUMNS
        .iter()
        .map(|c| match c.width {
            Width::Fixed(n) => n,
            Width::Percent(_) => 0,
        })
        .sum();
    let percent: usize = COLUMNS
        .iter()
        .map(|c| match c.width {
            Width::Percent(p) => p,
            Width::Fixed(_) => 0,
        })
        .sum();
    let flexible = cols.saturating_sub(fixed);
    COLUMNS.each_ref().map(|c| match c.width {
        Width::Fixed(n) => n,
        Width::Percent(p) => flexible * p / percent,
    })
}

/// Draws `progressbar_look = ->`: the part played as a line ending in an
/// arrow, and nothing for the rest.
fn progress(t: &mut Term<'_>, th: &Theme) {
    let (rows, cols) = (t.rows(), t.cols());
    let (_, fraction) = sample::ELAPSED;
    // The width is at most a few hundred cells.
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    let played = ((cols as f32 * fraction).round() as usize).max(1);
    let bar = format!("{}>", "-".repeat(played - 1));
    t.print(rows - BOTTOM_ROWS, 0, &bar, Pen::fg(th.progress).bold());
}

/// Returns the playlist's title as ncmpcpp writes it, such as
/// `Playlist (22 items, length: 1 hour, 41 minutes, 31 seconds)`.
fn playlist_title(songs: &[Song]) -> String {
    let total: u32 = songs.iter().map(|s| seconds(s.time)).sum();
    let units = [
        (total / 86_400, "day"),
        (total / 3600 % 24, "hour"),
        (total / 60 % 60, "minute"),
        (total % 60, "second"),
    ];
    let length: Vec<String> = units
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|&(n, unit)| format!("{n} {unit}{}", if n == 1 { "" } else { "s" }))
        .collect();
    format!(
        "Playlist ({} items, length: {})",
        songs.len(),
        length.join(", ")
    )
}

/// Returns the seconds in a time written as `m:ss`, or 0 if it is not one.
fn seconds(time: &str) -> u32 {
    let Some((m, s)) = time.split_once(':') else {
        return 0;
    };
    m.parse::<u32>().unwrap_or(0) * 60 + s.parse::<u32>().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_the_playlist_length_as_ncmpcpp_does() {
        let song = |time| Song {
            time,
            ..sample::PLAYLIST[0]
        };
        assert_eq!(
            playlist_title(&[song("59:00"), song("2:01")]),
            "Playlist (2 items, length: 1 hour, 1 minute, 1 second)"
        );
        assert_eq!(
            playlist_title(&[song("3:00"), song("4:00")]),
            "Playlist (2 items, length: 7 minutes)"
        );
    }

    #[test]
    fn stretches_the_columns_to_the_line() {
        let widths = column_widths(93);
        assert_eq!(widths, [17, 6, 44, 17, 7]);
    }
}
