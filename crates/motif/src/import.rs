//! `motif import`: turns a theme into a palette file.

use std::env;
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use clap::ValueEnum;
use clap::builder::NonEmptyStringValueParser;
use motif_core::registry::{Match, PortKind, Registry};
use motif_core::store::{self, Overwrite, WriteError};
use motif_core::validate::{ContrastWarning, Problem};
use motif_core::wallpaper::{self, Image, Rejected, WallpaperError};
use motif_core::{LoadError, Loaded, Options, Palette, Semantic, Slug, SlugError};

use crate::locate::{self, LocateError, Located};

/// Import a theme as a palette.
///
/// Reads the theme THEME names, builds a palette from it and saves the
/// palette as SLUG.json in the palette folder, where the theme switcher finds
/// it. With --wallpapers, the theme's wallpapers are copied into
/// ~/Pictures/wallpapers/SLUG/ and one of them is set with the palette.
/// An existing palette or wallpaper is never replaced without --force.
///
/// A theme listed by `motif registry`, in any format, gets that theme's own
/// Neovim, Zed, GTK and Obsidian themes in its palette, where it has them,
/// in place of the ones motif generates; --verbose names them and what
/// provides them. motif installs none of them.
#[derive(Debug, clap::Args)]
#[command(after_help = "\
THEME is one of:
  a folder           ~/src/omarchy-nord-theme
  a scheme file      ~/src/schemes/base16/nord.yaml (Base16 or Base24)
  an https:// URL    https://github.com/owner/omarchy-nord-theme
  GitHub owner/repo  owner/omarchy-nord-theme
  a catalog name     Nord (see motif catalog)

A folder or repository holds an Omarchy theme or a single scheme file.

A repository is cloned without running anything from it: https only, no
hooks, submodules, LFS or symbolic links, with its size capped.

Examples:
  motif import ~/src/omarchy-nord-theme
  motif import --name 'Nord Frost' --semantic fixed ./nord
  motif import ~/src/schemes/base24/dracula.yaml
  motif import --wallpapers all 'Tokyo Night'
  motif import --wallpapers 1-city.jpg,2-rain.png --wallpaper 2-rain.png owner/repo
  motif import --dry-run ./nord | jq .palette")]
pub(crate) struct Args {
    /// The theme: a folder, a scheme file, an https:// URL, owner/repo or a
    /// catalog name.
    #[arg(value_name = "THEME")]
    theme: OsString,

    /// The name shown in the theme picker [default: the theme's name]
    #[arg(long, value_parser = NonEmptyStringValueParser::new())]
    name: Option<String>,

    /// The palette's file name, without .json [default: made from the name]
    ///
    /// Lowercase letters, digits and hyphens, starting with a letter or
    /// digit, at most 64 characters.
    #[arg(long, value_parser = parse_slug)]
    slug: Option<Slug>,

    /// How to choose the error, warning and success colors.
    #[arg(long, value_enum, default_value_t = SemanticArg::Literal)]
    semantic: SemanticArg,

    #[arg(
        long,
        value_name = "DIR",
        help = "The folder to save the palette in [default: $XDG_CONFIG_HOME/matugen/palettes]"
    )]
    output_dir: Option<PathBuf>,

    /// Which wallpapers to copy: none, all, or file names separated by
    /// commas [default: none]
    ///
    /// `motif wallpapers THEME` lists them with their sizes. Only jpg, jpeg,
    /// png and webp images that pass motif's checks are copied.
    #[arg(long, value_name = "WHICH", value_parser = parse_wallpapers)]
    wallpapers: Option<Wallpapers>,

    /// The copied wallpaper to set with the palette [default: the first]
    #[arg(long, value_name = "NAME", requires = "wallpapers")]
    wallpaper: Option<String>,

    /// Keep motif's generated themes for Neovim, Zed, GTK and the rest, even
    /// for a theme in the registry.
    #[arg(long)]
    no_ports: bool,

    /// Print the palette to standard output and save nothing.
    #[arg(long)]
    dry_run: bool,

    /// Replace a palette or wallpaper with the same name.
    #[arg(long)]
    force: bool,

    #[command(flatten)]
    output: Verbosity,
}

/// How much an import prints besides errors.
#[derive(Debug, clap::Args)]
struct Verbosity {
    /// Print nothing but errors.
    #[arg(short, long)]
    quiet: bool,

