//! The sample content shown in the mockup's windows.
//!
//! Everything here is plain data, so the scene can be changed without
//! touching the drawing code.

use motif_core::Color;

/// The file open in the editor.
pub(crate) const CODE_FILE: &str = "src/main.rs";

/// The other buffer in the editor's tab line.
pub(crate) const OTHER_BUFFER: &str = "lib.rs";

/// The code in the editor. The highlighter knows enough Rust for this.
pub(crate) const CODE: &str = r#"use std::collections::HashMap;

/// Counts how often each word appears in `text`.
pub fn word_counts(text: &str) -> HashMap<&str, usize> {
    let mut counts = HashMap::new();
    for word in text.split_whitespace() {
        *counts.entry(word).or_insert(0) += 1;
    }
    counts
}

fn main() {
    let text = "the quick brown fox jumps over the lazy dog";
    let counts = word_counts(text);
    let total: usize = counts.values().sum();
    // Print a summary, then the most common word.
    println!("{total} words, {} distinct", counts.len());
    if let Some((word, n)) = counts.iter().max_by_key(|e| e.1) {
        eprintln!("'{word}' appears {n} times");
    }
    let ratio = total as f64 / 3.0;
    assert!(ratio > 0.5, "too few words");
}"#;

/// The line the editor's cursor is on, counting from 1.
pub(crate) const CURSOR_LINE: usize = 14;

/// The file manager's location.
pub(crate) const FILES_PATH: &str = "/home/user/";

/// The places in the file manager's side pane.
pub(crate) const PLACES: &[(&str, Place)] = &[
    ("Computer", Place::Drive),
    ("user", Place::Home),
    ("Desktop", Place::Folder),
    ("Recent", Place::Recent),
    ("Trash", Place::Trash),
    ("Documents", Place::Folder),
    ("Downloads", Place::Folder),
    ("Music", Place::Folder),
    ("Pictures", Place::Folder),
    ("Videos", Place::Folder),
];

/// The kinds of entries in the side pane, each drawn with its own icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    Drive,
    Home,
    Folder,
    Recent,
    Trash,
}

/// The file manager's rows: name, size, type and date.
pub(crate) const FILES: &[(&str, &str, &str, &str)] = &[
    ("Desktop", "3 items", "Folder", "Thursday"),
    ("Documents", "29 items", "Folder", "Yesterday"),
    ("Downloads", "42 items", "Folder", "11/10/2026"),
    ("Music", "103 items", "Folder", "06/14/2026"),
    ("Pictures", "8 items", "Folder", "08/25/2026"),
    ("Projects", "12 items", "Folder", "Today"),
    ("Videos", "5 items", "Folder", "09/24/2026"),
    ("notes.md", "4.2 KiB", "Markdown document", "Today"),
    ("setup.sh", "1.8 KiB", "Shell script", "10/02/2026"),
    ("wallpaper.jpg", "2.4 MiB", "JPEG image", "11/02/2026"),
];

/// The row selected in the file manager.
pub(crate) const FILES_SELECTED: usize = 5;

/// The file manager's status bar.
pub(crate) const FILES_STATUS: &str = "7 folders  |  3 files: 2.4 MiB  |  Free space: 431.0 GiB";

/// The applications in the launcher: name and generic name.
pub(crate) const APPS: &[(&str, &str, AppIcon)] = &[
    ("Files", "File Manager", AppIcon::Folder),
    (
        "Firefox",
        "Web Browser",
        AppIcon::Tile(Color::new(0xff, 0x71, 0x39)),
    ),
    (
        "GIMP",
        "Image Editor",
        AppIcon::Tile(Color::new(0x8a, 0x7d, 0x6b)),
    ),
    (
        "Kitty",
        "Terminal Emulator",
        AppIcon::Tile(Color::new(0x4a, 0x4a, 0x4a)),
    ),
    (
        "Obsidian",
        "Note Taking",
        AppIcon::Tile(Color::new(0x7c, 0x3a, 0xed)),
    ),
    (
        "Zed",
        "Text Editor",
        AppIcon::Tile(Color::new(0x3b, 0x82, 0xf6)),
    ),
];

