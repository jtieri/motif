//! `motif browse`: a terminal browser over the themes motif knows.
//!
//! The browser lists every [`Collection`] it is given, reads the selected
//! theme in the background once the selection rests, and shows its
//! picture over a panel of sections about it. While a theme is selected
//! the terminal is retinted with it; its own colors are put back on exit,
//! however the browser ends.
//!
//! To list a new kind of theme, such as Base16 schemes or the registry,
//! implement [`Collection`] in motif-core and add it in [`collections`].

mod app;
mod dialog;
mod filter;
mod keys;
mod osc;
mod pictures;
mod ports;
mod stash;
mod term;
mod view;
mod words;
mod worker;

use std::io::{self, IsTerminal, Stdout, Write};
use std::os::fd::AsFd;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use motif_core::listing::{Collection, Folders, OmarchyBuiltin, OmarchyCatalog, TintedSchemes};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::event::{self, Event};
use ratatui_image::picker::{Picker, ProtocolType};
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

use self::app::{Action, App, Command, Load, Message, Picture, Viewing};
use self::osc::Originals;
use self::pictures::{Need, Pictures};
use self::term::Session;
use self::view::{Areas, Scrolls, ViewState};
use self::worker::{Key, Reply, Workers};
use crate::locate::{self, LocateError};

/// How long the selection must rest before the theme is read, so that
/// moving through the list fetches nothing on the way.
const SETTLE: Duration = Duration::from_millis(150);

/// How long to wait for the terminal to report its colors.
const QUERY_TIMEOUT: Duration = Duration::from_secs(1);

/// How long after a new kitty image is first drawn the screen is drawn
/// again in full. kitty may not show an image whose placeholder cells
/// arrived while its data was still being stored, until they are written
/// again.
const KITTY_REFRESH: Duration = Duration::from_millis(150);

/// The longest the event loop sleeps between looking at its workers.
const TICK: Duration = Duration::from_millis(30);

/// How often the screen is drawn while a theme is read, to show how long
/// it has taken.
const PROGRESS: Duration = Duration::from_millis(100);

/// How many themes after the selection are read ahead of time.
const AHEAD: usize = 3;

/// Browse themes in the terminal.
///
/// Lists the Omarchy catalog, the themes that come with Omarchy,
/// tinted-theming's Base16 and Base24 schemes and any theme folders given,
/// with search and filters. Well-known themes are marked. The selected
/// theme is shown as a mockup of the desktop wearing it, or the author's
/// picture, with sections on what it is, its colors and how readable they
/// are, its official versions for other apps, its wallpapers and notes
/// from reading it. The terminal is retinted with it while it is selected.
/// Enter imports it as `motif import` does, after showing what will be
/// written and which wallpapers to copy.
///
/// A catalog theme is fetched when it is selected, without its large
/// wallpapers: the one the mockup is drawn over is downloaded on its own,
/// and the others when asked for. The next themes in the list are read
/// ahead. What was read is saved in motif's cache, so a theme seen before
/// shows at once, and is checked against its repository in the background.
/// Omarchy's themes and the schemes are fetched once and kept in motif's
/// cache until --refresh. Pictures use the kitty graphics protocol where
/// the terminal has it, and half blocks otherwise.
#[derive(Debug, clap::Args)]
#[command(after_help = after_help())]
pub(crate) struct Args {
    /// Theme folders, or folders of theme folders, to list as well.
    #[arg(value_name = "PATH")]
    paths: Vec<PathBuf>,

    /// List only these collections, and the PATHs [default: all]
    #[arg(short, long = "collection", value_name = "NAME", value_enum)]
    collections: Vec<Listed>,

    /// List only the PATHs.
    #[arg(long, requires = "paths", conflicts_with = "collections")]
    only_paths: bool,

    /// Download the catalog, Omarchy's themes and the schemes again.
    #[arg(long)]
    refresh: bool,

    /// Never retint the terminal.
    #[arg(long)]
    no_tint: bool,
}

/// A collection `motif browse` can list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum Listed {
    /// The Omarchy catalog on omarchy.org.
    Omarchy,
    /// The themes that come with Omarchy.
    Builtin,
    /// tinted-theming's Base16 schemes.
    Base16,
    /// tinted-theming's Base24 schemes.
    Base24,
}

fn after_help() -> String {
    format!(
        "{}\nExamples:\n  motif browse\n  motif browse -c base16 -c base24\n  motif browse --only-paths ./my-theme ~/src/themes",
        keys::help_text()
    )
}

