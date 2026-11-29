//! The mockup of the desktop, drawn as SVG.
//!
//! [`Layout`] places each part of the desktop, and each part is drawn by
//! its own module from the palette's colors and its rectangle, so the scene
//! can be rearranged by changing the layout alone.

mod bar;
mod btop;
mod editor;
mod files;
mod frame;
mod graph;
mod highlight;
mod icons;
mod launcher;
mod player;
mod term;

use motif_core::Palette;

use self::frame::{BORDER, Focus};
use crate::colors::Colors;
use crate::geom::Rect;
use crate::svg::Svg;

/// `gaps inner 10`: the space between two windows.
const GAP_INNER: f32 = 10.0;
/// The space between windows and the screen's edges: `gaps outer 10` plus
/// the inner gap, which i3 also leaves at the edges.
const GAP_EDGE: f32 = 20.0;
/// `gaps top 40` plus the inner gap.
const GAP_TOP: f32 = 50.0;

/// picom's opacity rules: kitty at 95% focused and 90% otherwise, other
/// windows at `inactive-opacity`.
const KITTY_FOCUSED: f32 = 0.95;
const KITTY: f32 = 0.9;
const INACTIVE: f32 = 0.85;

/// kitty's `window_padding_width 8`.
const KITTY_PADDING: f32 = 8.0;

/// Where each part of the desktop goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Layout {
    pub(crate) screen: Rect,
    pub(crate) bar: Rect,
    pub(crate) editor: Rect,
    pub(crate) player: Rect,
    pub(crate) files: Rect,
    pub(crate) monitor: Rect,
    pub(crate) launcher: Rect,
}

impl Layout {
    /// Lays the desktop out on a screen `width` by `height` scene pixels.
    pub(crate) fn new(width: f32, height: f32) -> Self {
        let screen = Rect::new(0.0, 0.0, width, height);
        let bar = Rect::new(0.0, 0.0, width, bar::HEIGHT);
        let work = Rect::new(
            GAP_EDGE,
            GAP_TOP,
            width - 2.0 * GAP_EDGE,
            height - GAP_TOP - GAP_EDGE,
        );
        let (left, right) = work.columns(0.5, GAP_INNER);
        // btop goes at the bottom right, where the launcher covers the
        // least of it: the left of its usage graph rather than its per-core
        // figures or the process list.
        let (editor, player) = left.rows(0.56, GAP_INNER);
        let (files, monitor) = right.rows(0.48, GAP_INNER);
        let launcher = screen.centered(launcher::WIDTH, launcher::height());
        Self {
            screen,
            bar,
            editor,
            player,
            files,
            monitor,
            launcher,
        }
    }
}

/// An area drawn translucent, under which the background shows blurred,
/// as picom's `blur-background` shows it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Frost {
    pub(crate) rect: Rect,
    pub(crate) radius: f32,
}

/// One pass of drawing: the areas to frost, then the SVG drawn over them.
#[derive(Debug)]
pub(crate) struct Layer {
    pub(crate) frost: Vec<Frost>,
    pub(crate) svg: String,
}

/// Draws the scene as layers to composite in order: the bar and tiled
/// windows, then the launcher floating over them.
pub(crate) fn layers(palette: &Palette, layout: &Layout, family: &str) -> Vec<Layer> {
    let c = Colors::new(palette);
    let (w, h) = (layout.screen.w, layout.screen.h);

    let mut svg = Svg::new(w, h, family);
    tiled(&mut svg, &c, layout, family);
    let windows = [layout.editor, layout.player, layout.files, layout.monitor];
    let tiled = Layer {
        frost: windows
            .iter()
            .map(|r| Frost {
                rect: r.inset(BORDER),
                radius: 0.0,
            })
            .collect(),
        svg: svg.finish(),
    };

    let mut svg = Svg::new(w, h, family);
    launcher::draw(&mut svg, &c, layout.launcher);
    let floating = Layer {
        frost: vec![Frost {
            rect: layout.launcher,
            radius: launcher::RADIUS,
        }],
        svg: svg.finish(),
    };

    vec![tiled, floating]
}

/// Draws the whole scene as one SVG document, without the wallpaper and
/// the blur under translucent windows.
pub(crate) fn document(palette: &Palette, layout: &Layout, family: &str) -> String {
    let c = Colors::new(palette);
    let mut svg = Svg::new(layout.screen.w, layout.screen.h, family);
    tiled(&mut svg, &c, layout, family);
    launcher::draw(&mut svg, &c, layout.launcher);
    svg.finish()
}

fn tiled(svg: &mut Svg, c: &Colors, layout: &Layout, family: &str) {
    bar::draw(svg, c, layout.bar, family);

    let body = frame::window(
        svg,
        c,
        layout.editor,
        Focus::Focused,
        c.surface,
        KITTY_FOCUSED,
    );
    editor::draw(svg, c, body.inset(KITTY_PADDING));

    let body = frame::window(svg, c, layout.player, Focus::Unfocused, c.surface, KITTY);
    player::draw(svg, c, body.inset(KITTY_PADDING));

    // Thunar fills its own parts, so its frame is left empty.
    let body = frame::window(svg, c, layout.files, Focus::Unfocused, c.background, 0.0);
    files::draw(svg, c, body, INACTIVE);

    let body = frame::window(svg, c, layout.monitor, Focus::Unfocused, c.surface, KITTY);
    btop::draw(svg, c, body.inset(KITTY_PADDING));
}
