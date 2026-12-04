//! Which listed themes the browser shows.

use motif_core::Mode;
use motif_core::listing::Item;
use motif_core::registry::key;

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
    /// Dark themes.
    Dark,
    /// Light themes.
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

    /// Reports whether a theme of `mode` passes. A theme whose mode is not
    /// known, because it has not been read, passes only when any mode does.
    fn allows(self, mode: Option<Mode>) -> bool {
        match (self, mode) {
            (Self::Any, _) => true,
            (_, None) => false,
            (Self::Dark, Some(mode)) => mode == Mode::Dark,
            (Self::Light, Some(mode)) => mode == Mode::Light,
        }
    }
}

/// A listed theme with the text searches look in, lowercased once.
#[derive(Debug, Clone)]
pub(super) struct Searchable {
    pub(super) item: Item,
    /// The registry variant the theme is, or looks like until it is read.
    pub(super) known: Option<String>,
    haystack: String,
}

impl Searchable {
    pub(super) fn new(item: Item) -> Self {
        // The name's key lets "gruvbox dark hard" find "Gruvbox dark, hard".
        let haystack =
            format!("{}\n{}\n{}", item.name, item.location, key(&item.name)).to_lowercase();
        let known = super::ports::recognize(&item);
        Self {
            item,
            known,
            haystack,
        }
    }
}

impl Filter {
    /// Reports whether the filter shows everything.
    pub(super) fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Returns the indices of the entries the filter shows, in order.
    ///
    /// The query is looked for as typed, ignoring case, and as a key, with
    /// punctuation and spaces folded the way the registry compares names.
    pub(super) fn apply(&self, entries: &[Searchable]) -> Vec<usize> {
        let query = self.query.to_lowercase();
        let keyed = key(&query);
        entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                self.mode.allows(e.item.mode)
                    && self.collection.is_none_or(|c| c == e.item.collection)
                    && (e.haystack.contains(&query)
                        || (!keyed.is_empty() && e.haystack.contains(&keyed)))
            })
            .map(|(i, _)| i)
            .collect()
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
        assert_eq!(shown("rose pine, dawn"), [3]);
        assert_eq!(shown("zzz"), [] as [usize; 0]);
    }

    #[test]
    fn filters_by_mode_leaving_out_unknown_modes() {
        let entries = entries();
        let shown = |mode| {
            Filter {
                mode,
                ..Filter::default()
            }
            .apply(&entries)
        };
        assert_eq!(shown(ModeFilter::Dark), [0]);
        assert_eq!(shown(ModeFilter::Light), [1, 3]);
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