/// The error returned when the browser cannot run.
#[derive(Debug, thiserror::Error)]
pub(crate) enum BrowseError {
    #[error("standard input and output must be a terminal")]
    NotATerminal,
    #[error(transparent)]
    Locate(#[from] LocateError),
    #[error("cannot use the terminal")]
    Terminal(#[source] io::Error),
}

/// Runs `motif browse`.
pub(crate) fn run(args: &Args) -> Result<(), BrowseError> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(BrowseError::NotATerminal);
    }
    let cache = locate::cache()?;
    let collections = collections(args, &cache);
    let names: Vec<&'static str> = collections.iter().map(|c| c.name()).collect();

    // Both queries read the terminal's answers from standard input, so they
    // run before anything else reads it.
    let picker = Picker::from_query_stdio().unwrap_or_else(|_| Picker::halfblocks());
    let session = Session::start().map_err(BrowseError::Terminal)?;
    let originals = if args.no_tint {
        Originals::default()
    } else {
        osc::query(io::stdin().as_fd(), &mut io::stdout(), QUERY_TIMEOUT).unwrap_or_default()
    };
    let kitty = picker.protocol_type() == ProtocolType::Kitty;
    session.on_exit(exit_sequence(&originals, kitty, false));

    // A signal that would end the browser ends the event loop instead, so
    // that the terminal is put back; the signal is raised again after.
    let stop = Arc::new(AtomicUsize::new(0));
    for signal in [SIGTERM, SIGHUP, SIGINT] {
        let flag = Arc::clone(&stop);
        signal_hook::flag::register_usize(signal, flag, signal_number(signal))
            .map_err(BrowseError::Terminal)?;
    }

    let font = picker.font_size();
    let (workers, replies) = Workers::start(collections, &cache, picker);
    let mut terminal =
        Terminal::new(CrosstermBackend::new(io::stdout())).map_err(BrowseError::Terminal)?;
    let mut browser = Browser {
        app: App::new(&names, !originals.is_empty()),
        workers,
        pictures: Pictures::default(),
        view: ViewState::new((font.width, font.height)),
        areas: Areas::default(),
        originals,
        kitty,
        tinted: None,
        selected: None,
        since: Instant::now(),
        shown: None,
        refresh_at: None,
        back_busy: false,
        drawn_at: Instant::now(),
    };
    let result = browser.run(&mut terminal, &replies, &stop, &session);
    // Dropping the terminal shows the cursor, and reports a failure on
    // standard error, which panics when the terminal is gone. The session
    // shows the cursor anyway, so a terminal that cannot is not dropped.
    if terminal.show_cursor().is_ok() {
        drop(terminal);
    } else {
        std::mem::forget(terminal);
    }
    drop(session);
    let signal = stop.load(Ordering::Relaxed);
    if signal != 0 {
        let signal = i32::try_from(signal).unwrap_or(SIGTERM);
        signal_hook::low_level::emulate_default_handler(signal).map_err(BrowseError::Terminal)?;
    }
    result.map_err(BrowseError::Terminal)
}

/// Draws a frame with the selected theme's picture, chosen for the area
/// this frame gives it, and returns the frame's areas, the picture drawn,
/// if any, and how far what was drawn can scroll.
fn draw_frame(
    frame: &mut ratatui::Frame<'_>,
    app: &App,
    view: &mut ViewState,
    pictures: &Pictures,
    now: Instant,
) -> (Areas, Option<Key>, Scrolls) {
    let areas = view::areas(frame.area(), app, view);
    let mut drawn = None;
    let picture = match app.selected() {
        Some(id) => {
            let picture = app.picture();
            let shot = pictures.shot(id, picture, areas.picture);
            if let Ok(Some(_)) = shot {
                drawn = Some(Key::new(id, picture, areas.picture));
            }
            shot
        }
        None => Ok(None),
    };
    let scrolls = view::draw(frame, app, view, picture, now);
    (areas, drawn, scrolls)
}

/// Returns a signal's number as the flag records it.
fn signal_number(signal: i32) -> usize {
    usize::try_from(signal).unwrap_or(1)
}

