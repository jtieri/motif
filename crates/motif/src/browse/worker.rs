//! The work the browser does off its UI thread.
//!
//! The selected theme is read on a thread of its own, so that nothing else
//! ever holds it up; a request that finds newer ones waiting is dropped
//! for the newest. A second thread does the rest, one job at a time and
//! only when the event loop hands it one: checking a theme read from
//! motif's saved copy against its repository, learning the sizes of its
//! wallpapers, and reading the next themes in the list ahead of time. At
//! most two requests reach the network at once.
//!
//! Pictures are encoded for the terminal on a third thread, and an import
//! runs on a thread of its own.

use std::collections::BTreeSet;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Instant;

use image::imageops::FilterType;
use image::{DynamicImage, ImageReader, RgbaImage};
use motif_core::cache::Cache;
use motif_core::fetch::{self, Remote};
use motif_core::kept;
use motif_core::listing::{Collection, Location};
use motif_core::peek::{self, PEEK_LIMITS, Picture as Shot};
use motif_core::registry::Registry;
use motif_core::{Options, Palette};
use motif_render::{Fonts, Size, Wallpaper};
use ratatui::layout::Size as Cells;
use ratatui_image::picker::Picker;
use ratatui_image::protocol::Protocol;
use ratatui_image::{FilterType as Filter, Resize};

use super::app::{Fresh, How, Message, Picture, Shown, Source, Step};
use super::dialog::{Choice, Confirm, Dialog};
use super::stash::{Fit, Identity, Stash};
use crate::import::{self, Request, Wallpapers};
use crate::locate::{self, Located};

/// The size previews are drawn at, shrunk to fit the terminal later.
const MOCKUP: (u32, u32) = (1280, 720);

/// The largest a picture shown on its own is kept at.
const SHOW: (u32, u32) = (1280, 800);

/// The most memory decoding a picture may take.
const MAX_DECODE: u64 = 512 * 1024 * 1024;

/// The most wallpapers of one theme whose sizes are asked for.
const MAX_PROBES: usize = 40;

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
    /// A wallpaper asked for, ready to show.
    Wallpaper {
        id: usize,
        index: usize,
        image: Arc<DynamicImage>,
    },
    /// A picture encoded for the terminal, or why it could not be.
    Encoded {
        key: Key,
        result: Result<Protocol, String>,
    },
    /// A request to encode a picture was dropped for a newer one.
    EncodeDropped { key: Key },
    /// The background thread finished its job and can take another.
    Idle,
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
            Self::Wallpaper { id, index, .. } => f
                .debug_struct("Wallpaper")
                .field("id", id)
                .field("index", index)
                .finish(),
            Self::Encoded { key, result } => f
                .debug_struct("Encoded")
                .field("key", key)
                .field("ok", &result.is_ok())
                .finish(),
            Self::EncodeDropped { key } => {
                f.debug_struct("EncodeDropped").field("key", key).finish()
            }
            Self::Idle => f.write_str("Idle"),
            Self::Import { generation, dialog } => f
                .debug_struct("Import")
                .field("generation", generation)
                .field("dialog", dialog)
                .finish(),
        }
    }
}

/// Where a theme's pictures are read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Pictures {
    /// A repository at a commit.
    Fetched { remote: Remote, commit: String },
    /// A theme folder on this machine.
    Folder(PathBuf),
}

impl Pictures {
    /// Returns where the pictures of a theme that was read are, if it has
    /// any.
    pub(super) fn of(source: &Source) -> Option<Self> {
        match (&source.remote, &source.commit, &source.path) {
            (Some(remote), Some(commit), _) => Some(Self::Fetched {
                remote: remote.clone(),
                commit: commit.clone(),
            }),
            (_, _, Some(path)) if path.is_dir() => Some(Self::Folder(path.clone())),
            _ => None,
        }
    }
}

/// Work for the thread that reads the selected theme.
#[derive(Debug)]
enum Front {
    Load {
        id: usize,
        location: Location,
    },
    View {
        id: usize,
        index: usize,
        name: String,
        from: Pictures,
    },
}

/// Work for the background thread.
#[derive(Debug)]
enum Back {
    Load {
        id: usize,
        location: Location,
    },
    Check {
        id: usize,
        location: Location,
        commit: String,
    },
    Probe {
        id: usize,
        remote: Remote,
        commit: String,
        names: Vec<String>,
    },
}

