//! The work the browser does off its UI thread.
//!
//! Each kind of work has one thread, so that the network is used for one
//! theme at a time and a slow fetch never holds up drawing. Requests to read
//! a theme or encode a picture are only worth doing for the newest: a thread
//! that finds several waiting does the last and drops the rest.

use std::io::Cursor;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use image::{DynamicImage, ImageReader, RgbaImage};
use motif_core::cache::Cache;
use motif_core::listing::{Collection, Location};
use motif_core::peek::{self, Picture as Shot, PictureError};
use motif_core::registry::Registry;
use motif_core::{Options, Palette};
use motif_render::{Fonts, Size, Wallpaper};
use ratatui::layout::Size as Cells;
use ratatui_image::picker::Picker;
use ratatui_image::protocol::Protocol;
use ratatui_image::{FilterType, Resize};

use super::app::{Message, Picture, Shown};
use super::dialog::{Choice, Confirm, Dialog};
use crate::import::{self, Request, Wallpapers};
use crate::locate::{self, Located};

/// The size mockups are drawn at, shrunk to fit the terminal later.
const MOCKUP: (u32, u32) = (1280, 720);

/// The largest a screenshot is kept at.
const SCREENSHOT: (u32, u32) = (1280, 800);

/// The most memory decoding a screenshot may take.
const MAX_DECODE: u64 = 512 * 1024 * 1024;

/// Which picture of which theme, at which size in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Key {
    pub(super) id: usize,
    pub(super) picture: Picture,
    pub(super) width: u16,
    pub(super) height: u16,
}

impl Key {
    /// Returns the key of a theme's picture drawn in `area`.
    pub(super) fn new(id: usize, picture: Picture, area: ratatui::layout::Rect) -> Self {
        Self {
            id,
            picture,
            width: area.width,
            height: area.height,
        }
    }
}

/// What a worker sends back.
pub(super) enum Reply {
    /// Something for the browser's state.
    App(Message),
    /// The pictures of a theme that was read.
    Pictures {
        id: usize,
        mockup: Option<Arc<DynamicImage>>,
        screenshot: Option<Arc<DynamicImage>>,
    },
    /// A picture encoded for the terminal, or why it could not be.
    Encoded {
        key: Key,
        result: Result<Protocol, String>,
    },
    /// A request to encode a picture was dropped for a newer one.
    EncodeDropped { key: Key },
    /// An import moved on.
    Import {
        /// Which import, counting from 1, so that a cancelled one's last
        /// word is told from the current one's.
        generation: u64,
        dialog: Dialog,
    },
}

impl std::fmt::Debug for Reply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::App(message) => f.debug_tuple("App").field(message).finish(),
            Self::Pictures { id, .. } => f.debug_struct("Pictures").field("id", id).finish(),
            Self::Encoded { key, result } => f
                .debug_struct("Encoded")
                .field("key", key)
                .field("ok", &result.is_ok())
                .finish(),
            Self::EncodeDropped { key } => {
                f.debug_struct("EncodeDropped").field("key", key).finish()
            }
            Self::Import { generation, dialog } => f
                .debug_struct("Import")
                .field("generation", generation)
                .field("dialog", dialog)
                .finish(),
        }
    }
}

/// The browser's workers.
#[derive(Debug)]
pub(super) struct Workers {
    load: Sender<(usize, Location)>,
    encode: Sender<(Key, Arc<DynamicImage>)>,
    replies: Sender<Reply>,
    import: Option<Sender<Option<Decision>>>,
    generation: u64,
}

/// What the user decided in the import dialog.
#[derive(Debug)]
struct Decision {
    wallpapers: Vec<String>,
    overwrite: bool,
}

