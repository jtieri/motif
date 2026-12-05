//! What is drawn over the main screen: the help and the import dialog.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Padding, Paragraph, Wrap};

use super::KNOWN;
use crate::browse::dialog::{Confirm, Dialog};
use crate::browse::keys::{DIALOG_HELP, HELP};
use crate::browse::words;

/// The marks in the list, and what they mean.
const MARKS: &[(&str, &str)] = &[
    (
        KNOWN,
        "a well-known theme: motif knows its official versions for apps such as Neovim and Zed",
    ),
    (
        "?",
        "dark or light is not known until the theme is read, so the theme shows only when the \
         list shows every mode",
    ),
    ("…", "the theme is being read"),
    ("!", "the theme could not be read; select it to see why"),
];

/// The words the browser uses, and what they mean.
const TERMS: &[(&str, &str)] = &[
    (
        "Preview",
        "a picture of motif's own desktop wearing the theme's colors, over its first wallpaper",
    ),
    (
        "Author's picture",
        "the picture the theme's author included, often of their own desktop; some authors \
         include only a wallpaper",
    ),
    (
        "Official versions",
        "versions of a well-known theme its makers publish for other apps; motif uses their \
         names on import and makes its own versions for every other app",
    ),
    (
        "Readability",
        "how far apart two colors are in brightness (contrast). The WCAG accessibility \
         guideline asks for 4.5:1 for text and 3:1 for borders and icons",
    ),
    (
        "Tint",
        "while a theme is selected, this terminal shows its colors; t turns that off, and \
         quitting puts the terminal's own colors back",
    ),
];

/// The widest the help is drawn.
const HELP_WIDTH: u16 = 100;

/// Draws the help, scrolled by `scroll` lines, and returns how far it can
/// scroll.
pub(super) fn help(frame: &mut Frame<'_>, scroll: u16) -> u16 {
    let width = usize::from(inner_width(frame.area().width, HELP_WIDTH));
    let mut lines = vec![Line::from("Keys".bold())];
    let keys = HELP.iter().map(|(k, _)| k.len()).max().unwrap_or(0);
    for (key, what) in HELP {
        let first = vec![format!("  {key:keys$}  ").bold()];
        lines.extend(hanging(first, what, keys + 4, width));
    }
    lines.push(Line::default());
    lines.push(Line::from("Marks in the list".bold()));
    for (mark, meaning) in MARKS {
        lines.extend(hanging(
            vec![format!("  {mark}  ").bold()],
            meaning,
            5,
            width,
        ));
    }
    let mut section = |title: &'static str, entries: &[(&str, &str)]| {
        lines.push(Line::default());
        lines.push(Line::from(title.bold()));
        for (term, meaning) in entries {
            lines.push(Line::from(Span::raw(format!("  {term}")).bold()));
            lines.extend(hanging(vec![Span::raw("    ")], meaning, 4, width));
        }
    };
    section("Collections", words::COLLECTIONS);
    section("Words", TERMS);
    lines.push(Line::default());
    lines.push(Line::from(
        "j and k scroll this help; any other key closes it.".dim(),
    ));
    popup(frame, " Help ", lines, HELP_WIDTH, Scroll::By(scroll))
}

/// Returns `first` followed by `text` wrapped at `width`, with the lines
/// after the first indented by `indent` columns.
fn hanging(
    first: Vec<Span<'static>>,
    text: &str,
    indent: usize,
    width: usize,
) -> Vec<Line<'static>> {
    let room = width.saturating_sub(indent).max(10);
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        if !current.is_empty() && current.chars().count() + 1 + word.chars().count() > room {
            lines.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(word);
    }
    lines.push(current);
    let mut first = Some(first);
    lines
        .into_iter()
        .map(|line| {
            let mut spans = first
                .take()
                .unwrap_or_else(|| vec![Span::raw(" ".repeat(indent))]);
            spans.push(Span::raw(line));
            Line::from(spans)
        })
        .collect()
}

/// Returns the width of a popup at most `max` wide in a window `window`
/// wide.
fn outer_width(window: u16, max: u16) -> u16 {
    max.min(window.saturating_sub(4)).max(20).min(window)
}

/// Returns the width of the text in a popup at most `max` wide.
fn inner_width(window: u16, max: u16) -> u16 {
    outer_width(window, max).saturating_sub(4).max(1)
}

/// Draws the import dialog.
pub(super) fn dialog(frame: &mut Frame<'_>, dialog: &Dialog) {
    let (title, lines) = match dialog {
        Dialog::Preparing { name } => (
            format!(" Import {name} "),
            vec![
                Line::from("Downloading the whole theme to see its wallpapers…"),
                Line::default(),
                Line::from("Esc cancels.".dim()),
            ],
        ),
        Dialog::Confirm(confirm) => {
            let (lines, cursor) = confirm_lines(confirm);
            let title = format!(" Import {} ", confirm.name);
            popup(frame, &title, lines, 90, Scroll::Keep(cursor));
            return;
        }
        Dialog::Working { name } => (
            format!(" Import {name} "),
            vec![Line::from("Writing the palette and wallpapers…")],
        ),
        Dialog::Done { lines } => {
            let mut out: Vec<Line<'static>> = lines.iter().map(|l| Line::from(l.clone())).collect();
            out.push(Line::default());
            out.push(Line::from("Any key closes this.".dim()));
            (" Imported ".to_owned(), out)
        }
        Dialog::Failed { message } => (
            " Import failed ".to_owned(),
            vec![
                Line::from(message.clone().red()),
                Line::default(),
                Line::from("Any key closes this.".dim()),
            ],
        ),
    };
    popup(frame, &title, lines, 90, Scroll::By(0));
}

