//! Terminal state: the daemon uses it to restore the screen on reattach, and
//! the client to clean up on detach.

use std::io::Write;
use std::num::NonZeroU16;

use vt100::capture::{BasicFormattedCaptureRange, BasicFormattedCaptureState};

use crate::keyboard::Keyboard;

/// Longer incomplete sequences are not held back any further.
const MAX_PENDING: usize = 64 * 1024;

/// The state of a terminal, independent of the library behind it.
pub trait Terminal: Send {
    /// Processes output that does not end in the middle of a sequence.
    fn process(&mut self, bytes: &[u8]);
    fn resize(&mut self, rows: u16, cols: u16);
    /// Is a full screen program running?
    fn fullscreen(&self) -> bool;
    /// Sequences that bring a terminal of the same size into this state.
    fn snapshot(&mut self) -> Vec<u8>;
    /// Repaints only the visible screen.
    fn redraw(&self) -> Vec<u8>;
    /// The screen as plain text, optionally with the scrollback before it.
    fn text(&mut self, scrollback: bool) -> String;
    /// Has the bell rung since the last question?
    fn take_bell(&mut self) -> bool;
}

fn nonzero(value: u16) -> NonZeroU16 {
    NonZeroU16::new(value).unwrap_or(NonZeroU16::MIN)
}

/// What the screen library reports besides the picture.
#[derive(Default)]
struct Events {
    title: Vec<u8>,
    bell: bool,
}

impl vt100::Callbacks for Events {
    fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
        self.title = title.to_vec();
    }

    fn audible_bell(&mut self, _: &mut vt100::Screen) {
        self.bell = true;
    }
}

pub struct Vt100 {
    parser: vt100::Parser<Events>,
    keyboard: Keyboard,
}

impl Vt100 {
    pub fn new(rows: u16, cols: u16, history: usize) -> Self {
        let parser = vt100::Parser::new_with_callbacks(
            nonzero(rows),
            nonzero(cols),
            history,
            Events::default(),
        );
        Self {
            parser,
            keyboard: Keyboard::default(),
        }
    }
}

impl Terminal for Vt100 {
    fn process(&mut self, bytes: &[u8]) {
        self.parser.process(bytes);
        self.keyboard.process(bytes);
    }

    fn resize(&mut self, rows: u16, cols: u16) {
        self.parser
            .screen_mut()
            .set_size(nonzero(rows), nonzero(cols));
    }

    fn fullscreen(&self) -> bool {
        self.parser.screen().alternate_screen()
    }

    fn redraw(&self) -> Vec<u8> {
        self.parser.screen().contents_formatted().into_bytes()
    }

    fn text(&mut self, scrollback: bool) -> String {
        let (rows, cols) = self.parser.screen().size();
        let mut lines = Vec::new();
        if scrollback {
            // The history belongs to the normal screen; behind a full screen
            // program it is only reachable by switching over for a moment.
            let fullscreen = self.fullscreen();
            if fullscreen {
                self.parser.process(b"\x1b[?47l");
            }
            self.parser.screen_mut().set_scrollback(usize::MAX);
            let mut left = self.parser.screen().scrollback();
            // A screen full at a time.
            while left > 0 {
                self.parser.screen_mut().set_scrollback(left);
                let count = left.min(rows.get().into());
                lines.extend(self.parser.screen().rows(0, cols.get()).take(count));
                left -= count;
            }
            self.parser.screen_mut().set_scrollback(0);
            if fullscreen {
                lines.extend(
                    self.parser
                        .screen()
                        .rows(0, cols.get())
                        .take(rows.get().into()),
                );
                while lines.last().is_some_and(|line| line.trim_end().is_empty()) {
                    lines.pop();
                }
                self.parser.process(b"\x1b[?47h");
            }
        }
        lines.extend(
            self.parser
                .screen()
                .rows(0, cols.get())
                .take(rows.get().into()),
        );
        let mut text = String::new();
        for line in lines {
            text.push_str(line.trim_end());
            text.push('\n');
        }
        text.truncate(text.trim_end_matches('\n').len());
        if !text.is_empty() {
            text.push('\n');
        }
        text
    }

    fn take_bell(&mut self) -> bool {
        std::mem::take(&mut self.parser.callbacks_mut().bell)
    }

