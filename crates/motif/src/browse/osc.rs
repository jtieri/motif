//! Retinting the terminal with OSC 4, 10, 11 and 12, and putting its colors
//! back.
//!
//! The terminal's own colors are asked for first. Only the colors it
//! answers for are changed, so that each can be put back exactly as it was;
//! a terminal that answers for none is left alone.

use std::fmt::Write as _;
use std::io::{self, Write};
use std::os::fd::BorrowedFd;
use std::time::{Duration, Instant};

use motif_core::{Color, Palette};

/// The most bytes of answers read before giving up on the rest.
const MAX_REPLY: usize = 64 * 1024;

/// A terminal color that can be changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Slot {
    /// One of the 16 ANSI colors.
    Ansi(u8),
    /// The default text color.
    Foreground,
    /// The default background.
    Background,
    /// The cursor.
    Cursor,
}

impl Slot {
    /// Every slot, in the order they are asked for.
    pub(super) fn all() -> impl Iterator<Item = Self> {
        (0..16)
            .map(Self::Ansi)
            .chain([Self::Foreground, Self::Background, Self::Cursor])
    }

    /// Writes the OSC parameters that name the slot, such as `4;1` or `11`.
    fn write_name(self, out: &mut String) {
        let _ = match self {
            Self::Ansi(n) => write!(out, "4;{n}"),
            Self::Foreground => write!(out, "10"),
            Self::Background => write!(out, "11"),
            Self::Cursor => write!(out, "12"),
        };
    }

    /// Returns the color a palette gives the slot, as the dotfiles' kitty
    /// template does.
    fn color_in(self, palette: &Palette) -> Option<Color> {
        match self {
            Self::Ansi(n) => palette.ansi.get(&format!("color{n}")),
            Self::Foreground => palette.palette.get("on_surface"),
            Self::Background => palette.palette.get("surface"),
            Self::Cursor => palette.ansi.get("cursor"),
        }
    }
}

/// The terminal's colors as it reported them, in its own notation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Originals {
    colors: Vec<(Slot, String)>,
}

impl Originals {
    /// Reports whether the terminal reported no color.
    pub(super) fn is_empty(&self) -> bool {
        self.colors.is_empty()
    }

    /// Returns the sequence that gives the reported slots the palette's
    /// colors.
    pub(super) fn retint(&self, palette: &Palette) -> String {
        let mut out = String::new();
        for &(slot, _) in &self.colors {
            if let Some(color) = slot.color_in(palette) {
                set(
                    &mut out,
                    slot,
                    &format!("rgb:{:02x}/{:02x}/{:02x}", color.r, color.g, color.b),
                );
            }
        }
        out
    }

    /// Returns the sequence that puts the reported colors back.
    pub(super) fn restore(&self) -> String {
        let mut out = String::new();
        for (slot, spec) in &self.colors {
            set(&mut out, *slot, spec);
        }
        out
    }
}

/// Appends the sequence that sets `slot` to `spec`.
fn set(out: &mut String, slot: Slot, spec: &str) {
    out.push_str("\x1b]");
    slot.write_name(out);
    out.push(';');
    out.push_str(spec);
    out.push_str("\x1b\\");
}

/// Returns the sequence that asks for every slot's color, followed by a
/// request for the terminal's attributes, which every terminal answers, so
/// that the end of the answers is known.
pub(super) fn query_sequence() -> String {
    let mut out = String::new();
    for slot in Slot::all() {
        out.push_str("\x1b]");
        slot.write_name(&mut out);
        out.push_str(";?\x1b\\");
    }
    out.push_str("\x1b[c");
    out
}

/// Asks the terminal for its colors through `out` and reads the answers
/// from `input`, waiting at most `timeout`. The terminal must be in raw
/// mode, and nothing else may read `input` meanwhile.
///
/// # Errors
///
/// Returns an error if writing, waiting or reading fails.
pub(super) fn query(
    input: BorrowedFd<'_>,
    out: &mut impl Write,
    timeout: Duration,
) -> io::Result<Originals> {
    out.write_all(query_sequence().as_bytes())?;
    out.flush()?;
    let deadline = Instant::now() + timeout;
    let mut replies = Vec::new();
    let mut buf = [0_u8; 1024];
    while replies.len() < MAX_REPLY {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        let timespec = rustix::event::Timespec::try_from(left).map_err(io::Error::other)?;
        let mut fds = [rustix::event::PollFd::new(
            &input,
            rustix::event::PollFlags::IN,
        )];
        match rustix::event::poll(&mut fds, Some(&timespec)) {
            Ok(0) => break,
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => continue,
            Err(err) => return Err(err.into()),
        }
        let n = rustix::io::read(input, &mut buf)?;
        if n == 0 {
            break;
        }
        replies.extend_from_slice(&buf[..n]);
        if let Some(originals) = parse(&replies) {
            return Ok(originals);
        }
    }
    Ok(Originals::default())
}

/// Reads the terminal's answers, or returns `None` if the answer to the
/// attributes request, which ends them, has not arrived yet.
pub(super) fn parse(replies: &[u8]) -> Option<Originals> {
    let mut colors = Vec::new();
    let mut rest = replies;
    loop {
        let start = rest.iter().position(|&b| b == 0x1b)?;
        rest = &rest[start..];
        match rest.get(1) {
            Some(b']') => {
                let body = &rest[2..];
                let (end, terminator) = osc_end(body)?;
                if let Some(color) = color_reply(&body[..end])
                    && !colors.iter().any(|(slot, _)| *slot == color.0)
                {
                    colors.push(color);
                }
                rest = &body[end + terminator..];
            }
            Some(b'[') => {
                let body = &rest[2..];
                let end = body.iter().position(|b| (0x40..=0x7e).contains(b))?;
                if body.first() == Some(&b'?') && body[end] == b'c' {
                    return Some(Originals { colors });
                }
                rest = &body[end + 1..];
            }
            Some(_) => rest = &rest[1..],
            None => return None,
        }
    }
}