/// The browser's workers.
#[derive(Debug)]
pub(super) struct Workers {
    front: Sender<Front>,
    back: Sender<Back>,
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

/// What a reading thread works with.
struct Context {
    cache: Cache,
    stash: Arc<Stash>,
    fonts: Option<Fonts>,
}

impl Context {
    fn fonts(&mut self) -> &Fonts {
        self.fonts.get_or_insert_with(Fonts::system)
    }
}

impl Workers {
    /// Starts the workers, which list `collections` right away, and returns
    /// them with the channel their replies arrive on.
    pub(super) fn start(
        collections: Vec<Box<dyn Collection>>,
        cache: &Cache,
        picker: Picker,
    ) -> (Self, Receiver<Reply>) {
        let (replies, inbox) = mpsc::channel();
        let stash = Arc::new(Stash::new(cache.clone()));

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

        let evicting = Arc::clone(&stash);
        thread::spawn(move || evicting.evict());

        let context = |stash: &Arc<Stash>| Context {
            cache: cache.clone(),
            stash: Arc::clone(stash),
            fonts: None,
        };
        let (front, requests) = mpsc::channel();
        let (tx, mut ctx) = (replies.clone(), context(&stash));
        thread::spawn(move || run_front(&requests, &tx, &mut ctx));

        let (back, requests) = mpsc::channel();
        let (tx, mut ctx) = (replies.clone(), context(&stash));
        thread::spawn(move || run_back(&requests, &tx, &mut ctx));

        let (encode, requests) = mpsc::channel();
        let tx = replies.clone();
        thread::spawn(move || encoder(&requests, &tx, &picker));

        let workers = Self {
            front,
            back,
            encode,
            replies,
            import: None,
            generation: 0,
        };
        (workers, inbox)
    }

    /// Asks for the selected theme `id` at `location` to be read.
    pub(super) fn load(&self, id: usize, location: Location) {
        let _ = self.front.send(Front::Load { id, location });
    }

    /// Asks for a wallpaper of the selected theme to be fetched to show.
    pub(super) fn view(&self, id: usize, index: usize, name: String, from: Pictures) {
        let _ = self.front.send(Front::View {
            id,
            index,
            name,
            from,
        });
    }

    /// Asks the background thread to read the theme `id` ahead of time.
    /// The event loop hands the background thread one job at a time.
    pub(super) fn read_ahead(&self, id: usize, location: Location) {
        let _ = self.back.send(Back::Load { id, location });
    }

    /// Asks the background thread whether the theme `id`, read from
    /// motif's saved copy at `commit`, is still current, and to read it
    /// again if not.
    pub(super) fn check(&self, id: usize, location: Location, commit: String) {
        let _ = self.back.send(Back::Check {
            id,
            location,
            commit,
        });
    }

    /// Asks the background thread for the sizes of a theme's wallpapers.
    pub(super) fn probe(&self, id: usize, remote: Remote, commit: String, names: Vec<String>) {
        let _ = self.back.send(Back::Probe {
            id,
            remote,
            commit,
            names,
        });
    }

    /// Asks for a picture to be encoded at the size `key` gives.
    pub(super) fn encode(&self, key: Key, image: Arc<DynamicImage>) {
        let _ = self.encode.send((key, image));
    }