/// Returns the collections to list: the Omarchy catalog, unless
/// `--no-catalog`, then the folders given.
fn collections(args: &Args, cache: &motif_core::cache::Cache) -> Vec<Box<dyn Collection>> {
    let wanted = |listed| {
        !args.only_paths && (args.collections.is_empty() || args.collections.contains(&listed))
    };
    let mut collections: Vec<Box<dyn Collection>> = Vec::new();
    if wanted(Listed::Omarchy) {
        collections.push(Box::new(OmarchyCatalog::new(cache.clone(), args.refresh)));
    }
    if wanted(Listed::Builtin) {
        collections.push(Box::new(OmarchyBuiltin::new(cache.clone(), args.refresh)));
    }
    let [base16, base24] = TintedSchemes::pair(cache, args.refresh);
    if wanted(Listed::Base16) {
        collections.push(Box::new(base16));
    }
    if wanted(Listed::Base24) {
        collections.push(Box::new(base24));
    }
    if !args.paths.is_empty() {
        collections.push(Box::new(Folders::new(args.paths.clone())));
    }
    collections
}

/// Returns what to write when the browser ends: the terminal's colors put
/// back if they were changed, and the browser's images deleted.
fn exit_sequence(originals: &Originals, kitty: bool, tinted: bool) -> String {
    let mut sequence = String::new();
    if kitty {
        sequence.push_str(term::DELETE_IMAGES);
    }
    if tinted {
        sequence.push_str(&originals.restore());
    }
    sequence
}

/// The browser's state and everything the event loop drives.
#[derive(Debug)]
struct Browser {
    app: App,
    workers: Workers,
    pictures: Pictures,
    view: ViewState,
    areas: Areas,
    originals: Originals,
    kitty: bool,
    /// The theme the terminal is retinted with.
    tinted: Option<usize>,
    /// The selection, and since when it rests there.
    selected: Option<usize>,
    since: Instant,
    /// The picture last drawn, and when to draw the screen again in full
    /// for kitty.
    shown: Option<Key>,
    refresh_at: Option<Instant>,
    /// Whether the background worker has a job.
    back_busy: bool,
    /// When the screen was last drawn.
    drawn_at: Instant,
}

impl Browser {
    fn run(
        &mut self,
        terminal: &mut Terminal<CrosstermBackend<Stdout>>,
        replies: &Receiver<Reply>,
        stop: &AtomicUsize,
        session: &Session,
    ) -> io::Result<()> {
        let mut dirty = true;
        while !self.app.quit() && stop.load(Ordering::Relaxed) == 0 {
            while let Ok(reply) = replies.try_recv() {
                self.receive(reply);
                dirty = true;
            }
            self.start_work();
            dirty |= self.retint(terminal.backend_mut(), session)?;
            if self.refresh_at.is_some_and(|at| at <= Instant::now()) {
                self.refresh_at = None;
                // Compares the next frame with a blank one, so that every
                // cell drawn is written again. Clearing would do the same
                // but asks the terminal where the cursor is, reading
                // standard input under the event loop.
                terminal.swap_buffers();
                dirty = true;
            }
            dirty |= self.app.loading() && self.drawn_at.elapsed() >= PROGRESS;
            if dirty {
                let (mut drawn, mut scrolls) = (None, Scrolls::default());
                let now = Instant::now();
                terminal.draw(|frame| {
                    (self.areas, drawn, scrolls) =
                        draw_frame(frame, &self.app, &mut self.view, &self.pictures, now);
                })?;
                self.drawn_at = now;
                self.app.set_scroll_max(scrolls.section);
                self.app.set_help_max(scrolls.help);
                if self.kitty && drawn.is_some() && drawn != self.shown {
                    self.refresh_at = Some(Instant::now() + KITTY_REFRESH);
                }
                self.shown = drawn;
                self.app.set_page(usize::from(self.areas.rows));
                // The picture's area is known only once drawn.
                dirty = self.request_picture();
            }
            // The terminal is watched here rather than by crossterm, which
            // spins without returning once the terminal hangs up.
            if term::wait_for_input(TICK)? == term::Input::HungUp {
                break;
            }
            while event::poll(Duration::ZERO)? {
                match event::read()? {
                    Event::Key(key) => {
                        let action = keys::action(key, self.app.input(), self.app.overlay());
                        if let Some(action) = action {
                            self.handle(action);
                        }
                    }
                    Event::Resize(..) => terminal.autoresize()?,
                    _ => {}
                }
                dirty = true;
            }
        }
        self.workers.cancel_import();
        Ok(())
    }