/// Returns where an OSC body ends and the length of its terminator, BEL or
/// ESC `\`.
fn osc_end(body: &[u8]) -> Option<(usize, usize)> {
    body.iter().enumerate().find_map(|(i, &b)| match b {
        0x07 => Some((i, 1)),
        0x1b if body.get(i + 1) == Some(&b'\\') => Some((i, 2)),
        _ => None,
    })
}

/// Reads an answer such as `4;1;rgb:cccc/0000/0000` or `11;rgb:1e/1e/2e`.
fn color_reply(body: &[u8]) -> Option<(Slot, String)> {
    let body = std::str::from_utf8(body).ok()?;
    let (slot, spec) = if let Some(rest) = body.strip_prefix("4;") {
        let (n, spec) = rest.split_once(';')?;
        let n: u8 = n.parse().ok().filter(|n| *n < 16)?;
        (Slot::Ansi(n), spec)
    } else {
        let (code, spec) = body.split_once(';')?;
        let slot = match code {
            "10" => Slot::Foreground,
            "11" => Slot::Background,
            "12" => Slot::Cursor,
            _ => return None,
        };
        (slot, spec)
    };
    is_rgb_spec(spec).then(|| (slot, spec.to_owned()))
}

/// Reports whether `spec` is an X11 `rgb:` color with one to four hex
/// digits a channel, the only form written back to the terminal.
fn is_rgb_spec(spec: &str) -> bool {
    let Some(channels) = spec.strip_prefix("rgb:") else {
        return false;
    };
    let parts: Vec<&str> = channels.split('/').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| (1..=4).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_hexdigit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kitty_replies() -> Vec<u8> {
        let mut out = Vec::new();
        for n in 0..16 {
            out.extend(format!("\x1b]4;{n};rgb:{n:02x}{n:02x}/0000/ffff\x1b\\").bytes());
        }
        out.extend(b"\x1b]10;rgb:cdcd/d6d6/f4f4\x07");
        out.extend(b"\x1b]11;rgb:1e1e/1e1e/2e2e\x1b\\");
        out.extend(b"\x1b]12;rgb:f5f5/e0e0/dcdc\x1b\\");
        out.extend(b"\x1b[?62;c");
        out
    }

    #[test]
    fn asks_for_every_color_then_the_attributes() {
        let query = query_sequence();
        assert!(query.starts_with("\x1b]4;0;?\x1b\\\x1b]4;1;?\x1b\\"));
        assert!(query.ends_with("\x1b]10;?\x1b\\\x1b]11;?\x1b\\\x1b]12;?\x1b\\\x1b[c"));
        assert_eq!(query.matches(";?").count(), 19);
    }

    #[test]
    fn reads_the_answers_and_waits_for_the_last() {
        let replies = kitty_replies();
        assert_eq!(parse(&replies[..replies.len() - 3]), None);
        let originals = parse(&replies).unwrap();
        assert_eq!(originals.colors.len(), 19);
        assert_eq!(
            originals.colors[1],
            (Slot::Ansi(1), "rgb:0101/0000/ffff".to_owned())
        );
        assert_eq!(
            originals.colors[17],
            (Slot::Background, "rgb:1e1e/1e1e/2e2e".to_owned())
        );
    }

    #[test]
    fn a_terminal_that_answers_nothing_is_left_alone() {
        let originals = parse(b"\x1b[?1;2c").unwrap();
        assert!(originals.is_empty());
        assert_eq!(originals.restore(), "");
        let palette = super::super::app::tests::shown(motif_core::Mode::Dark).palette;
        assert_eq!(originals.retint(&palette), "");
    }

    #[test]
    fn skips_answers_it_cannot_write_back() {
        let replies = b"\x1b]4;1;rgb:ff/00/00\x07\x1b]4;2;#00ff00\x07\x1b]4;99;rgb:1/2/3\x07\
            \x1b]11;rgb:1/2/3;rgb:4/5/6\x07\x1b]4;3;rgb:12345/0/0\x07\x1b]4;1;rgb:0/0/0\x07\
            \x1b[0n\x1b[?6c";
        let originals = parse(replies).unwrap();
        assert_eq!(
            originals.colors,
            [(Slot::Ansi(1), "rgb:ff/00/00".to_owned())]
        );
    }

    #[test]
    fn retints_and_restores_only_the_colors_reported() {
        let originals =
            parse(b"\x1b]4;1;rgb:aaaa/0000/0000\x07\x1b]11;rgb:1/2/3\x07\x1b[?6c").unwrap();
        let palette = super::super::app::tests::shown(motif_core::Mode::Dark).palette;
        let red = palette.ansi.get("color1").unwrap();
        let surface = palette.palette.get("surface").unwrap();
        assert_eq!(
            originals.retint(&palette),
            format!(
                "\x1b]4;1;rgb:{:02x}/{:02x}/{:02x}\x1b\\\x1b]11;rgb:{:02x}/{:02x}/{:02x}\x1b\\",
                red.r, red.g, red.b, surface.r, surface.g, surface.b
            )
        );
        assert_eq!(
            originals.restore(),
            "\x1b]4;1;rgb:aaaa/0000/0000\x1b\\\x1b]11;rgb:1/2/3\x1b\\"
        );
    }
}