/// How an application's icon is drawn. Icons do not change with the
/// palette, except Papirus folders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AppIcon {
    Folder,
    Tile(Color),
}

/// The launcher row that is selected.
pub(crate) const APPS_SELECTED: usize = 0;

/// A song in the music player's playlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Song {
    pub(crate) artist: &'static str,
    pub(crate) track: &'static str,
    pub(crate) title: &'static str,
    pub(crate) album: &'static str,
    pub(crate) year: &'static str,
    /// The length, as `m:ss`.
    pub(crate) time: &'static str,
}

const fn song(
    artist: &'static str,
    track: &'static str,
    title: &'static str,
    (album, year): (&'static str, &'static str),
    time: &'static str,
) -> Song {
    Song {
        artist,
        track,
        title,
        album,
        year,
        time,
    }
}

const AFTERGLOW: (&str, &str) = ("Afterglow", "2023");
const SMALL_HOURS: (&str, &str) = ("Small Hours", "2019");
const FIRED: (&str, &str) = ("Fired", "2025");

/// The music player's playlist.
pub(crate) const PLAYLIST: &[Song] = &[
    song("Neon Arcade", "01", "Static Bloom", AFTERGLOW, "3:51"),
    song("Neon Arcade", "02", "Night Drive", AFTERGLOW, "4:05"),
    song("Neon Arcade", "03", "Glass Harbor", AFTERGLOW, "5:12"),
    song("Neon Arcade", "04", "Low Tide", AFTERGLOW, "3:28"),
    song("Neon Arcade", "05", "Paper Moon Motel", AFTERGLOW, "4:33"),
    song("Neon Arcade", "06", "Signal Fire", AFTERGLOW, "3:57"),
    song("Neon Arcade", "07", "Overpass", AFTERGLOW, "6:14"),
    song("Paper Lanterns", "01", "Slow Orbit", SMALL_HOURS, "4:44"),
    song("Paper Lanterns", "02", "Cedar Street", SMALL_HOURS, "3:09"),
    song("Paper Lanterns", "03", "Last Ferry", SMALL_HOURS, "6:01"),
    song("Paper Lanterns", "04", "Window Seat", SMALL_HOURS, "3:46"),
    song("Paper Lanterns", "05", "Quiet Rooms", SMALL_HOURS, "5:20"),
    song("Paper Lanterns", "06", "Northbound", SMALL_HOURS, "4:02"),
    song("Kiln", "01", "Ember Field", FIRED, "4:17"),
    song("Kiln", "02", "Soft Machine", FIRED, "3:36"),
    song("Kiln", "03", "Copper Sky", FIRED, "5:02"),
    song("Kiln", "04", "Afterimage", FIRED, "4:22"),
    song("Kiln", "05", "Long Way Home", FIRED, "6:48"),
    song("Kiln", "06", "Salt and Iron", FIRED, "3:55"),
    song("Kiln", "07", "Slow Burn", FIRED, "4:40"),
    song("Kiln", "08", "Lantern Light", FIRED, "5:31"),
    song("Kiln", "09", "Coda", FIRED, "2:58"),
];

/// The index in [`PLAYLIST`] of the song playing.
pub(crate) const PLAYING: usize = 1;

/// How much of the song playing has played, as `m:ss` and as a fraction.
pub(crate) const ELAPSED: (&str, f32) = ("1:42", 0.42);

/// The bitrate of the song playing, in kbps.
pub(crate) const BITRATE: u32 = 320;

/// The player's volume, in percent.
pub(crate) const VOLUME: u32 = 80;

/// The player's flags, as ncmpcpp shows them: random is on.
pub(crate) const PLAYER_FLAGS: &str = "[-z----]";

/// The workspace names, as `strip-wsnumbers` shows them.
pub(crate) const WORKSPACES: &[&str] = &["一", "二", "三", "四", "五"];

/// The focused workspace.
pub(crate) const WORKSPACE_FOCUSED: usize = 0;

