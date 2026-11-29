//! `motif import`: turns a theme into a palette file.

use std::env;
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use clap::ValueEnum;
use clap::builder::NonEmptyStringValueParser;
use motif_core::store::{self, Overwrite, WriteError};
use motif_core::validate::{ContrastWarning, Problem};
use motif_core::wallpaper::{self, Image, WallpaperError};
use motif_core::{LoadError, Options, Palette, Semantic, Slug, SlugError, Warning};

use crate::locate::{self, LocateError, Located};

/// Import a theme as a palette.
///
/// Reads the theme THEME names, builds a palette from it and saves the
/// palette as SLUG.json in the palette folder, where the theme switcher finds
/// it. With --wallpapers, the theme's wallpapers are copied into
/// ~/Pictures/wallpapers/SLUG/ and one of them is set with the palette.
/// An existing palette or wallpaper is never replaced without --force.
#[derive(Debug, clap::Args)]
#[command(after_help = "\
THEME is one of:
  a folder           ~/src/omarchy-nord-theme
  an https:// URL    https://github.com/owner/omarchy-nord-theme
  GitHub owner/repo  owner/omarchy-nord-theme
  a catalog name     Nord (see motif catalog)

A repository is cloned without running anything from it: https only, no
hooks, submodules, LFS or symbolic links, with its size capped.

Examples:
  motif import ~/src/omarchy-nord-theme
  motif import --name 'Nord Frost' --semantic fixed ./nord
  motif import --wallpapers all 'Tokyo Night'
  motif import --wallpapers 1-city.jpg,2-rain.png --wallpaper 2-rain.png owner/repo
  motif import --dry-run ./nord | jq .palette")]
pub(crate) struct Args {
    /// The theme: a folder, an https:// URL, owner/repo or a catalog name.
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
    /// `motif wallpapers THEME` lists them with their sizes. Only jpg, jpeg
    /// and png images that pass motif's checks are copied.
    #[arg(long, value_name = "WHICH", value_parser = parse_wallpapers)]
    wallpapers: Option<Wallpapers>,

    /// The copied wallpaper to set with the palette [default: the first]
    #[arg(long, value_name = "NAME", requires = "wallpapers")]
    wallpaper: Option<String>,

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

    /// List each pair of colors below WCAG contrast, instead of a count.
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
enum Wallpapers {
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

/// Runs `motif import`.
pub(crate) fn run(args: &Args) -> Result<(), ImportError> {
    let output_dir = match (&args.output_dir, args.dry_run) {
        (Some(dir), _) => Some(dir.clone()),
        (None, false) => Some(default_output_dir().ok_or(ImportError::NoConfigHome)?),
        (None, true) => None,
    };

    let located = locate::locate(&args.theme)?;
    let loaded = located.load()?;
    let options = Options {
        name: args.name.clone(),
        slug: args.slug.clone(),
        semantic: args.semantic.into(),
    };
    let mut palette =
        Palette::from_theme(&loaded.theme, &options).map_err(|error| ImportError::Slug {
            name: options
                .name
                .clone()
                .unwrap_or_else(|| loaded.theme.name.clone()),
            error,
        })?;

    let chosen = match &args.wallpapers {
        Some(which) => choose_wallpapers(&located, which)?,
        None => Vec::new(),
    };
    let slug = palette.meta.slug.clone();
    palette.meta.wallpaper = main_wallpaper(&chosen, args.wallpaper.as_deref())?
        .map(|image| format!("{slug}/{}", image.name));

    let report = palette.validate();
    if !report.is_valid() {
        return Err(ImportError::Invalid {
            path: located.name(located.dir()),
            problems: report.problems,
        });
    }
    let json = palette.to_json();
    let Some(dir) = output_dir else {
        print(&json)?;
        if !args.output.quiet {
            located.warn_skipped();
            findings(args, &loaded.warnings, &report.warnings, &palette);
        }
        return Ok(());
    };
    let overwrite = if args.force {
        Overwrite::Allow
    } else {
        Overwrite::Never
    };
    let file_name = format!("{slug}.json");

    // Check the palette before copying wallpapers, so that a refused import
    // leaves nothing behind.
    if !dir.is_dir() {
        return Err(ImportError::Write(WriteError::NotAFolder { path: dir }));
    }
    let palette_path = dir.join(&file_name);
    if overwrite == Overwrite::Never && palette_path.symlink_metadata().is_ok() {
        return Err(ImportError::Exists { path: palette_path });
    }
    let copied = if chosen.is_empty() {
        None
    } else {
        let folder = pictures_dir()
            .ok_or(ImportError::NoPictures)?
            .join("wallpapers")
            .join(slug.as_str());
        let images: Vec<&Image> = chosen.iter().collect();
        wallpaper::install(&images, &folder, overwrite)?;
        Some((images.len(), folder))
    };

    let written = store::write_atomic(&dir, &file_name, json.as_bytes(), overwrite).map_err(
        |err| match err {
            WriteError::Exists { path } => ImportError::Exists { path },
            other => ImportError::Write(other),
        },
    )?;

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
        if let Some((count, folder)) = copied {
            let noun = if count == 1 {
                "wallpaper"
            } else {
                "wallpapers"
            };
            crate::diagnostic(&format!(
                "motif: copied {count} {noun} into {}",
                folder.display()
            ));
        }
        located.warn_skipped();
        findings(args, &loaded.warnings, &report.warnings, &palette);
    }
    Ok(())
}

/// Returns the wallpapers --wallpapers chooses, in name order. Choosing all
/// leaves out the files that fail motif's checks with a warning; naming one
/// of them is an error.
fn choose_wallpapers(located: &Located, which: &Wallpapers) -> Result<Vec<Image>, ImportError> {
    if *which == Wallpapers::None {
        return Ok(Vec::new());
    }
    let scan = located.wallpapers()?;
    let Wallpapers::Named(names) = which else {
        for rejected in &scan.rejected {
            crate::warning(&format_args!("not copying {rejected}"));
        }
        return Ok(scan.images);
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
    Ok(chosen)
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

/// Returns `$XDG_PICTURES_DIR`, or `~/Pictures` when it is unset or not
/// absolute. The dotfiles' theme switcher looks for wallpapers in
/// `~/Pictures/wallpapers`.
fn pictures_dir() -> Option<PathBuf> {
    let absolute = |var| {
        env::var_os(var)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    absolute("XDG_PICTURES_DIR").or_else(|| absolute("HOME").map(|home| home.join("Pictures")))
}

/// Prints what a successful import found: each problem in the theme file,
/// then the pairs below WCAG contrast, listed with --verbose and otherwise
/// counted on one line.
fn findings(args: &Args, skipped: &[Warning], contrast: &[ContrastWarning], palette: &Palette) {
    for warning in skipped {
        crate::warning(warning);
    }
    let slug = &palette.meta.slug;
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

/// Returns `$XDG_CONFIG_HOME/matugen/palettes`, or `~/.config/matugen/palettes`
/// when `XDG_CONFIG_HOME` is unset or not absolute, as the XDG Base Directory
/// specification requires.
fn default_output_dir() -> Option<PathBuf> {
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
    fn checks_the_command_line_definition() {
        use clap::CommandFactory;
        crate::Cli::command().debug_assert();
    }
}
