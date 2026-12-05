//! The browser's state and how keys and finished work change it.
//!
//! Nothing here touches the terminal, the network or the disk: [`App`]
//! takes [`Action`]s from the keyboard and [`Message`]s from the workers,
//! and says what work to start through the [`Command`]s it returns and the
//! state the event loop reads back.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use motif_core::fetch::Remote;
use motif_core::listing::{Item, Location};
use motif_core::peek::Listed;
use motif_core::validate::ContrastWarning;
use motif_core::{Palette, SourceKind};

#[cfg(test)]
use super::dialog::Confirm;
use super::dialog::Dialog;
use super::filter::{Filter, Searchable};
use super::ports::Known;

/// What a key asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    /// Moves the selection by this many themes.
    Move(isize),
    /// Moves the selection by this many pages.
    Page(isize),
    /// Selects the first theme.
    First,
    /// Selects the last theme.
    Last,
    /// Starts typing a search.
    Search,
    /// Adds a character to the search.
    Type(char),
    /// Removes the last character of the search.
    Erase,
    /// Clears the search text.
    ClearSearch,
    /// Keeps the search and goes back to moving through the list.
    Accept,
    /// Leaves full screen, clears the search or the filters, or quits when
    /// there is nothing left to undo.
    Escape,
    /// Shows dark, light or all themes, in turn.
    CycleMode,
    /// Shows each collection, or all, in turn.
    CycleCollection,
    /// Turns retinting the terminal on or off.
    ToggleTint,
    /// Shows the mockup or the author's picture.
    TogglePicture,
    /// Shows the next section of the panel, or with -1 the one before.
    Section(isize),
    /// Scrolls the section by this many lines, or in the wallpapers
    /// section moves among the wallpapers.
    Scroll(isize),
    /// Gives the theme's pane the whole window, or gives it back.
    Wide,
    /// Ticks or unticks the wallpaper under the cursor for import.
    Tick,
    /// Shows the wallpaper under the cursor, or the preview again.
    View,
    /// Shows or hides the help.
    Help,
    /// Starts importing the selected theme.
    Import,
    /// Checks or unchecks the wallpaper under the cursor.
    Toggle,
    /// Checks every wallpaper, or none.
    ToggleAll,
    /// Allows or forbids replacing an existing palette.
    ToggleOverwrite,
    /// Confirms the import.
    Confirm,
    /// Closes the dialog or the help.
    Close,
    /// Quits the browser.
    Quit,
}

/// Work for the event loop to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Command {
    /// Fetch the theme in full and say what importing it would write,
    /// offering the wallpapers ticked.
    PrepareImport {
        /// The theme.
        id: usize,
        /// The file names of the wallpapers ticked, or `None` if the theme
        /// was not read, so that none could be.
        ticked: Option<BTreeSet<String>>,
    },
    /// Import the prepared theme with these wallpapers.
    Import {
        /// The wallpapers to copy, by file name.
        wallpapers: Vec<String>,
        /// Whether an existing palette or wallpaper may be replaced.
        overwrite: bool,
    },
    /// Drop the prepared theme without importing it.
    CancelImport,
    /// Get one of a theme's wallpapers to show.
    ViewWallpaper {
        /// The theme.
        id: usize,
        /// The wallpaper's place in the theme's list.
        index: usize,
    },
}

/// Work that finished on another thread.
#[derive(Debug)]
pub(super) enum Message {
    /// A collection was listed.
    Listed {
        /// The collection's name.
        collection: &'static str,
        /// Its themes, or why they could not be listed.
        result: Result<Vec<Item>, String>,
    },
    /// Reading a theme moved on to another step.
    Step {
        /// The theme.
        id: usize,
        /// The step.
        step: Step,
    },
    /// A theme was read.
    Loaded {
        /// The theme.
        id: usize,
        /// What to show of it, or why it could not be read.
        result: Result<Box<Shown>, String>,
    },
    /// A request to read a theme was dropped for a newer one.
    Dropped {
        /// The theme.
        id: usize,
    },
    /// A theme read from motif's saved copy was checked against its
    /// repository and is still current, or could not be checked.
    Checked {
        /// The theme.
        id: usize,
        /// Why it could not be checked, if it could not.
        result: Result<(), String>,
    },
    /// The sizes of a theme's wallpapers were learned.
    Probed {
        /// The theme.
        id: usize,
        /// The wallpapers, with what was learned.
        wallpapers: Vec<Listed>,
    },
    /// A wallpaper asked for is ready to show, or could not be had.
    Viewed {
        /// The theme.
        id: usize,
        /// The wallpaper's place in the theme's list.
        index: usize,
        /// Why it cannot be shown, if it cannot.
        result: Result<(), String>,
    },
    /// An import moved on.
    Import(Dialog),
}

/// A step of reading a theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    /// Reading the theme's files on this machine.
    Reading,
    /// Reading the copy motif saved the last time.
    Restoring,
    /// Downloading the theme.
    Downloading,
    /// Getting the wallpaper the preview is drawn over.
    Wallpaper,
    /// Drawing the preview.
    Drawing,
    /// Getting the author's picture.
    Screenshot,
}

/// What is known of a listed theme.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Load {
    /// It has not been read.
    Idle,
    /// It is being read.
    Loading(Progress),
    /// It was read.
    Ready(Box<Shown>),
    /// It could not be read; this says why.
    Failed(String),
}

/// How far reading a theme has got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Progress {
    /// The step it is on.
    pub(super) step: Step,
    /// When reading began.
    pub(super) since: Instant,
}