impl Workers {
    /// Starts the workers, which list `collections` right away, and returns
    /// them with the channel their replies arrive on.
    pub(super) fn start(
        collections: Vec<Box<dyn Collection>>,
        cache: Cache,
        picker: Picker,
    ) -> (Self, Receiver<Reply>) {
        let (replies, inbox) = mpsc::channel();

        let tx = replies.clone();
        thread::spawn(move || {
            for collection in collections {
                let result = collection.list().map_err(|err| crate::describe(&err));
                let message = Message::Listed {
                    collection: collection.name(),
                    result,
                };
                if tx.send(Reply::App(message)).is_err() {
                    return;
                }
            }
        });

        let (load, requests) = mpsc::channel();
        let tx = replies.clone();
        thread::spawn(move || loader(&requests, &tx, &cache));

        let (encode, requests) = mpsc::channel();
        let tx = replies.clone();
        thread::spawn(move || encoder(&requests, &tx, &picker));

        let workers = Self {
            load,
            encode,
            replies,
            import: None,
            generation: 0,
        };
        (workers, inbox)
    }

    /// Asks for the theme `id` at `location` to be read.
    pub(super) fn load(&self, id: usize, location: Location) {
        let _ = self.load.send((id, location));
    }

    /// Asks for a picture to be encoded at the size `key` gives.
    pub(super) fn encode(&self, key: Key, image: Arc<DynamicImage>) {
        let _ = self.encode.send((key, image));
    }

    /// Starts preparing an import of the theme at `location`: fetching it
    /// in full and saying what importing it would write.
    pub(super) fn prepare_import(&mut self, name: String, location: Location) {
        let (decide, decision) = mpsc::channel();
        self.import = Some(decide);
        self.generation += 1;
        let generation = self.generation;
        let tx = self.replies.clone();
        thread::spawn(move || {
            let send = |dialog| tx.send(Reply::Import { generation, dialog }).is_ok();
            if let Some(dialog) = run_import(&name, location, send, &decision) {
                send(dialog);
            }
        });
    }

    /// Returns the current import's generation.
    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    /// Imports the prepared theme.
    pub(super) fn import(&mut self, wallpapers: Vec<String>, overwrite: bool) {
        if let Some(decide) = &self.import {
            let _ = decide.send(Some(Decision {
                wallpapers,
                overwrite,
            }));
        }
    }

    /// Drops the prepared theme.
    pub(super) fn cancel_import(&mut self) {
        if let Some(decide) = self.import.take() {
            let _ = decide.send(None);
        }
    }
}

fn loader(requests: &Receiver<(usize, Location)>, tx: &Sender<Reply>, cache: &Cache) {
    let mut fonts = None;
    while let Ok(mut request) = requests.recv() {
        while let Ok(newer) = requests.try_recv() {
            let _ = tx.send(Reply::App(Message::Dropped { id: request.0 }));
            request = newer;
        }
        let (id, location) = request;
        let fonts = fonts.get_or_insert_with(Fonts::system);
        let (result, pictures) = match read(&location, cache, fonts) {
            Ok((shown, mockup, screenshot)) => (Ok(shown), Some((mockup, screenshot))),
            Err(message) => (Err(message), None),
        };
        if let Some((mockup, screenshot)) = pictures {
            let _ = tx.send(Reply::Pictures {
                id,
                mockup,
                screenshot,
            });
        }
        if tx.send(Reply::App(Message::Loaded { id, result })).is_err() {
            return;
        }
    }
}

type Read = (
    Box<Shown>,
    Option<Arc<DynamicImage>>,
    Option<Arc<DynamicImage>>,
);

