//! The keys the browser answers to.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use super::app::{Action, Input, Overlay};
use super::dialog::Dialog;

/// The keys, as `motif browse --help` and the help screen list them.
pub(super) const HELP: &[(&str, &str)] = &[
    ("j, Down", "next theme"),
    ("k, Up", "previous theme"),
    ("Ctrl-d, PageDown", "next page"),
    ("Ctrl-u, PageUp", "previous page"),
    ("g, Home", "first theme"),
    ("G, End", "last theme"),
    (
        "/",
        "search names and repositories; Enter keeps it, Esc clears it",
    ),
    ("m", "show dark, light or all themes"),
    ("s", "show one collection, or all"),
    ("p, Tab", "show the mockup or the author's screenshot"),
    ("t", "retint this terminal with the theme, or stop"),
    ("Enter, i", "import the theme"),
    ("?", "show the keys"),
    ("Esc", "clear the search and filters, or quit"),
    ("q, Ctrl-c", "quit"),
];

/// The keys of the import dialog.
pub(super) const DIALOG_HELP: &[(&str, &str)] = &[
    ("j, k", "move"),
    ("Space", "copy the wallpaper or not"),
    ("a", "copy every wallpaper, or none"),
    ("f", "allow replacing an existing palette or wallpaper"),
    ("Enter", "import"),
    ("Esc, q", "cancel"),
];

/// Returns the action a key asks for in the browser's current state.
pub(super) fn action(key: KeyEvent, input: Input, overlay: &Overlay) -> Option<Action> {
    if key.kind == KeyEventKind::Release {
        return None;
    }
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    if ctrl && key.code == KeyCode::Char('c') {
        return Some(Action::Quit);
    }
    match overlay {
        Overlay::Help => Some(Action::Close),
        Overlay::Import(Dialog::Confirm(_)) => dialog(key.code),
        Overlay::Import(_) => match key.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Enter => Some(Action::Close),
            _ => None,
        },
        Overlay::None if input == Input::Search => search(key.code, ctrl),
        Overlay::None => normal(key.code, ctrl),
    }
}

fn normal(code: KeyCode, ctrl: bool) -> Option<Action> {
    let action = match code {
        KeyCode::Char('d') if ctrl => Action::Page(1),
        KeyCode::Char('u') if ctrl => Action::Page(-1),
        KeyCode::Char('n') if ctrl => Action::Move(1),
        KeyCode::Char('p') if ctrl => Action::Move(-1),
        _ if ctrl => return None,
        KeyCode::Char('j') | KeyCode::Down => Action::Move(1),
        KeyCode::Char('k') | KeyCode::Up => Action::Move(-1),
        KeyCode::PageDown => Action::Page(1),
        KeyCode::PageUp => Action::Page(-1),
        KeyCode::Char('g') | KeyCode::Home => Action::First,
        KeyCode::Char('G') | KeyCode::End => Action::Last,
        KeyCode::Char('/') => Action::Search,
        KeyCode::Char('m') => Action::CycleMode,
        KeyCode::Char('s') => Action::CycleCollection,
        KeyCode::Char('p') | KeyCode::Tab => Action::TogglePicture,
        KeyCode::Char('t') => Action::ToggleTint,
        KeyCode::Enter | KeyCode::Char('i') => Action::Import,
        KeyCode::Char('?') => Action::Help,
        KeyCode::Esc => Action::Escape,
        KeyCode::Char('q') => Action::Quit,
        _ => return None,
    };
    Some(action)
}

fn search(code: KeyCode, ctrl: bool) -> Option<Action> {
    let action = match code {
        KeyCode::Char('u') if ctrl => Action::ClearSearch,
        KeyCode::Char('n') if ctrl => Action::Move(1),
        KeyCode::Char('p') if ctrl => Action::Move(-1),
        _ if ctrl => return None,
        KeyCode::Char(c) => Action::Type(c),
        KeyCode::Backspace => Action::Erase,
        KeyCode::Down => Action::Move(1),
        KeyCode::Up => Action::Move(-1),
        KeyCode::Enter => Action::Accept,
        KeyCode::Esc => Action::Escape,
        _ => return None,
    };
    Some(action)
}