    fn snapshot(&mut self) -> Vec<u8> {
        let rows = self.parser.screen().size().0.get();
        let mut out = Vec::new();
        // Push the previous content of the terminal into the scrollback.
        let _ = write!(
            out,
            "\x1b[0m\x1b[{rows};1H{}\x1b[H",
            "\n".repeat(rows.into())
        );

        // The normal screen behind the alternate one is only visible after switching
        // over for a moment.
        let fullscreen = self.fullscreen();
        if fullscreen {
            self.parser.process(b"\x1b[?47l");
        }
        let screen = self.parser.screen();
        let mut lines = String::new();
        let mut state = BasicFormattedCaptureState::new();
        // Writing into a string does not fail.
        let _ = screen.write_contents_formatted_basic(
            &mut lines,
            BasicFormattedCaptureRange::Full(&mut state),
        );
        out.extend_from_slice(lines.replace('\n', "\r\n").as_bytes());
        out.extend_from_slice(b"\x1b[0m");
        out.extend_from_slice(screen.cursor_state_formatted().as_bytes());
        if fullscreen {
            self.parser.process(b"\x1b[?47h");
            out.extend_from_slice(&self.keyboard.restore("\x1b[?1049h"));
            out.extend_from_slice(self.parser.screen().contents_formatted().as_bytes());
        } else {
            out.extend_from_slice(&self.keyboard.restore(""));
            out.extend_from_slice(self.parser.screen().attributes_formatted().as_bytes());
        }
        out.extend_from_slice(self.parser.screen().input_mode_formatted().as_bytes());
        let title = &self.parser.callbacks().title;
        if !title.is_empty() {
            out.extend_from_slice(&[b"\x1b]2;", title.as_slice(), b"\x07"].concat());
        }
        out
    }
}

/// Remembers in the client which modes the session has switched on.
pub struct Modes {
    screen: vt100::Parser,
    keyboard: Keyboard,
}

impl Modes {
    pub fn new() -> Self {
        Self {
            screen: vt100::Parser::new(nonzero(24), nonzero(80), 0),
            keyboard: Keyboard::default(),
        }
    }

    pub fn process(&mut self, bytes: &[u8]) {
        self.screen.process(bytes);
        self.keyboard.process(bytes);
    }

    /// Does the terminal encode `Esc`?
    pub fn escape_encoded(&mut self) -> bool {
        self.keyboard.escape_encoded()
    }

    /// Is the session currently in full screen mode?
    pub fn fullscreen(&self) -> bool {
        self.screen.screen().alternate_screen()
    }

    /// Sets cursor and attributes the way the session had them last.
    pub fn cursor(&self) -> Vec<u8> {
        let screen = self.screen.screen();
        let visibility: &[u8] = if screen.hide_cursor() {
            b"\x1b[?25l"
        } else {
            b"\x1b[?25h"
        };
        [visibility, screen.attributes_formatted().as_bytes()].concat()
    }

