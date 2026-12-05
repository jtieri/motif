//! Fetches from repositories built to attack motif.
//!
//! Each test builds a repository in a temporary folder with the git command
//! line and fetches it through the same code the `https` path uses, with the
//! `file` transport allowed for the test only. The checks prove that nothing
//! in the repository is followed, run or copied, and that nothing is written
//! outside the cache and the two output folders.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;

use super::*;
use crate::palette::{Options, Palette};
use crate::store::{self, Overwrite};
use crate::wallpaper::{self, Image};

const COLORS: &str = "background = \"#1a1b26\"\nforeground = \"#c0caf5\"\n\
    color1 = \"#f7768e\"\ncolor2 = \"#9ece6a\"\ncolor3 = \"#e0af68\"\n\
    color4 = \"#7aa2f7\"\ncolor5 = \"#bb9af7\"\ncolor6 = \"#7dcfff\"\n";

/// A temporary root holding the fixture repository, motif's cache and the
/// two output folders.
struct Root {
    tmp: TempDir,
}

impl Root {
    fn new() -> Self {
        Self {
            tmp: TempDir::new().unwrap(),
        }
    }

    fn path(&self) -> &Path {
        self.tmp.path()
    }

    fn repo(&self) -> PathBuf {
        self.path().join("omarchy-evil-theme")
    }

    fn cache(&self) -> Cache {
        Cache::new(self.path().join("cache"))
    }

    /// The file a hook, filter or Lua snippet in the fixture would create.
    fn marker(&self) -> PathBuf {
        self.path().join("pwned")
    }

    /// Runs git in the fixture repository with no configuration but the
    /// author.
    fn git(&self, args: &[&str]) -> String {
        self.git_input(args, None)
    }

    fn git_input(&self, args: &[&str], input: Option<&[u8]>) -> String {
        use std::io::Write;
        let mut cmd = Command::new("git");
        cmd.current_dir(self.repo())
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", self.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "init.defaultBranch=main",
                "-c",
                "protocol.file.allow=always",
            ])
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped());
        let mut child = cmd.spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        if let Some(input) = input {
            stdin.write_all(input).unwrap();
        }
        drop(stdin);
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "git {args:?} failed");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    fn write(&self, path: &str, contents: impl AsRef<[u8]>) {
        let path = self.repo().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn init(&self) {
        fs::create_dir(self.repo()).unwrap();
        self.git(&["init", "-q"]);
    }

    fn commit(&self) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", "theme"]);
    }

    fn remote(&self) -> Remote {
        Remote::local_for_tests(&self.repo())
    }

    /// Lists every file under the root outside the fixture repository.
    fn written(&self) -> Vec<PathBuf> {
        let mut files = Vec::new();
        let mut pending = vec![self.path().to_owned()];
        while let Some(dir) = pending.pop() {
            for entry in fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path == self.repo() {
                    continue;
                }
                if fs::symlink_metadata(&path).unwrap().is_dir() {
                    pending.push(path);
                } else {
                    files.push(path.strip_prefix(self.path()).unwrap().to_owned());
                }
            }
        }
        files.sort();
        files
    }
}

fn small_limits() -> Limits {
    Limits {
        max_file_bytes: 64 * 1024,
        ..Limits::default()
    }
}