fn dialog(code: KeyCode) -> Option<Action> {
    let action = match code {
        KeyCode::Char('j') | KeyCode::Down => Action::Move(1),
        KeyCode::Char('k') | KeyCode::Up => Action::Move(-1),
        KeyCode::Char('g') | KeyCode::Home => Action::First,
        KeyCode::Char('G') | KeyCode::End => Action::Last,
        KeyCode::Char(' ') => Action::Toggle,
        KeyCode::Char('a') => Action::ToggleAll,
        KeyCode::Char('f') => Action::ToggleOverwrite,
        KeyCode::Enter => Action::Confirm,
        KeyCode::Esc | KeyCode::Char('q') => Action::Close,
        _ => return None,
    };
    Some(action)
}

/// Returns the keys as the text `motif browse --help` ends with.
pub(super) fn help_text() -> String {
    use std::fmt::Write as _;
    let width = HELP
        .iter()
        .chain(DIALOG_HELP)
        .map(|(k, _)| k.len())
        .max()
        .unwrap_or(0);
    let mut out = String::from("Keys:\n");
    for (keys, what) in HELP {
        let _ = writeln!(out, "  {keys:<width$}  {what}");
    }
    out.push_str("\nIn the import dialog:\n");
    for (keys, what) in DIALOG_HELP {
        let _ = writeln!(out, "  {keys:<width$}  {what}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::dialog::tests::confirm;
    use super::*;

    fn press(code: KeyCode, input: Input, overlay: &Overlay) -> Option<Action> {
        action(KeyEvent::from(code), input, overlay)
    }

    #[test]
    fn maps_unix_keys_in_the_list() {
        let n = |code| press(code, Input::Normal, &Overlay::None);
        assert_eq!(n(KeyCode::Char('j')), Some(Action::Move(1)));
        assert_eq!(n(KeyCode::Up), Some(Action::Move(-1)));
        assert_eq!(n(KeyCode::Char('/')), Some(Action::Search));
        assert_eq!(n(KeyCode::Enter), Some(Action::Import));
        assert_eq!(n(KeyCode::Char('q')), Some(Action::Quit));
        assert_eq!(n(KeyCode::Esc), Some(Action::Escape));
        assert_eq!(n(KeyCode::Char('x')), None);
        let ctrl_d = KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL);
        assert_eq!(
            action(ctrl_d, Input::Normal, &Overlay::None),
            Some(Action::Page(1))
        );
    }

    #[test]
    fn types_letters_while_searching() {
        let s = |code| press(code, Input::Search, &Overlay::None);
        assert_eq!(s(KeyCode::Char('q')), Some(Action::Type('q')));
        assert_eq!(s(KeyCode::Char('j')), Some(Action::Type('j')));
        assert_eq!(s(KeyCode::Backspace), Some(Action::Erase));
        assert_eq!(s(KeyCode::Enter), Some(Action::Accept));
        assert_eq!(s(KeyCode::Down), Some(Action::Move(1)));
    }

    #[test]
    fn ctrl_c_quits_everywhere() {
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        let dialog = Overlay::Import(Dialog::Confirm(confirm()));
        for overlay in [Overlay::None, Overlay::Help, dialog] {
            for input in [Input::Normal, Input::Search] {
                assert_eq!(action(ctrl_c, input, &overlay), Some(Action::Quit));
            }
        }
    }

    #[test]
    fn maps_the_dialog_keys() {
        let dialog = Overlay::Import(Dialog::Confirm(confirm()));
        let d = |code| press(code, Input::Normal, &dialog);
        assert_eq!(d(KeyCode::Char(' ')), Some(Action::Toggle));
        assert_eq!(d(KeyCode::Char('q')), Some(Action::Close));
        assert_eq!(d(KeyCode::Enter), Some(Action::Confirm));
        let working = Overlay::Import(Dialog::Working {
            name: "x".to_owned(),
        });
        assert_eq!(press(KeyCode::Char('j'), Input::Normal, &working), None);
        assert_eq!(
            press(KeyCode::Char('x'), Input::Normal, &Overlay::Help),
            Some(Action::Close)
        );
    }

    #[test]
    fn ignores_key_releases() {
        let mut key = KeyEvent::from(KeyCode::Char('j'));
        key.kind = KeyEventKind::Release;
        assert_eq!(action(key, Input::Normal, &Overlay::None), None);
    }
}