/// What the browser shows of a theme it has read.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Shown {
    /// The theme's name.
    pub(super) name: String,
    /// The format it was read from.
    pub(super) kind: SourceKind,
    /// The palette `motif import` would make from it.
    pub(super) palette: Palette,
    /// The pairs of the palette below WCAG contrast.
    pub(super) contrast: Vec<ContrastWarning>,
    /// Problems found reading the theme, as the loader words them.
    pub(super) warnings: Vec<String>,
    /// Whether the mockup was drawn, or why not.
    pub(super) mockup: Result<(), String>,
    /// The wallpaper the mockup is drawn over, or why there is none.
    pub(super) wallpaper: Result<Option<String>, String>,
    /// The author's picture, or why it cannot be shown.
    pub(super) screenshot: Result<Option<String>, String>,
    /// What the registry says about the theme, if it knows it.
    pub(super) ports: Option<Known>,
    /// Where the theme comes from.
    pub(super) source: Source,
    /// Every wallpaper of the theme.
    pub(super) wallpapers: Vec<Listed>,
    /// Files of the wallpaper folder that are not offered, with why.
    pub(super) rejected: Vec<String>,
    /// Files of the repository that were left out, with why.
    pub(super) skipped: Vec<String>,
    /// How the theme was read.
    pub(super) how: How,
}

/// Where a theme comes from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Source {
    /// Its address on the web: its repository, or its file or folder in
    /// one.
    pub(super) link: Option<String>,
    /// The repository it is read from, when it is fetched for itself.
    pub(super) remote: Option<Remote>,
    /// The commit it was read at.
    pub(super) commit: Option<String>,
    /// The file or folder on this machine, for a theme with no address.
    pub(super) path: Option<PathBuf>,
}

/// How a theme was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct How {
    /// How long reading it took.
    pub(super) took: Duration,
    /// Whether what is shown is known to be current.
    pub(super) fresh: Fresh,
}

/// Whether what is shown of a theme is known to be current.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Fresh {
    /// It was read from this machine.
    Local,
    /// It was downloaded just now.
    Downloaded,
    /// It was read from motif's saved copy and is being checked.
    Saved,
    /// It was read from motif's saved copy, which is still current.
    Checked,
    /// It was read from motif's saved copy, which could not be checked;
    /// this says why.
    Unchecked(String),
    /// The repository changed since the saved copy, so it was downloaded
    /// again.
    Updated,
}

/// A collection's listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Collection {
    /// Its name.
    pub(super) name: &'static str,
    /// Whether it is listed, and if not why.
    pub(super) state: Listing,
}

/// Whether a collection is listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Listing {
    /// It is being listed.
    Pending,
    /// It is listed, with this many themes.
    Done(usize),
    /// It could not be listed; this says why.
    Failed(String),
}

/// What the keyboard drives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Input {
    /// Moving through the list.
    Normal,
    /// Typing a search.
    Search,
}

/// What covers the main screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Overlay {
    /// Nothing.
    None,
    /// The help.
    Help,
    /// An import.
    Import(Dialog),
}

/// Which picture of the selected theme is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Picture {
    /// The mockup of the desktop wearing the palette.
    Mockup,
    /// The author's picture.
    Screenshot,
    /// One of the theme's wallpapers, by its place in the list.
    Wallpaper(usize),
}

/// A section of the panel under the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Section {
    /// What the theme is.
    Overview,
    /// Its colors.
    Colors,
    /// The official versions of it for other apps.
    Versions,
    /// Its wallpapers.
    Wallpapers,
    /// Notes from reading it.
    Notes,
}

impl Section {
    /// Every section, in the order shown.
    pub(super) const ALL: [Self; 5] = [
        Self::Overview,
        Self::Colors,
        Self::Versions,
        Self::Wallpapers,
        Self::Notes,
    ];

    fn index(self) -> usize {
        Self::ALL.iter().position(|&s| s == self).unwrap_or(0)
    }
}

/// Whether a wallpaper asked for can be shown yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Viewing {
    /// It is being fetched.
    Loading,
    /// It is ready.
    Ready,
    /// It cannot be shown; this says why.
    Failed(String),
}

/// The browser's state.
#[derive(Debug)]
pub(super) struct App {
    entries: Vec<Searchable>,
    loads: Vec<Load>,
    visible: Vec<usize>,
    cursor: usize,
    filter: Filter,
    input: Input,
    overlay: Overlay,
    collections: Vec<Collection>,
    /// Whether the terminal is retinted, or `None` if it cannot be.
    tint: Option<bool>,
    picture: Picture,
    page: usize,
    quit: bool,
    section: Section,
    scroll: u16,
    scroll_max: u16,
    wide: bool,
    /// The theme the panel was last shown for.
    shown_for: Option<usize>,
    /// The wallpaper under the cursor in the wallpapers section.
    wallpaper: usize,
    /// The wallpaper shown in place of the preview.
    viewing: Option<usize>,
    views: HashMap<(usize, usize), Viewing>,
    ticks: HashMap<usize, BTreeSet<String>>,
    probed: HashSet<usize>,
    checked: HashSet<usize>,
    help_scroll: u16,
    help_max: u16,
}

