//! The fonts the mockup is drawn with.

use std::fmt;
use std::sync::Arc;

use resvg::usvg::fontdb::Database;

/// The font the desktop uses for terminals, the bar, rofi and GTK.
pub const FAMILY: &str = "JetBrainsMono Nerd Font";

/// Monospaced families to draw with when [`FAMILY`] is not installed, in
/// order of preference.
const FALLBACKS: &[&str] = &[
    "JetBrains Mono",
    "DejaVu Sans Mono",
    "Liberation Mono",
    "Noto Sans Mono",
    "Hack",
    "Source Code Pro",
];

/// A font database and the family chosen from it.
///
/// Loading the system's fonts takes a while, so a program that draws many
/// previews loads them once and passes the same `Fonts` to each render.
#[derive(Clone)]
pub struct Fonts {
    db: Arc<Database>,
    family: String,
    fallback: Option<Fallback>,
}

impl fmt::Debug for Fonts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Fonts")
            .field("faces", &self.db.len())
            .field("family", &self.family)
            .field("fallback", &self.fallback)
            .finish()
    }
}

/// What a preview is drawn with when [`FAMILY`] is not installed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Fallback {
    /// Another monospaced family.
    Family(String),
    /// Nothing: there is no monospaced font, so text is left out.
    NoFont,
}

impl fmt::Display for Fallback {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Family(family) => {
                write!(f, "{FAMILY} is not installed; drawing text in {family}")
            }
            Self::NoFont => write!(
                f,
                "{FAMILY} is not installed and neither is any other monospaced font; leaving text out"
            ),
        }
    }
}

impl Fonts {
    /// Loads the fonts installed on the system.
    pub fn system() -> Self {
        let mut db = Database::new();
        db.load_system_fonts();
        Self::from_database(db)
    }

    /// Uses the fonts in `db`.
    pub fn from_database(db: Database) -> Self {
        let has = |family: &str| {
            db.faces().any(|face| {
                face.families
                    .iter()
                    .any(|(name, _)| name.eq_ignore_ascii_case(family))
            })
        };
        let (family, fallback) = if has(FAMILY) {
            (FAMILY.to_owned(), None)
        } else if let Some(family) = FALLBACKS.iter().find(|f| has(f)) {
            (
                (*family).to_owned(),
                Some(Fallback::Family((*family).to_owned())),
            )
        } else if let Some(family) = db
            .faces()
            .filter(|face| face.monospaced)
            .filter_map(|face| face.families.first().map(|(name, _)| name.clone()))
            .min()
        {
            (family.clone(), Some(Fallback::Family(family)))
        } else {
            (FAMILY.to_owned(), Some(Fallback::NoFont))
        };
        Self {
            db: Arc::new(db),
            family,
            fallback,
        }
    }

    /// Returns the family the preview is drawn in.
    pub fn family(&self) -> &str {
        &self.family
    }

    /// Returns what is used instead of [`FAMILY`] when it is not installed.
    pub fn fallback(&self) -> Option<&Fallback> {
        self.fallback.as_ref()
    }

    pub(crate) fn database(&self) -> Arc<Database> {
        Arc::clone(&self.db)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_a_missing_font() {
        let fonts = Fonts::from_database(Database::new());
        assert_eq!(fonts.fallback(), Some(&Fallback::NoFont));
        assert_eq!(fonts.family(), FAMILY);
        assert!(
            fonts
                .fallback()
                .unwrap()
                .to_string()
                .starts_with("JetBrainsMono Nerd Font is not installed")
        );
    }
}
