//! Draws the preview of a palette file, such as one of the dotfiles' own
//! curated palettes, and reports how long each step took.
//!
//! ```text
//! cargo run --release -p motif-render --example palette -- PALETTE.json OUT.png [WALLPAPER]
//! ```

use std::error::Error;
use std::io::{self, Write};
use std::time::Instant;
use std::{env, fs};

use motif_core::palette::{Accents, ColorMap, Meta, SchemeNames, Source};
use motif_core::{Color, Mode, Palette};
use motif_render::{Fonts, Size, Wallpaper};
use serde_json::Value;

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    let [palette, out, rest @ ..] = args.as_slice() else {
        return Err("usage: palette PALETTE.json OUT.png [WALLPAPER]".into());
    };
    let palette = read_palette(&fs::read_to_string(palette)?)?;
    let mut log = io::stderr().lock();

    let start = Instant::now();
    let fonts = Fonts::system();
    writeln!(log, "fonts: {:?}", start.elapsed())?;
    if let Some(fallback) = fonts.fallback() {
        writeln!(log, "warning: {fallback}")?;
    }

    let wallpaper = match rest.first() {
        Some(path) => {
            let start = Instant::now();
            let wallpaper = Wallpaper::decode(&fs::read(path)?)?;
            writeln!(log, "wallpaper: {:?}", start.elapsed())?;
            Some(wallpaper)
        }
        None => None,
    };

    let start = Instant::now();
    let preview = motif_render::render(&palette, wallpaper.as_ref(), Size::DEFAULT, &fonts)?;
    writeln!(log, "render: {:?}", start.elapsed())?;
    let start = Instant::now();
    let png = preview.to_png()?;
    writeln!(log, "encode: {:?}", start.elapsed())?;
    fs::write(out, png)?;
    Ok(())
}

/// Reads a palette file. Only what the preview uses is required.
fn read_palette(json: &str) -> Result<Palette, Box<dyn Error>> {
    let doc: Value = serde_json::from_str(json)?;
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let colors = |v: &Value| -> Result<ColorMap, Box<dyn Error>> {
        let map = v.as_object().ok_or("expected an object of colors")?;
        map.iter()
            .map(|(k, v)| Ok((k.clone(), text(v).parse::<Color>()?)))
            .collect()
    };
    let meta = &doc["meta"];
    let names = &meta["scheme_names"];
    Ok(Palette {
        meta: Meta {
            name: text(&meta["name"]),
            slug: text(&meta["slug"]).parse()?,
            mode: if meta["mode"] == "light" {
                Mode::Light
            } else {
                Mode::Dark
            },
            source_color: text(&meta["source_color"]).parse()?,
            scheme_names: SchemeNames {
                nvim_colorscheme: text(&names["nvim_colorscheme"]),
                zed_dark_theme: text(&names["zed_dark_theme"]),
                zed_light_theme: text(&names["zed_light_theme"]),
                jetbrains_scheme: text(&names["jetbrains_scheme"]),
                gtk_theme: text(&names["gtk_theme"]),
                gtk_icon_theme: text(&names["gtk_icon_theme"]),
                papirus_folder_color: text(&names["papirus_folder_color"]),
                cursor_theme: text(&names["cursor_theme"]),
                obsidian_theme: names["obsidian_theme"].as_str().map(str::to_owned),
                obsidian_classes: None,
            },
            wallpaper: None,
            accents: Accents {
                gtk_theme: String::new(),
                papirus_folder_color: String::new(),
                available: Vec::new(),
            },
            source: Source {
                kind: "curated".to_owned(),
                url: None,
                commit: None,
            },
        },
        ansi: colors(&doc["ansi"])?,
        colors: colors(&doc["colors"])?,
        palette: colors(&doc["palette"])?,
    })
}
