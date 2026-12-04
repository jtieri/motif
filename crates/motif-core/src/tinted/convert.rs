//! Turning a scheme into a [`Theme`], following tinted-theming's styling
//! guidelines for Base16 (version 0.4.2) and Base24 (version 0.1.3).

use super::{Scheme, System};
use crate::theme::{
    Assets, Background, Foreground, NamedColor, Provenance, Selection, SourceKind, Theme,
};

/// The slot behind each of the 16 terminal colors in a Base16 scheme: the
/// "ANSI" column of the Base16 guidelines. Colors 9 to 14 repeat 1 to 6,
/// since Base16 has no bright hues.
const BASE16_ANSI: [usize; 16] = [
    0x00, 0x08, 0x0B, 0x0A, 0x0D, 0x0E, 0x0C, 0x05, //
    0x03, 0x08, 0x0B, 0x0A, 0x0D, 0x0E, 0x0C, 0x07,
];

/// The slot behind each terminal color in a Base24 scheme, whose `base12` to
/// `base17` are the bright hues.
const BASE24_ANSI: [usize; 16] = [
    0x00, 0x08, 0x0B, 0x0A, 0x0D, 0x0E, 0x0C, 0x05, //
    0x03, 0x12, 0x14, 0x13, 0x16, 0x17, 0x15, 0x07,
];

/// The hues, in slot order, under the names the guidelines give them.
const HUES: [(&str, usize); 8] = [
    ("red", 0x08),
    ("orange", 0x09),
    ("yellow", 0x0A),
    ("green", 0x0B),
    ("cyan", 0x0C),
    ("blue", 0x0D),
    ("magenta", 0x0E),
    ("brown", 0x0F),
];

impl Scheme {
    /// Builds a [`Theme`] from the scheme.
    ///
    /// The slots fill the model as the styling guidelines use them: `base00`
    /// is the background, `base01` the lighter background, `base02` the
    /// selection, `base03` comments (the muted color), `base04` to `base07`
    /// the foregrounds from dim to brightest, and `base08` to `base0F` the
    /// hues. `base0D` is the accent, the color the guidelines give focused
    /// workspaces and windows. A Base24 scheme adds its darker backgrounds,
    /// `base10` and `base11`, and its bright hues, which become terminal
    /// colors 9 to 14.
    #[must_use]
    pub fn to_theme(&self, provenance: Provenance) -> Theme {
        let base = |slot: usize| self.colors()[slot];
        let base24 = self.system == System::Base24;
        let ansi_slots = if base24 { &BASE24_ANSI } else { &BASE16_ANSI };
        Theme {
            name: self.name.clone(),
            mode: self.mode(),
            ansi: ansi_slots.map(base),
            background: Background {
                base: base(0x00),
                dark: base24.then(|| base(0x10)),
                darker: base24.then(|| base(0x11)),
                lighter: Some(base(0x01)),
            },
            foreground: Foreground {
                base: base(0x05),
                dark: Some(base(0x04)),
                light: Some(base(0x06)),
                bright: Some(base(0x07)),
            },
            accent: Some(base(0x0D)),
            selection: Selection {
                foreground: Some(base(0x05)),
                background: Some(base(0x02)),
            },
            muted: Some(base(0x03)),
            cursor: Some(base(0x05)),
            hues: HUES
                .iter()
                .map(|&(name, slot)| NamedColor {
                    name: name.to_owned(),
                    color: base(slot),
                })
                .collect(),
            extras: Vec::new(),
            provenance,
            assets: Assets::default(),
        }
    }
}

impl System {
    /// Returns the source kind of a scheme of this system.
    #[must_use]
    pub const fn source_kind(self) -> SourceKind {
        match self {
            Self::Base16 => SourceKind::Base16,
            Self::Base24 => SourceKind::Base24,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write as _;

    use crate::{Color, Mode};

    /// A scheme whose slot `n` is `#0n0n0n`, so each color names its slot.
    fn numbered(system: System) -> Scheme {
        let mut text = format!("system: {system}\nname: Numbered\npalette:\n");
        for i in 0..system.color_count() {
            let _ = writeln!(text, "  base{i:02X}: '{i:02x}{i:02x}{i:02x}'");
        }
        Scheme::parse(text.as_bytes()).unwrap()
    }

    fn slot(color: Color) -> u8 {
        color.r
    }

    #[test]
    fn maps_a_base16_scheme() {
        let theme = numbered(System::Base16).to_theme(Provenance::local(SourceKind::Base16, "x"));
        let ansi: Vec<u8> = theme.ansi.iter().copied().map(slot).collect();
        assert_eq!(
            ansi,
            [
                0x00, 0x08, 0x0B, 0x0A, 0x0D, 0x0E, 0x0C, 0x05, 0x03, 0x08, 0x0B, 0x0A, 0x0D, 0x0E,
                0x0C, 0x07
            ]
        );
        assert_eq!(slot(theme.background.base), 0x00);
        assert_eq!(theme.background.dark, None);
        assert_eq!(theme.background.darker, None);
        assert_eq!(theme.background.lighter.map(slot), Some(0x01));
        assert_eq!(slot(theme.foreground.base), 0x05);
        assert_eq!(theme.foreground.dark.map(slot), Some(0x04));
        assert_eq!(theme.foreground.light.map(slot), Some(0x06));
        assert_eq!(theme.foreground.bright.map(slot), Some(0x07));
        assert_eq!(theme.selection.background.map(slot), Some(0x02));
        assert_eq!(theme.muted.map(slot), Some(0x03));
        assert_eq!(theme.accent.map(slot), Some(0x0D));
        assert_eq!(theme.cursor.map(slot), Some(0x05));
        let hues: Vec<(&str, u8)> = theme
            .hues
            .iter()
            .map(|h| (h.name.as_str(), slot(h.color)))
            .collect();
        assert_eq!(
            hues,
            [
                ("red", 0x08),
                ("orange", 0x09),
                ("yellow", 0x0A),
                ("green", 0x0B),
                ("cyan", 0x0C),
                ("blue", 0x0D),
                ("magenta", 0x0E),
                ("brown", 0x0F)
            ]
        );
        assert_eq!(theme.mode, Mode::Dark);
        assert_eq!(theme.name, "Numbered");
    }

    #[test]
    fn maps_a_base24_scheme() {
        let theme = numbered(System::Base24).to_theme(Provenance::local(SourceKind::Base24, "x"));
        let ansi: Vec<u8> = theme.ansi.iter().copied().map(slot).collect();
        assert_eq!(
            ansi,
            [
                0x00, 0x08, 0x0B, 0x0A, 0x0D, 0x0E, 0x0C, 0x05, 0x03, 0x12, 0x14, 0x13, 0x16, 0x17,
                0x15, 0x07
            ]
        );
        assert_eq!(theme.background.dark.map(slot), Some(0x10));
        assert_eq!(theme.background.darker.map(slot), Some(0x11));
        assert_eq!(theme.hues.len(), 8);
    }
}