impl App {
    /// Returns a browser waiting for the named collections to be listed,
    /// which retints the terminal if `tint` allows.
    pub(super) fn new(collections: &[&'static str], tint: bool) -> Self {
        Self {
            entries: Vec::new(),
            loads: Vec::new(),
            visible: Vec::new(),
            cursor: 0,
            filter: Filter::default(),
            input: Input::Normal,
            overlay: Overlay::None,
            collections: collections
                .iter()
                .map(|&name| Collection {
                    name,
                    state: Listing::Pending,
                })
                .collect(),
            tint: tint.then_some(true),
            picture: Picture::Mockup,
            page: 10,
            quit: false,
            section: Section::Overview,
            scroll: 0,
            scroll_max: 0,
            wide: false,
            shown_for: None,
            wallpaper: 0,
            viewing: None,
            views: HashMap::new(),
            ticks: HashMap::new(),
            probed: HashSet::new(),
            checked: HashSet::new(),
            help_scroll: 0,
            help_max: 0,
        }
    }

    /// Applies a key's action and returns the work it starts.
    pub(super) fn handle(&mut self, action: Action) -> Option<Command> {
        let command = self.apply(action);
        self.follow_selection();
        command
    }

    fn apply(&mut self, action: Action) -> Option<Command> {
        if action == Action::Quit {
            self.quit = true;
            return self.cancel_import();
        }
        match &mut self.overlay {
            Overlay::Import(_) => return self.handle_import(action),
            Overlay::Help => {
                if let Action::Scroll(delta) = action {
                    self.help_scroll = scrolled(self.help_scroll, delta, self.help_max);
                } else {
                    self.overlay = Overlay::None;
                    self.help_scroll = 0;
                }
                return None;
            }
            Overlay::None => {}
        }
        match action {
            Action::Move(delta) => self.move_by(delta),
            Action::Page(pages) => {
                let rows = isize::try_from(self.page.max(1)).unwrap_or(isize::MAX);
                self.move_by(pages.saturating_mul(rows));
            }
            Action::First => self.cursor = 0,
            Action::Last => self.cursor = self.visible.len().saturating_sub(1),
            Action::Search => self.input = Input::Search,
            Action::Type(c) => {
                self.filter.query.push(c);
                self.refilter(None);
            }
            Action::Erase => {
                self.filter.query.pop();
                self.refilter(None);
            }
            Action::ClearSearch => {
                self.filter.query.clear();
                self.refilter(None);
            }
            Action::Accept => self.input = Input::Normal,
            Action::Escape => self.escape(),
            Action::CycleMode => {
                self.filter.mode = self.filter.mode.next();
                self.refilter(None);
            }
            Action::CycleCollection => {
                self.filter.collection = self.next_collection();
                self.refilter(None);
            }
            Action::ToggleTint => self.tint = self.tint.map(|on| !on),
            Action::TogglePicture => {
                self.picture = match (self.viewing.take(), self.picture) {
                    (Some(_), picture) => picture,
                    (None, Picture::Mockup) => Picture::Screenshot,
                    (None, _) => Picture::Mockup,
                };
            }
            Action::Section(delta) => {
                let count = Section::ALL.len();
                let step = delta.rem_euclid(isize::try_from(count).unwrap_or(1));
                let step = usize::try_from(step).unwrap_or(0);
                self.section = Section::ALL[(self.section.index() + step) % count];
                self.scroll = 0;
            }
            Action::Scroll(delta) => self.scroll_by(delta),
            Action::Wide => self.wide = !self.wide,
            Action::Tick => self.tick(),
            Action::View => return self.view(),
            Action::Help => self.overlay = Overlay::Help,
            Action::Import => {
                let id = self.selected()?;
                self.overlay = Overlay::Import(Dialog::Preparing {
                    name: self.entries[id].item.name.clone(),
                });
                let read = matches!(self.loads[id], Load::Ready(_));
                return Some(Command::PrepareImport {
                    id,
                    ticked: read.then(|| self.ticked(id)),
                });
            }
            Action::Toggle
            | Action::ToggleAll
            | Action::ToggleOverwrite
            | Action::Confirm
            | Action::Close
            | Action::Quit => {}
        }
        None
    }

    fn handle_import(&mut self, action: Action) -> Option<Command> {
        let Overlay::Import(dialog) = &mut self.overlay else {
            return None;
        };
        match dialog {
            Dialog::Confirm(confirm) => match action {
                Action::Move(delta) => confirm.move_cursor(delta),
                Action::First => confirm.cursor = 0,
                Action::Last => confirm.move_cursor(isize::MAX),
                Action::Toggle => confirm.toggle(),
                Action::ToggleAll => confirm.toggle_all(),
                Action::ToggleOverwrite => confirm.overwrite = !confirm.overwrite,
                Action::Confirm if !confirm.blocked() => {
                    let command = Command::Import {
                        wallpapers: confirm.chosen(),
                        overwrite: confirm.overwrite,
                    };
                    *dialog = Dialog::Working {
                        name: confirm.name.clone(),
                    };
                    return Some(command);
                }
                Action::Close | Action::Escape => return self.cancel_import(),
                _ => {}
            },
            // Nothing can be stopped while it is written.
            Dialog::Working { .. } => {}
            Dialog::Preparing { .. } => {
                if matches!(action, Action::Close | Action::Escape) {
                    return self.cancel_import();
                }
            }
            Dialog::Done { .. } | Dialog::Failed { .. } => self.overlay = Overlay::None,
        }
        None
    }

    /// Closes the import dialog, and says to drop the prepared theme if
    /// one may be waiting.
    fn cancel_import(&mut self) -> Option<Command> {
        let Overlay::Import(dialog) = &self.overlay else {
            return None;
        };
        let waiting = matches!(dialog, Dialog::Preparing { .. } | Dialog::Confirm(_));
        if matches!(dialog, Dialog::Working { .. }) && !self.quit {
            return None;
        }
        self.overlay = Overlay::None;
        waiting.then_some(Command::CancelImport)
    }

    /// Applies work that finished on another thread.
    pub(super) fn receive(&mut self, message: Message) {
        self.apply_message(message);
        self.follow_selection();
    }

    fn apply_message(&mut self, message: Message) {
        match message {
            Message::Listed { collection, result } => {
                let state = match result {
                    Ok(items) => {
                        let count = items.len();
                        let selected = self.selected();
                        self.entries.extend(items.into_iter().map(Searchable::new));
                        self.loads.resize(self.entries.len(), Load::Idle);
                        self.refilter(selected);
                        Listing::Done(count)
                    }
                    Err(message) => Listing::Failed(message),
                };
                if let Some(c) = self.collections.iter_mut().find(|c| c.name == collection) {
                    c.state = state;
                }
            }
            Message::Step { id, step } => {
                if let Some(Load::Loading(progress)) = self.loads.get_mut(id) {
                    progress.step = step;
                }
            }
            Message::Loaded { id, result } => {
                let Some(load) = self.loads.get_mut(id) else {
                    return;
                };
                *load = match result {
                    Ok(shown) => {
                        let mode = shown.palette.meta.mode;
                        self.entries[id].item.mode = Some(mode);
                        self.entries[id].known = shown.ports.as_ref().map(|p| p.variant.clone());
                        // Pictures of an older read are no longer the
                        // theme's.
                        self.views.retain(|(theme, _), _| *theme != id);
                        self.probed.remove(&id);
                        Load::Ready(shown)
                    }
                    Err(message) => Load::Failed(message),
                };
                // Learning a mode can hide a theme; the one selected stays.
                let selected = self.selected();
                self.refilter_pinned(selected);
            }
            Message::Dropped { id } => {
                if let Some(load @ Load::Loading(_)) = self.loads.get_mut(id) {
                    *load = Load::Idle;
                }
            }
            Message::Checked { id, result } => {
                if let Some(Load::Ready(shown)) = self.loads.get_mut(id) {
                    shown.how.fresh = match result {
                        Ok(()) => Fresh::Checked,
                        Err(why) => Fresh::Unchecked(why),
                    };
                }
            }
            Message::Probed { id, wallpapers } => {
                if let Some(Load::Ready(shown)) = self.loads.get_mut(id) {
                    for learned in wallpapers {
                        let known = shown.wallpapers.iter_mut().find(|w| w.name == learned.name);
                        if let Some(wallpaper) = known {
                            *wallpaper = learned;
                        }
                    }
                }
            }
            Message::Viewed { id, index, result } => {
                if let Some(view) = self.views.get_mut(&(id, index)) {
                    *view = match result {
                        Ok(()) => Viewing::Ready,
                        Err(why) => Viewing::Failed(why),
                    };
                }
            }
            Message::Import(dialog) => {
                if matches!(self.overlay, Overlay::Import(_)) {
                    self.overlay = Overlay::Import(dialog);
                }
            }
        }
    }

    /// Resets what belongs to one theme when another is selected.
    fn follow_selection(&mut self) {
        let selected = self.selected();
        if selected != self.shown_for {
            self.shown_for = selected;
            self.scroll = 0;
            self.wallpaper = 0;
            self.viewing = None;
        }
    }

    /// Returns the selected theme's index, if any theme is shown.
    pub(super) fn selected(&self) -> Option<usize> {
        self.visible.get(self.cursor).copied()
    }

    /// Returns the selected theme if it is still to be read.
    pub(super) fn wanted(&self) -> Option<(usize, &Item)> {
        let id = self.selected()?;
        matches!(self.loads[id], Load::Idle).then(|| (id, &self.entries[id].item))
    }

    /// Returns up to `count` themes after the selection, in the order
    /// shown, that have not been read, to read ahead.
    pub(super) fn ahead(&self, count: usize) -> Vec<(usize, &Item)> {
        self.visible
            .iter()
            .skip(self.cursor + 1)
            .take(count)
            .filter(|&&id| matches!(self.loads[id], Load::Idle))
            .map(|&id| (id, &self.entries[id].item))
            .collect()
    }

    /// Returns the selected theme if it was read from motif's saved copy
    /// and has not been checked against its repository, with where it is
    /// read from and the commit the copy is of.
    pub(super) fn to_check(&self) -> Option<(usize, Location, String)> {
        let (id, shown) = self.shown()?;
        if shown.how.fresh != Fresh::Saved || self.checked.contains(&id) {
            return None;
        }
        let remote = shown.source.remote.clone()?;
        Some((id, Location::Remote(remote), shown.source.commit.clone()?))
    }

    /// Records that the theme `id` is being checked.
    pub(super) fn mark_checking(&mut self, id: usize) {
        self.checked.insert(id);
    }

    /// Returns the selected theme if some of its wallpapers' sizes are not
    /// known and have not been asked for, with the repository, commit and
    /// the wallpapers to ask about.
    pub(super) fn to_probe(&self) -> Option<(usize, Remote, String, Vec<String>)> {
        let (id, shown) = self.shown()?;
        if self.probed.contains(&id) {
            return None;
        }
        let names: Vec<String> = shown
            .wallpapers
            .iter()
            .filter(|w| w.bytes.is_none())
            .map(|w| w.name.clone())
            .collect();
        if names.is_empty() {
            return None;
        }
        let remote = shown.source.remote.clone()?;
        Some((id, remote, shown.source.commit.clone()?, names))
    }

    /// Records that the wallpapers of theme `id` are being asked about.
    pub(super) fn mark_probing(&mut self, id: usize) {
        self.probed.insert(id);
    }

    /// Records that the theme `id` is being read, from `now`.
    pub(super) fn mark_loading(&mut self, id: usize, now: Instant) {
        if let Some(load) = self.loads.get_mut(id) {
            *load = Load::Loading(Progress {
                step: Step::Reading,
                since: now,
            });
        }
    }

    /// Reports whether any theme is being read.
    pub(super) fn loading(&self) -> bool {
        self.loads.iter().any(|l| matches!(l, Load::Loading(_)))
    }

    /// Forgets what was read of the theme `id`, so that it is read again.
    pub(super) fn forget(&mut self, id: usize) {
        if let Some(load) = self.loads.get_mut(id) {
            *load = Load::Idle;
        }
        self.views.retain(|(theme, _), _| *theme != id);
    }

    /// Returns the palette to retint the terminal with: the selected
    /// theme's, once it is read, while retinting is on.
    pub(super) fn tint_palette(&self) -> Option<&Palette> {
        if self.tint != Some(true) {
            return None;
        }
        self.shown().map(|(_, shown)| &shown.palette)
    }

    /// Returns the themes shown, in order.
    pub(super) fn visible(&self) -> &[usize] {
        &self.visible
    }

    /// Returns the position of the selection among the themes shown.
    pub(super) fn cursor(&self) -> usize {
        self.cursor
    }

    /// Returns a listed theme.
    pub(super) fn item(&self, id: usize) -> &Item {
        &self.entries[id].item
    }

    /// Returns the registry variant a listed theme is, or looks like.
    pub(super) fn known(&self, id: usize) -> Option<&str> {
        self.entries[id].known.as_deref()
    }

    /// Returns what is known of a listed theme.
    pub(super) fn load(&self, id: usize) -> &Load {
        &self.loads[id]
    }

    /// Returns how many themes are listed in all.
    pub(super) fn total(&self) -> usize {
        self.entries.len()
    }

    pub(super) fn filter(&self) -> &Filter {
        &self.filter
    }

    pub(super) fn input(&self) -> Input {
        self.input
    }

    pub(super) fn overlay(&self) -> &Overlay {
        &self.overlay
    }

    pub(super) fn collections(&self) -> &[Collection] {
        &self.collections
    }

    /// Reports whether the terminal is retinted with the theme selected.
    pub(super) fn tint(&self) -> bool {
        self.tint == Some(true)
    }

    /// Returns the picture shown of the selected theme.
    pub(super) fn picture(&self) -> Picture {
        self.viewing.map_or(self.picture, Picture::Wallpaper)
    }

    /// Records that a wallpaper shown before is being fetched again, as
    /// its picture was forgotten.
    pub(super) fn refetch_view(&mut self, id: usize, index: usize) {
        self.views.insert((id, index), Viewing::Loading);
    }

    /// Returns whether a wallpaper asked for can be shown yet.
    pub(super) fn viewing(&self, id: usize, index: usize) -> Option<&Viewing> {
        self.views.get(&(id, index))
    }

    pub(super) fn section(&self) -> Section {
        self.section
    }

    /// Returns how far the section is scrolled.
    pub(super) fn scroll(&self) -> u16 {
        self.scroll
    }

    pub(super) fn wide(&self) -> bool {
        self.wide
    }

    /// Returns the wallpaper under the cursor in the wallpapers section.
    pub(super) fn wallpaper_cursor(&self) -> usize {
        self.wallpaper
    }

    /// Returns the file names of the wallpapers ticked for import: those
    /// the user ticked, or at first the one the preview is drawn over.
    pub(super) fn ticked(&self, id: usize) -> BTreeSet<String> {
        if let Some(ticked) = self.ticks.get(&id) {
            return ticked.clone();
        }
        match &self.loads[id] {
            Load::Ready(shown) => shown
                .wallpapers
                .first()
                .map(|w| w.file_name().to_owned())
                .into_iter()
                .collect(),
            _ => BTreeSet::new(),
        }
    }

    pub(super) fn quit(&self) -> bool {
        self.quit
    }

    /// Records how many themes the list shows at once, for paging.
    pub(super) fn set_page(&mut self, rows: usize) {
        self.page = rows;
    }

    /// Records how far the section can scroll, as the last frame laid it
    /// out, and keeps the scroll within it.
    pub(super) fn set_scroll_max(&mut self, max: u16) {
        self.scroll_max = max;
        self.scroll = self.scroll.min(max);
    }

    /// Returns how far the help is scrolled.
    pub(super) fn help_scroll(&self) -> u16 {
        self.help_scroll
    }

    /// Records how far the help can scroll, as the last frame laid it out.
    pub(super) fn set_help_max(&mut self, max: u16) {
        self.help_max = max;
        self.help_scroll = self.help_scroll.min(max);
    }

    /// Returns the dialog's confirm state, for the event loop's tests.
    #[cfg(test)]
    pub(super) fn confirm(&self) -> Option<&Confirm> {
        match &self.overlay {
            Overlay::Import(Dialog::Confirm(confirm)) => Some(confirm),
            _ => None,
        }
    }

    /// Returns the selected theme, if it was read.
    fn shown(&self) -> Option<(usize, &Shown)> {
        let id = self.selected()?;
        match &self.loads[id] {
            Load::Ready(shown) => Some((id, shown)),
            _ => None,
        }
    }

    fn scroll_by(&mut self, delta: isize) {
        if self.section == Section::Wallpapers {
            let count = self.shown().map_or(0, |(_, s)| s.wallpapers.len());
            let last = count.saturating_sub(1);
            self.wallpaper = self.wallpaper.saturating_add_signed(delta).min(last);
            return;
        }
        self.scroll = scrolled(self.scroll, delta, self.scroll_max);
    }

    fn tick(&mut self) {
        if self.section != Section::Wallpapers {
            return;
        }
        let Some((id, shown)) = self.shown() else {
            return;
        };
        let Some(name) = shown
            .wallpapers
            .get(self.wallpaper)
            .map(|w| w.file_name().to_owned())
        else {
            return;
        };
        let mut ticked = self.ticked(id);
        if !ticked.remove(&name) {
            ticked.insert(name);
        }
        self.ticks.insert(id, ticked);
    }

    fn view(&mut self) -> Option<Command> {
        if self.viewing.take().is_some() || self.section != Section::Wallpapers {
            return None;
        }
        let (id, shown) = self.shown()?;
        let index = self.wallpaper;
        shown.wallpapers.get(index)?;
        self.viewing = Some(index);
        let ask = !matches!(self.views.get(&(id, index)), Some(Viewing::Ready));
        if ask {
            self.views.insert((id, index), Viewing::Loading);
        }
        ask.then_some(Command::ViewWallpaper { id, index })
    }

    fn move_by(&mut self, delta: isize) {
        let last = self.visible.len().saturating_sub(1);
        self.cursor = self.cursor.saturating_add_signed(delta).min(last);
    }

    fn escape(&mut self) {
        match self.input {
            Input::Search => {
                self.input = Input::Normal;
                self.filter.query.clear();
                self.refilter(self.selected());
            }
            Input::Normal if self.wide => self.wide = false,
            Input::Normal if self.viewing.is_some() => self.viewing = None,
            Input::Normal if !self.filter.is_empty() => {
                self.filter = Filter::default();
                self.refilter(self.selected());
            }
            Input::Normal => self.quit = true,
        }
    }

    /// Returns the collection after the one filtered by, in listing order,
    /// or none after the last.
    fn next_collection(&self) -> Option<&'static str> {
        let names: Vec<&'static str> = self.collections.iter().map(|c| c.name).collect();
        match self.filter.collection {
            None => names.first().copied(),
            Some(current) => names
                .iter()
                .position(|&n| n == current)
                .and_then(|i| names.get(i + 1))
                .copied(),
        }
    }

