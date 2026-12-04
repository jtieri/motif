//! The browser's state and how keys and finished work change it.
//!
//! Nothing here touches the terminal, the network or the disk: [`App`]
//! takes [`Action`]s from the keyboard and [`Message`]s from the workers,
//! and says what work to start through the [`Command`]s it returns and the
//! state the event loop reads back.

use motif_core::listing::Item;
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
    /// Clears the search or the filters, or quits when there are none.
    Escape,
    /// Shows dark, light or all themes, in turn.
    CycleMode,
    /// Shows each collection, or all, in turn.
    CycleCollection,
    /// Turns retinting the terminal on or off.
    ToggleTint,
    /// Shows the mockup or the author's screenshot.
    TogglePicture,
    /// Shows or hides the list of keys.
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
    /// Fetch the theme in full and say what importing it would write.
    PrepareImport(usize),
    /// Import the prepared theme with these wallpapers.
    Import {
        /// The wallpapers to copy, by file name.
        wallpapers: Vec<String>,
        /// Whether an existing palette or wallpaper may be replaced.
        overwrite: bool,
    },
    /// Drop the prepared theme without importing it.
    CancelImport,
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
    /// An import moved on.
    Import(Dialog),
}

/// What is known of a listed theme.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Load {
    /// It has not been read.
    Idle,
    /// It is being read.
    Loading,
    /// It was read.
    Ready(Box<Shown>),
    /// It could not be read; this says why.
    Failed(String),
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
    /// Problems found reading the theme.
    pub(super) warnings: Vec<String>,
    /// Whether the mockup was drawn, or why not.
    pub(super) mockup: Result<(), String>,
    /// The wallpaper the mockup is drawn over, or why there is none.
    pub(super) wallpaper: Result<Option<String>, String>,
    /// The author's screenshot, or why it cannot be shown.
    pub(super) screenshot: Result<Option<String>, String>,
    /// What the registry says about the theme, if it knows it.
    pub(super) ports: Option<Known>,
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
    /// The list of keys.
    Help,
    /// An import.
    Import(Dialog),
}

/// Which picture of the selected theme is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Picture {
    /// The mockup of the desktop wearing the palette.
    Mockup,
    /// The author's screenshot.
    Screenshot,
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
    can_tint: bool,
    tint: bool,
    picture: Picture,
    page: usize,
    quit: bool,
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
            can_tint: tint,
            tint,
            picture: Picture::Mockup,
            page: 10,
            quit: false,
        }
    }

    /// Applies a key's action and returns the work it starts.
    pub(super) fn handle(&mut self, action: Action) -> Option<Command> {
        if action == Action::Quit {
            self.quit = true;
            return self.cancel_import();
        }
        match &mut self.overlay {
            Overlay::Import(_) => return self.handle_import(action),
            Overlay::Help => {
                self.overlay = Overlay::None;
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
            Action::ToggleTint => self.tint = self.can_tint && !self.tint,
            Action::TogglePicture => {
                self.picture = match self.picture {
                    Picture::Mockup => Picture::Screenshot,
                    Picture::Screenshot => Picture::Mockup,
                };
            }
            Action::Help => self.overlay = Overlay::Help,
            Action::Import => {
                let id = self.selected()?;
                self.overlay = Overlay::Import(Dialog::Preparing {
                    name: self.entries[id].item.name.clone(),
                });
                return Some(Command::PrepareImport(id));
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
            Message::Loaded { id, result } => {
                let Some(load) = self.loads.get_mut(id) else {
                    return;
                };
                *load = match result {
                    Ok(shown) => {
                        let mode = shown.palette.meta.mode;
                        self.entries[id].item.mode = Some(mode);
                        self.entries[id].known = shown.ports.as_ref().map(|p| p.variant.clone());
                        Load::Ready(shown)
                    }
                    Err(message) => Load::Failed(message),
                };
                // Learning a mode can hide a theme; the one selected stays.
                let selected = self.selected();
                self.refilter_pinned(selected);
            }
            Message::Dropped { id } => {
                if let Some(load @ Load::Loading) = self.loads.get_mut(id) {
                    *load = Load::Idle;
                }
            }
            Message::Import(dialog) => {
                if matches!(self.overlay, Overlay::Import(_)) {
                    self.overlay = Overlay::Import(dialog);
                }
            }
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

    /// Records that the theme `id` is being read.
    pub(super) fn mark_loading(&mut self, id: usize) {
        if let Some(load) = self.loads.get_mut(id) {
            *load = Load::Loading;
        }
    }

    /// Forgets what was read of the theme `id`, so that it is read again.
    pub(super) fn forget(&mut self, id: usize) {
        if let Some(load) = self.loads.get_mut(id) {
            *load = Load::Idle;
        }
    }

    /// Returns the palette to retint the terminal with: the selected
    /// theme's, once it is read, while retinting is on.
    pub(super) fn tint_palette(&self) -> Option<&Palette> {
        if !self.tint {
            return None;
        }
        match self.loads.get(self.selected()?)? {
            Load::Ready(shown) => Some(&shown.palette),
            _ => None,
        }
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

    pub(super) fn tint(&self) -> bool {
        self.tint
    }

    pub(super) fn picture(&self) -> Picture {
        self.picture
    }

    pub(super) fn quit(&self) -> bool {
        self.quit
    }

    /// Records how many themes the list shows at once, for paging.
    pub(super) fn set_page(&mut self, rows: usize) {
        self.page = rows;
    }

    /// Returns the dialog's confirm state, for the event loop's tests.
    #[cfg(test)]
    pub(super) fn confirm(&self) -> Option<&Confirm> {
        match &self.overlay {
            Overlay::Import(Dialog::Confirm(confirm)) => Some(confirm),
            _ => None,
        }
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
            wallpaper: Ok(None),
            screenshot: Ok(None),
            ports,
        })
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
    fn escape_clears_filters_then_quits() {
        let mut app = app();
        app.handle(Action::CycleMode);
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
        app.handle(Action::Move(1));
        assert_eq!(app.wanted().map(|(id, _)| id), Some(1));
        app.mark_loading(1);
        assert_eq!(app.wanted(), None);
        app.receive(Message::Dropped { id: 1 });
        assert_eq!(app.wanted().map(|(id, _)| id), Some(1));
        app.mark_loading(1);
        app.receive(Message::Loaded {
            id: 1,
            result: Ok(shown(Mode::Light)),
        });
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
    fn imports_through_a_confirmation() {
        let mut app = app();
        assert_eq!(app.handle(Action::Import), Some(Command::PrepareImport(0)));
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
        app.handle(Action::Move(1));
        assert_eq!(app.overlay(), &Overlay::None);
        assert_eq!(app.cursor(), 0);
        app.handle(Action::TogglePicture);
        assert_eq!(app.picture(), Picture::Screenshot);
    }
}
