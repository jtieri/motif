//! Which listed themes the browser shows.

use motif_core::Mode;
use motif_core::listing::Item;

/// The search and filters applied to the list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Filter {
    /// Text a theme's name or location must contain, ignoring case.
    pub(super) query: String,
    /// The mode a theme must have.
    pub(super) mode: ModeFilter,
    /// The collection a theme must come from, or any.
    pub(super) collection: Option<&'static str>,
}

/// The modes the list shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum ModeFilter {
    /// Dark and light themes.
    #[default]
    Any,
    /// Dark themes, and those whose mode is not known yet.
    Dark,
    /// Light themes, and those whose mode is not known yet.
    Light,
}

impl ModeFilter {
    /// Returns the next filter in the order any, dark, light.
    pub(super) fn next(self) -> Self {
        match self {
            Self::Any => Self::Dark,
            Self::Dark => Self::Light,
            Self::Light => Self::Any,
        }
    }

    /// Returns `"any"`, `"dark"` or `"light"`.
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    /// Reports whether a theme of `mode` passes. A theme is read only when
    /// it is selected, so its mode may not be known; such a theme passes
    /// until it is.
    fn allows(self, mode: Option<Mode>) -> bool {
        match (self, mode) {
            (Self::Any, _) | (_, None) => true,
            (Self::Dark, Some(mode)) => mode == Mode::Dark,
            (Self::Light, Some(mode)) => mode == Mode::Light,
        }
    }
}

/// A listed theme with the text searches look in, lowercased once.
#[derive(Debug, Clone)]
pub(super) struct Searchable {
    pub(super) item: Item,
    haystack: String,
}

impl Searchable {
    pub(super) fn new(item: Item) -> Self {
        let haystack = format!("{}\n{}", item.name, item.location).to_lowercase();
        Self { item, haystack }
    }
}

impl Filter {
    /// Reports whether the filter shows everything.
    pub(super) fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Returns the indices of the entries the filter shows, in order.
    pub(super) fn apply(&self, entries: &[Searchable]) -> Vec<usize> {
        let query = self.query.to_lowercase();
        let narrowed = Self {
            query,
            ..self.clone()
        };
        entries
            .iter()
            .enumerate()
            .filter(|(_, e)| narrowed.shows(e))
            .map(|(i, _)| i)
            .collect()
    }

    /// Reports whether the filter shows `entry`; the query must be
    /// lowercase.
    fn shows(&self, entry: &Searchable) -> bool {
        self.mode.allows(entry.item.mode)
            && self.collection.is_none_or(|c| c == entry.item.collection)
            && entry.haystack.contains(&self.query)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use motif_core::listing::Location;

    use super::*;

    pub(in crate::browse) fn item(
        name: &str,
        collection: &'static str,
        mode: Option<Mode>,
    ) -> Item {
        let slug = name.to_lowercase().replace(' ', "-");
        Item {
            name: name.to_owned(),
            collection,
            location: Location::Remote(format!("someone/omarchy-{slug}-theme").parse().unwrap()),
            mode,
        }
    }

    fn entries() -> Vec<Searchable> {
        [
            item("Nord", "omarchy", Some(Mode::Dark)),
            item("Nord Light", "omarchy", Some(Mode::Light)),
            item("Ash", "omarchy", None),
            item("Rose Pine Dawn", "local", Some(Mode::Light)),
        ]
        .into_iter()
        .map(Searchable::new)
        .collect()
    }

    #[test]
    fn searches_names_and_locations_ignoring_case() {
        let entries = entries();
        let shown = |query: &str| {
            Filter {
                query: query.to_owned(),
                ..Filter::default()
            }
            .apply(&entries)
        };
        assert_eq!(shown(""), [0, 1, 2, 3]);
        assert_eq!(shown("NORD"), [0, 1]);
        assert_eq!(shown("omarchy-ash"), [2]);
        assert_eq!(shown("pine d"), [3]);
        assert_eq!(shown("zzz"), [] as [usize; 0]);
    }

    #[test]
    fn filters_by_mode_keeping_unknown_modes() {
        let entries = entries();
        let shown = |mode| {
            Filter {
                mode,
                ..Filter::default()
            }
            .apply(&entries)
        };
        assert_eq!(shown(ModeFilter::Dark), [0, 2]);
        assert_eq!(shown(ModeFilter::Light), [1, 2, 3]);
        assert_eq!(ModeFilter::Any.next().next().next(), ModeFilter::Any);
    }

    #[test]
    fn filters_by_collection_and_combines_filters() {
        let entries = entries();
        let filter = Filter {
            query: "nord".to_owned(),
            mode: ModeFilter::Light,
            collection: Some("omarchy"),
        };
        assert_eq!(filter.apply(&entries), [1]);
        assert!(!filter.is_empty());
        assert!(Filter::default().is_empty());
    }
}
