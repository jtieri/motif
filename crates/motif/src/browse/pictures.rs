//! The pictures of themes that were read, kept for when they are shown
//! again.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use image::DynamicImage;
use ratatui::layout::Rect;
use ratatui_image::protocol::Protocol;

use super::app::Picture;
use super::view::Shot;
use super::worker::Key;

/// How many pictures are kept. A mockup is a few megabytes.
const KEEP: usize = 32;

/// How many encoded pictures are kept, for moving back and forth.
const KEEP_ENCODED: usize = 8;

/// Pictures by theme, and the encoded ones by theme and size.
#[derive(Default)]
pub(super) struct Pictures {
    images: HashMap<(usize, Picture), Arc<DynamicImage>>,
    order: VecDeque<(usize, Picture)>,
    encoded: VecDeque<(Key, Protocol)>,
    pending: Option<Key>,
    failed: Option<(Key, String)>,
}

impl std::fmt::Debug for Pictures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pictures")
            .field("images", &self.order)
            .field("encoded", &self.encoded.len())
            .field("pending", &self.pending)
            .field("failed", &self.failed)
            .finish_non_exhaustive()
    }
}

/// What the event loop should do to show a picture.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Need {
    /// Nothing: it is shown, or on its way.
    Nothing,
    /// Encode this picture at this size.
    Encode(Key, Arc<DynamicImage>),
    /// The picture is gone; read the theme again.
    Reload,
}

impl Pictures {
    /// Keeps a theme's picture, forgetting the oldest beyond [`KEEP`], and
    /// any encoding of the picture it replaces.
    pub(super) fn insert(&mut self, id: usize, picture: Picture, image: Arc<DynamicImage>) {
        let same = |k: &Key| k.id == id && k.picture == picture;
        self.encoded.retain(|(k, _)| !same(k));
        if self.pending.is_some_and(|k| same(&k)) {
            self.pending = None;
        }
        if self.failed.as_ref().is_some_and(|(k, _)| same(k)) {
            self.failed = None;
        }
        let key = (id, picture);
        if self.images.insert(key, image).is_none() {
            self.order.push_back(key);
        }
        while self.order.len() > KEEP {
            if let Some(old) = self.order.pop_front() {
                self.images.remove(&old);
            }
        }
    }

    /// Reports whether a theme's picture is kept.
    #[cfg(test)]
    fn has(&self, id: usize, picture: Picture) -> bool {
        self.images.contains_key(&(id, picture))
    }

    /// Keeps an encoded picture, if it is the one awaited. One encoded from
    /// a picture since replaced is dropped.
    pub(super) fn encoded(&mut self, key: Key, protocol: Protocol) {
        if self.pending != Some(key) {
            return;
        }
        self.pending = None;
        self.encoded.retain(|(k, _)| *k != key);
        self.encoded.push_back((key, protocol));
        while self.encoded.len() > KEEP_ENCODED {
            self.encoded.pop_front();
        }
    }

    /// Records that a picture could not be encoded, so that it is not
    /// tried again at that size.
    pub(super) fn failed(&mut self, key: Key, message: String) {
        self.dropped(key);
        self.failed = Some((key, message));
    }

    /// Forgets that a picture is being encoded.
    pub(super) fn dropped(&mut self, key: Key) {
        if self.pending == Some(key) {
            self.pending = None;
        }
    }

    /// Returns the encoded picture to draw in `area`: ready, on its way,
    /// or why it could not be encoded.
    pub(super) fn shot(&self, id: usize, picture: Picture, area: Rect) -> Shot<'_> {
        let key = key(id, picture, area);
        if let Some((_, message)) = self.failed.as_ref().filter(|(k, _)| *k == key) {
            return Err(message);
        }
        Ok(self
            .encoded
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, protocol)| protocol))
    }

    /// Says what it takes to show the picture of theme `id` in `area`,
    /// once the theme is read. `exists` says whether the theme has such a
    /// picture at all.
    pub(super) fn need(&mut self, id: usize, picture: Picture, area: Rect, exists: bool) -> Need {
        if area.is_empty() || !exists {
            return Need::Nothing;
        }
        let key = key(id, picture, area);
        let failed = self.failed.as_ref().is_some_and(|(k, _)| *k == key);
        if failed || self.pending == Some(key) || self.encoded.iter().any(|(k, _)| *k == key) {
            return Need::Nothing;
        }
        match self.images.get(&(id, picture)) {
            Some(image) => {
                self.pending = Some(key);
                Need::Encode(key, Arc::clone(image))
            }
            None => Need::Reload,
        }
    }
}