    /// Name the ports from the registry and what provides them, and list
    /// each pair of colors below WCAG contrast instead of a count.
    ///
    /// Low contrast is reported, never fixed: an imported theme keeps the
    /// colors its author chose.
    #[arg(short, long, conflicts_with = "quiet")]
    verbose: bool,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum SemanticArg {
    /// The theme's own red, yellow and green.
    Literal,
    /// Canonical hues at the lightness and saturation of the theme's colors.
    Tinted,
    /// Canonical colors, whatever the theme.
    Fixed,
}

impl From<SemanticArg> for Semantic {
    fn from(arg: SemanticArg) -> Self {
        match arg {
            SemanticArg::Literal => Self::Literal,
            SemanticArg::Tinted => Self::Tinted,
            SemanticArg::Fixed => Self::Fixed,
        }
    }
}

fn parse_slug(s: &str) -> Result<Slug, String> {
    s.parse::<Slug>().map_err(|err| err.kind().to_string())
}

/// The wallpapers chosen with --wallpapers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Wallpapers {
    None,
    All,
    Named(Vec<String>),
}

fn parse_wallpapers(s: &str) -> Result<Wallpapers, String> {
    match s {
        "none" => Ok(Wallpapers::None),
        "all" => Ok(Wallpapers::All),
        _ => {
            let names: Vec<String> = s.split(',').map(|n| n.trim().to_owned()).collect();
            if names.iter().any(String::is_empty) {
                return Err("expected none, all, or file names separated by commas".to_owned());
            }
            Ok(Wallpapers::Named(names))
        }
    }
}

/// The error returned when an import fails.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ImportError {
    #[error(transparent)]
    Locate(#[from] LocateError),
    #[error(transparent)]
    Load(#[from] LoadError),
    #[error("cannot make a slug from the name {name:?} because {}; pass --slug", error.kind())]
    Slug { name: String, error: SlugError },
    #[error("the palette made from {} is invalid, which is a bug in motif: {}", path.display(), list(problems))]
    Invalid {
        path: PathBuf,
        problems: Vec<Problem>,
    },
    #[error(
        "cannot find the palette folder: neither XDG_CONFIG_HOME nor HOME is an absolute path; pass --output-dir"
    )]
    NoConfigHome,
    #[error("cannot save the palette")]
    Write(#[source] WriteError),
    #[error("{}: a palette with this slug exists; pass --force to replace it or --slug to choose another", path.display())]
    Exists { path: PathBuf },
    #[error("cannot write the palette to standard output")]
    Stdout(#[source] io::Error),
    #[error(
        "cannot find the wallpaper folder: neither XDG_PICTURES_DIR nor HOME is an absolute path"
    )]
    NoPictures,
    #[error(transparent)]
    Wallpaper(#[from] WallpaperError),
    #[error("the theme has no wallpaper {name:?}{}", offered(available))]
    NoSuchWallpaper {
        name: String,
        available: Vec<String>,
    },
    #[error("the wallpaper {name} is not copied because it {reason}")]
    RejectedWallpaper { name: String, reason: String },
    #[error("--wallpaper {name} is not one of the wallpapers chosen with --wallpapers")]
    UnchosenWallpaper { name: String },
}

fn offered(available: &[String]) -> String {
    if available.is_empty() {
        "; it has none motif can copy".to_owned()
    } else {
        format!("; it has {}", available.join(", "))
    }
}

