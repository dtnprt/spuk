//! Statuszeile in der untersten Terminalzeile.
//!
//! Die Shell bekommt eine Zeile weniger, und der Scrollbereich des Terminals
//! endet oberhalb der Statuszeile. Dafür wird die Ausgabe gefiltert:
//! Sequenzen, die in die unterste Zeile reichen würden, werden begrenzt, und
//! nach Löschen, Reset oder Bildschirmwechsel wird neu gezeichnet. Gezeichnet
//! wird nie mitten in einer Escape-Sequenz oder einem UTF-8-Zeichen.

use std::io::Write;
use std::num::NonZeroU16;

/// Längere CSI-Sequenzen werden ungeprüft durchgereicht.
const MAX_SEQUENCE: usize = 256;

#[derive(Clone, Copy, PartialEq)]
enum State {
    Ground,
    Escape,
    EscapeIntermediate,
    Csi,
    /// OSC, DCS und ähnliche Zeichenketten.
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

/// Zeilen, die der Shell bleiben. In winzigen Terminals entfällt die Statuszeile.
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

    /// Schafft Platz, ohne den bisherigen Bildschirminhalt zu verlieren.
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

    /// Verarbeitet Ausgabe der Shell und liefert, was ans Terminal geht.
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
        // Die alte Statuszeile stünde sonst mitten im größeren Fenster.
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

    /// Gibt dem Terminal den vollen Scrollbereich zurück und löscht die Zeile.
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
        // Ein anstehender Zeilenumbruch ginge beim Versetzen des Cursors verloren.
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

    /// Prüft eine vollständige CSI-Sequenz und begrenzt sie bei Bedarf.
    fn adjust(&mut self, sequence: Vec<u8>) -> Vec<u8> {
        let (&last, body) = sequence[2..]
            .split_last()
            .expect("Sequenz hat ein Endzeichen");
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

    /// Ein "echtes" Terminal mit 5 Zeilen, das die gefilterte Ausgabe anzeigt.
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
    fn scrollen_laesst_die_statuszeile_stehen() {
        let (mut status, mut terminal) = setup();
        feed(&mut status, &mut terminal, b"1\r\n2\r\n3\r\n4\r\n5\r\n6");
        assert_eq!(lines(&terminal), ["3", "4", "5", "6", " spuk"]);
    }

    #[test]
    fn loeschen_zeichnet_neu_und_behaelt_den_cursor() {
        let (mut status, mut terminal) = setup();
        feed(&mut status, &mut terminal, b"alt\x1b[H\x1b[2Jneu");
        assert_eq!(lines(&terminal), ["neu", "", "", "", " spuk"]);
        assert_eq!(terminal.screen().cursor_position(), (0, 3));
    }

    #[test]
    fn spruenge_und_scrollbereich_werden_begrenzt() {
        let (mut status, mut terminal) = setup();
        feed(
            &mut status,
            &mut terminal,
            b"\x1b[r\x1b[999;1Hunten\nweiter",
        );
        assert_eq!(lines(&terminal)[4], " spuk");
        assert_eq!(lines(&terminal)[2], "unten");
    }

    #[test]
    fn zerteilte_sequenzen_und_zeichen_bleiben_heil() {
        let (mut status, mut terminal) = setup();
        for byte in "\x1b[2J\x1b[Hä€\x1b]0;titel\x07ok".as_bytes() {
            feed(&mut status, &mut terminal, &[*byte]);
        }
        assert_eq!(lines(&terminal), ["ä€ok", "", "", "", " spuk"]);
    }

    #[test]
    fn groessenaenderung_verschiebt_die_zeile() {
        let (mut status, mut terminal) = setup();
        terminal.screen_mut().set_size(nonzero(8), nonzero(20));
        terminal.process(&status.resize(8, 20));
        assert_eq!(lines(&terminal), ["", "", "", "", "", "", "", " spuk"]);
    }
}
