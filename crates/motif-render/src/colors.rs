//! The palette roles each part of the desktop uses.
//!
//! The roles follow the dotfiles' matugen templates, so the mockup shows the
//! colors that applying the palette would give each program.

use motif_core::{Color, Palette};

/// Colors looked up once from a palette.
#[derive(Debug, Clone)]
pub(crate) struct Colors {
    pub(crate) lowest: Color,
    pub(crate) low: Color,
    pub(crate) surface: Color,
    pub(crate) container: Color,
    pub(crate) high: Color,
    pub(crate) background: Color,
    pub(crate) on_surface: Color,
    pub(crate) on_surface_variant: Color,
    pub(crate) on_surface_dim: Color,
    pub(crate) on_background: Color,
    pub(crate) primary: Color,
    pub(crate) tertiary: Color,
    pub(crate) accent: Color,
    pub(crate) error: Color,
    pub(crate) warning: Color,
    pub(crate) success: Color,
    pub(crate) outline: Color,
    /// `accent_1` to `accent_10`.
    pub(crate) accents: [Color; 10],
    /// The 16 terminal colors.
    pub(crate) ansi: [Color; 16],
    pub(crate) cursor: Color,
    /// The Papirus folder color.
    pub(crate) folder: Color,
}

/// The color used for a role the palette lacks. A palette made by motif
/// has every role; this only shows up for a hand-edited one.
const MISSING: Color = Color::new(0x80, 0x80, 0x80);

impl Colors {
    pub(crate) fn new(palette: &Palette) -> Self {
        let role = |key: &str| palette.palette.get(key).unwrap_or(MISSING);
        let ansi = |i: usize| palette.ansi.get(&format!("color{i}")).unwrap_or(MISSING);
        let primary = role("primary");
        Self {
            lowest: role("surface_container_lowest"),
            low: role("surface_container_low"),
            surface: role("surface"),
            container: role("surface_container"),
            high: role("surface_container_high"),
            background: role("background"),
            on_surface: role("on_surface"),
            on_surface_variant: role("on_surface_variant"),
            on_surface_dim: role("on_surface_dim"),
            on_background: role("on_background"),
            primary,
            tertiary: role("tertiary"),
            accent: role("accent"),
            error: role("error"),
            warning: role("warning"),
            success: role("success"),
            outline: role("outline"),
            accents: std::array::from_fn(|i| role(&format!("accent_{}", i + 1))),
            ansi: std::array::from_fn(ansi),
            cursor: palette.ansi.get("cursor").unwrap_or(MISSING),
            folder: folder_color(palette).unwrap_or(primary),
        }
    }

    /// Returns base16 slot `n` as `nvim-base16.lua.tmpl` fills it.
    pub(crate) fn base16(&self, n: u8) -> Color {
        match n {
            0x00 => self.surface,
            0x01 => self.container,
            0x02 => self.high,
            0x03 => self.on_surface_dim,
            0x04 => self.on_surface_variant,
            0x05 | 0x06 => self.on_surface,
            0x07 => self.on_background,
            0x08 | 0x0f => self.ansi[1],
            0x09 => self.ansi[9],
            0x0a => self.ansi[3],
            0x0b => self.ansi[2],
            0x0c => self.ansi[6],
            0x0d => self.ansi[4],
            _ => self.ansi[5],
        }
    }
}

/// Mixes `a` toward `b` by `t`, from 0 (all `a`) to 1 (all `b`).
pub(crate) fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let channel = |x: u8, y: u8| {
        let v = f32::from(x) + (f32::from(y) - f32::from(x)) * t;
        // The value is within 0..=255 because t is clamped.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let v = v.round() as u8;
        v
    };
    Color::new(channel(a.r, b.r), channel(a.g, b.g), channel(a.b, b.b))
}

/// Returns the color at `t` along a btop gradient from `start` through `mid`
/// to `end`.
pub(crate) fn gradient(start: Color, mid: Color, end: Color, t: f32) -> Color {
    if t < 0.5 {
        mix(start, mid, t * 2.0)
    } else {
        mix(mid, end, t * 2.0 - 1.0)
    }
}

/// Finds the color of the palette's Papirus folders.
///
/// `scheme_names.papirus_folder_color` is a hex color for an imported
/// palette, a Papirus color name, or a Catppuccin folder name such as
/// `cat-mocha-mauve`, whose accent is looked up in the palette's colors.
fn folder_color(palette: &Palette) -> Option<Color> {
    let name = palette.meta.scheme_names.papirus_folder_color.as_str();
    if let Ok(color) = name.parse() {
        return Some(color);
    }
    if let Some(rest) = name.strip_prefix("cat-") {
        let accent = rest.rsplit('-').next()?;
        return palette.colors.get(accent);
    }
    papirus(name)
}

/// The main color of each folder color Papirus ships.
fn papirus(name: &str) -> Option<Color> {
    let hex = match name {
        "adwaita" => 0x93_c0_ea,
        "black" => 0x4f_4f_4f,
        "blue" => 0x52_94_e2,
        "bluegrey" => 0x60_7d_8b,
        "breeze" => 0x57_b8_ec,
        "brown" => 0xae_8e_6c,
        "carmine" => 0xa3_00_02,
        "cyan" => 0x00_bc_d4,
        "darkcyan" => 0x45_ab_b7,
        "deeporange" => 0xeb_66_37,
        "green" => 0x87_b1_58,
        "grey" => 0x8e_8e_8e,
        "indigo" => 0x5c_6b_c0,
        "magenta" => 0xca_71_df,
        "nordic" => 0x81_a1_c1,
        "orange" => 0xee_92_3a,
        "palebrown" => 0xd1_bf_ae,
        "paleorange" => 0xee_ca_8f,
        "pink" => 0xf0_62_92,
        "red" => 0xe2_52_52,
        "teal" => 0x16_a0_85,
        "violet" => 0x7e_57_c2,
        "white" => 0xe4_e4_e4,
        "yaru" => 0x67_67_67,
        "yellow" => 0xf9_bd_30,
        _ => return None,
    };
    let [_, r, g, b] = u32::to_be_bytes(hex);
    Some(Color::new(r, g, b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixes_colors() {
        let black = Color::BLACK;
        let white = Color::WHITE;
        assert_eq!(mix(black, white, 0.0), black);
        assert_eq!(mix(black, white, 1.0), white);
        assert_eq!(mix(black, white, 0.5), Color::new(128, 128, 128));
        assert_eq!(gradient(black, white, black, 0.5), white);
    }

    #[test]
    fn knows_papirus_colors() {
        assert_eq!(papirus("blue"), Some(Color::new(0x52, 0x94, 0xe2)));
        assert_eq!(papirus("plaid"), None);
    }
}