    /// Sequences that bring the terminal back to normal.
    pub fn reset(&self) -> Vec<u8> {
        let screen = self.screen.screen();
        let leave = if screen.alternate_screen() {
            "\x1b[?1049l"
        } else {
            ""
        };
        let mut out = self.keyboard.reset(leave);
        let normal = vt100::Parser::new(nonzero(24), nonzero(80), 0);
        out.extend_from_slice(normal.screen().input_mode_diff(screen).as_bytes());
        // Focus reports, cursor, attributes and scroll region.
        out.extend_from_slice(b"\x1b[?1004l\x1b[?25h\x1b[0m\x1b7\x1b[r\x1b8");
        out
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum State {
    #[default]
    Ground,
    Escape,
    Intermediate,
    Csi,
    Text {
        escape: bool,
    },
}

/// Splits the output so that no piece ends in the middle of an escape sequence
/// or a UTF-8 character.
#[derive(Default)]
pub struct Splitter {
    state: State,
    utf8_missing: u8,
    pending: Vec<u8>,
}

impl Splitter {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut complete = 0;
        for &byte in bytes {
            self.step(byte);
            self.pending.push(byte);
            if self.state == State::Ground && self.utf8_missing == 0 {
                complete = self.pending.len();
            }
        }
        if self.pending.len() - complete > MAX_PENDING {
            complete = self.pending.len();
        }
        let rest = self.pending.split_off(complete);
        std::mem::replace(&mut self.pending, rest)
    }

    fn step(&mut self, byte: u8) {
        self.state = match (self.state, byte) {
            (_, 0x18 | 0x1a) => State::Ground,
            (State::Text { escape: true }, b'\\') => State::Ground,
            (State::Text { .. }, 0x07) => State::Ground,
            (State::Text { .. }, _) => State::Text {
                escape: byte == 0x1b,
            },
            (_, 0x1b) => State::Escape,
            (State::Escape, b'[') => State::Csi,
            (State::Escape, b']' | b'P' | b'X' | b'^' | b'_') => State::Text { escape: false },
            (State::Escape | State::Intermediate, 0x20..=0x2f) => State::Intermediate,
            (State::Csi, 0x40..=0x7e) => State::Ground,
            (State::Csi, _) => State::Csi,
            _ => State::Ground,
        };
        self.utf8_missing = match byte {
            0x80..=0xbf => self.utf8_missing.saturating_sub(1),
            0xc0..=0xdf => 1,
            0xe0..=0xef => 2,
            0xf0..=0xf7 => 3,
            _ => 0,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn real(rows: u16, cols: u16) -> vt100::Parser {
        vt100::Parser::new(nonzero(rows), nonzero(cols), 100)
    }

    /// All lines including scrollback, without formatting and trailing blanks.
    fn everything(parser: &mut vt100::Parser) -> Vec<String> {
        let (rows, cols) = parser.screen().size();
        parser.screen_mut().set_scrollback(usize::MAX);
        let depth = parser.screen().scrollback();
        let mut lines = Vec::new();
        for offset in (1..=depth).rev() {
            parser.screen_mut().set_scrollback(offset);
            lines.extend(parser.screen().rows(0, cols.get()).next());
        }
        parser.screen_mut().set_scrollback(0);
        lines.extend(parser.screen().rows(0, cols.get()).take(rows.get().into()));
        lines
            .iter()
            .map(|line| line.trim_end().to_owned())
            .collect()
    }

    #[test]
    fn screen_and_scrollback_return() {
        let mut session = Vt100::new(4, 10, 100);
        session.process(b"one\r\ntwo\r\n\x1b[31mthree\x1b[0m\r\n0123456789wrapped\r\n\r\n$ ab");
        let mut terminal = real(4, 10);
        terminal.process(b"before");
        terminal.process(&session.snapshot());

        let lines = everything(&mut terminal);
        assert_eq!(
            lines[lines.len() - 7..],
            ["one", "two", "three", "0123456789", "wrapped", "", "$ ab"]
        );
        assert!(lines.contains(&"before".to_owned()));
        assert_eq!(terminal.screen().cursor_position(), (3, 4));
    }

    #[test]
    fn almost_empty_screen() {
        let mut session = Vt100::new(5, 20, 100);
        session.process(b"$ ");
        let mut terminal = real(5, 20);
        terminal.process(b"a\r\nb\r\nc\r\nd\r\ne\r\nf");
        terminal.process(&session.snapshot());
        assert_eq!(terminal.screen().contents().trim_end(), "$");
        assert_eq!(terminal.screen().cursor_position(), (0, 2));
    }

    #[test]
    fn full_screen_program_with_normal_screen_behind() {
        let mut session = Vt100::new(4, 20, 100);
        session
            .process(b"$ vim\r\n\x1b]0;vim\x07\x1b[?1049h\x1b[?1000h\x1b[2J\x1b[Htext\x1b[3;1H~");
        let mut terminal = real(4, 20);
        let snapshot = session.snapshot();
        terminal.process(&snapshot);
        assert!(terminal.screen().alternate_screen());
        assert_eq!(terminal.screen().contents().trim_end(), "text\n\n~");
        assert_eq!(terminal.screen().cursor_position(), (2, 1));
        assert!(snapshot.ends_with(b"\x1b]2;vim\x07"));

        // The session itself is unchanged as well.
        assert!(session.fullscreen());
        assert_eq!(session.parser.screen().contents().trim_end(), "text\n\n~");

        terminal.process(b"\x1b[?1049l");
        assert_eq!(terminal.screen().contents().trim_end(), "$ vim");
    }

    #[test]
    fn the_history_stays_reachable_behind_full_screen_programs() {
        let mut terminal = Vt100::new(3, 20, 100);
        terminal.process(b"one\r\ntwo\r\nthree\r\nfour\r\n\x1b[?1049h\x1b[Heditor");
        assert_eq!(terminal.text(false), "editor\n");
        assert_eq!(terminal.text(true), "one\ntwo\nthree\nfour\neditor\n");
        assert!(terminal.fullscreen());
        assert_eq!(terminal.text(false), "editor\n");
    }

    #[test]
    fn text_and_bell() {
        let mut session = Vt100::new(3, 20, 100);
        session.process(b"\x1b]0;title\x07one\r\ntwo\r\nthree\r\nfour\r\nfive   ");
        assert!(!session.take_bell(), "the end of a title is no bell");
        assert_eq!(session.text(false), "three\nfour\nfive\n");
        assert_eq!(session.text(true), "one\ntwo\nthree\nfour\nfive\n");
        session.process(b"\x07");
        assert!(session.take_bell());
        assert!(!session.take_bell());
        assert_eq!(Vt100::new(3, 20, 100).text(true), "");
    }

    #[test]
    fn modes_are_reset() {
        let mut modes = Modes::new();
        let on = b"\x1b[?1049h\x1b[?1002h\x1b[?1006h\x1b[?2004h\x1b[?1h\x1b[?25l";
        modes.process(on);
        let mut terminal = real(24, 80);
        terminal.process(on);
        terminal.process(&modes.reset());
        let screen = terminal.screen();
        assert!(!screen.alternate_screen() && !screen.hide_cursor());
        assert!(!screen.bracketed_paste() && !screen.application_cursor());
        assert_eq!(screen.mouse_protocol_mode(), vt100::MouseProtocolMode::None);
    }

    #[test]
    fn splitter_holds_back_partial_sequences() {
        let mut splitter = Splitter::default();
        assert_eq!(splitter.push(b"a\x1b[3"), b"a");
        assert_eq!(splitter.push(b"1mb\xe2\x82"), b"\x1b[31mb");
        assert_eq!(splitter.push(b"\xac\x1b]0;t\x1b"), "€".as_bytes());
        assert_eq!(splitter.push(b"\\c"), b"\x1b]0;t\x1b\\c");
    }
}
