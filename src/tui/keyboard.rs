//! Extended keys for the `/` find prompt (#314).
//!
//! Most terminals send `Shift+Enter` as a plain `Enter` unless the program
//! asks them to tell the two apart. The app asks only while the find prompt is
//! open, so no other key changes anywhere else. A terminal that does not know
//! the request ignores it.

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};

use crossterm::event::{
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::queue;

/// Set while a request is outstanding, for the panic hook.
static PUSHED: AtomicBool = AtomicBool::new(false);

/// Asks for extended keys and withdraws the request again. `Drop` covers every
/// normal exit; [`restore`] covers the panic hook.
pub struct ExtendedKeys<W: Write> {
    out: W,
    on: bool,
}

impl<W: Write> ExtendedKeys<W> {
    pub fn new(out: W) -> Self {
        Self { out, on: false }
    }

    /// Ask when `want`, withdraw when not. Writes only on a change.
    pub fn sync(&mut self, want: bool) {
        if want == self.on {
            return;
        }
        // A failure is ignored: the worst case is that `Shift+Enter` reads as
        // `Enter`, and `↑` still goes back. Windows reports the modifier
        // without being asked and rejects the request.
        let _ = if want {
            queue!(
                self.out,
                PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
            )
        } else {
            queue!(self.out, PopKeyboardEnhancementFlags)
        }
        .and_then(|()| self.out.flush());
        self.on = want;
        PUSHED.store(want, Ordering::Relaxed);
    }
}

impl<W: Write> Drop for ExtendedKeys<W> {
    fn drop(&mut self) {
        self.sync(false);
    }
}

/// Withdraw an outstanding request from the panic hook, which runs before
/// `Drop`. Must run before the alternate screen is left: terminals keep the
/// request per screen.
pub fn restore() {
    if PUSHED.swap(false, Ordering::Relaxed) {
        let mut out = std::io::stdout();
        let _ = queue!(out, PopKeyboardEnhancementFlags).and_then(|()| out.flush());
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn asks_once_and_withdraws_once() {
        let mut bytes = Vec::new();
        {
            let mut keys = ExtendedKeys::new(&mut bytes);
            keys.sync(false);
            keys.sync(true);
            keys.sync(true);
            keys.sync(false);
            keys.sync(false);
        }
        assert_eq!(bytes, b"\x1b[>1u\x1b[<1u");
    }

    #[test]
    fn dropping_while_asking_withdraws() {
        let mut bytes = Vec::new();
        ExtendedKeys::new(&mut bytes).sync(true);
        assert_eq!(bytes, b"\x1b[>1u\x1b[<1u");
    }
}