    /// Applies the filter again, keeping the theme `keep` selected if it is
    /// still shown, and otherwise the first.
    fn refilter(&mut self, keep: Option<usize>) {
        self.visible = self.filter.apply(&self.entries);
        self.cursor = keep
            .and_then(|id| self.visible.iter().position(|&v| v == id))
            .unwrap_or(0);
    }

    /// Applies the filter again, showing the theme `keep` even if the
    /// filter hides it, so that a selection never vanishes on its own.
    fn refilter_pinned(&mut self, keep: Option<usize>) {
        self.visible = self.filter.apply(&self.entries);
        if let Some(id) = keep {
            let at = self.visible.partition_point(|&v| v < id);
            if self.visible.get(at) != Some(&id) {
                self.visible.insert(at, id);
            }
            self.cursor = at;
        } else {
            self.cursor = 0;
        }
    }
}

/// Returns `scroll` moved by `delta` lines, within `0..=max`.
fn scrolled(scroll: u16, delta: isize, max: u16) -> u16 {
    let delta = i32::try_from(delta).unwrap_or(0);
    let scroll = (i32::from(scroll) + delta).clamp(0, i32::from(max));
    u16::try_from(scroll).unwrap_or(0)
}

#[cfg(test)]
pub(super) mod tests {
    use motif_core::{Mode, Options, Palette};