fn list(problems: &[Problem]) -> String {
    problems
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

/// What to import, settled before anything is read.
#[derive(Debug, Clone)]
pub(crate) struct Request {
    /// The choices the theme does not settle.
    pub(crate) options: Options,
    /// Which wallpapers to copy.
    pub(crate) wallpapers: Wallpapers,
    /// The copied wallpaper to set with the palette, or the first.
    pub(crate) main_wallpaper: Option<String>,
    /// The folder to save the palette in, or `None` to save nothing.
    pub(crate) output_dir: Option<PathBuf>,
    /// Whether an existing palette or wallpaper may be replaced.
    pub(crate) overwrite: Overwrite,
    /// Whether a theme in the registry gets its own ports in the palette.
    pub(crate) ports: bool,
}

/// What an import made and wrote.
#[derive(Debug)]
pub(crate) struct Outcome {
    /// The palette.
    pub(crate) palette: Palette,
    /// The registry variant the theme was recognized as.
    pub(crate) matched: Option<Match<'static>>,
    /// The palette as saved, or as it would have been.
    pub(crate) json: String,
    /// The pairs of colors below WCAG contrast.
    pub(crate) contrast: Vec<ContrastWarning>,
    /// The palette file written, unless nothing was saved.
    pub(crate) saved: Option<PathBuf>,
    /// How many wallpapers were copied, and where to.
    pub(crate) copied: Option<(usize, PathBuf)>,
    /// The wallpapers left out of `--wallpapers all` because they fail
    /// motif's checks.
    pub(crate) rejected: Vec<Rejected>,
}

/// Runs `motif import`.
pub(crate) fn run(args: &Args) -> Result<(), ImportError> {
    let output_dir = if args.dry_run {
        None
    } else {
        let dir = args.output_dir.clone().or_else(default_output_dir);
        Some(dir.ok_or(ImportError::NoConfigHome)?)
    };
    let request = Request {
        options: Options {
            name: args.name.clone(),
            slug: args.slug.clone(),
            semantic: args.semantic.into(),
        },
        wallpapers: args.wallpapers.clone().unwrap_or(Wallpapers::None),
        main_wallpaper: args.wallpaper.clone(),
        output_dir,
        overwrite: if args.force {
            Overwrite::Allow
        } else {
            Overwrite::Never
        },
        ports: !args.no_ports,
    };

    let located = locate::locate(&args.theme)?;
    let loaded = located.load()?;
    let outcome = import(&located, &loaded, &request)?;

    let Some(written) = &outcome.saved else {
        print(&outcome.json)?;
        if !args.output.quiet {
            report(args, &located, &loaded, &outcome);
        }
        return Ok(());
    };
    if !args.output.quiet {
        let message = if args.output_dir.is_none() {
            format!(
                "motif: saved {}; to keep it on every machine, run `dots capture {0}` then `dots push`",
                written.display()
            )
        } else {
            format!("motif: saved {}", written.display())
        };
        crate::diagnostic(&message);
        if let Some((count, folder)) = &outcome.copied {
            let noun = if *count == 1 {
                "wallpaper"
            } else {
                "wallpapers"
            };
            crate::diagnostic(&format!(
                "motif: copied {count} {noun} into {}",
                folder.display()
            ));
        }
        report(args, &located, &loaded, &outcome);
    }
    Ok(())
}

/// Builds the palette `request` asks for from a theme and saves it with
/// the chosen wallpapers. Nothing is printed, so that the browser can
/// import through the same path as the command.
///
/// Every check runs before anything is written, so that a refused import
/// leaves nothing behind.
pub(crate) fn import(
    located: &Located,
    loaded: &Loaded,
    request: &Request,
) -> Result<Outcome, ImportError> {
    let options = &request.options;
    let mut palette =
        Palette::from_theme(&loaded.theme, options).map_err(|error| ImportError::Slug {
            name: options
                .name
                .clone()
                .unwrap_or_else(|| loaded.theme.name.clone()),
            error,
        })?;
    let matched = Registry::builtin().find(&loaded.theme);
    if let Some(m) = matched.filter(|_| request.ports) {
        m.variant.apply(&mut palette);
    }

    let (chosen, rejected) = choose_wallpapers(located, &request.wallpapers)?;
    let slug = palette.meta.slug.clone();
    palette.meta.wallpaper = main_wallpaper(&chosen, request.main_wallpaper.as_deref())?
        .map(|image| format!("{slug}/{}", image.name));

    let report = palette.validate();
    if !report.is_valid() {
        return Err(ImportError::Invalid {
            path: located.name(located.dir()),
            problems: report.problems,
        });
    }
    let json = palette.to_json();
    let mut outcome = Outcome {
        palette,
        matched,
        json,
        contrast: report.warnings,
        saved: None,
        copied: None,
        rejected,
    };
    let Some(dir) = &request.output_dir else {
        return Ok(outcome);
    };
    let overwrite = request.overwrite;
    let file_name = format!("{slug}.json");

    if !dir.is_dir() {
        return Err(ImportError::Write(WriteError::NotAFolder {
            path: dir.clone(),
        }));
    }
    let palette_path = dir.join(&file_name);
    if overwrite == Overwrite::Never && palette_path.symlink_metadata().is_ok() {
        return Err(ImportError::Exists { path: palette_path });
    }
    if !chosen.is_empty() {
        let folder = wallpaper_dir(&slug).ok_or(ImportError::NoPictures)?;
        let images: Vec<&Image> = chosen.iter().collect();
        wallpaper::install(&images, &folder, overwrite)?;
        outcome.copied = Some((images.len(), folder));
    }

    let written = store::write_atomic(dir, &file_name, outcome.json.as_bytes(), overwrite)
        .map_err(|err| match err {
            WriteError::Exists { path } => ImportError::Exists { path },
            other => ImportError::Write(other),
        })?;
    outcome.saved = Some(written);
    Ok(outcome)
}

/// Returns the wallpapers `which` chooses, in name order, and the files
/// that choosing all leaves out because they fail motif's checks. Naming one
/// of those is an error.
fn choose_wallpapers(
    located: &Located,
    which: &Wallpapers,
) -> Result<(Vec<Image>, Vec<Rejected>), ImportError> {
    if *which == Wallpapers::None {
        return Ok((Vec::new(), Vec::new()));
    }
    let scan = located.wallpapers()?;
    let Wallpapers::Named(names) = which else {
        return Ok((scan.images, scan.rejected));
    };
    let mut chosen: Vec<Image> = Vec::new();
    for name in names {
        if let Some(image) = scan.images.iter().find(|i| matches_name(i, name)) {
            if !chosen.contains(image) {
                chosen.push(image.clone());
            }
        } else if let Some(rejected) = scan.rejected.iter().find(|r| r.name == *name) {
            return Err(ImportError::RejectedWallpaper {
                name: name.clone(),
                reason: rejected.reason.to_string(),
            });
        } else {
            return Err(ImportError::NoSuchWallpaper {
                name: name.clone(),
                available: scan.images.iter().map(|i| i.name.clone()).collect(),
            });
        }
    }
    chosen.sort_by(|a, b| a.name.cmp(&b.name));
    Ok((chosen, Vec::new()))
}

/// Returns the wallpaper --wallpaper names among those chosen, or the first.
fn main_wallpaper<'a>(
    chosen: &'a [Image],
    name: Option<&str>,
) -> Result<Option<&'a Image>, ImportError> {
    match name {
        Some(name) => chosen
            .iter()
            .find(|image| matches_name(image, name))
            .map(Some)
            .ok_or_else(|| ImportError::UnchosenWallpaper {
                name: name.to_owned(),
            }),
        None => Ok(chosen.first()),
    }
}

