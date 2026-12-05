use std::time::{Duration, Instant};

use motif_core::Mode;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::Color as Ansi;
use ratatui_image::Resize;
use ratatui_image::picker::Picker;

use super::*;
use crate::browse::app::tests::{app, shown};
use crate::browse::app::{Action, Message, Section};
use crate::browse::dialog::Dialog;
use crate::browse::dialog::tests::confirm;

/// A window tiled beside others, a normal one and a full screen one, in
/// cells.
const SIZES: [(&str, u16, u16); 3] = [("small", 90, 28), ("normal", 140, 40), ("full", 220, 56)];

fn render_at(app: &App, picture: Shot<'_>, (width, height): (u16, u16)) -> Terminal<TestBackend> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    let mut state = ViewState::default();
    let now = Instant::now();
    terminal
        .draw(|frame| {
            draw(frame, app, &mut state, picture, now);
        })
        .unwrap();
    terminal
}

fn screen_at(app: &App, size: (u16, u16)) -> String {
    render_at(app, Ok(None), size).backend().to_string()
}

fn screen(app: &App) -> String {
    screen_at(app, (100, 34))
}

/// Marks the theme `id` read, with a little of everything to show.
fn ready(app: &mut App, id: usize) {
    let mut shown = shown(Mode::Dark);
    shown.name = app.item(id).name.clone();
    shown.screenshot = Ok(Some("preview.png".to_owned()));
    shown.warnings = vec![
        "https://github.com/someone/omarchy-catppuccin-theme/neovim.lua: sets the colorscheme \
         with code rather than a name; motif reads only literal values"
            .to_owned(),
    ];
    shown.rejected =
        vec!["clip.mp4: mp4 images are not accepted; motif takes jpg, jpeg, png and webp".into()];
    app.receive(Message::Loaded {
        id,
        result: Ok(shown),
    });
}

#[test]
fn draws_a_theme_being_fetched() {
    let mut app = app();
    let now = Instant::now();
    app.mark_loading(0, now);
    app.receive(Message::Step {
        id: 0,
        step: crate::browse::app::Step::Downloading,
    });
    let mut terminal = Terminal::new(TestBackend::new(100, 34)).unwrap();
    let mut state = ViewState::default();
    terminal
        .draw(|frame| {
            draw(
                frame,
                &app,
                &mut state,
                Ok(None),
                now + Duration::from_millis(1300),
            );
        })
        .unwrap();
    insta::assert_snapshot!(terminal.backend().to_string());
}

#[test]
fn draws_each_section_at_each_size() {
    let mut app = app();
    ready(&mut app, 0);
    for section in Section::ALL {
        for (name, width, height) in SIZES {
            let snapshot = format!("{section:?}_{name}").to_lowercase();
            insta::assert_snapshot!(snapshot, screen_at(&app, (width, height)));
        }
        app.handle(Action::Section(1));
    }
}

#[test]
fn draws_full_screen() {
    let mut app = app();
    ready(&mut app, 0);
    app.handle(Action::Wide);
    insta::assert_snapshot!(screen_at(&app, (140, 40)));
}

#[test]
fn draws_the_author_picture_label_and_a_wallpaper_chosen() {
    let mut app = app();
    ready(&mut app, 0);
    app.handle(Action::TogglePicture);
    let author = screen_at(&app, (140, 40));
    assert!(
        author.contains("The author's picture (preview.png)"),
        "{author}"
    );
    assert!(author.contains("p: our desktop"), "{author}");
    app.handle(Action::TogglePicture);
    for _ in 0..3 {
        app.handle(Action::Section(1));
    }
    app.handle(Action::Scroll(1));
    app.handle(Action::View);
    let wallpaper = screen_at(&app, (140, 40));
    assert!(wallpaper.contains("Wallpaper 2 of 3"), "{wallpaper}");
    assert!(wallpaper.contains("Getting the wallpaper…"), "{wallpaper}");
}

#[test]
fn never_clips_a_section_without_a_way_to_scroll() {
    let mut app = app();
    ready(&mut app, 0);
    for section in Section::ALL {
        for (_, width, height) in SIZES {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            let mut state = ViewState::default();
            let mut scrolls = Scrolls::default();
            terminal
                .draw(|frame| {
                    scrolls = draw(frame, &app, &mut state, Ok(None), Instant::now());
                })
                .unwrap();
            let text = terminal.backend().to_string();
            // A section that does not fit says how to scroll it, and shows
            // a scroll bar.
            if scrolls.section > 0 {
                assert!(text.contains('┃'), "{section:?} at {width}x{height}");
            }
        }
        app.handle(Action::Section(1));
    }
}