    /// Starts preparing an import of the theme at `location`: fetching it
    /// in full and saying what importing it would write, with the
    /// wallpapers `ticked` checked, or the first if none were chosen.
    pub(super) fn prepare_import(
        &mut self,
        name: String,
        location: Location,
        ticked: Option<BTreeSet<String>>,
    ) {
        let (decide, decision) = mpsc::channel();
        self.import = Some(decide);
        self.generation += 1;
        let generation = self.generation;
        let tx = self.replies.clone();
        thread::spawn(move || {
            let send = |dialog| tx.send(Reply::Import { generation, dialog }).is_ok();
            if let Some(dialog) = run_import(&name, location, ticked.as_ref(), send, &decision) {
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

fn run_front(requests: &Receiver<Front>, tx: &Sender<Reply>, ctx: &mut Context) {
    while let Ok(mut job) = requests.recv() {
        while let Ok(newer) = requests.try_recv() {
            if let Front::Load { id, .. } = job {
                let _ = tx.send(Reply::App(Message::Dropped { id }));
            }
            job = newer;
        }
        let sent = match job {
            Front::Load { id, location } => load(id, &location, ctx, tx, true),
            Front::View {
                id,
                index,
                name,
                from,
            } => {
                let reply = match view(&name, &from, ctx) {
                    Ok(image) => Reply::Wallpaper {
                        id,
                        index,
                        image: Arc::new(image),
                    },
                    Err(why) => Reply::App(Message::Viewed {
                        id,
                        index,
                        result: Err(why),
                    }),
                };
                tx.send(reply).is_ok()
            }
        };
        if !sent {
            return;
        }
    }
}

fn run_back(requests: &Receiver<Back>, tx: &Sender<Reply>, ctx: &mut Context) {
    while let Ok(job) = requests.recv() {
        let sent = match job {
            Back::Load { id, location } => load(id, &location, ctx, tx, true),
            Back::Check {
                id,
                location,
                commit,
            } => check(id, &location, &commit, ctx, tx),
            Back::Probe {
                id,
                remote,
                commit,
                names,
            } => {
                let wallpapers = probe(&remote, &commit, &names, &ctx.stash);
                tx.send(Reply::App(Message::Probed { id, wallpapers }))
                    .is_ok()
            }
        };
        if !sent || tx.send(Reply::Idle).is_err() {
            return;
        }
    }
}

/// Reads a theme and sends what was read. Returns whether the browser is
/// still there to send to.
fn load(
    id: usize,
    location: &Location,
    ctx: &mut Context,
    tx: &Sender<Reply>,
    use_saved: bool,
) -> bool {
    let step = |step| {
        let _ = tx.send(Reply::App(Message::Step { id, step }));
    };
    let result = match read(location, ctx, &step, use_saved) {
        Ok((shown, mockup, screenshot)) => {
            let _ = tx.send(Reply::Pictures {
                id,
                mockup,
                screenshot,
            });
            Ok(shown)
        }
        Err(message) => Err(message),
    };
    tx.send(Reply::App(Message::Loaded { id, result })).is_ok()
}

/// Checks a theme read from motif's saved copy against its repository,
/// and reads it again if it changed. Returns whether the browser is still
/// there to send to.
fn check(
    id: usize,
    location: &Location,
    commit: &str,
    ctx: &mut Context,
    tx: &Sender<Reply>,
) -> bool {
    let Location::Remote(remote) = location else {
        return true;
    };
    let result = match fetch::head(remote, &ctx.cache, &PEEK_LIMITS) {
        Ok(head) if head == commit => Ok(()),
        Ok(_) => return load(id, location, ctx, tx, false),
        Err(err) => Err(crate::describe(&err)),
    };
    tx.send(Reply::App(Message::Checked { id, result })).is_ok()
}

type Read = (
    Box<Shown>,
    Option<Arc<DynamicImage>>,
    Option<Arc<DynamicImage>>,
);

/// Reads a theme and gets its pictures: from motif's saved copy when
/// `use_saved` allows and there is one, and otherwise from the theme
/// itself, saving what was read for next time.
fn read(
    location: &Location,
    ctx: &mut Context,
    step: &dyn Fn(Step),
    use_saved: bool,
) -> Result<Read, String> {
    let start = Instant::now();
    let (read, fresh) = open(location, ctx, step, use_saved)?;
    let theme = &read.loaded.theme;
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
    let source = source(location, &read);

    let mut wallpapers = read.wallpapers.clone();
    if let Some((remote, commit)) = read.origin() {
        for learned in ctx.stash.probes(remote, commit) {
            if let Some(w) = wallpapers.iter_mut().find(|w| w.name == learned.name) {
                *w = learned;
            }
        }
    }

    let (mockup, mockup_note, wallpaper_note) = preview(&read, &palette, ctx, step);
    let (screenshot, screenshot_note) = match &read.screenshot {
        Some(name) => {
            let got = picture(&read, name, Fit::Show, &ctx.stash, &|| {
                step(Step::Screenshot);
            });
            match got {
                Ok(image) => (Some(Arc::new(image)), Ok(Some(name.clone()))),
                Err(why) => (None, Err(why)),
            }
        }
        None => (None, Ok(None)),
    };

    let shown = Shown {
        name: theme.name.clone(),
        kind: theme.provenance.kind,
        contrast: report.warnings,
        warnings: read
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
        source,
        wallpapers,
        rejected: read.rejected.clone(),
        skipped: read.skipped.clone(),
        how: How {
            took: start.elapsed(),
            fresh,
        },
    };
    Ok((Box::new(shown), mockup, screenshot))
}

/// Reads a theme's files: a fetched theme from motif's saved copy if
/// `use_saved` allows and there is a usable one, and otherwise from where
/// it lives, saving a copy of a fetched theme for next time.
fn open(
    location: &Location,
    ctx: &Context,
    step: &dyn Fn(Step),
    use_saved: bool,
) -> Result<(peek::Read, Fresh), String> {
    let Location::Remote(remote) = location else {
        step(Step::Reading);
        let read = peek::read(location, &ctx.cache).map_err(|err| crate::describe(&err))?;
        return Ok((read, Fresh::Local));
    };
    if use_saved && let Some(snapshot) = ctx.stash.snapshot(remote) {
        step(Step::Restoring);
        // A copy that no longer reads is replaced by a new download.
        if let Ok(read) = peek::restore(&snapshot, &ctx.cache) {
            return Ok((read, Fresh::Saved));
        }
    }
    step(Step::Downloading);
    let read = peek::read(location, &ctx.cache).map_err(|err| crate::describe(&err))?;
    if let Some(snapshot) = read.snapshot() {
        ctx.stash.put_snapshot(remote, &snapshot);
    }
    let fresh = if use_saved {
        Fresh::Downloaded
    } else {
        Fresh::Updated
    };
    Ok((read, fresh))
}

/// Returns where a theme comes from, for the person to find it: its
/// repository, or for a theme in one of the repositories motif keeps, the
/// theme's own file or folder there. A cache path is never shown.
fn source(location: &Location, read: &peek::Read) -> Source {
    match location {
        Location::Remote(remote) => Source {
            link: Some(remote.as_str().to_owned()),
            remote: Some(remote.clone()),
            commit: read.origin().map(|(_, commit)| commit.to_owned()),
            path: None,
        },
        Location::Folder(path) | Location::File(path) => {
            let origin = kept::origin(path);
            let is_file = matches!(location, Location::File(_));
            Source {
                link: origin.as_ref().map(|o| o.web_url(is_file)),
                remote: None,
                commit: origin.map(|o| o.commit),
                path: Some(path.clone()),
            }
        }
        _ => Source::default(),
    }
}

/// The preview of a theme: the picture, whether it was drawn, and which
/// wallpaper it is drawn over.
type Preview = (
    Option<Arc<DynamicImage>>,
    Result<(), String>,
    Result<Option<String>, String>,
);

/// Draws the preview over the theme's first wallpaper, or takes it from
/// motif's saved copy.
fn preview(
    read: &peek::Read,
    palette: &Palette,
    ctx: &mut Context,
    step: &dyn Fn(Step),
) -> Preview {
    let size = match Size::new(MOCKUP.0, MOCKUP.1) {
        Ok(size) => size,
        Err(err) => return (None, Err(err.to_string()), Ok(None)),
    };
    let first = read.wallpapers.first().map(|w| w.name.clone());
    let mut wallpaper_note = Ok(first.clone());
    let identity = match &first {
        Some(name) => match identify(read, name) {
            Ok(found) => Some(found),
            Err(why) => {
                wallpaper_note = Err(why);
                None
            }
        },
        None => None,
    };
    let scene = motif_render::svg(palette, size, ctx.fonts().family());
    let wallpaper_identity = identity.as_ref().map(|(identity, _)| identity);
    if let Some(image) = ctx.stash.mockup(&scene, wallpaper_identity) {
        return (Some(Arc::new(image)), Ok(()), wallpaper_note);
    }

    let wallpaper = match (&first, identity.as_ref()) {
        (Some(name), Some((identity, shot))) => {
            let saved = ctx.stash.picture(identity, Fit::Cover);
            let cover = saved.map_or_else(
                || {
                    step(Step::Wallpaper);
                    cover(read, name, shot.as_ref()).inspect(|image| {
                        ctx.stash.put_picture(identity, Fit::Cover, image);
                    })
                },
                Ok,
            );
            match cover {
                Ok(image) => Some(Wallpaper::from_image(image)),
                Err(why) => {
                    wallpaper_note = Err(why);
                    None
                }
            }
        }
        _ => None,
    };
    // A preview drawn without its wallpaper is not saved as if it had one.
    let drawn_over = wallpaper.as_ref().and(wallpaper_identity);

    step(Step::Drawing);
    match motif_render::render(palette, wallpaper.as_ref(), size, ctx.fonts()) {
        Ok(preview) => {
            let pixels = preview.pixels().to_vec();
            match RgbaImage::from_raw(preview.width(), preview.height(), pixels) {
                Some(image) => {
                    let image = DynamicImage::ImageRgba8(image);
                    ctx.stash.put_mockup(&scene, drawn_over, &image);
                    (Some(Arc::new(image)), Ok(()), wallpaper_note)
                }
                None => (
                    None,
                    Err("the preview has the wrong size, which is a bug in motif".to_owned()),
                    wallpaper_note,
                ),
            }
        }
        Err(err) => (None, Err(crate::describe(&err)), wallpaper_note),
    }
}

/// Reads and decodes the wallpaper `name` to draw a preview over, unless
/// it was read already.
fn cover(read: &peek::Read, name: &str, shot: Option<&Shot>) -> Result<DynamicImage, String> {
    if let Some(shot) = shot {
        return Ok(fit(decode(shot)?, Fit::Cover));
    }
    let shot = read.picture(name).map_err(|err| crate::describe(&err))?;
    Ok(fit(decode(&shot)?, Fit::Cover))
}

/// Returns what a picture of the theme is, to find it in motif's saved
/// copy by, with the picture itself when it had to be read to tell.
fn identify(read: &peek::Read, name: &str) -> Result<(Identity, Option<Shot>), String> {
    if let Some((remote, commit)) = read.origin() {
        return Ok((Identity::fetched(remote, commit, name), None));
    }
    let shot = read.picture(name).map_err(|err| crate::describe(&err))?;
    Ok((Identity::local(&shot.bytes), Some(shot)))
}

/// Returns a picture of the theme shrunk to `to`, from motif's saved copy
/// or read, decoded and saved. `fetching` is called before a picture is
/// read from the theme.
fn picture(
    read: &peek::Read,
    name: &str,
    to: Fit,
    stash: &Stash,
    fetching: &dyn Fn(),
) -> Result<DynamicImage, String> {
    let (identity, shot) = identify(read, name)?;
    if let Some(image) = stash.picture(&identity, to) {
        return Ok(image);
    }
    fetching();
    let shot = match shot {
        Some(shot) => shot,
        None => read.picture(name).map_err(|err| crate::describe(&err))?,
    };
    let image = fit(decode(&shot)?, to);
    stash.put_picture(&identity, to, &image);
    Ok(image)
}

/// Gets a wallpaper to show on its own, from motif's saved copy or from
/// the theme, checked as `motif import` checks it.
fn view(name: &str, from: &Pictures, ctx: &Context) -> Result<DynamicImage, String> {
    let shot = match from {
        Pictures::Fetched { remote, commit } => {
            let identity = Identity::fetched(remote, commit, name);
            if let Some(image) = ctx.stash.picture(&identity, Fit::Show) {
                return Ok(image);
            }
            let shot = peek::download(remote, commit, name).map_err(|err| crate::describe(&err))?;
            (identity, shot)
        }
        Pictures::Folder(dir) => {
            let shot = peek::read_file(dir, name).map_err(|err| crate::describe(&err))?;
            let identity = Identity::local(&shot.bytes);
            if let Some(image) = ctx.stash.picture(&identity, Fit::Show) {
                return Ok(image);
            }
            (identity, shot)
        }
    };
    let (identity, shot) = shot;
    let image = fit(decode(&shot)?, Fit::Show);
    ctx.stash.put_picture(&identity, Fit::Show, &image);
    Ok(image)
}

/// Learns the sizes of the wallpapers `names` of `remote` at `commit`, one
/// at a time, and saves them for next time.
fn probe(remote: &Remote, commit: &str, names: &[String], stash: &Stash) -> Vec<peek::Listed> {
    let learned: Vec<peek::Listed> = names
        .iter()
        .take(MAX_PROBES)
        .filter_map(|name| peek::probe(remote, commit, name).ok())
        .collect();
    stash.put_probes(remote, commit, &learned);
    learned
}

/// Decodes a picture within memory limits.
fn decode(shot: &Shot) -> Result<DynamicImage, String> {
    let format = image::ImageFormat::from_extension(shot.format.as_str())
        .ok_or_else(|| format!("{} images cannot be shown", shot.format))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(shot.width);
    limits.max_image_height = Some(shot.height);
    limits.max_alloc = Some(MAX_DECODE);
    let mut reader = ImageReader::with_format(Cursor::new(&shot.bytes), format);
    reader.limits(limits);
    reader
        .decode()
        .map_err(|err| format!("{}: {err}", shot.name))
}

/// Shrinks a picture to the size it is kept at: just large enough to
/// cover a preview, or to fit the largest picture shown on its own.
fn fit(image: DynamicImage, to: Fit) -> DynamicImage {
    let (width, height) = (image.width().max(1), image.height().max(1));
    match to {
        Fit::Cover => {
            let scale = f64::max(
                f64::from(MOCKUP.0) / f64::from(width),
                f64::from(MOCKUP.1) / f64::from(height),
            );
            if scale >= 1.0 {
                return image;
            }
            // Rounding up keeps both sides at least as large as the
            // preview's.
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "the sides shrink, so they fit in u32"
            )]
            let side = |x: u32| (f64::from(x) * scale).ceil() as u32;
            image.resize_exact(side(width), side(height), FilterType::Triangle)
        }
        Fit::Show if width > SHOW.0 || height > SHOW.1 => image.thumbnail(SHOW.0, SHOW.1),
        Fit::Show => image,
    }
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
            .new_protocol((*image).clone(), cells, Resize::Fit(Some(Filter::Triangle)))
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
    ticked: Option<&BTreeSet<String>>,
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
                    super::words::bytes(image.bytes)
                ),
                // The wallpapers ticked in the browser, or the first, which
                // the preview is drawn over.
                checked: ticked.map_or(i == 0, |ticked| ticked.contains(&image.name)),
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads the repositories in `MOTIF_MEASURE`, such as `a/b,c/d`, with
    /// the cache in `MOTIF_MEASURE_CACHE`, first as found and then again
    /// from what the first read saved, and prints how long each took and
    /// how long checking for changes takes. Run by hand with an empty cache
    /// folder:
    /// `cargo test --release -- --ignored --nocapture measures_reading`.
    #[test]
    #[ignore = "uses the network; run by hand"]
    fn measures_reading() {
        let repos = std::env::var("MOTIF_MEASURE").expect("MOTIF_MEASURE");
        let cache = Cache::new(std::env::var("MOTIF_MEASURE_CACHE").expect("MOTIF_MEASURE_CACHE"));
        let mut ctx = Context {
            cache: cache.clone(),
            stash: Arc::new(Stash::new(cache.clone())),
            fonts: None,
        };
        let start = Instant::now();
        ctx.fonts();
        println!("fonts: {:?}", start.elapsed());
        for repo in repos.split(',') {
            let remote: Remote = repo.parse().unwrap();
            let location = Location::Remote(remote.clone());
            let mut times = Vec::new();
            for _ in 0..2 {
                let start = Instant::now();
                let (shown, ..) = read(&location, &mut ctx, &|_| {}, true).unwrap();
                times.push((start.elapsed(), shown.how.fresh));
            }
            let start = Instant::now();
            let head = fetch::head(&remote, &cache, &PEEK_LIMITS);
            let check = start.elapsed();
            println!(
                "{repo}: first {:?} ({:?}), again {:?} ({:?}), check {check:?} ({})",
                times[0].0,
                times[0].1,
                times[1].0,
                times[1].1,
                if head.is_ok() { "ok" } else { "failed" }
            );
        }
    }

    #[test]
    fn shrinks_pictures_to_the_size_kept() {
        let image = |w, h| DynamicImage::new_rgb8(w, h);
        let cover = fit(image(3840, 2160), Fit::Cover);
        assert_eq!((cover.width(), cover.height()), (1280, 720));
        // A tall picture keeps its shape and still covers the preview.
        let tall = fit(image(2000, 4000), Fit::Cover);
        assert_eq!((tall.width(), tall.height()), (1280, 2560));
        let small = fit(image(640, 480), Fit::Cover);
        assert_eq!((small.width(), small.height()), (640, 480));
        let shown = fit(image(3840, 2400), Fit::Show);
        assert_eq!((shown.width(), shown.height()), (1280, 800));
    }

    #[test]
    fn finds_the_pictures_of_a_theme() {
        let remote: Remote = "someone/x".parse().unwrap();
        let fetched = Source {
            link: None,
            remote: Some(remote.clone()),
            commit: Some("a".repeat(40)),
            path: None,
        };
        assert_eq!(
            Pictures::of(&fetched),
            Some(Pictures::Fetched {
                remote,
                commit: "a".repeat(40)
            })
        );
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let folder = Source {
            path: Some(dir.clone()),
            ..Source::default()
        };
        assert_eq!(Pictures::of(&folder), Some(Pictures::Folder(dir)));
        assert_eq!(Pictures::of(&Source::default()), None);
    }
}