    use super::super::dialog::tests::confirm;
    use super::super::filter::ModeFilter;
    use super::super::filter::tests::item;
    use super::*;

    /// Returns a browser with four themes listed from two collections.
    pub(in crate::browse) fn app() -> App {
        let mut app = App::new(&["omarchy", "local"], true);
        app.receive(Message::Listed {
            collection: "omarchy",
            result: Ok(vec![
                item("Ash", "omarchy", None),
                item("Nord", "omarchy", None),
                item("Nord Light", "omarchy", None),
            ]),
        });
        app.receive(Message::Listed {
            collection: "local",
            result: Ok(vec![item("Mine", "local", Some(Mode::Dark))]),
        });
        app
    }

    fn names(app: &App) -> Vec<&str> {
        app.visible()
            .iter()
            .map(|&id| app.item(id).name.as_str())
            .collect()
    }

    pub(in crate::browse) fn listed(name: &str, bytes: Option<u64>) -> Listed {
        Listed {
            name: format!("backgrounds/{name}"),
            bytes,
            size: bytes.map(|_| (3840, 2160)),
        }
    }

    pub(in crate::browse) fn shown(mode: Mode) -> Box<Shown> {
        let mut theme = motif_core::source::load(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../motif-core/tests/fixtures/omarchy/themes/catppuccin"),
        )
        .unwrap()
        .theme;
        theme.mode = mode;
        let palette = Palette::from_theme(&theme, &Options::default()).unwrap();
        let ports = super::super::ports::of(&theme);
        Box::new(Shown {
            name: theme.name,
            kind: SourceKind::OmarchyColors,
            contrast: palette.validate().warnings,
            palette,
            warnings: Vec::new(),
            mockup: Ok(()),
            wallpaper: Ok(Some("backgrounds/1-sea.jpg".to_owned())),
            screenshot: Ok(None),
            ports,
            source: Source {
                link: Some("https://github.com/someone/omarchy-catppuccin-theme".to_owned()),
                remote: Some("someone/omarchy-catppuccin-theme".parse().unwrap()),
                commit: Some("0123456789abcdef0123456789abcdef01234567".to_owned()),
                path: None,
            },
            wallpapers: vec![
                listed("1-sea.jpg", Some(2_100_000)),
                listed("2-hills.png", Some(4_400_000)),
                listed("3-night.jpg", None),
            ],
            rejected: Vec::new(),
            skipped: Vec::new(),
            how: How {
                took: Duration::from_millis(1400),
                fresh: Fresh::Downloaded,
            },
        })
    }