/// Reports whether `name` is the image's file name, or its name without the
/// extension.
fn matches_name(image: &Image, name: &str) -> bool {
    image.name == name
        || Path::new(&image.name)
            .file_stem()
            .is_some_and(|stem| stem == name)
}

/// Returns the folder the wallpapers of the palette `slug` are copied
/// into: `wallpapers/SLUG` in `$XDG_PICTURES_DIR`, or in `~/Pictures` when it
/// is unset or not absolute. The dotfiles' theme switcher looks for
/// wallpapers in `~/Pictures/wallpapers`.
pub(crate) fn wallpaper_dir(slug: &Slug) -> Option<PathBuf> {
    let absolute = |var| {
        env::var_os(var)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let pictures = absolute("XDG_PICTURES_DIR")
        .or_else(|| absolute("HOME").map(|home| home.join("Pictures")))?;
    Some(pictures.join("wallpapers").join(slug.as_str()))
}

/// Prints what a successful import found: the files of a fetched theme
/// and the wallpapers left out, each problem in the theme file, then the
/// pairs below WCAG contrast, listed with --verbose and otherwise counted on
/// one line.
fn report(args: &Args, located: &Located, loaded: &Loaded, outcome: &Outcome) {
    located.warn_skipped();
    for rejected in &outcome.rejected {
        crate::warning(&format_args!("not copying {rejected}"));
    }
    for warning in &loaded.warnings {
        crate::warning(warning);
    }
    ports(args, outcome.matched.as_ref(), loaded);
    let contrast = &outcome.contrast;
    let slug = &outcome.palette.meta.slug;
    if args.output.verbose {
        for warning in contrast {
            crate::warning(&format_args!("{slug}: {warning}"));
        }
    } else if !contrast.is_empty() {
        let (pairs, verb) = if contrast.len() == 1 {
            ("pair", "is")
        } else {
            ("pairs", "are")
        };
        crate::diagnostic(&format!(
            "motif: note: {} color {pairs} in {slug} {verb} below WCAG contrast; --verbose lists them",
            contrast.len()
        ));
    }
}

/// Prints what the registry says about the theme. With --verbose, each line
/// starts with `motif: registry:` and names the variant the theme was
/// recognized as, each port and what provides it, and a neovim.lua that
/// names another colorscheme; otherwise one note names the programs that
/// get a port.
fn ports(args: &Args, matched: Option<&Match<'_>>, loaded: &Loaded) {
    let Some(m) = matched else {
        if args.output.verbose {
            crate::diagnostic(
                "motif: registry: the theme is not listed; the palette names motif's generated themes",
            );
        }
        return;
    };
    let variant = m.variant;
    let kinds: Vec<&str> = variant.ports.iter().map(|p| p.kind.as_str()).collect();
    if !args.output.verbose {
        if !args.no_ports {
            crate::diagnostic(&format!(
                "motif: note: {} is in the registry, so the palette names its own themes for {}; --verbose lists what provides them",
                variant.name,
                and_list(&kinds)
            ));
        }
        return;
    }
    crate::diagnostic(&format!(
        "motif: registry: recognized {} by {}",
        variant.name, m.rule
    ));
    if args.no_ports {
        crate::diagnostic("motif: registry: --no-ports keeps motif's generated themes");
        return;
    }
    for port in &variant.ports {
        crate::diagnostic(&format!(
            "motif: registry: {} {}, from {}",
            port.kind, port.name, port.install
        ));
    }
    let own = loaded
        .theme
        .assets
        .neovim
        .as_ref()
        .and_then(|spec| spec.colorscheme.as_deref());
    if let (Some(own), Some(port)) = (own, variant.port(PortKind::Nvim))
        && own != port.name
    {
        crate::diagnostic(&format!(
            "motif: registry: the theme's neovim.lua names {own}; the registry's {} is used instead",
            port.name
        ));
    }
}

/// Joins words as "a, b and c".
fn and_list(words: &[&str]) -> String {
    match words {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Returns `$XDG_CONFIG_HOME/matugen/palettes`, or `~/.config/matugen/palettes`
/// when `XDG_CONFIG_HOME` is unset or not absolute, as the XDG Base Directory
/// specification requires.
pub(crate) fn default_output_dir() -> Option<PathBuf> {
    let absolute = |var| {
        env::var_os(var)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let config = absolute("XDG_CONFIG_HOME")
        .or_else(|| absolute("HOME").map(|home| home.join(".config")))?;
    Some(config.join("matugen").join("palettes"))
}

/// Writes the palette to standard output. A reader that stops early, as
/// `head` does, is not an error.
fn print(json: &str) -> Result<(), ImportError> {
    let mut stdout = io::stdout().lock();
    match stdout
        .write_all(json.as_bytes())
        .and_then(|()| stdout.flush())
    {
        Err(err) if err.kind() != io::ErrorKind::BrokenPipe => Err(ImportError::Stdout(err)),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_problems() {
        let problems = [
            Problem {
                key: "a".into(),
                message: "is missing".into(),
            },
            Problem {
                key: "b".into(),
                message: "is not a #rrggbb color".into(),
            },
        ];
        assert_eq!(list(&problems), "a: is missing; b: is not a #rrggbb color");
    }

    #[test]
    fn rejects_bad_slugs_on_the_command_line() {
        assert!(parse_slug("ok-1").is_ok());
        assert_eq!(
            parse_slug("Bad").unwrap_err(),
            "only a-z, 0-9 and - are allowed"
        );
    }

    #[test]
    fn parses_the_wallpaper_choice() {
        assert_eq!(parse_wallpapers("none"), Ok(Wallpapers::None));
        assert_eq!(parse_wallpapers("all"), Ok(Wallpapers::All));
        assert_eq!(
            parse_wallpapers("a.jpg, b"),
            Ok(Wallpapers::Named(vec!["a.jpg".into(), "b".into()]))
        );
        assert!(parse_wallpapers("a,,b").is_err());
        assert!(parse_wallpapers("").is_err());
    }

    #[test]
    fn joins_lists_in_prose() {
        assert_eq!(and_list(&[]), "");
        assert_eq!(and_list(&["nvim"]), "nvim");
        assert_eq!(and_list(&["nvim", "zed"]), "nvim and zed");
        assert_eq!(and_list(&["nvim", "zed", "gtk"]), "nvim, zed and gtk");
    }

    #[test]
    fn checks_the_command_line_definition() {
        use clap::CommandFactory;
        crate::Cli::command().debug_assert();
    }
}
