//! Taking over the terminal and always giving it back.
//!
//! [`Session::start`] puts the terminal in raw mode on the alternate screen
//! and records what undoes that. The record is played once: when the
//! session is dropped, which covers returning, errors and unwinding, or from
//! the panic hook, which runs first so that the panic message is printed on
//! the normal screen. Colors and images the browser changes are added to
//! the record as they change.

use std::io::{self, Write};
use std::sync::{Mutex, Once, PoisonError, TryLockError};
use std::thread::{self, ThreadId};
use std::time::Duration;

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;

use ratatui::crossterm::terminal;

/// Leaves the alternate screen and shows the cursor.
const LEAVE: &[u8] = b"\x1b[?25h\x1b[?1049l";

/// Enters the alternate screen and hides the cursor.
const ENTER: &[u8] = b"\x1b[?1049h\x1b[?25l";

/// Deletes every image placed with the kitty graphics protocol and frees
/// its data. Only the browser's images are on the alternate screen.
pub(super) const DELETE_IMAGES: &str = "\x1b_Ga=d,d=A,q=2\x1b\\";

/// What undoes the session, while one is active.
static ACTIVE: Mutex<Option<Teardown>> = Mutex::new(None);

static HOOK: Once = Once::new();

/// How to put the terminal back.
struct Teardown {
    /// Where the terminal is written to.
    out: Box<dyn Write + Send>,
    /// What to write before leaving the alternate screen.
    before: String,
    /// Whether raw mode was entered.
    raw: bool,
    /// The thread that draws, whose panic ends the browser. A worker that
    /// panics only stops its own work.
    owner: ThreadId,
}

/// The terminal, taken over until this is dropped.
#[derive(Debug)]
pub(super) struct Session {
    _private: (),
}

impl Session {
    /// Puts the terminal in raw mode on the alternate screen.
    ///
    /// # Errors
    ///
    /// Returns an error if raw mode cannot be entered or the terminal cannot
    /// be written to; the terminal is put back first.
    pub(super) fn start() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        Self::activate(Box::new(io::stdout()), true)
    }

    /// Records how to undo the session, then enters the alternate screen
    /// through `out`.
    fn activate(mut out: Box<dyn Write + Send>, raw: bool) -> io::Result<Self> {
        install_hook();
        let entered = out.write_all(ENTER).and_then(|()| out.flush());
        *lock() = Some(Teardown {
            out,
            before: String::new(),
            raw,
            owner: thread::current().id(),
        });
        let session = Self { _private: () };
        entered?;
        Ok(session)
    }

    /// Sets what to write when the session ends, before leaving the
    /// alternate screen, such as the sequence that puts colors back.
    #[allow(
        clippy::unused_self,
        reason = "the record belongs to the session, which the caller must hold"
    )]
    pub(super) fn on_exit(&self, sequence: String) {
        if let Some(teardown) = lock().as_mut() {
            teardown.before = sequence;
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let teardown = lock().take();
        if let Some(teardown) = teardown {
            teardown.run();
        }
    }
}

impl Teardown {
    fn run(mut self) {
        // Nothing can be done about a terminal that cannot be written to.
        let _ = self
            .out
            .write_all(self.before.as_bytes())
            .and_then(|()| self.out.write_all(LEAVE))
            .and_then(|()| self.out.flush());
        if self.raw {
            let _ = terminal::disable_raw_mode();
        }
    }
}

fn lock() -> std::sync::MutexGuard<'static, Option<Teardown>> {
    ACTIVE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Installs, once, a panic hook that puts the terminal back before the
/// panic is reported.
fn install_hook() {
    HOOK.call_once(wrap_hook);
}

/// Wraps the current panic hook so that it puts the terminal back first.
fn wrap_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // The panicking thread may hold the lock; then the session's drop
        // puts the terminal back while unwinding.
        let mine = |t: &Teardown| t.owner == thread::current().id();
        let teardown = match ACTIVE.try_lock() {
            Ok(mut active) => active.take_if(|t| mine(t)),
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner().take_if(|t| mine(t)),
            Err(TryLockError::WouldBlock) => None,
        };
        if let Some(teardown) = teardown {
            teardown.run();
        }
        previous(info);
    }));
}

/// What waiting on the terminal found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Input {
    /// Something can be read.
    Ready,
    /// Nothing arrived in time.
    Timeout,
    /// The terminal is gone.
    HungUp,
}

/// Waits at most `timeout` for standard input to have something to read.
///
/// # Errors
///
/// Returns an error if waiting fails.
pub(super) fn wait_for_input(timeout: Duration) -> io::Result<Input> {
    let stdin = io::stdin();
    let timespec = Timespec::try_from(timeout).map_err(io::Error::other)?;
    let mut fds = [PollFd::new(&stdin, PollFlags::IN)];
    match poll(&mut fds, Some(&timespec)) {
        Ok(0) | Err(Errno::INTR) => Ok(Input::Timeout),
        Ok(_) => {
            let events = fds[0].revents();
            if events.intersects(PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL) {
                Ok(Input::HungUp)
            } else {
                Ok(Input::Ready)
            }
        }
        Err(err) => Err(err.into()),
    }
}

#[cfg(test)]
mod tests {
    use std::panic;
    use std::sync::Arc;

    use super::*;

    /// A writer whose bytes the test can read afterwards.
    #[derive(Debug, Clone, Default)]
    struct Shared(Arc<Mutex<Vec<u8>>>);

    impl Write for Shared {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Shared {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }
    }

    // One test, since the session is global to the process.
    #[test]
    fn puts_the_terminal_back_on_return_and_on_panic() {
        // Returning.
        let out = Shared::default();
        let session = Session::activate(Box::new(out.clone()), false).unwrap();
        session.on_exit("\x1b]11;rgb:1/2/3\x1b\\".to_owned());
        drop(session);
        assert_eq!(
            out.text(),
            "\x1b[?1049h\x1b[?25l\x1b]11;rgb:1/2/3\x1b\\\x1b[?25h\x1b[?1049l"
        );

        // Panicking: the hook puts the terminal back once, before the
        // message, and the drop while unwinding finds nothing left to do.
        let out = Shared::default();
        let seen_by_hook = Shared::default();
        let original = panic::take_hook();
        let (o, s) = (out.clone(), seen_by_hook.clone());
        panic::set_hook(Box::new(move |_| {
            let _ = s.clone().write_all(o.text().as_bytes());
        }));
        wrap_hook();
        let result = panic::catch_unwind(|| {
            let session = Session::activate(Box::new(out.clone()), false).unwrap();
            session.on_exit(DELETE_IMAGES.to_owned());
            panic!("boom");
        });
        let _ = panic::take_hook();
        panic::set_hook(original);
        assert!(result.is_err());
        let expected = format!("\x1b[?1049h\x1b[?25l{DELETE_IMAGES}\x1b[?25h\x1b[?1049l");
        assert_eq!(out.text(), expected);
        assert_eq!(seen_by_hook.text(), expected);
        assert!(lock().is_none());

        // A panic on another thread leaves the terminal to the session.
        let other = Shared::default();
        let session = Session::activate(Box::new(other.clone()), false).unwrap();
        let worker = thread::spawn(|| panic!("worker"));
        assert!(worker.join().is_err());
        assert_eq!(other.text(), "\x1b[?1049h\x1b[?25l");
        drop(session);
        assert!(other.text().ends_with("\x1b[?25h\x1b[?1049l"));
    }
}
