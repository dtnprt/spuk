//! Status line in the bottom row of the terminal.
//!
//! The shell gets one row less, and the scroll region of the terminal ends
//! above the status line. To keep it that way the output is filtered:
//! sequences reaching into the bottom row are clamped, and after clearing,
//! reset or screen changes the line is redrawn. Drawing never happens in the
//! middle of an escape sequence or a UTF-8 character.

use std::io::Write;
use std::num::NonZeroU16;

/// Longer CSI sequences are passed through unchecked.
const MAX_SEQUENCE: usize = 256;

#[derive(Clone, Copy, PartialEq)]
enum State {
    Ground,
    Escape,
    EscapeIntermediate,
    Csi,
    /// OSC, DCS and similar strings.
    Text {
        escape: bool,
    },
}

pub struct StatusLine {
    rows: u16,
    cols: u16,
    label: String,
    screen: vt100::Parser,
    state: State,
    sequence: Vec<u8>,
    utf8_missing: u8,
    redraw: bool,
    reset_region: bool,
}

fn nonzero(value: u16) -> NonZeroU16 {
    NonZeroU16::new(value).unwrap_or(NonZeroU16::MIN)
}

/// Rows left for the shell. Tiny terminals get no status line.
pub fn child_rows(rows: u16) -> u16 {
    if rows > 2 { rows - 1 } else { rows }
}

impl StatusLine {
    pub fn new(rows: u16, cols: u16, label: String) -> Self {
        Self {
            rows,
            cols,
            label,
            screen: vt100::Parser::new(nonzero(child_rows(rows)), nonzero(cols), 0),
            state: State::Ground,
            sequence: Vec::new(),
            utf8_missing: 0,
            redraw: true,
            reset_region: false,
        }
    }

    fn visible(&self) -> bool {
        child_rows(self.rows) < self.rows
    }

    /// Makes room without losing the previous screen content.
    pub fn start(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        let _ = write!(
            out,
            "\x1b[{};1H{}",
            self.rows,
            "\n".repeat(self.rows.into())
        );
        let _ = write!(out, "\x1b[1;{}r\x1b[H", child_rows(self.rows));
        self.draw(&mut out);
        out
    }

    /// Processes output of the shell and returns what goes to the terminal.
    pub fn output(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(bytes.len() + 128);
        for &byte in bytes {
            self.filter(byte, &mut out);
        }
        self.draw(&mut out);
        out
    }

    pub fn resize(&mut self, rows: u16, cols: u16) -> Vec<u8> {
        let mut out = Vec::new();
        // Otherwise the old status line would end up in the middle of the window.
        if self.visible() && rows > self.rows && self.at_boundary() {
            let (row, col) = self.screen.screen().cursor_position();
            let _ = write!(
                out,
                "\x1b[0m\x1b[{};1H\x1b[2K\x1b[{};{}H",
                self.rows,
                row + 1,
                col + 1
            );
            out.extend_from_slice(self.screen.screen().attributes_formatted().as_bytes());
        }
        self.rows = rows;
        self.cols = cols;
        self.screen
            .screen_mut()
            .set_size(nonzero(child_rows(rows)), nonzero(cols));
        self.redraw = true;
        self.reset_region = true;
        self.draw(&mut out);
        out
    }

    /// Gives the terminal its full scroll region back and erases the line.
    pub fn finish(&mut self) -> Vec<u8> {
        let (row, col) = self.screen.screen().cursor_position();
        let mut out = Vec::new();
        let _ = write!(out, "\x1b[0m\x1b[r");
        if self.visible() {
            let _ = write!(out, "\x1b[{};1H\x1b[2K", self.rows);
        }
        let _ = write!(out, "\x1b[{};{}H", row + 1, col + 1);
        out
    }

    fn at_boundary(&self) -> bool {
        self.state == State::Ground && self.utf8_missing == 0
    }

    fn draw(&mut self, out: &mut Vec<u8>) {
        if !(self.redraw || self.reset_region) || !self.at_boundary() {
            return;
        }
        let screen = self.screen.screen();
        let (row, col) = screen.cursor_position();
        // A pending line wrap would be lost by moving the cursor.
        if col >= self.cols {
            return;
        }
        if self.reset_region {
            let _ = write!(out, "\x1b[1;{}r", child_rows(self.rows));
        }
        if self.visible() {
            let width = usize::from(self.cols);
            let text: String = self.label.chars().take(width).collect();
            let _ = write!(
                out,
                "\x1b[0m\x1b[{};1H\x1b[7m{text:<width$}\x1b[0m",
                self.rows
            );
        }
        let _ = write!(out, "\x1b[{};{}H", row + 1, col + 1);
        out.extend_from_slice(screen.attributes_formatted().as_bytes());
        self.redraw = false;
        self.reset_region = false;
    }

    fn emit(&mut self, bytes: &[u8], out: &mut Vec<u8>) {
        self.screen.process(bytes);
        out.extend_from_slice(bytes);
    }