/// Reads a theme and draws its pictures.
fn read(location: &Location, cache: &Cache, fonts: &Fonts) -> Result<Read, String> {
    let peek = peek::peek(location, cache).map_err(|err| crate::describe(&err))?;
    let theme = &peek.loaded.theme;
    let mut palette = Palette::from_theme(theme, &Options::default()).map_err(|err| {
        format!(
            "cannot name a palette after {:?}: {}",
            theme.name,
            err.kind()
        )
    })?;
    // The palette names the registry's ports, as an import's does.
    if let Some(m) = Registry::builtin().find(theme) {
        m.variant.apply(&mut palette);
    }
    let report = palette.validate();

    let (wallpaper, wallpaper_note) = match peek.wallpaper {
        Ok(Some(shot)) => match Wallpaper::decode(&shot.bytes) {
            Ok(decoded) => (Some(decoded), Ok(Some(shot.name))),
            Err(err) => (
                None,
                Err(format!("{}: {}", shot.name, crate::describe(&err))),
            ),
        },
        Ok(None) => (None, Ok(None)),
        Err(err) => (None, Err(describe_picture(&err))),
    };
    let size = Size::new(MOCKUP.0, MOCKUP.1).map_err(|err| err.to_string())?;
    let (mockup, mockup_note) =
        match motif_render::render(&palette, wallpaper.as_ref(), size, fonts) {
            Ok(preview) => {
                let pixels = preview.pixels().to_vec();
                match RgbaImage::from_raw(preview.width(), preview.height(), pixels) {
                    Some(image) => (Some(Arc::new(DynamicImage::ImageRgba8(image))), Ok(())),
                    None => (
                        None,
                        Err("the preview has the wrong size, which is a bug in motif".to_owned()),
                    ),
                }
            }
            Err(err) => (None, Err(crate::describe(&err))),
        };

    let (screenshot, screenshot_note) = match peek.screenshot {
        Ok(Some(shot)) => match decode(&shot) {
            Ok(image) => (Some(Arc::new(image)), Ok(Some(shot.name))),
            Err(message) => (None, Err(format!("{}: {message}", shot.name))),
        },
        Ok(None) => (None, Ok(None)),
        Err(err) => (None, Err(describe_picture(&err))),
    };

    let shown = Shown {
        name: theme.name.clone(),
        kind: theme.provenance.kind,
        contrast: report.warnings,
        warnings: peek
            .loaded
            .warnings
            .iter()
            .map(ToString::to_string)
            .collect(),
        palette,
        mockup: mockup_note,
        wallpaper: wallpaper_note,
        screenshot: screenshot_note,
        ports: super::ports::of(theme),
    };
    Ok((Box::new(shown), mockup, screenshot))
}

fn describe_picture(err: &PictureError) -> String {
    crate::describe(err)
}

/// Decodes a screenshot within memory limits and shrinks it to the size
/// it is shown at.
fn decode(shot: &Shot) -> Result<DynamicImage, String> {
    let format = image::ImageFormat::from_extension(shot.format.as_str())
        .ok_or_else(|| format!("{} images cannot be shown", shot.format))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(shot.width);
    limits.max_image_height = Some(shot.height);
    limits.max_alloc = Some(MAX_DECODE);
    let mut reader = ImageReader::with_format(Cursor::new(&shot.bytes), format);
    reader.limits(limits);
    let image = reader.decode().map_err(|err| err.to_string())?;
    Ok(
        if image.width() > SCREENSHOT.0 || image.height() > SCREENSHOT.1 {
            image.thumbnail(SCREENSHOT.0, SCREENSHOT.1)
        } else {
            image
        },
    )
}

fn encoder(requests: &Receiver<(Key, Arc<DynamicImage>)>, tx: &Sender<Reply>, picker: &Picker) {
    while let Ok(mut request) = requests.recv() {
        while let Ok(newer) = requests.try_recv() {
            let _ = tx.send(Reply::EncodeDropped { key: request.0 });
            request = newer;
        }
        let (key, image) = request;
        let cells = Cells::new(key.width, key.height);
        let result = picker
            .new_protocol(
                (*image).clone(),
                cells,
                Resize::Fit(Some(FilterType::Triangle)),
            )
            .map_err(|err| err.to_string());
        if tx.send(Reply::Encoded { key, result }).is_err() {
            return;
        }
    }
}