#[test]
fn shows_the_upstream_address_never_a_cache_path() {
    let mut app = app();
    let mut kept = shown(Mode::Dark);
    kept.source = crate::browse::app::Source {
        link: Some("https://github.com/omacom/omarchy/tree/0123456789abcdef/themes/nord".into()),
        remote: None,
        commit: Some("0123456789abcdef0123456789abcdef01234567".into()),
        path: Some("/home/me/.cache/motif/sources/omarchy-themes/files/nord".into()),
    };
    app.receive(Message::Loaded {
        id: 0,
        result: Ok(kept),
    });
    let text = screen_at(&app, (140, 40));
    assert!(
        text.contains("https://github.com/omacom/omarchy/tree/"),
        "{text}"
    );
    assert!(!text.contains(".cache"), "{text}");
}

#[test]
fn draws_the_swatches_in_the_palette_colors() {
    let mut app = app();
    ready(&mut app, 0);
    app.handle(Action::Section(1));
    let terminal = render_at(&app, Ok(None), (140, 40));
    let buffer: &Buffer = terminal.backend().buffer();
    let Load::Ready(shown) = app.load(0) else {
        panic!("the theme was read");
    };
    let red = shown.palette.ansi.get("color1").unwrap();
    let found = buffer
        .content()
        .iter()
        .any(|cell| cell.symbol() == "█" && cell.fg == Ansi::Rgb(red.r, red.g, red.b));
    assert!(found, "no swatch in color1");
}

#[test]
fn draws_a_theme_that_failed() {
    let mut app = app();
    app.receive(Message::Loaded {
        id: 0,
        result: Err("cannot fetch https://github.com/someone/omarchy-ash-theme: git clone failed: repository not found".to_owned()),
    });
    insta::assert_snapshot!(screen(&app));
}

#[test]
fn draws_a_search() {
    let mut app = app();
    app.handle(Action::Search);
    for c in "nord".chars() {
        app.handle(Action::Type(c));
    }
    app.handle(Action::CycleMode);
    insta::assert_snapshot!(screen(&app));
}

#[test]
fn draws_an_empty_result() {
    let mut app = app();
    app.handle(Action::Search);
    app.handle(Action::Type('z'));
    app.handle(Action::Accept);
    app.handle(Action::CycleMode);
    insta::assert_snapshot!(screen(&app));
}

#[test]
fn draws_the_help() {
    let mut app = app();
    app.handle(Action::Help);
    insta::assert_snapshot!(screen_at(&app, (140, 56)));
    // In a small window the help scrolls.
    let mut terminal = Terminal::new(TestBackend::new(90, 28)).unwrap();
    let mut state = ViewState::default();
    let mut scrolls = Scrolls::default();
    terminal
        .draw(|frame| scrolls = draw(frame, &app, &mut state, Ok(None), Instant::now()))
        .unwrap();
    assert!(scrolls.help > 0);
    insta::assert_snapshot!("draws_the_help_small", terminal.backend().to_string());
}

#[test]
fn draws_the_import_confirmation() {
    let mut app = app();
    ready(&mut app, 0);
    app.handle(Action::Import);
    let mut existing = confirm();
    existing.exists = true;
    existing.rejected = vec!["clip.mp4: has no image extension".to_owned()];
    app.receive(Message::Import(Dialog::Confirm(existing)));
    insta::assert_snapshot!(screen(&app));
}

#[test]
fn draws_the_import_result() {
    let mut app = app();
    app.handle(Action::Import);
    app.receive(Message::Import(Dialog::Done {
        lines: vec![
            "Saved /home/me/.config/matugen/palettes/ash.json.".to_owned(),
            "Copied 1 wallpaper into /home/me/Pictures/wallpapers/ash.".to_owned(),
            "To keep it on every machine, run:".to_owned(),
            "  dots capture /home/me/.config/matugen/palettes/ash.json".to_owned(),
            "  dots push".to_owned(),
        ],
    }));
    insta::assert_snapshot!(screen(&app));
}

