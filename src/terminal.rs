//! Terminal-Zustand: Damit stellt der Daemon beim Reattach den Bildschirm
//! wieder her, und der Client räumt beim Trennen auf.

use std::io::Write;
use std::num::NonZeroU16;

use vt100::capture::{BasicFormattedCaptureRange, BasicFormattedCaptureState};

/// So viele Zeilen Scrollback hebt der Daemon auf.
const HISTORY: usize = 2000;
/// Längere unvollständige Sequenzen werden nicht weiter zurückgehalten.
const MAX_PENDING: usize = 64 * 1024;

/// Der Zustand eines Terminals, unabhängig von der Bibliothek dahinter.
pub trait Terminal: Send {
    /// Verarbeitet Ausgabe, die nicht mitten in einer Sequenz endet.
    fn process(&mut self, bytes: &[u8]);
    fn resize(&mut self, rows: u16, cols: u16);
    /// Läuft gerade ein Vollbildprogramm?
    fn fullscreen(&self) -> bool;
    /// Sequenzen, die ein Terminal gleicher Größe in diesen Zustand bringen.
    fn snapshot(&mut self) -> Vec<u8>;
    /// Zeichnet nur den sichtbaren Bildschirm neu.
    fn redraw(&self) -> Vec<u8>;
}

fn nonzero(value: u16) -> NonZeroU16 {
    NonZeroU16::new(value).unwrap_or(NonZeroU16::MIN)
}

#[derive(Default)]
struct WindowTitle(Vec<u8>);

impl vt100::Callbacks for WindowTitle {
    fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
        self.0 = title.to_vec();
    }
}

pub struct Vt100 {
    parser: vt100::Parser<WindowTitle>,
}

impl Vt100 {
    pub fn new(rows: u16, cols: u16) -> Self {
        let parser = vt100::Parser::new_with_callbacks(
            nonzero(rows),
            nonzero(cols),
            HISTORY,
            WindowTitle::default(),
        );
        Self { parser }
    }
}

impl Terminal for Vt100 {
    fn process(&mut self, bytes: &[u8]) {
        self.parser.process(bytes);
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

    fn snapshot(&mut self) -> Vec<u8> {
        let rows = self.parser.screen().size().0.get();
        let mut out = Vec::new();
        // Den bisherigen Inhalt des Terminals ins Scrollback schieben.
        let _ = write!(
            out,
            "\x1b[0m\x1b[{rows};1H{}\x1b[H",
            "\n".repeat(rows.into())
        );

        // Der normale Bildschirm ist hinter dem alternativen nur sichtbar,
        // wenn man kurz umschaltet.
        let fullscreen = self.fullscreen();
        if fullscreen {
            self.parser.process(b"\x1b[?47l");
        }
        let screen = self.parser.screen();
        let mut lines = String::new();
        let mut state = BasicFormattedCaptureState::new();
        // Schreiben in einen String schlägt nicht fehl.
        let _ = screen.write_contents_formatted_basic(
            &mut lines,
            BasicFormattedCaptureRange::Full(&mut state),
        );
        out.extend_from_slice(lines.replace('\n', "\r\n").as_bytes());
        out.extend_from_slice(b"\x1b[0m");
        out.extend_from_slice(screen.cursor_state_formatted().as_bytes());
        if fullscreen {
            self.parser.process(b"\x1b[?47h");
            out.extend_from_slice(b"\x1b[?1049h");
            out.extend_from_slice(self.parser.screen().contents_formatted().as_bytes());
        } else {
            out.extend_from_slice(self.parser.screen().attributes_formatted().as_bytes());
        }
        out.extend_from_slice(self.parser.screen().input_mode_formatted().as_bytes());
        let title = &self.parser.callbacks().0;
        if !title.is_empty() {
            out.extend_from_slice(&[b"\x1b]2;", title.as_slice(), b"\x07"].concat());
        }
        out
    }
}

/// Merkt sich im Client, welche Modi die Session eingeschaltet hat.
pub struct Modes(vt100::Parser);

impl Modes {
    pub fn new() -> Self {
        Self(vt100::Parser::new(nonzero(24), nonzero(80), 0))
    }

    pub fn process(&mut self, bytes: &[u8]) {
        self.0.process(bytes);
    }