    fn ready(app: &App, id: usize) -> &Shown {
        match app.load(id) {
            Load::Ready(shown) => shown,
            other => panic!("the theme was not read: {other:?}"),
        }
    }

    #[test]
    fn lists_collections_as_they_arrive() {
        let mut app = App::new(&["omarchy", "local"], false);
        assert_eq!(app.selected(), None);
        assert_eq!(app.collections()[0].state, Listing::Pending);
        app.receive(Message::Listed {
            collection: "local",
            result: Err("cannot read /x".to_owned()),
        });
        assert_eq!(
            app.collections()[1].state,
            Listing::Failed("cannot read /x".to_owned())
        );
        let app = self::app();
        assert_eq!(names(&app), ["Ash", "Nord", "Nord Light", "Mine"]);
        assert_eq!(app.collections()[0].state, Listing::Done(3));
        assert_eq!(app.selected(), Some(0));
    }

    #[test]
    fn moves_within_the_list() {
        let mut app = app();
        app.set_page(2);
        app.handle(Action::Move(-1));
        assert_eq!(app.cursor(), 0);
        app.handle(Action::Move(2));
        assert_eq!(app.cursor(), 2);
        app.handle(Action::Page(1));
        assert_eq!(app.cursor(), 3);
        app.handle(Action::Page(-1));
        assert_eq!(app.cursor(), 1);
        app.handle(Action::Last);
        assert_eq!(app.cursor(), 3);
        app.handle(Action::First);
        assert_eq!(app.cursor(), 0);
    }

