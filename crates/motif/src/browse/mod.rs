//! `motif browse`: a terminal browser over the themes motif knows.
//!
//! The browser lists every [`Collection`] it is given, reads the selected
//! theme in the background once the selection rests, and shows its
//! mockup or screenshot, swatches and contrast findings. While a theme is
//! selected the terminal is retinted with it; its own colors are put back
//! on exit, however the browser ends.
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
mod term;
mod view;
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

use self::app::{Action, App, Command, Load, Message, Picture};
use self::osc::Originals;
use self::pictures::{Need, Pictures};
use self::term::Session;
use self::view::{Areas, ViewState};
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

/// Browse themes in the terminal.
///
/// Lists the Omarchy catalog, the themes Omarchy ships, tinted-theming's
/// Base16 and Base24 schemes and any theme folders given, with search and
/// filters. Themes the registry knows are marked, with the ports importing
/// them would name. The selected theme is shown as a mockup of the desktop wearing
/// it (or the author's screenshot), with its colors and the pairs of them
/// below WCAG contrast, and the terminal is retinted with it while it is
/// selected. Enter imports it as `motif import` does, after showing what
/// will be written and which wallpapers to copy.
///
/// A catalog theme is fetched when it is selected, without its wallpapers
/// but the first; the mockup is drawn over that one. Omarchy's themes and
/// the schemes are fetched once and kept in motif's cache until --refresh.
/// Pictures use the kitty
/// graphics protocol where the terminal has it, and half blocks otherwise.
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
    /// The themes Omarchy ships.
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

    let (workers, replies) = Workers::start(collections, cache, picker);
    let mut terminal =
        Terminal::new(CrosstermBackend::new(io::stdout())).map_err(BrowseError::Terminal)?;
    let mut browser = Browser {
        app: App::new(&names, !originals.is_empty()),
        workers,
        pictures: Pictures::default(),
        view: ViewState::default(),
        areas: Areas::default(),
        originals,
        kitty,
        tinted: None,
        selected: None,
        since: Instant::now(),
        shown: None,
        refresh_at: None,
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
            if dirty {
                let mut drawn = None;
                terminal.draw(|frame| {
                    let picture = match self.app.selected() {
                        Some(id) => {
                            let picture = self.app.picture();
                            let shot = self.pictures.shot(id, picture, self.areas.picture);
                            if let Ok(Some(_)) = shot {
                                drawn = Some(Key::new(id, picture, self.areas.picture));
                            }
                            shot
                        }
                        None => Ok(None),
                    };
                    self.areas = view::draw(frame, &self.app, &mut self.view, picture);
                })?;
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
            Some(Command::PrepareImport(id)) => {
                let item = self.app.item(id);
                self.workers
                    .prepare_import(item.name.clone(), item.location.clone());
            }
            Some(Command::Import {
                wallpapers,
                overwrite,
            }) => self.workers.import(wallpapers, overwrite),
            Some(Command::CancelImport) => self.workers.cancel_import(),
            None => {}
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

    /// Reads the selected theme once the selection has rested.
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
            self.app.mark_loading(id);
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
        };
        match self.pictures.need(id, picture, self.areas.picture, exists) {
            Need::Nothing => false,
            Need::Encode(key, image) => {
                self.workers.encode(key, image);
                false
            }
            Need::Reload => {
                self.app.forget(id);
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