/// The bar's clock.
pub(crate) const CLOCK: &str = "13:31:27";

/// The bar's system modules: Nerd Font icon and value.
pub(crate) const BAR_STATS: &[(&str, &str)] = &[
    ("\u{f02ca}", "43%"),
    ("\u{f035b}", "57%"),
    ("\u{f061a}", "3%"),
    ("\u{f050f}", "39°C"),
];

/// The bar's icon-only modules after the separator: sound, Bluetooth,
/// Wi-Fi and power.
pub(crate) const BAR_ICONS: &[&str] = &["\u{f057e}", "\u{f294}", "\u{f0928}", "\u{f011}"];

/// The processor btop shows: its name and clock speed.
pub(crate) const CPU_NAME: (&str, &str) = ("Ryzen 5 7600", "4.7 GHz");

/// The use of all cores together and their temperature, in percent and
/// degrees Celsius.
pub(crate) const CPU_TOTAL: (f32, u32) = (0.12, 52);

/// Each core's use and temperature.
pub(crate) const CPU_CORES: &[(f32, u32)] = &[
    (0.06, 48),
    (0.21, 51),
    (0.03, 47),
    (0.38, 55),
    (0.09, 49),
    (0.02, 46),
];

/// The load averages over 1, 5 and 15 minutes.
pub(crate) const LOAD_AVERAGE: &str = "0.84 0.71 0.66";

/// How long the machine has been up.
pub(crate) const UPTIME: &str = "up 3d 04:12";

/// The history of the processors' use, newest first, from 0 to 1. The
/// graphs repeat it when they are wider.
pub(crate) const CPU_HISTORY: &[f32] = &[
    0.08, 0.12, 0.10, 0.07, 0.05, 0.06, 0.09, 0.31, 0.46, 0.28, 0.12, 0.06, 0.04, 0.05, 0.05, 0.07,
    0.06, 0.04, 0.03, 0.05, 0.08, 0.11, 0.09, 0.06, 0.05, 0.04, 0.04, 0.06, 0.18, 0.62, 0.74, 0.41,
    0.16, 0.08, 0.05, 0.04, 0.03, 0.04, 0.05, 0.04, 0.03, 0.03, 0.05, 0.07, 0.06, 0.04, 0.03, 0.04,
    0.05, 0.09, 0.14, 0.10, 0.06, 0.04, 0.03, 0.03, 0.04, 0.05, 0.04, 0.03, 0.02, 0.03, 0.04, 0.05,
];

/// The memory meters: name, amount and the fraction of the total. The
/// first, the total, has no meter.
pub(crate) const MEMORY: &[(&str, &str, f32)] = &[
    ("Total:", "31.2 GiB", 1.0),
    ("Used:", "9.4 GiB", 0.30),
    ("Available:", "21.8 GiB", 0.70),
    ("Cached:", "6.1 GiB", 0.20),
    ("Free:", "12.3 GiB", 0.39),
];

/// The disks: mount name, size, used and the fraction used.
pub(crate) const DISKS: &[(&str, &str, &str, f32)] = &[
    ("root", "98.0 GiB", "41.2 GiB", 0.42),
    ("home", "814 GiB", "377 GiB", 0.46),
    ("boot", "1022 MiB", "184 MiB", 0.18),
];

/// The network's history, newest first, from 0 to 1 of the graph's scale:
/// download, then upload.
pub(crate) const NET_HISTORY: (&[f32], &[f32]) = (
    &[
        0.52, 0.61, 0.58, 0.66, 0.49, 0.40, 0.55, 0.63, 0.57, 0.44, 0.21, 0.08, 0.04, 0.02, 0.0,
        0.0, 0.0, 0.01, 0.0, 0.0, 0.03, 0.12, 0.35, 0.48, 0.52, 0.47, 0.30, 0.10, 0.02, 0.0, 0.0,
        0.0,
    ],
    &[
        0.04, 0.06, 0.05, 0.08, 0.04, 0.03, 0.05, 0.07, 0.05, 0.04, 0.02, 0.01, 0.0, 0.0, 0.0, 0.0,
        0.0, 0.0, 0.0, 0.0, 0.01, 0.02, 0.04, 0.05, 0.06, 0.04, 0.03, 0.01, 0.0, 0.0, 0.0, 0.0,
    ],
);