    fn handle(&mut self, action: Action) {
        match self.app.handle(action) {
            Some(Command::PrepareImport { id, ticked }) => {
                let item = self.app.item(id);
                self.workers
                    .prepare_import(item.name.clone(), item.location.clone(), ticked);
            }
            Some(Command::Import {
                wallpapers,
                overwrite,
            }) => self.workers.import(wallpapers, overwrite),
            Some(Command::CancelImport) => self.workers.cancel_import(),
            Some(Command::ViewWallpaper { id, index }) => self.view_wallpaper(id, index),
            None => {}
        }
    }

    /// Asks for a wallpaper of the theme `id` to show.
    fn view_wallpaper(&mut self, id: usize, index: usize) {
        let Load::Ready(shown) = self.app.load(id) else {
            return;
        };
        let name = shown.wallpapers.get(index).map(|w| w.name.clone());
        match (name, worker::Pictures::of(&shown.source)) {
            (Some(name), Some(from)) => self.workers.view(id, index, name, from),
            _ => self.app.receive(Message::Viewed {
                id,
                index,
                result: Err("motif does not know where to get it".to_owned()),
            }),
        }
    }

    fn receive(&mut self, reply: Reply) {
        match reply {
            Reply::App(message) => self.app.receive(message),
            Reply::Pictures {
                id,
                mockup,
                screenshot,
            } => {
                if let Some(image) = mockup {
                    self.pictures.insert(id, Picture::Mockup, image);
                }
                if let Some(image) = screenshot {
                    self.pictures.insert(id, Picture::Screenshot, image);
                }
            }
            Reply::Wallpaper { id, index, image } => {
                self.pictures.insert(id, Picture::Wallpaper(index), image);
                self.app.receive(Message::Viewed {
                    id,
                    index,
                    result: Ok(()),
                });
            }
            Reply::Idle => self.back_busy = false,
            Reply::Encoded { key, result } => match result {
                Ok(protocol) => self.pictures.encoded(key, protocol),
                Err(message) => self.pictures.failed(key, message),
            },
            Reply::EncodeDropped { key } => self.pictures.dropped(key),
            Reply::Import { generation, dialog } => {
                if generation == self.workers.generation() {
                    self.app.receive(Message::Import(dialog));
                }
            }
        }
    }

    /// Reads the selected theme once the selection has rested, and gives
    /// the background worker its next job: checking a theme shown from
    /// motif's saved copy, learning the sizes of its wallpapers, or
    /// reading the next themes ahead, in that order.
    fn start_work(&mut self) {
        let selected = self.app.selected();
        if selected != self.selected {
            self.selected = selected;
            self.since = Instant::now();
        }
        if self.since.elapsed() < SETTLE {
            return;
        }
        if let Some((id, item)) = self.app.wanted() {
            self.workers.load(id, item.location.clone());
            self.app.mark_loading(id, Instant::now());
        }
        if self.back_busy {
            return;
        }
        let settled = selected.is_some_and(|id| !matches!(self.app.load(id), Load::Loading(_)));
        if let Some((id, location, commit)) = self.app.to_check() {
            self.app.mark_checking(id);
            self.workers.check(id, location, commit);
            self.back_busy = true;
        } else if let Some((id, remote, commit, names)) = self.app.to_probe() {
            self.app.mark_probing(id);
            self.workers.probe(id, remote, commit, names);
            self.back_busy = true;
        } else if settled && let Some((id, item)) = self.app.ahead(AHEAD).first() {
            let (id, location) = (*id, item.location.clone());
            self.workers.read_ahead(id, location);
            self.app.mark_loading(id, Instant::now());
            self.back_busy = true;
        }
    }

    /// Asks for the selected theme's picture to be encoded for its area.
    /// Returns whether the theme must be read again because its picture
    /// was forgotten.
    fn request_picture(&mut self) -> bool {
        let Some(id) = self.app.selected() else {
            return false;
        };
        let Load::Ready(shown) = self.app.load(id) else {
            return false;
        };
        let picture = self.app.picture();
        let exists = match picture {
            Picture::Mockup => shown.mockup.is_ok(),
            Picture::Screenshot => matches!(shown.screenshot, Ok(Some(_))),
            Picture::Wallpaper(index) => {
                matches!(self.app.viewing(id, index), Some(Viewing::Ready))
            }
        };
        match self.pictures.need(id, picture, self.areas.picture, exists) {
            Need::Nothing => false,
            Need::Encode(key, image) => {
                self.workers.encode(key, image);
                false
            }
            // A wallpaper is fetched again on its own; any other picture
            // comes with reading the theme.
            Need::Reload => {
                if let Picture::Wallpaper(index) = picture {
                    self.app.refetch_view(id, index);
                    self.view_wallpaper(id, index);
                } else {
                    self.app.forget(id);
                }
                true
            }
        }
    }