    #[test]
    fn searches_as_you_type_and_escape_clears() {
        let mut app = app();
        app.handle(Action::Search);
        assert_eq!(app.input(), Input::Search);
        for c in "NORD".chars() {
            app.handle(Action::Type(c));
        }
        assert_eq!(names(&app), ["Nord", "Nord Light"]);
        app.handle(Action::Move(1));
        app.handle(Action::Erase);
        app.handle(Action::Accept);
        assert_eq!(app.input(), Input::Normal);
        assert_eq!(app.filter().query, "NOR");
        app.handle(Action::Search);
        app.handle(Action::Escape);
        assert_eq!(app.filter().query, "");
        assert_eq!(names(&app).len(), 4);
        assert!(!app.quit());
    }

    #[test]
    fn escape_leaves_full_screen_clears_filters_then_quits() {
        let mut app = app();
        app.handle(Action::CycleMode);
        app.handle(Action::Wide);
        assert!(app.wide());
        app.handle(Action::Escape);
        assert!(!app.wide());
        assert_eq!(app.filter().mode, ModeFilter::Dark);
        app.handle(Action::Escape);
        assert_eq!(app.filter().mode, ModeFilter::Any);
        assert!(!app.quit());
        app.handle(Action::Escape);
        assert!(app.quit());
    }

    #[test]
    fn cycles_through_collections() {
        let mut app = app();
        app.handle(Action::CycleCollection);
        assert_eq!(names(&app), ["Ash", "Nord", "Nord Light"]);
        app.handle(Action::CycleCollection);
        assert_eq!(names(&app), ["Mine"]);
        app.handle(Action::CycleCollection);
        assert_eq!(names(&app).len(), 4);
    }

    #[test]
    fn loads_the_selection_once_and_learns_its_mode() {
        let mut app = app();
        let now = Instant::now();
        app.handle(Action::Move(1));
        assert_eq!(app.wanted().map(|(id, _)| id), Some(1));
        app.mark_loading(1, now);
        assert_eq!(app.wanted(), None);
        assert!(app.loading());
        app.receive(Message::Step {
            id: 1,
            step: Step::Downloading,
        });
        assert!(matches!(
            app.load(1),
            Load::Loading(Progress {
                step: Step::Downloading,
                ..
            })
        ));
        app.receive(Message::Dropped { id: 1 });
        assert_eq!(app.wanted().map(|(id, _)| id), Some(1));
        app.mark_loading(1, now);
        app.receive(Message::Loaded {
            id: 1,
            result: Ok(shown(Mode::Light)),
        });
        assert!(!app.loading());
        assert_eq!(app.item(1).mode, Some(Mode::Light));
        assert!(app.tint_palette().is_some());
        app.handle(Action::ToggleTint);
        assert!(app.tint_palette().is_none());
        let mut untinted = App::new(&["omarchy"], false);
        untinted.handle(Action::ToggleTint);
        assert!(!untinted.tint());

        app.receive(Message::Loaded {
            id: 2,
            result: Err("cannot fetch".to_owned()),
        });
        assert_eq!(app.load(2), &Load::Failed("cannot fetch".to_owned()));
    }

    #[test]
    fn reads_ahead_of_the_selection() {
        let mut app = app();
        let ahead = |app: &App, count| -> Vec<usize> {
            app.ahead(count).iter().map(|(id, _)| *id).collect()
        };
        assert_eq!(ahead(&app, 2), [1, 2]);
        app.mark_loading(1, Instant::now());
        assert_eq!(ahead(&app, 2), [2]);
        app.handle(Action::Last);
        assert_eq!(ahead(&app, 3), [] as [usize; 0]);
    }

    #[test]
    fn checks_a_saved_copy_once_and_probes_unknown_sizes_once() {
        let mut app = app();
        let mut saved = shown(Mode::Dark);
        saved.how.fresh = Fresh::Saved;
        app.receive(Message::Loaded {
            id: 0,
            result: Ok(saved),
        });
        let (id, location, commit) = app.to_check().unwrap();
        assert_eq!(id, 0);
        assert!(matches!(location, Location::Remote(_)));
        assert_eq!(commit.len(), 40);
        app.mark_checking(0);
        assert_eq!(app.to_check(), None);
        app.receive(Message::Checked {
            id: 0,
            result: Err("offline".to_owned()),
        });
        assert_eq!(
            ready(&app, 0).how.fresh,
            Fresh::Unchecked("offline".to_owned())
        );

        let (_, _, _, names) = app.to_probe().unwrap();
        assert_eq!(names, ["backgrounds/3-night.jpg"]);
        app.mark_probing(0);
        assert_eq!(app.to_probe(), None);
        app.receive(Message::Probed {
            id: 0,
            wallpapers: vec![listed("3-night.jpg", Some(900_000))],
        });
        assert_eq!(ready(&app, 0).wallpapers[2].bytes, Some(900_000));
    }

    #[test]
    fn keeps_a_selection_its_new_mode_would_hide() {
        let mut app = app();
        app.handle(Action::CycleMode);
        // Only the theme known to be dark is shown.
        assert_eq!(names(&app), ["Mine"]);
        // It turns out light once read, and stays selected.
        app.receive(Message::Loaded {
            id: 3,
            result: Ok(shown(Mode::Light)),
        });
        assert_eq!(app.selected(), Some(3));
        assert_eq!(names(&app), ["Mine"]);
        // Filtering again hides it.
        app.handle(Action::CycleMode);
        assert_eq!(names(&app), ["Mine"]);
        app.handle(Action::CycleMode);
        app.handle(Action::CycleMode);
        assert_eq!(names(&app), [] as [&str; 0]);
    }

