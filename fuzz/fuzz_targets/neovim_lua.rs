//! Reads arbitrary text as a theme's `neovim.lua`.
//!
//! The extractor must never panic or overflow the stack, and whatever it
//! returns must be a plain plugin and colorscheme name.

#![no_main]

use libfuzzer_sys::fuzz_target;
use motif_core::fetch::Remote;
use motif_core::neovim;

fuzz_target!(|data: &[u8]| {
    let Ok(source) = std::str::from_utf8(data) else {
        return;
    };
    let found = neovim::extract(source);
    if let Some(spec) = found.spec {
        if let Some(plugin) = &spec.plugin {
            assert!(Remote::is_shorthand(plugin) || Remote::parse(plugin).is_ok());
        }
        if let Some(name) = &spec.colorscheme {
            assert!(
                name.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            );
        }
    }
});