    /// Retints the terminal with the selected theme, or puts its colors
    /// back. Returns whether anything was written.
    fn retint(&mut self, out: &mut impl Write, session: &Session) -> io::Result<bool> {
        let wanted = self.app.tint_palette().and(self.app.selected());
        if wanted == self.tinted {
            return Ok(false);
        }
        let sequence = match self.app.tint_palette() {
            Some(palette) => self.originals.retint(palette),
            None => self.originals.restore(),
        };
        out.write_all(sequence.as_bytes())?;
        out.flush()?;
        self.tinted = wanted;
        session.on_exit(exit_sequence(&self.originals, self.kitty, wanted.is_some()));
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use motif_core::Mode;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::layout::Rect;
    use ratatui::style::Color;
    use ratatui_image::Resize;

    use super::app::tests::{app, shown};
    use super::*;

    /// Returns how many cells of the screen are painted in `color`.
    fn painted(terminal: &Terminal<TestBackend>, color: Color) -> usize {
        let buffer = terminal.backend().buffer();
        buffer.content().iter().filter(|c| c.fg == color).count()
    }

    #[test]
    fn draws_a_picture_already_encoded_in_the_first_frame_back() {
        let mut app = app();
        for id in [0, 1] {
            app.receive(Message::Loaded {
                id,
                result: Ok(shown(Mode::Dark)),
            });
        }
        let mut terminal = Terminal::new(TestBackend::new(100, 40)).unwrap();
        let mut view = ViewState::default();
        let mut pictures = Pictures::default();

        let area = view::areas(Rect::new(0, 0, 100, 40), &app, &view).picture;
        let color = Color::Rgb(0x12, 0x34, 0x56);
        let image = image::RgbaImage::from_pixel(200, 120, image::Rgba([0x12, 0x34, 0x56, 0xff]));
        let protocol = Picker::halfblocks()
            .new_protocol(
                image::DynamicImage::ImageRgba8(image),
                ratatui::layout::Size::new(area.width, area.height),
                Resize::Fit(None),
            )
            .unwrap();
        pictures.insert(
            0,
            Picture::Mockup,
            Arc::new(image::DynamicImage::new_rgba8(1, 1)),
        );
        assert!(matches!(
            pictures.need(0, Picture::Mockup, area, true),
            Need::Encode(..)
        ));
        pictures.encoded(Key::new(0, Picture::Mockup, area), protocol);

        let mut frame = |app: &App, terminal: &mut Terminal<TestBackend>| {
            let mut result = None;
            let now = Instant::now();
            terminal
                .draw(|frame| result = Some(draw_frame(frame, app, &mut view, &pictures, now)))
                .unwrap();
            let (areas, drawn, _) = result.unwrap();
            (areas, drawn)
        };
        let (_, drawn) = frame(&app, &mut terminal);
        assert_eq!(drawn, Some(Key::new(0, Picture::Mockup, area)));
        assert!(painted(&terminal, color) > 100);

        // Another theme, then back: its picture is drawn at once.
        app.handle(Action::Move(1));
        let (_, drawn) = frame(&app, &mut terminal);
        assert_eq!(drawn, None);
        assert_eq!(painted(&terminal, color), 0);
        app.handle(Action::Move(-1));
        let (_, drawn) = frame(&app, &mut terminal);
        assert_eq!(drawn, Some(Key::new(0, Picture::Mockup, area)));
        assert!(painted(&terminal, color) > 100);

        // A larger window, then back: the picture for the size the window
        // has again is drawn in the first frame, though the last frame laid
        // the pane out for the larger one.
        terminal.backend_mut().resize(160, 50);
        terminal.autoresize().unwrap();
        let (areas, drawn) = frame(&app, &mut terminal);
        assert_ne!(areas.picture, area);
        assert_eq!(drawn, None);
        terminal.backend_mut().resize(100, 40);
        terminal.autoresize().unwrap();
        let (_, drawn) = frame(&app, &mut terminal);
        assert_eq!(drawn, Some(Key::new(0, Picture::Mockup, area)));
        assert!(painted(&terminal, color) > 100);
    }
}