fn key(id: usize, picture: Picture, area: Rect) -> Key {
    Key::new(id, picture, area)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image() -> Arc<DynamicImage> {
        Arc::new(DynamicImage::new_rgba8(2, 2))
    }

    #[test]
    fn asks_once_for_each_size() {
        let mut pictures = Pictures::default();
        let area = Rect::new(0, 0, 40, 12);
        assert_eq!(pictures.need(0, Picture::Mockup, area, true), Need::Reload);
        assert_eq!(
            pictures.need(0, Picture::Mockup, area, false),
            Need::Nothing
        );
        pictures.insert(0, Picture::Mockup, image());
        let Need::Encode(key, _) = pictures.need(0, Picture::Mockup, area, true) else {
            panic!("expected a request to encode");
        };
        assert_eq!(pictures.need(0, Picture::Mockup, area, true), Need::Nothing);
        pictures.failed(key, "too large".to_owned());
        assert_eq!(pictures.need(0, Picture::Mockup, area, true), Need::Nothing);
        assert!(matches!(
            pictures.shot(0, Picture::Mockup, area),
            Err("too large")
        ));
        // Another size is tried.
        assert!(matches!(
            pictures.need(0, Picture::Mockup, Rect::new(0, 0, 41, 12), true),
            Need::Encode(..)
        ));
        let bigger = Rect::new(0, 0, 80, 24);
        assert!(matches!(
            pictures.need(0, Picture::Mockup, bigger, true),
            Need::Encode(..)
        ));
        assert_eq!(
            pictures.need(0, Picture::Mockup, Rect::default(), true),
            Need::Nothing
        );
    }

    #[test]
    fn drops_an_encoding_of_a_picture_since_replaced() {
        let mut pictures = Pictures::default();
        let area = Rect::new(0, 0, 4, 2);
        let protocol = || {
            ratatui_image::picker::Picker::halfblocks()
                .new_protocol(
                    DynamicImage::new_rgba8(8, 8),
                    ratatui::layout::Size::new(4, 2),
                    ratatui_image::Resize::Fit(None),
                )
                .unwrap()
        };
        pictures.insert(0, Picture::Mockup, image());
        let Need::Encode(key, _) = pictures.need(0, Picture::Mockup, area, true) else {
            panic!("expected a request to encode");
        };
        // The theme is read again while the old picture is encoded.
        pictures.insert(0, Picture::Mockup, image());
        pictures.encoded(key, protocol());
        assert!(matches!(pictures.shot(0, Picture::Mockup, area), Ok(None)));
        assert!(matches!(
            pictures.need(0, Picture::Mockup, area, true),
            Need::Encode(..)
        ));
        pictures.encoded(key, protocol());
        assert!(matches!(
            pictures.shot(0, Picture::Mockup, area),
            Ok(Some(_))
        ));
        // A new picture replaces the encoding of the old.
        pictures.insert(0, Picture::Mockup, image());
        assert!(matches!(pictures.shot(0, Picture::Mockup, area), Ok(None)));
    }

    #[test]
    fn forgets_the_oldest_pictures() {
        let mut pictures = Pictures::default();
        for id in 0..=KEEP {
            pictures.insert(id, Picture::Mockup, image());
        }
        assert!(!pictures.has(0, Picture::Mockup));
        assert!(pictures.has(KEEP, Picture::Mockup));
    }
}