#[test]
fn draws_the_picture_centered_with_half_blocks() {
    let mut app = app();
    ready(&mut app, 0);
    let state = ViewState::default();
    let area = areas(Rect::new(0, 0, 140, 40), &app, &state).picture;
    let image = image::RgbaImage::from_pixel(400, 400, image::Rgba([0x12, 0x34, 0x56, 0xff]));
    let protocol = Picker::halfblocks()
        .new_protocol(
            image::DynamicImage::ImageRgba8(image),
            ratatui::layout::Size::new(area.width, area.height),
            Resize::Fit(None),
        )
        .unwrap();
    let terminal = render_at(&app, Ok(Some(&protocol)), (140, 40));
    let buffer = terminal.backend().buffer();
    let painted: Vec<u16> = buffer
        .content()
        .iter()
        .enumerate()
        .filter(|(_, cell)| cell.fg == Ansi::Rgb(0x12, 0x34, 0x56))
        .map(|(i, _)| u16::try_from(i % 140).unwrap())
        .collect();
    assert!(painted.len() >= 100, "the picture was not drawn");
    // A square picture in a wide area sits in its middle.
    let left = *painted.iter().min().unwrap() - area.x;
    let right = area.right() - 1 - *painted.iter().max().unwrap();
    assert!(left > 5 && left.abs_diff(right) <= 1, "{left} and {right}");
}

#[test]
fn gives_the_picture_its_shape_and_the_panel_the_rest() {
    let mut app = app();
    ready(&mut app, 0);
    let state = ViewState::new((10, 20));
    for (_, width, height) in SIZES {
        let window = Rect::new(0, 0, width, height);
        let picture = areas(window, &app, &state).picture;
        // Never taller than the preview's shape at the pane's width.
        let shape = u32::from(picture.width) * 10 * 9 / (16 * 20) + 1;
        assert!(u32::from(picture.height) <= shape, "{width}x{height}");
        assert!(picture.height >= 6, "{width}x{height}: {picture:?}");
    }
    // Full screen gives the picture more room.
    let normal = areas(Rect::new(0, 0, 140, 40), &app, &state).picture;
    app.handle(Action::Wide);
    let wide = areas(Rect::new(0, 0, 140, 40), &app, &state).picture;
    assert!(wide.width > normal.width && wide.height >= normal.height);
}

/// Moves through a list as long as the catalog and Base16 together,
/// drawing each step, and prints the time per step. Run with
/// `cargo test --release -- --ignored --nocapture measures`.
#[test]
#[ignore = "measures time; run by hand"]
fn measures_moving_through_a_long_list() {
    let mut app = App::new(&["omarchy"], false);
    let items = (0..1000)
        .map(|i| crate::browse::filter::tests::item(&format!("Theme {i}"), "omarchy", None))
        .collect();
    app.receive(Message::Listed {
        collection: "omarchy",
        result: Ok(items),
    });
    let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
    let mut state = ViewState::default();
    let start = Instant::now();
    for _ in 0..1000 {
        app.handle(Action::Move(1));
        terminal
            .draw(|frame| {
                draw(frame, &app, &mut state, Ok(None), Instant::now());
            })
            .unwrap();
    }
    let per_step = start.elapsed() / 1000;
    let start = Instant::now();
    app.handle(Action::Search);
    for c in "theme 99".chars() {
        app.handle(Action::Type(c));
    }
    let search = start.elapsed() / 8;
    println!("one step with a frame: {per_step:?}; one search keystroke: {search:?}");
}

#[test]
fn truncates_long_names() {
    assert_eq!(truncate("Nord", 10), "Nord");
    assert_eq!(truncate("Abyssal Cartographer", 8), "Abyssal…");
    assert_eq!(truncate("x", 0), "…");
}

#[test]
fn keeps_the_wallpaper_chosen_in_a_long_import_dialog_in_view() {
    let mut app = app();
    app.handle(Action::Import);
    let mut long = confirm();
    long.choices = (1..=30)
        .map(|i| crate::browse::dialog::Choice {
            name: format!("{i:02}.jpg"),
            detail: "3840x2160, 2.1 MB".to_owned(),
            checked: false,
        })
        .collect();
    app.receive(Message::Import(Dialog::Confirm(long)));
    for _ in 0..29 {
        app.handle(Action::Move(1));
    }
    let text = screen_at(&app, (90, 28));
    assert!(text.contains("30.jpg"), "{text}");
    assert!(!text.contains("01.jpg"), "{text}");
}