/// Builds the adversarial repository.
fn adversarial(root: &Root) {
    use std::os::unix::fs::{PermissionsExt, symlink};

    root.init();
    let marker = root.marker();
    let marker = marker.to_str().unwrap();
    root.write("colors.toml", COLORS);
    root.write("icons.theme", "Yaru-blue\n");
    root.write(
        "neovim.lua",
        format!(
            "os.execute(\"touch {marker}\")\nreturn {{\n  {{ \"folke/tokyonight.nvim\", \
             config = function() os.execute(\"touch {marker}\") end }},\n  \
             {{ \"LazyVim/LazyVim\", opts = {{ colorscheme = \"tokyonight-night\" }} }},\n}}\n"
        ),
    );
    root.write("backgrounds/1-ok.png", wallpaper::tests::PNG);
    root.write("backgrounds/2-ok.jpg", wallpaper::tests::JPEG);
    root.write("backgrounds/3-ok.webp", wallpaper::tests::WEBP_LOSSY);
    root.write(
        "backgrounds/bomb.png",
        wallpaper::tests::png(100_000, 100_000),
    );
    root.write("backgrounds/corrupt.jpg", b"\xff\xd8\xff\xe0 not really");
    root.write("backgrounds/clip.mp4", b"\x00\x00\x00\x18ftypmp42");
    root.write("big.bin", vec![b'x'; 100 * 1024]);
    // Hooks and filters do nothing in a clone, but are offered anyway.
    let hook = format!("#!/bin/sh\ntouch {marker}\n");
    root.write("hooks/post-checkout", &hook);
    root.write(".githooks/post-checkout", &hook);
    for path in ["hooks/post-checkout", ".githooks/post-checkout"] {
        fs::set_permissions(root.repo().join(path), fs::Permissions::from_mode(0o755)).unwrap();
    }
    root.write(".gitattributes", "* filter=evil\n");
    root.git(&["config", "filter.evil.smudge", &format!("touch {marker}")]);
    root.git(&["config", "core.hooksPath", ".githooks"]);
    root.write(
        ".gitmodules",
        format!(
            "[submodule \"sub\"]\n\tpath = sub\n\turl = file://{}\n",
            root.path().display()
        ),
    );
    // Symbolic links to a file, a folder, and out of the repository.
    symlink("colors.toml", root.repo().join("link-file")).unwrap();
    symlink("backgrounds", root.repo().join("link-dir")).unwrap();
    symlink("/etc/passwd", root.repo().join("escape")).unwrap();
    symlink("/etc/passwd", root.repo().join("backgrounds/3-passwd.png")).unwrap();
    root.git(&["add", "-A"]);
    let head = "0123456789abcdef0123456789abcdef01234567";
    root.git(&[
        "update-index",
        "--add",
        "--cacheinfo",
        &format!("160000,{head},sub"),
    ]);
    root.git(&["commit", "-q", "-m", "evil"]);
}

#[test]
fn fetches_only_plain_files_and_runs_nothing() {
    let root = Root::new();
    adversarial(&root);
    let limits = small_limits();
    let checkout = fetch(&root.remote(), &root.cache(), &limits).unwrap();

    let commit = root.git(&["rev-parse", "HEAD"]);
    assert_eq!(checkout.commit(), commit);
    assert_eq!(checkout.dir().file_name().unwrap(), "omarchy-evil-theme");
    let mut skipped: Vec<String> = checkout.skipped().iter().map(ToString::to_string).collect();
    skipped.sort();
    assert_eq!(
        skipped,
        [
            "backgrounds/3-passwd.png: left out because it is a symbolic link",
            "big.bin: left out because it is too large",
            "escape: left out because it is a symbolic link",
            "link-dir: left out because it is a symbolic link",
            "link-file: left out because it is a symbolic link",
            "sub: left out because it is a submodule",
        ]
    );

    // Every file written is a plain file without the executable bit.
    let summary = check_tree(checkout.dir(), &limits).unwrap();
    assert_eq!(summary.files, 13);
    let hook = fs::metadata(checkout.dir().join("hooks/post-checkout")).unwrap();
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(&hook.permissions()) & 0o777,
        0o644
    );
    for absent in ["escape", "link-file", "link-dir", "sub", "big.bin"] {
        assert!(
            fs::symlink_metadata(checkout.dir().join(absent)).is_err(),
            "{absent}"
        );
    }
    // The clone itself is gone once the files are out.
    assert!(!checkout.work().join("git").exists());

    // The theme loads, with the Lua read as data.
    let loaded = checkout.load().unwrap();
    let theme = &loaded.theme;
    assert_eq!(theme.name, "Evil");
    assert_eq!(
        theme.provenance.url.as_deref(),
        Some(root.remote().as_str())
    );
    assert_eq!(theme.provenance.commit.as_deref(), Some(commit.as_str()));
    assert_eq!(theme.provenance.path, None);
    let neovim = theme.assets.neovim.as_ref().unwrap();
    assert_eq!(neovim.plugin.as_deref(), Some("folke/tokyonight.nvim"));
    assert_eq!(neovim.colorscheme.as_deref(), Some("tokyonight-night"));
    assert_eq!(theme.assets.icon_theme.as_deref(), Some("Yaru-blue"));

    // Only the valid images are offered.
    let scan = wallpaper::scan(checkout.dir()).unwrap();
    let offered: Vec<&str> = scan.images.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(offered, ["1-ok.png", "2-ok.jpg", "3-ok.webp"]);
    let rejected: Vec<&str> = scan.rejected.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(rejected, ["bomb.png", "clip.mp4", "corrupt.jpg"]);

    // Import into the two output folders.
    let palettes = root.path().join("palettes");
    let wallpapers = root.path().join("pictures/wallpapers/evil");
    fs::create_dir(&palettes).unwrap();
    let palette = Palette::from_theme(theme, &Options::default()).unwrap();
    assert!(palette.validate().is_valid());
    store::write_atomic(
        &palettes,
        "evil.json",
        palette.to_json().as_bytes(),
        Overwrite::Never,
    )
    .unwrap();
    let images: Vec<&Image> = scan.images.iter().collect();
    wallpaper::install(&images, &wallpapers, Overwrite::Never).unwrap();
    drop(checkout);

    assert!(!root.marker().exists(), "something in the repository ran");
    let written = root.written();
    assert_eq!(
        written,
        [
            PathBuf::from("palettes/evil.json"),
            PathBuf::from("pictures/wallpapers/evil/1-ok.png"),
            PathBuf::from("pictures/wallpapers/evil/2-ok.jpg"),
            PathBuf::from("pictures/wallpapers/evil/3-ok.webp"),
        ],
        "the cache keeps nothing and nothing else is written"
    );
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(palettes.join("evil.json")).unwrap()).unwrap();
    assert_eq!(saved["meta"]["source"]["commit"], commit.as_str());
}

