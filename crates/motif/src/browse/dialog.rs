//! The import dialog: what an import will write, and the wallpapers to
//! copy with it.

use std::path::PathBuf;

/// The state of an import started from the browser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Dialog {
    /// The theme's repository is being fetched in full.
    Preparing {
        /// The theme's name.
        name: String,
    },
    /// The import waits for the user to confirm it.
    Confirm(Confirm),
    /// The palette and wallpapers are being written.
    Working {
        /// The theme's name.
        name: String,
    },
    /// The import finished; these lines say what it did.
    Done {
        /// What was written, and what to do next.
        lines: Vec<String>,
    },
    /// The import failed.
    Failed {
        /// Why, on one line.
        message: String,
    },
}

/// An import ready to confirm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Confirm {
    /// The theme's name.
    pub(super) name: String,
    /// The palette file to write, if the palette folder is known.
    pub(super) palette: Option<PathBuf>,
    /// Whether that file exists.
    pub(super) exists: bool,
    /// The folder wallpapers are copied into, if it is known.
    pub(super) wallpaper_dir: Option<PathBuf>,
    /// The wallpapers offered.
    pub(super) choices: Vec<Choice>,
    /// The wallpapers not offered, each with the reason.
    pub(super) rejected: Vec<String>,
    /// The choice under the cursor.
    pub(super) cursor: usize,
    /// Whether an existing palette or wallpaper may be replaced.
    pub(super) overwrite: bool,
}

/// A wallpaper offered for import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Choice {
    /// The file name.
    pub(super) name: String,
    /// Its dimensions and size, such as `3840x2160, 2.1 MiB`.
    pub(super) detail: String,
    /// Whether it is copied.
    pub(super) checked: bool,
}

impl Confirm {
    /// Moves the cursor by `delta` choices, stopping at either end.
    pub(super) fn move_cursor(&mut self, delta: isize) {
        let last = self.choices.len().saturating_sub(1);
        self.cursor = self.cursor.saturating_add_signed(delta).min(last);
    }

    /// Checks or unchecks the wallpaper under the cursor.
    pub(super) fn toggle(&mut self) {
        if let Some(choice) = self.choices.get_mut(self.cursor) {
            choice.checked = !choice.checked;
        }
    }

    /// Checks every wallpaper, or unchecks them all if all are checked.
    pub(super) fn toggle_all(&mut self) {
        let all = self.choices.iter().all(|c| c.checked);
        for choice in &mut self.choices {
            choice.checked = !all;
        }
    }

    /// Returns the names of the checked wallpapers.
    pub(super) fn chosen(&self) -> Vec<String> {
        self.choices
            .iter()
            .filter(|c| c.checked)
            .map(|c| c.name.clone())
            .collect()
    }

    /// Reports whether confirming would be refused because the palette
    /// exists and may not be replaced.
    pub(super) fn blocked(&self) -> bool {
        self.exists && !self.overwrite
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in crate::browse) fn confirm() -> Confirm {
        let choice = |name: &str, checked| Choice {
            name: name.to_owned(),
            detail: "1920x1080, 1.2 MiB".to_owned(),
            checked,
        };
        Confirm {
            name: "Nord".to_owned(),
            palette: Some(PathBuf::from("/p/nord.json")),
            exists: false,
            wallpaper_dir: Some(PathBuf::from("/w/nord")),
            choices: vec![choice("1.jpg", true), choice("2.png", false)],
            rejected: Vec::new(),
            cursor: 0,
            overwrite: false,
        }
    }

    #[test]
    fn moves_and_toggles_choices() {
        let mut c = confirm();
        c.move_cursor(-1);
        assert_eq!(c.cursor, 0);
        c.move_cursor(5);
        assert_eq!(c.cursor, 1);
        c.toggle();
        assert_eq!(c.chosen(), ["1.jpg", "2.png"]);
        c.toggle_all();
        assert_eq!(c.chosen(), [] as [String; 0]);
        c.toggle_all();
        assert_eq!(c.chosen().len(), 2);
    }

    #[test]
    fn blocks_an_existing_palette_until_overwrite() {
        let mut c = confirm();
        assert!(!c.blocked());
        c.exists = true;
        assert!(c.blocked());
        c.overwrite = true;
        assert!(!c.blocked());
        let mut empty = Confirm {
            choices: Vec::new(),
            ..confirm()
        };
        empty.move_cursor(1);
        empty.toggle();
        assert_eq!(empty.cursor, 0);
    }
}
