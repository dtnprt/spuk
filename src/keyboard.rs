//! The keyboard modes a session switches on in the terminal: the flags of the
//! kitty keyboard protocol and `modifyOtherKeys` of xterm. With either of them
//! keys such as `Ctrl+Space` arrive as escape sequences.
//!
//! The screen library does not know these modes, so they are followed here: to
//! take them back on detach and to switch them on again on reattach.

use std::fmt::Write;

/// More entries are not kept per screen; terminals limit their stacks as well.
const DEPTH: usize = 16;
/// Longer sequences are none of the ones of interest.
const MAX_PARAMETERS: usize = 32;

/// The kitty flags of one screen; the main and the alternate screen have their
/// own.
#[derive(Default)]
struct Stack {
    /// The flags below everything pushed.
    base: u32,
    pushed: Vec<u32>,
}

impl Stack {
    fn current(&mut self) -> &mut u32 {
        self.pushed.last_mut().unwrap_or(&mut self.base)
    }

    fn push(&mut self, flags: u32) {
        if self.pushed.len() == DEPTH {
            self.pushed.remove(0);
        }
        self.pushed.push(flags);
    }

    fn pop(&mut self, count: u32) {
        for _ in 0..count.min(DEPTH as u32 + 1) {
            if self.pushed.pop().is_none() {
                self.base = 0;
            }
        }
    }

    fn undo(&self, out: &mut String) {
        if !self.pushed.is_empty() {
            let _ = write!(out, "\x1b[<{}u", self.pushed.len());
        }
        if self.base != 0 {
            out.push_str("\x1b[=0u");
        }
    }

    fn redo(&self, out: &mut String) {
        if self.base != 0 {
            let _ = write!(out, "\x1b[={}u", self.base);
        }
        for flags in &self.pushed {
            let _ = write!(out, "\x1b[>{flags}u");
        }
    }
}

#[derive(Default)]
enum State {
    #[default]
    Ground,
    Escape,
    Csi(String),
}

#[derive(Default)]
pub struct Keyboard {
    state: State,
    main: Stack,
    alternate: Stack,
    on_alternate: bool,
    modify_other_keys: u32,
}

impl Keyboard {
    pub fn process(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.state = match (std::mem::take(&mut self.state), byte) {
                (_, 0x1b) => State::Escape,
                (State::Escape, b'[') => State::Csi(String::new()),
                (State::Escape, b'c') => {
                    *self = Self::default();
                    State::Ground
                }
                (State::Csi(parameters), 0x40..=0x7e) => {
                    self.csi(&parameters, byte);
                    State::Ground
                }
                (State::Csi(mut parameters), 0x20..=0x3f) if parameters.len() < MAX_PARAMETERS => {
                    parameters.push(char::from(byte));
                    State::Csi(parameters)
                }
                _ => State::Ground,
            };
        }
    }

    fn csi(&mut self, parameters: &str, last: u8) {
        let mut chars = parameters.chars();
        let marker = chars.next();
        let numbers: Vec<Option<u32>> = chars.as_str().split(';').map(|n| n.parse().ok()).collect();
        let first = numbers[0];
        let second = numbers.get(1).copied().flatten();
        let stack = if self.on_alternate {
            &mut self.alternate
        } else {
            &mut self.main
        };
        match (marker, last) {
            (Some('>'), b'u') => stack.push(first.unwrap_or(0)),
            (Some('<'), b'u') => stack.pop(first.unwrap_or(1).max(1)),
            (Some('='), b'u') => {
                let flags = first.unwrap_or(0);
                let current = stack.current();
                match second.unwrap_or(1) {
                    2 => *current |= flags,
                    3 => *current &= !flags,
                    _ => *current = flags,
                }
            }
            (Some('>'), b'm') if first == Some(4) => {
                self.modify_other_keys = second.unwrap_or(0);
            }
            (Some('>'), b'm') if parameters == ">" => self.modify_other_keys = 0,
            (Some('?'), b'h' | b'l')
                if numbers.iter().any(|n| matches!(n, Some(47 | 1047 | 1049))) =>
            {
                self.on_alternate = last == b'h';
            }
            _ => {}
        }
    }

    /// Is the kitty protocol on? Then `Esc` is encoded as well, so an escape
    /// byte on its own is always the beginning of a sequence.
    pub fn escape_encoded(&mut self) -> bool {
        let stack = if self.on_alternate {
            &mut self.alternate
        } else {
            &mut self.main
        };
        *stack.current() != 0
    }

    /// Takes back what is switched on, on the alternate screen first and then,
    /// after `leave`, on the main screen.
    pub fn reset(&self, leave: &str) -> Vec<u8> {
        let mut out = String::new();
        if self.on_alternate {
            self.alternate.undo(&mut out);
            out.push_str(leave);
        }
        self.main.undo(&mut out);
        if self.modify_other_keys != 0 {
            out.push_str("\x1b[>4m");
        }
        out.into_bytes()
    }

    /// Switches the modes on again. `enter` switches to the alternate screen,
    /// if the session is on it.
    pub fn restore(&self, enter: &str) -> Vec<u8> {
        let mut out = String::new();
        self.main.redo(&mut out);
        if !enter.is_empty() {
            out.push_str(enter);
            self.alternate.redo(&mut out);
        }
        if self.modify_other_keys != 0 {
            let _ = write!(out, "\x1b[>4;{}m", self.modify_other_keys);
        }
        out.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(bytes: &[u8]) -> Keyboard {
        let mut keyboard = Keyboard::default();
        // In single bytes: sequences may arrive in pieces.
        for byte in bytes {
            keyboard.process(&[*byte]);
        }
        keyboard
    }

    #[test]
    fn modes_are_followed_per_screen() {
        // As sent by Claude Code, which pops before it pushes.
        let mut keyboard = after(b"\x1b[?u\x1b[<u\x1b[>5u\x1b[>4;2m\x1b[31m");
        assert!(keyboard.escape_encoded());
        assert_eq!(keyboard.restore(""), b"\x1b[>5u\x1b[>4;2m");
        assert_eq!(keyboard.reset(""), b"\x1b[<1u\x1b[>4m");

        keyboard.process(b"\x1b[?1049h\x1b[>1u\x1b[>3u");
        assert_eq!(keyboard.reset("L"), b"\x1b[<2uL\x1b[<1u\x1b[>4m");
        assert_eq!(
            keyboard.restore("E"),
            b"\x1b[>5uE\x1b[>1u\x1b[>3u\x1b[>4;2m"
        );

        keyboard.process(b"\x1b[<9u\x1b[?1049l\x1b[<u\x1b[>4;0m");
        assert!(!keyboard.escape_encoded());
        assert!(keyboard.reset("").is_empty());
    }

    #[test]
    fn flags_set_without_pushing() {
        let mut keyboard = after(b"\x1b[=1u\x1b[=4;2u");
        assert_eq!(keyboard.restore(""), b"\x1b[=5u");
        assert_eq!(keyboard.reset(""), b"\x1b[=0u");
        keyboard.process(b"\x1bc");
        assert!(!keyboard.escape_encoded());
    }
}