#[test]
fn refuses_a_colors_toml_that_is_a_symlink() {
    let root = Root::new();
    root.init();
    root.write("real.toml", COLORS);
    std::os::unix::fs::symlink("real.toml", root.repo().join("colors.toml")).unwrap();
    root.commit();
    let checkout = fetch(&root.remote(), &root.cache(), &Limits::default()).unwrap();
    assert_eq!(checkout.skipped().len(), 1);
    assert!(!checkout.dir().join("colors.toml").exists());
    assert!(matches!(
        checkout.load(),
        Err(LoadError::Unrecognized { .. })
    ));
}

#[test]
fn refuses_paths_that_leave_the_repository() {
    for name in ["..", ".git", ".GIT"] {
        let root = Root::new();
        root.init();
        root.write("colors.toml", COLORS);
        root.commit();
        // git add refuses such paths, so the trees are built by hand.
        let blob = root.git_input(&["hash-object", "-w", "--stdin"], Some(b"#!/bin/sh\n"));
        let inner = root.git_input(
            &["mktree"],
            Some(format!("100755 blob {blob}\tpost-checkout\n").as_bytes()),
        );
        let colors = root.git(&["rev-parse", "HEAD:colors.toml"]);
        let tree = root.git_input(
            &["mktree"],
            Some(
                format!("100644 blob {colors}\tcolors.toml\n040000 tree {inner}\t{name}\n")
                    .as_bytes(),
            ),
        );
        let commit = root.git(&["commit-tree", &tree, "-m", "escape"]);
        root.git(&["update-ref", "refs/heads/main", &commit]);

        let err = fetch(&root.remote(), &root.cache(), &Limits::default()).unwrap_err();
        assert!(
            matches!(err, FetchError::Git { step: "clone", .. }),
            "{name}: {err}"
        );
        assert_eq!(root.written(), Vec::<PathBuf>::new(), "{name}");
    }
}

#[test]
fn refuses_too_many_files() {
    let root = Root::new();
    root.init();
    for i in 0..12 {
        root.write(&format!("f{i}"), "x");
    }
    root.commit();
    let limits = Limits {
        max_files: 10,
        ..Limits::default()
    };
    let err = fetch(&root.remote(), &root.cache(), &limits).unwrap_err();
    assert!(
        matches!(err, FetchError::TooManyFiles { limit: 10 }),
        "{err}"
    );
    assert_eq!(root.written(), Vec::<PathBuf>::new());
}

