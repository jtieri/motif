//! Reads arbitrary bytes as a Base16 or Base24 scheme and maps it onto a
//! palette.

#![no_main]

use libfuzzer_sys::fuzz_target;
use motif_core::tinted::{MAX_SCHEME_SIZE, Scheme};
use motif_core::{Options, Palette, Provenance};

fuzz_target!(|data: &[u8]| {
    // motif never reads a larger file.
    if data.len() as u64 > MAX_SCHEME_SIZE {
        return;
    }
    let Ok(scheme) = Scheme::parse(data) else {
        return;
    };
    assert_eq!(scheme.colors().len(), scheme.system.color_count());
    let theme = scheme.to_theme(Provenance::local(scheme.system.source_kind(), "fuzz"));
    // A name without an ASCII letter or digit cannot become a slug.
    if let Ok(palette) = Palette::from_theme(&theme, &Options::default()) {
        assert!(palette.validate().is_valid());
    }
});