/// Fetches a theme in full, offers it for import through `send`, and
/// imports it if the user confirms. Returns the dialog to end on, or `None`
/// if the import was cancelled.
fn run_import(
    name: &str,
    location: Location,
    send: impl Fn(Dialog) -> bool,
    decision: &Receiver<Option<Decision>>,
) -> Option<Dialog> {
    let failed = |message: String| Some(Dialog::Failed { message });
    let located = match location {
        Location::Remote(remote) => match locate::fetch_entry(remote) {
            Ok(located) => located,
            Err(err) => return failed(crate::describe(&err)),
        },
        Location::Folder(path) | Location::File(path) => Located::Local(path),
        other => return failed(format!("cannot import {other} from the browser yet")),
    };
    let loaded = match located.load() {
        Ok(loaded) => loaded,
        Err(err) => return failed(crate::describe(&err)),
    };
    let palette = match Palette::from_theme(&loaded.theme, &Options::default()) {
        Ok(palette) => palette,
        Err(err) => {
            return failed(format!(
                "cannot name a palette after {name:?}: {}; use motif import --slug",
                err.kind()
            ));
        }
    };
    let slug = palette.meta.slug;
    let scan = match located.wallpapers() {
        Ok(scan) => scan,
        Err(err) => return failed(crate::describe(&err)),
    };
    let output_dir = import::default_output_dir();
    let palette_path = output_dir.as_ref().map(|d| d.join(format!("{slug}.json")));
    let confirm = Confirm {
        name: name.to_owned(),
        exists: palette_path
            .as_ref()
            .is_some_and(|p| p.symlink_metadata().is_ok()),
        palette: palette_path,
        wallpaper_dir: import::wallpaper_dir(&slug),
        choices: scan
            .images
            .iter()
            .enumerate()
            .map(|(i, image)| Choice {
                name: image.name.clone(),
                detail: format!(
                    "{}x{}, {}",
                    image.width,
                    image.height,
                    crate::wallpapers::size(image.bytes)
                ),
                // The first is the one the mockup is drawn over.
                checked: i == 0,
            })
            .collect(),
        rejected: scan.rejected.iter().map(ToString::to_string).collect(),
        cursor: 0,
        overwrite: false,
    };
    if !send(Dialog::Confirm(confirm)) {
        return None;
    }
    let Ok(Some(decision)) = decision.recv() else {
        // Cancelled: the fetched repository is removed as `located` drops.
        return None;
    };
    let Some(output_dir) = output_dir else {
        return failed(crate::describe(&import::ImportError::NoConfigHome));
    };
    let request = Request {
        options: Options::default(),
        wallpapers: if decision.wallpapers.is_empty() {
            Wallpapers::None
        } else {
            Wallpapers::Named(decision.wallpapers)
        },
        main_wallpaper: None,
        output_dir: Some(output_dir),
        overwrite: if decision.overwrite {
            motif_core::store::Overwrite::Allow
        } else {
            motif_core::store::Overwrite::Never
        },
        ports: true,
    };
    match import::import(&located, &loaded, &request) {
        Ok(outcome) => Some(Dialog::Done {
            lines: done_lines(&outcome, &located, loaded.warnings.len()),
        }),
        Err(err) => failed(crate::describe(&err)),
    }
}

/// Says what an import wrote and what to do next, as `motif import` does.
fn done_lines(outcome: &import::Outcome, located: &Located, warnings: usize) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(path) = &outcome.saved {
        lines.push(format!("Saved {}.", path.display()));
    }
    if let Some((count, folder)) = &outcome.copied {
        let noun = if *count == 1 {
            "wallpaper"
        } else {
            "wallpapers"
        };
        lines.push(format!("Copied {count} {noun} into {}.", folder.display()));
    }
    if let Some(path) = &outcome.saved {
        lines.push("To keep it on every machine, run:".to_owned());
        lines.push(format!("  dots capture {}", path.display()));
        lines.push("  dots push".to_owned());
    }
    if let Located::Fetched(checkout) = located {
        let skipped = checkout.skipped().len();
        if skipped > 0 {
            lines.push(format!(
                "{skipped} files of the repository were left out; motif import lists them."
            ));
        }
    }
    if warnings > 0 {
        lines.push(format!(
            "{warnings} lines of the theme file were skipped; motif import lists them."
        ));
    }
    let pairs = outcome.contrast.len();
    if pairs > 0 {
        let noun = if pairs == 1 { "pair is" } else { "pairs are" };
        lines.push(format!("{pairs} color {noun} below WCAG contrast."));
    }
    lines
}