    #[test]
    fn moves_through_sections_and_scrolls_within_them() {
        let mut app = app();
        assert_eq!(app.section(), Section::Overview);
        app.handle(Action::Section(-1));
        assert_eq!(app.section(), Section::Notes);
        app.handle(Action::Section(1));
        app.handle(Action::Section(1));
        assert_eq!(app.section(), Section::Colors);
        app.set_scroll_max(5);
        app.handle(Action::Scroll(3));
        app.handle(Action::Scroll(3));
        assert_eq!(app.scroll(), 5);
        app.handle(Action::Scroll(-9));
        assert_eq!(app.scroll(), 0);
        app.handle(Action::Scroll(2));
        // Another section, or another theme, starts at the top.
        app.handle(Action::Section(1));
        assert_eq!(app.scroll(), 0);
        app.handle(Action::Section(-1));
        app.handle(Action::Scroll(2));
        app.handle(Action::Move(1));
        assert_eq!(app.scroll(), 0);
        // A layout with less to scroll keeps the scroll within it.
        app.set_scroll_max(9);
        app.handle(Action::Scroll(8));
        app.set_scroll_max(4);
        assert_eq!(app.scroll(), 4);
    }

    #[test]
    fn ticks_and_views_wallpapers() {
        let mut app = app();
        app.receive(Message::Loaded {
            id: 0,
            result: Ok(shown(Mode::Dark)),
        });
        assert_eq!(app.ticked(0), BTreeSet::from(["1-sea.jpg".to_owned()]));
        // Ticking and viewing work in the wallpapers section only.
        app.handle(Action::Tick);
        assert_eq!(app.handle(Action::View), None);
        assert_eq!(app.ticked(0).len(), 1);
        for _ in 0..3 {
            app.handle(Action::Section(1));
        }
        assert_eq!(app.section(), Section::Wallpapers);
        app.handle(Action::Tick);
        assert!(app.ticked(0).is_empty());
        app.handle(Action::Scroll(5));
        assert_eq!(app.wallpaper_cursor(), 2);
        app.handle(Action::Tick);
        assert_eq!(app.ticked(0), BTreeSet::from(["3-night.jpg".to_owned()]));

        assert_eq!(
            app.handle(Action::View),
            Some(Command::ViewWallpaper { id: 0, index: 2 })
        );
        assert_eq!(app.picture(), Picture::Wallpaper(2));
        assert_eq!(app.viewing(0, 2), Some(&Viewing::Loading));
        app.receive(Message::Viewed {
            id: 0,
            index: 2,
            result: Ok(()),
        });
        // v again, p or Esc goes back to the preview; a wallpaper already
        // fetched is not asked for again.
        app.handle(Action::View);
        assert_eq!(app.picture(), Picture::Mockup);
        assert_eq!(app.handle(Action::View), None);
        assert_eq!(app.picture(), Picture::Wallpaper(2));
        app.handle(Action::TogglePicture);
        assert_eq!(app.picture(), Picture::Mockup);
        app.handle(Action::View);
        app.handle(Action::Escape);
        assert_eq!(app.picture(), Picture::Mockup);
        assert!(!app.quit());

        assert_eq!(
            app.handle(Action::Import),
            Some(Command::PrepareImport {
                id: 0,
                ticked: Some(BTreeSet::from(["3-night.jpg".to_owned()])),
            })
        );
    }

    #[test]
    fn imports_through_a_confirmation() {
        let mut app = app();
        assert_eq!(
            app.handle(Action::Import),
            Some(Command::PrepareImport {
                id: 0,
                ticked: None,
            })
        );
        assert!(matches!(
            app.overlay(),
            Overlay::Import(Dialog::Preparing { .. })
        ));
        // Keys for the list do nothing while the dialog is open.
        app.handle(Action::Move(1));
        assert_eq!(app.cursor(), 0);

        app.receive(Message::Import(Dialog::Confirm(confirm())));
        app.handle(Action::Move(1));
        app.handle(Action::Toggle);
        assert_eq!(app.confirm().unwrap().chosen(), ["1.jpg", "2.png"]);
        assert_eq!(
            app.handle(Action::Confirm),
            Some(Command::Import {
                wallpapers: vec!["1.jpg".into(), "2.png".into()],
                overwrite: false,
            })
        );
        assert!(matches!(
            app.overlay(),
            Overlay::Import(Dialog::Working { .. })
        ));
        assert_eq!(app.handle(Action::Close), None);
        app.receive(Message::Import(Dialog::Done {
            lines: vec!["saved".into()],
        }));
        app.handle(Action::Close);
        assert_eq!(app.overlay(), &Overlay::None);
    }

    #[test]
    fn refuses_to_replace_a_palette_without_overwrite() {
        let mut app = app();
        app.handle(Action::Import);
        let mut existing = confirm();
        existing.exists = true;
        app.receive(Message::Import(Dialog::Confirm(existing)));
        assert_eq!(app.handle(Action::Confirm), None);
        app.handle(Action::ToggleOverwrite);
        assert!(matches!(
            app.handle(Action::Confirm),
            Some(Command::Import {
                overwrite: true,
                ..
            })
        ));
    }

    #[test]
    fn cancels_an_import_and_quits_from_anywhere() {
        let mut app = app();
        app.handle(Action::Import);
        assert_eq!(app.handle(Action::Escape), Some(Command::CancelImport));
        assert_eq!(app.overlay(), &Overlay::None);
        // A late answer for a closed dialog is ignored.
        app.receive(Message::Import(Dialog::Confirm(confirm())));
        assert_eq!(app.overlay(), &Overlay::None);

        app.handle(Action::Import);
        app.receive(Message::Import(Dialog::Confirm(confirm())));
        assert_eq!(app.handle(Action::Quit), Some(Command::CancelImport));
        assert!(app.quit());
    }

    #[test]
    fn shows_help_until_a_key() {
        let mut app = app();
        app.handle(Action::Help);
        assert_eq!(app.overlay(), &Overlay::Help);
        app.set_help_max(3);
        app.handle(Action::Scroll(5));
        assert_eq!(app.help_scroll(), 3);
        assert_eq!(app.overlay(), &Overlay::Help);
        app.handle(Action::Move(1));
        assert_eq!(app.help_scroll(), 0);
        assert_eq!(app.overlay(), &Overlay::None);
        assert_eq!(app.cursor(), 0);
        app.handle(Action::TogglePicture);
        assert_eq!(app.picture(), Picture::Screenshot);
    }
}