    fn filter(&mut self, byte: u8, out: &mut Vec<u8>) {
        match self.state {
            State::Ground => {
                if byte == 0x1b {
                    self.utf8_missing = 0;
                    self.state = State::Escape;
                    self.sequence = vec![byte];
                    return;
                }
                self.utf8_missing = match byte {
                    0x80..=0xbf => self.utf8_missing.saturating_sub(1),
                    0xc0..=0xdf => 1,
                    0xe0..=0xef => 2,
                    0xf0..=0xf7 => 3,
                    _ => 0,
                };
                self.emit(&[byte], out);
            }
            State::Escape => {
                self.sequence.push(byte);
                self.state = match byte {
                    b'[' => State::Csi,
                    b']' | b'P' | b'X' | b'^' | b'_' => State::Text { escape: false },
                    0x20..=0x2f => State::EscapeIntermediate,
                    _ => State::Ground,
                };
                if byte == b'c' {
                    self.redraw = true;
                    self.reset_region = true;
                }
                if self.state != State::Csi {
                    let sequence = std::mem::take(&mut self.sequence);
                    self.emit(&sequence, out);
                }
            }
            State::EscapeIntermediate => {
                if !(0x20..=0x2f).contains(&byte) {
                    self.state = State::Ground;
                }
                self.emit(&[byte], out);
            }
            State::Csi => {
                if byte == 0x1b {
                    let sequence = std::mem::replace(&mut self.sequence, vec![byte]);
                    self.emit(&sequence, out);
                    self.state = State::Escape;
                    return;
                }
                self.sequence.push(byte);
                let finished = (0x40..=0x7e).contains(&byte);
                if finished || matches!(byte, 0x18 | 0x1a) || self.sequence.len() >= MAX_SEQUENCE {
                    let mut sequence = std::mem::take(&mut self.sequence);
                    if finished {
                        sequence = self.adjust(sequence);
                    }
                    self.state = State::Ground;
                    self.emit(&sequence, out);
                }
            }
            State::Text { escape } => {
                self.state = match byte {
                    0x07 | 0x18 | 0x1a => State::Ground,
                    b'\\' if escape => State::Ground,
                    _ => State::Text {
                        escape: byte == 0x1b,
                    },
                };
                self.emit(&[byte], out);
            }
        }
    }

    /// Checks a complete CSI sequence and clamps it if necessary.
    fn adjust(&mut self, sequence: Vec<u8>) -> Vec<u8> {
        let (&last, body) = sequence[2..]
            .split_last()
            .expect("sequence has a final byte");
        match (body, last) {
            (_, b'J') => self.redraw = true,
            (b"?47" | b"?1047" | b"?1049", b'h' | b'l') | (b"!", b'p') => {
                self.redraw = true;
                self.reset_region = true;
            }
            _ => {}
        }
        if !self.visible() || !body.iter().all(|b| b.is_ascii_digit() || *b == b';') {
            return sequence;
        }
        let height = child_rows(self.rows);
        let body = String::from_utf8_lossy(body);
        let mut params = body.split(';');
        let mut next = || match params.next() {
            None | Some("") => 0,
            Some(number) => number.parse::<u16>().unwrap_or(u16::MAX),
        };
        let (first, second) = (next(), next());
        match last {
            b'r' => {
                let bottom = if second == 0 {
                    height
                } else {
                    second.min(height)
                };
                format!("\x1b[{};{bottom}r", first.max(1)).into_bytes()
            }
            b'H' | b'f' if first > height => {
                format!("\x1b[{height};{}H", second.max(1)).into_bytes()
            }
            b'd' if first > height => format!("\x1b[{height}d").into_bytes(),
            _ => sequence,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A "real" terminal with 5 rows showing the filtered output.
    fn setup() -> (StatusLine, vt100::Parser) {
        let mut status = StatusLine::new(5, 20, " spuk".into());
        let mut terminal = vt100::Parser::new(nonzero(5), nonzero(20), 0);
        terminal.process(&status.start());
        (status, terminal)
    }

    fn lines(terminal: &vt100::Parser) -> Vec<String> {
        terminal
            .screen()
            .rows(0, 20)
            .map(|row| row.trim_end().to_owned())
            .collect()
    }

    fn feed(status: &mut StatusLine, terminal: &mut vt100::Parser, bytes: &[u8]) {
        terminal.process(&status.output(bytes));
    }

    #[test]
    fn scrolling_keeps_the_status_line() {
        let (mut status, mut terminal) = setup();
        feed(&mut status, &mut terminal, b"1\r\n2\r\n3\r\n4\r\n5\r\n6");
        assert_eq!(lines(&terminal), ["3", "4", "5", "6", " spuk"]);
    }

    #[test]
    fn clearing_redraws_and_keeps_the_cursor() {
        let (mut status, mut terminal) = setup();
        feed(&mut status, &mut terminal, b"old\x1b[H\x1b[2Jnew");
        assert_eq!(lines(&terminal), ["new", "", "", "", " spuk"]);
        assert_eq!(terminal.screen().cursor_position(), (0, 3));
    }

    #[test]
    fn jumps_and_scroll_region_are_clamped() {
        let (mut status, mut terminal) = setup();
        feed(&mut status, &mut terminal, b"\x1b[r\x1b[999;1Hbelow\nmore");
        assert_eq!(lines(&terminal)[4], " spuk");
        assert_eq!(lines(&terminal)[2], "below");
    }

    #[test]
    fn split_sequences_and_characters_survive() {
        let (mut status, mut terminal) = setup();
        for byte in "\x1b[2J\x1b[Hä€\x1b]0;title\x07ok".as_bytes() {
            feed(&mut status, &mut terminal, &[*byte]);
        }
        assert_eq!(lines(&terminal), ["ä€ok", "", "", "", " spuk"]);
    }

    #[test]
    fn resizing_moves_the_line() {
        let (mut status, mut terminal) = setup();
        terminal.screen_mut().set_size(nonzero(8), nonzero(20));
        terminal.process(&status.resize(8, 20));
        assert_eq!(lines(&terminal), ["", "", "", "", "", "", "", " spuk"]);
    }
}