/// Returns the lines of the import confirmation, and the line the
/// wallpaper under the cursor is on.
fn confirm_lines(confirm: &Confirm) -> (Vec<Line<'static>>, u16) {
    let mut lines = Vec::new();
    let mut cursor = 0;
    match &confirm.palette {
        Some(path) => {
            lines.push(Line::from(vec![
                Span::raw("Palette     "),
                Span::raw(path.display().to_string()).bold(),
            ]));
            if confirm.exists {
                let note = if confirm.overwrite {
                    "            exists and will be replaced".yellow()
                } else {
                    "            exists; f allows replacing it".red()
                };
                lines.push(Line::from(note));
            }
        }
        None => lines.push(Line::from(
            "Neither XDG_CONFIG_HOME nor HOME is an absolute path; nothing can be saved.".red(),
        )),
    }
    if confirm.choices.is_empty() {
        lines.push(Line::from(
            "Wallpapers  none the wallpaper picker can use".dim(),
        ));
    } else {
        let folder = confirm.wallpaper_dir.as_ref().map_or_else(
            || "nowhere: XDG_PICTURES_DIR and HOME are unset".to_owned(),
            |d| d.display().to_string(),
        );
        lines.push(Line::from(vec![
            Span::raw("Wallpapers  "),
            Span::raw(folder).bold(),
        ]));
        let width = confirm
            .choices
            .iter()
            .map(|c| c.name.chars().count())
            .max()
            .unwrap_or(0);
        for (i, choice) in confirm.choices.iter().enumerate() {
            let check = if choice.checked { "[x]" } else { "[ ]" };
            let line = format!("  {check} {:width$}  {}", choice.name, choice.detail);
            let style = if i == confirm.cursor {
                cursor = u16::try_from(lines.len()).unwrap_or(u16::MAX);
                Style::new().add_modifier(Modifier::REVERSED)
            } else {
                Style::new()
            };
            lines.push(Line::styled(line, style));
        }
        lines.push(Line::from(
            "            the first checked is set with the palette".dim(),
        ));
    }
    for rejected in &confirm.rejected {
        lines.push(Line::from(format!("  not offered: {rejected}").dim()));
    }
    lines.push(Line::default());
    let width = DIALOG_HELP.iter().map(|(k, _)| k.len()).max().unwrap_or(0);
    for (keys, what) in DIALOG_HELP {
        lines.push(Line::from(format!("{keys:width$}  {what}").dim()));
    }
    (lines, cursor)
}

/// How a popup taller than the window is scrolled.
#[derive(Debug, Clone, Copy)]
enum Scroll {
    /// By this many lines.
    By(u16),
    /// So that this line is in view.
    Keep(u16),
}

/// Draws `lines` in a box in the middle of the screen, at most `max_width`
/// wide, scrolled as `scroll` says, and returns how far it can scroll.
fn popup(
    frame: &mut Frame<'_>,
    title: &str,
    lines: Vec<Line<'static>>,
    max_width: u16,
    scroll: Scroll,
) -> u16 {
    let area = frame.area();
    let width = outer_width(area.width, max_width);
    let paragraph = Paragraph::new(lines).wrap(Wrap { trim: false });
    let rows =
        u16::try_from(paragraph.line_count(inner_width(area.width, max_width))).unwrap_or(u16::MAX);
    let height = rows.saturating_add(4).min(area.height);
    let visible = height.saturating_sub(4);
    let max = rows.saturating_sub(visible);
    let (scroll, hint) = match scroll {
        Scroll::By(lines) => (lines.min(max), " j/k scroll "),
        Scroll::Keep(line) => (line.saturating_sub(visible.saturating_sub(2)).min(max), " "),
    };
    let [_, row, _] = Layout::vertical([
        Constraint::Fill(1),
        Constraint::Length(height),
        Constraint::Fill(1),
    ])
    .areas(area);
    let [_, popup, _] = Layout::horizontal([
        Constraint::Fill(1),
        Constraint::Length(width),
        Constraint::Fill(1),
    ])
    .areas(row);
    frame.render_widget(Clear, popup);
    let mut block = Block::bordered()
        .title(Line::from(title.to_owned()).bold())
        .padding(Padding::uniform(1));
    if max > 0 {
        block = block.title_bottom(Line::from(format!(" {}/{}{hint}", scroll + 1, max + 1)).dim());
    }
    frame.render_widget(paragraph.block(block).scroll((scroll, 0)), popup);
    max
}