#[test]
fn refuses_too_much_in_total() {
    let root = Root::new();
    root.init();
    for i in 0..4 {
        root.write(&format!("f{i}"), vec![b'0' + i; 1000]);
    }
    root.commit();
    let limits = Limits {
        max_total_bytes: 3000,
        ..Limits::default()
    };
    let err = fetch(&root.remote(), &root.cache(), &limits).unwrap_err();
    assert!(matches!(err, FetchError::TooLarge { limit: 3000 }), "{err}");
    assert_eq!(root.written(), Vec::<PathBuf>::new());
}

#[test]
fn stops_a_clone_that_grows_too_large() {
    let root = Root::new();
    root.init();
    // Random-looking content that does not compress.
    let mut state = 0x2545_f491_u32;
    let noise: Vec<u8> = (0..2_000_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state.to_le_bytes()[0]
        })
        .collect();
    root.write("noise.bin", noise);
    root.commit();
    let limits = Limits {
        max_repo_bytes: 100_000,
        ..Limits::default()
    };
    let err = fetch(&root.remote(), &root.cache(), &limits).unwrap_err();
    assert!(
        matches!(err, FetchError::RepoTooLarge { limit: 100_000 }),
        "{err}"
    );
    assert_eq!(root.written(), Vec::<PathBuf>::new());
}

#[test]
fn reports_a_missing_repository() {
    let root = Root::new();
    let err = fetch(&root.remote(), &root.cache(), &Limits::default()).unwrap_err();
    let FetchError::Git { step, message } = err else {
        panic!("expected a git error");
    };
    assert_eq!(step, "clone");
    assert_ne!(message, "");
    assert_eq!(root.written(), Vec::<PathBuf>::new());
}

#[test]
fn names_files_by_their_url_in_errors_and_warnings() {
    let root = Root::new();
    root.init();
    root.write("colors.toml", COLORS.replace("#7aa2f7", "#7aa2f7x"));
    root.write("neovim.lua", "return 1");
    root.commit();
    let checkout = fetch(&root.remote(), &root.cache(), &Limits::default()).unwrap();
    let url = root.remote().as_str().to_owned();
    let cache = root.cache().root().to_str().unwrap().to_owned();

    let err = checkout.load().unwrap_err();
    let mut message = err.to_string();
    let mut source = std::error::Error::source(&err);
    while let Some(cause) = source {
        message = format!("{message}: {cause}");
        source = cause.source();
    }
    assert!(
        message.starts_with(&format!("{url}/colors.toml does not describe")),
        "{message}"
    );
    assert!(!message.contains(&cache), "{message}");

    root.write("colors.toml", COLORS);
    root.commit();
    let checkout = fetch(&root.remote(), &root.cache(), &Limits::default()).unwrap();
    let loaded = checkout.load().unwrap();
    let warnings: Vec<String> = loaded.warnings.iter().map(ToString::to_string).collect();
    assert_eq!(
        warnings,
        [format!("{url}/neovim.lua: does not return a table")]
    );
    assert_eq!(checkout.name(checkout.dir()), PathBuf::from(&url));
    let outside = Path::new("/elsewhere/x");
    assert_eq!(checkout.name(outside), outside);
}

#[test]
fn asks_for_the_head_commit_without_cloning() {
    let root = Root::new();
    root.init();
    root.write("colors.toml", COLORS);
    root.commit();
    let limits = small_limits();
    let first = head(&root.remote(), &root.cache(), &limits).unwrap();
    assert_eq!(first, root.git(&["rev-parse", "HEAD"]));
    root.write("colors.toml", format!("{COLORS}accent = \"#7aa2f7\"\n"));
    root.commit();
    let second = head(&root.remote(), &root.cache(), &limits).unwrap();
    assert_ne!(second, first);
    // Nothing is left in the cache but its folder.
    assert_eq!(root.written(), [] as [PathBuf; 0]);

    let missing = Remote::local_for_tests(&root.path().join("nowhere"));
    assert!(matches!(
        head(&missing, &root.cache(), &limits),
        Err(FetchError::Git { .. })
    ));
}
