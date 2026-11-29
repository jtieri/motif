//! Reads every `neovim.lua` in a folder of third-party themes.
//!
//! Runs only when `MOTIF_NEOVIM_CORPUS` names a folder; every file in it
//! ending in `.lua` is read with [`neovim::extract`]. The test fails if any
//! file makes the extractor panic, and prints what it found for each with
//! `--nocapture`.

use std::fs;

use motif_core::neovim;

#[test]
fn reads_every_neovim_lua() {
    let Some(corpus) = std::env::var_os("MOTIF_NEOVIM_CORPUS") else {
        return;
    };
    let mut files: Vec<_> = fs::read_dir(corpus)
        .expect("corpus folder")
        .map(|e| e.expect("corpus entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "lua"))
        .collect();
    files.sort();
    let (mut both, mut some, mut none) = (0, 0, 0);
    for path in &files {
        let source = String::from_utf8_lossy(&fs::read(path).expect("read")).into_owned();
        let found = neovim::extract(&source);
        let name = path.file_name().expect("name").to_string_lossy();
        match &found.spec {
            Some(spec) if spec.plugin.is_some() && spec.colorscheme.is_some() => both += 1,
            Some(_) => some += 1,
            None => none += 1,
        }
        println!("{name}: {:?} {:?}", found.spec, found.warnings);
    }
    println!(
        "{} files: {both} with a plugin and a colorscheme, {some} with one, {none} with neither",
        files.len()
    );
    assert_ne!(files.len(), 0, "the corpus has no .lua files");
}