    /// Läuft die Session gerade im Vollbild?
    pub fn fullscreen(&self) -> bool {
        self.0.screen().alternate_screen()
    }

    /// Stellt Cursor und Attribute so ein, wie die Session sie zuletzt hatte.
    pub fn cursor(&self) -> Vec<u8> {
        let screen = self.0.screen();
        let visibility: &[u8] = if screen.hide_cursor() {
            b"\x1b[?25l"
        } else {
            b"\x1b[?25h"
        };
        [visibility, screen.attributes_formatted().as_bytes()].concat()
    }

    /// Sequenzen, die das Terminal wieder in den Normalzustand bringen.
    pub fn reset(&self) -> Vec<u8> {
        let screen = self.0.screen();
        let mut out = Vec::new();
        if screen.alternate_screen() {
            out.extend_from_slice(b"\x1b[?1049l");
        }
        let normal = vt100::Parser::new(nonzero(24), nonzero(80), 0);
        out.extend_from_slice(normal.screen().input_mode_diff(screen).as_bytes());
        // Fokusmeldungen, Cursor, Attribute und Scrollbereich.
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

/// Teilt die Ausgabe so, dass kein Stück mitten in einer Escape-Sequenz oder
/// einem UTF-8-Zeichen endet.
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

    /// Alle Zeilen samt Scrollback, ohne Formatierung und Leerraum am Ende.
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
    fn bildschirm_und_scrollback_kehren_zurueck() {
        let mut session = Vt100::new(4, 10);
        session.process(b"eins\r\nzwei\r\n\x1b[31mdrei\x1b[0m\r\n0123456789umbruch\r\n\r\n$ ab");
        let mut terminal = real(4, 10);
        terminal.process(b"vorher");
        terminal.process(&session.snapshot());

        let lines = everything(&mut terminal);
        assert_eq!(
            lines[lines.len() - 7..],
            ["eins", "zwei", "drei", "0123456789", "umbruch", "", "$ ab"]
        );
        assert!(lines.contains(&"vorher".to_owned()));
        assert_eq!(terminal.screen().cursor_position(), (3, 4));
    }

    #[test]
    fn fast_leerer_bildschirm() {
        let mut session = Vt100::new(5, 20);
        session.process(b"$ ");
        let mut terminal = real(5, 20);
        terminal.process(b"a\r\nb\r\nc\r\nd\r\ne\r\nf");
        terminal.process(&session.snapshot());
        assert_eq!(terminal.screen().contents().trim_end(), "$");
        assert_eq!(terminal.screen().cursor_position(), (0, 2));
    }

    #[test]
    fn vollbildprogramm_mit_normalem_bildschirm_dahinter() {
        let mut session = Vt100::new(4, 20);
        session
            .process(b"$ vim\r\n\x1b]0;vim\x07\x1b[?1049h\x1b[?1000h\x1b[2J\x1b[Htext\x1b[3;1H~");
        let mut terminal = real(4, 20);
        let snapshot = session.snapshot();
        terminal.process(&snapshot);
        assert!(terminal.screen().alternate_screen());
        assert_eq!(terminal.screen().contents().trim_end(), "text\n\n~");
        assert_eq!(terminal.screen().cursor_position(), (2, 1));
        assert!(snapshot.ends_with(b"\x1b]2;vim\x07"));

        // Auch die Session selbst ist unverändert.
        assert!(session.fullscreen());
        assert_eq!(session.parser.screen().contents().trim_end(), "text\n\n~");

        terminal.process(b"\x1b[?1049l");
        assert_eq!(terminal.screen().contents().trim_end(), "$ vim");
    }

    #[test]
    fn modi_werden_zurueckgesetzt() {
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
    fn splitter_haelt_halbe_sequenzen_zurueck() {
        let mut splitter = Splitter::default();
        assert_eq!(splitter.push(b"a\x1b[3"), b"a");
        assert_eq!(splitter.push(b"1mb\xe2\x82"), b"\x1b[31mb");
        assert_eq!(splitter.push(b"\xac\x1b]0;t\x1b"), "€".as_bytes());
        assert_eq!(splitter.push(b"\\c"), b"\x1b]0;t\x1b\\c");
    }
}