/// The scale of the network graphs.
pub(crate) const NET_SCALE: &str = "20M";

/// The network's download and upload figures: label and value.
pub(crate) const NET_DOWNLOAD: &[(&str, &str)] = &[
    ("12.5 MiB/s", "(105 Mibps)"),
    ("Top:", "(287 Mibps)"),
    ("Total:", "1.82 TiB"),
];

/// See [`NET_DOWNLOAD`].
pub(crate) const NET_UPLOAD: &[(&str, &str)] = &[
    ("302 KiB/s", "(2.36 Mibps)"),
    ("Top:", "(28.1 Mibps)"),
    ("Total:", "96.4 GiB"),
];

/// A process in btop's list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Process {
    pub(crate) pid: u32,
    pub(crate) program: &'static str,
    pub(crate) command: &'static str,
    pub(crate) user: &'static str,
    pub(crate) memory: &'static str,
    /// The fraction of all memory the process uses.
    pub(crate) memory_share: f32,
    /// The processor use, in percent of one core.
    pub(crate) cpu: f32,
}

const fn process(
    pid: u32,
    program: &'static str,
    command: &'static str,
    user: &'static str,
    (memory, memory_share): (&'static str, f32),
    cpu: f32,
) -> Process {
    Process {
        pid,
        program,
        command,
        user,
        memory,
        memory_share,
        cpu,
    }
}

/// The processes, sorted by memory as btop sorts them here.
pub(crate) const PROCESSES: &[Process] = &[
    process(
        2841,
        "firefox",
        "/usr/lib/firefox/firefox",
        "user",
        ("1.9G", 0.06),
        2.1,
    ),
    process(
        3107,
        "Isolated",
        "/usr/lib/firefox/firefox -contentproc",
        "user",
        ("812M", 0.03),
        0.8,
    ),
    process(
        1532,
        "Xorg",
        "/usr/lib/Xorg :0 vt1",
        "root",
        ("402M", 0.013),
        1.4,
    ),
    process(
        4410,
        "nvim",
        "nvim src/main.rs",
        "user",
        ("214M", 0.007),
        0.3,
    ),
    process(
        1987,
        "thunar",
        "thunar --daemon",
        "user",
        ("168M", 0.005),
        0.0,
    ),
    process(1764, "picom", "picom -b", "user", ("142M", 0.004), 0.9),
    process(4388, "kitty", "kitty", "user", ("131M", 0.004), 0.4),
    process(1802, "polybar", "polybar main", "user", ("96M", 0.003), 0.2),
    process(
        1641,
        "pipewire",
        "/usr/bin/pipewire",
        "user",
        ("71M", 0.002),
        0.5,
    ),
    process(4502, "btop", "btop", "user", ("38M", 0.001), 1.1),
    process(1712, "mpd", "mpd --no-daemon", "user", ("34M", 0.001), 0.1),
    process(4473, "ncmpcpp", "ncmpcpp", "user", ("29M", 0.001), 0.0),
    process(1655, "dunst", "/usr/bin/dunst", "user", ("24M", 0.001), 0.0),
    process(
        612,
        "NetworkManager",
        "/usr/bin/NetworkManager --no-daemon",
        "root",
        ("21M", 0.001),
        0.0,
    ),
    process(1, "systemd", "/sbin/init", "root", ("17M", 0.001), 0.0),
    process(4391, "bash", "/bin/bash", "user", ("9M", 0.0), 0.0),
    process(
        598,
        "systemd-journal",
        "/usr/lib/systemd/systemd-journald",
        "root",
        ("8M", 0.0),
        0.0,
    ),
    process(1690, "i3", "i3", "user", ("7M", 0.0), 0.0),
];

/// How many processes btop lists in all.
pub(crate) const PROCESS_COUNT: usize = 312;
