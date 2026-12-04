//! Das Menü hinter `Ctrl+A` und die Auswahl bei mehrdeutigen Namen. Hier
//! steht nur Zustand und Darstellung; ausgeführt wird im Client.

use unicode_width::UnicodeWidthChar;

use crate::keys::{Key, next_key};
use crate::session::{Info, shorten};
use crate::theme::*;

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Close,
    SendPrefix,
    Detach,
    Switch(String),
    Kill(String),
    Rename(String, String),
    New(Option<String>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Action {
    Back,
    Switch,
    Detach,
    Rename,
    Kill,
}

impl Action {
    fn label(self) -> &'static str {
        match self {
            Self::Back => "Zurück",
            Self::Switch => "Wechseln",
            Self::Detach => "Trennen",
            Self::Rename => "Umbenennen",
            Self::Kill => "Killen",
        }
    }
}

enum View {
    List,
    /// `shortcut`: über die Taste `k` geöffnet, ein Nein schließt dann alles.
    Confirm {
        yes: bool,
        shortcut: bool,
    },
    /// Name eingeben; `target` fehlt bei einer neuen Session.
    Name {
        target: Option<String>,
        text: String,
    },
}

pub struct Overlay {
    sessions: Vec<Info>,
    current: String,
    /// Index in `sessions`; dahinter liegt der Eintrag für eine neue Session.
    selected: usize,
    action: usize,
    view: View,
    pub message: String,
}

impl Overlay {
    pub fn new(sessions: Vec<Info>, current: &str) -> Self {
        let selected = sessions.iter().position(|s| s.id == current).unwrap_or(0);
        Self {
            sessions,
            current: current.to_owned(),
            selected,
            action: 0,
            view: View::List,
            message: String::new(),
        }
    }

    /// Neue Liste, die Wahl bleibt möglichst auf derselben Session.
    pub fn refresh(&mut self, sessions: Vec<Info>) {
        let chosen = self.sessions.get(self.selected).map(|s| s.id.clone());
        self.selected = sessions
            .iter()
            .position(|s| Some(&s.id) == chosen.as_ref())
            .unwrap_or(self.selected.min(sessions.len().saturating_sub(1)));
        self.sessions = sessions;
        self.action = 0;
        self.view = View::List;
    }

    fn actions(&self) -> &'static [Action] {
        match self.sessions.get(self.selected) {
            Some(session) if session.id == self.current => {
                &[Action::Back, Action::Detach, Action::Rename, Action::Kill]
            }
            Some(_) => &[Action::Switch, Action::Rename, Action::Kill],
            None => &[],
        }
    }

    /// Verarbeitet Eingaben, bis etwas zu tun ist.
    pub fn input(&mut self, mut bytes: &[u8]) -> Option<Outcome> {
        while let Some((key, rest)) = next_key(bytes) {
            bytes = rest;
            let confirming = matches!(self.view, View::Confirm { .. });
            if let Some(outcome) = self.key(key) {
                return Some(outcome);
            }
            // Vorab Getipptes darf eine Rückfrage nicht beantworten.
            if !confirming && matches!(self.view, View::Confirm { .. }) {
                break;
            }
        }
        None
    }

    fn key(&mut self, key: Key) -> Option<Outcome> {
        self.message.clear();
        match &mut self.view {
            View::List => return self.list_key(key),
            View::Confirm { yes, shortcut } => {
                let answer = match key {
                    Key::Left | Key::Right | Key::Up | Key::Down => {
                        *yes = !*yes;
                        return None;
                    }
                    Key::Char('y' | 'Y' | 'j' | 'J') => true,
                    Key::Enter => *yes,
                    Key::Char('n' | 'N') | Key::Escape => false,
                    _ => return None,
                };
                let shortcut = *shortcut;
                self.view = View::List;
                if answer {
                    let session = self.sessions.get(self.selected)?;
                    return Some(Outcome::Kill(session.id.clone()));
                }
                return shortcut.then_some(Outcome::Close);
            }
            View::Name { target, text } => match key {
                Key::Char(c) if text.len() + c.len_utf8() <= 64 => text.push(c),
                Key::Backspace => {
                    text.pop();
                }
                Key::Escape => self.view = View::List,
                Key::Enter => {
                    let text = text.clone();
                    return match target {
                        None => Some(Outcome::New(Some(text).filter(|t| !t.is_empty()))),
                        Some(id) => Some(Outcome::Rename(id.clone(), text)),
                    };
                }
                _ => {}
            },
        }
        None
    }

    fn list_key(&mut self, key: Key) -> Option<Outcome> {
        let entries = self.sessions.len() + 1;
        match key {
            Key::Up | Key::Down => {
                let step = if key == Key::Up { entries - 1 } else { 1 };
                self.selected = (self.selected + step) % entries;
                self.action = 0;
            }
            Key::Left => self.action = self.action.saturating_sub(1),
            Key::Right => {
                self.action = (self.action + 1).min(self.actions().len().saturating_sub(1));
            }
            Key::Enter => return self.activate(),
            Key::Escape => return Some(Outcome::Close),
            Key::Char(digit @ '0'..='9') => return self.jump(digit),
            Key::Char('d') | Key::Ctrl('d') => return Some(Outcome::Detach),
            Key::Char('a') => return Some(Outcome::SendPrefix),
            Key::Char('k') | Key::Ctrl('k') => {
                // Die Taste meint immer die eigene Session.
                self.selected = self.sessions.iter().position(|s| s.id == self.current)?;
                self.view = View::Confirm {
                    yes: false,
                    shortcut: true,
                };
            }
            _ => {}
        }
        None
    }

    /// Die Tasten `1` bis `9` meinen die Sessions mit dieser Nummer, `0` die
    /// zehnte.
    fn jump(&mut self, digit: char) -> Option<Outcome> {
        let number = match digit.to_digit(10)? {
            0 => 10,
            number => number,
        };
        match self.sessions.iter().find(|s| s.number == Some(number)) {
            Some(session) if session.id == self.current => Some(Outcome::Close),
            Some(session) => Some(Outcome::Switch(session.id.clone())),
            None => {
                self.message = format!("Es gibt keine Session {number}.");
                None
            }
        }
    }

    fn activate(&mut self) -> Option<Outcome> {
        let Some(session) = self.sessions.get(self.selected) else {
            self.view = View::Name {
                target: None,
                text: String::new(),
            };
            return None;
        };
        let id = session.id.clone();
        match self.actions()[self.action] {
            Action::Back => return Some(Outcome::Close),
            Action::Switch => return Some(Outcome::Switch(id)),
            Action::Detach => return Some(Outcome::Detach),
            Action::Rename => {
                self.view = View::Name {
                    target: Some(id),
                    text: String::new(),
                };
            }
            Action::Kill => {
                self.view = View::Confirm {
                    yes: false,
                    shortcut: false,
                };
            }
        }
        None
    }

    /// Die Zeile unter der Liste: Knöpfe, Rückfrage oder Eingabefeld.
    fn controls(&self) -> Vec<Part> {
        let button = |label: &str, active: bool, chosen: &'static str| {
            let style = if active { chosen } else { TEXT };
            (style, format!(" {label} "))
        };
        let gap = || (TEXT, " ".to_owned());
        match &self.view {
            View::List if self.sessions.get(self.selected).is_some() => self
                .actions()
                .iter()
                .enumerate()
                .flat_map(|(i, action)| {
                    let chosen = if *action == Action::Kill {
                        DANGER
                    } else {
                        BUTTON
                    };
                    [gap(), button(action.label(), i == self.action, chosen)]
                })
                .collect(),
            View::List => vec![gap(), button("Neue Session", true, BUTTON)],
            View::Confirm { yes, .. } => {
                let name = self
                    .sessions
                    .get(self.selected)
                    .map_or("", |s| s.name.as_str());
                vec![
                    (ORANGE, format!(" Session {name} killen?  ")),
                    button("Nein", !yes, BUTTON),
                    gap(),
                    button("Ja", *yes, DANGER),
                ]
            }
            View::Name { target, text } => {
                let question = match target {
                    None => "Name der neuen Session",
                    Some(_) => "Neuer Name",
                };
                vec![
                    (CYAN, format!(" {question}: ")),
                    (YELLOW, text.clone()),
                    (BUTTON, " ".to_owned()),
                ]
            }
        }
    }

    /// Je Zeile Paare aus Taste und Wirkung.
    fn hints(&self) -> [&'static [(&'static str, &'static str)]; 2] {
        match self.view {
            View::List => [
                &[
                    ("↑↓", "Session"),
                    ("←→", "Aktion"),
                    ("Enter", "OK"),
                    ("Esc", "zurück"),
                ],
                &[
                    ("1-9,0", "wechseln"),
                    ("d", "trennen"),
                    ("k", "killen"),
                    ("a", "Ctrl+A"),
                ],
            ],
            View::Confirm { .. } => [
                &[("←→", "wählen"), ("Enter", "OK"), ("Esc", "zurück")],
                &[("y", "ja"), ("n", "nein")],
            ],
            View::Name { target: None, .. } => [
                &[("Enter", "OK"), ("Esc", "zurück")],
                &[("", "Der Name darf leer bleiben.")],
            ],
            View::Name { .. } => [&[("Enter", "OK"), ("Esc", "zurück")], &[]],
        }
    }

    /// Zeichnet das Menü als Kasten in die Mitte eines leeren Bildschirms.
    pub fn render(&self, rows: u16, cols: u16) -> String {
        let (rows, cols) = (usize::from(rows), usize::from(cols));
        let inner = cols.saturating_sub(4).clamp(1, 76);

        let name_width = self
            .sessions
            .iter()
            .map(|s| width(&s.name))
            .fold("NAME".len(), usize::max)
            .min(20);
        let header = format!(
            "   NR  {}  {:<9}  BEFEHL",
            column("NAME", name_width),
            "ZUSTAND"
        );
        let mut entries: Vec<Vec<Part>> = self
            .sessions
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let (style, state) = if s.id == self.current {
                    (GREEN, "aktuell")
                } else if s.attached {
                    (ORANGE, "verbunden")
                } else {
                    (COMMENT, "getrennt")
                };
                // Auf der hinterlegten Zeile wäre Kommentargrau kaum lesbar.
                let quiet = |style| {
                    if i == self.selected && style == COMMENT {
                        TEXT
                    } else {
                        style
                    }
                };
                vec![
                    (PINK, marker(i == self.selected)),
                    (PURPLE, format!("{:>4}  ", s.number_text())),
                    (STRONG, format!("{}  ", column(&s.name, name_width))),
                    (quiet(style), format!("{state:<9}  ")),
                    (YELLOW, shorten(&s.command)),
                ]
            })
            .collect();
        entries.push(vec![
            (PINK, marker(self.selected == self.sessions.len())),
            (GREEN, "   +  neue Session".to_owned()),
        ]);

        let footer = if self.message.is_empty() { 8 } else { 9 };
        let room = rows.saturating_sub(footer).max(1);
        let first = (self.selected + 1).saturating_sub(room);

        let mut lines = vec![border('╭', " SPUK ", '╮', inner)];
        lines.push(boxed(&[(CYAN, header)], inner, BACKGROUND));
        for (i, entry) in entries.iter().enumerate().skip(first).take(room) {
            let background = if i == self.selected {
                HIGHLIGHT
            } else {
                BACKGROUND
            };
            lines.push(boxed(entry, inner, background));
        }
        lines.push(boxed(&[], inner, BACKGROUND));
        lines.push(boxed(&self.controls(), inner, BACKGROUND));
        if !self.message.is_empty() {
            let message = format!(" ! {}", self.message);
            lines.push(boxed(&[(ORANGE, message)], inner, BACKGROUND));
        }
        lines.push(border('├', "", '┤', inner));
        for hint in self.hints() {
            let parts: Vec<Part> = hint
                .iter()
                .flat_map(|(key, effect)| {
                    [(CYAN, format!(" {key}")), (COMMENT, format!(" {effect}  "))]
                })
                .collect();
            lines.push(boxed(&parts, inner, BACKGROUND));
        }
        lines.push(border('╰', "", '╯', inner));

        let top = rows.saturating_sub(lines.len()) / 2 + 1;
        let left = cols.saturating_sub(inner + 2) / 2 + 1;
        lines
            .iter()
            .take(rows)
            .enumerate()
            .map(|(i, line)| format!("\x1b[{};{left}H{line}", top + i))
            .collect()
    }
}

fn marker(chosen: bool) -> String {
    if chosen { " ▸" } else { "  " }.to_owned()
}

/// Ein Textstück mit seiner Darstellung.
type Part = (&'static str, String);

fn width(text: &str) -> usize {
    text.chars().filter_map(UnicodeWidthChar::width).sum()
}

/// So viel von `text`, wie in `room` Spalten passt.
fn clip(text: &str, room: usize) -> String {
    let mut used = 0;
    text.chars()
        .take_while(|c| {
            used += c.width().unwrap_or(0);
            used <= room
        })
        .collect()
}

/// Gekürzt und aufgefüllt auf genau `room` Spalten.
fn column(text: &str, room: usize) -> String {
    let text = clip(text, room);
    let gap = room - width(&text);
    text + &" ".repeat(gap)
}

/// Eine Zeile im Kasten.
fn boxed(parts: &[Part], inner: usize, background: &str) -> String {
    let side = format!("{}│", paint(BACKGROUND, PURPLE));
    let mut line = side.clone();
    let mut room = inner;
    for (style, text) in parts {
        let text = clip(text, room);
        room -= width(&text);
        line.push_str(&paint(background, style));
        line.push_str(&text);
    }
    line.push_str(&paint(background, TEXT));
    line + &" ".repeat(room) + &side + "\x1b[0m"
}

fn border(left: char, title: &str, right: char, inner: usize) -> String {
    let title = clip(title, inner);
    let rest = "─".repeat(inner - width(&title));
    let frame = paint(BACKGROUND, PURPLE);
    let accent = paint(BACKGROUND, PINK);
    format!("{frame}{left}{accent}{title}{frame}{rest}{right}\x1b[0m")
}

/// Spalten der Session-Liste, die erste Zeile ist die Überschrift.
pub fn table(sessions: &[Info], state: impl Fn(&Info) -> &'static str) -> Vec<String> {
    let width = sessions
        .iter()
        .map(|s| s.name.chars().count())
        .fold("NAME".len(), usize::max);
    let row = |number: &str, name: &str, pid: &str, state: &str, command: &str| {
        format!("{number:>3}  {name:<width$}  {pid:>7}  {state:<9}  {command}")
            .trim_end()
            .to_owned()
    };
    let mut lines = vec![row("NR", "NAME", "PID", "ZUSTAND", "BEFEHL")];
    lines.extend(sessions.iter().map(|s| {
        let pid = match s.pid {
            0 => "-".to_owned(),
            pid => pid.to_string(),
        };
        row(
            &s.number_text(),
            &s.name,
            &pid,
            state(s),
            &shorten(&s.command),
        )
    }));
    lines
}

/// Der sichtbare Ausschnitt einer Liste mit Markierung der Wahl.
pub fn window(entries: &[String], selected: usize, room: usize) -> Vec<String> {
    let first = (selected + 1).saturating_sub(room);
    entries
        .iter()
        .enumerate()
        .skip(first)
        .take(room)
        .map(|(i, entry)| {
            let marker = if i == selected { '>' } else { ' ' };
            format!(" {marker} {entry}")
        })
        .collect()
}

/// Kürzt auf die Breite, damit nichts umbricht.
pub fn fit(line: &str, cols: u16) -> String {
    line.chars()
        .take(usize::from(cols).saturating_sub(1))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(id: &str, name: &str) -> Info {
        Info {
            id: id.into(),
            number: id.parse().ok(),
            name: name.into(),
            pid: 1,
            attached: false,
            command: "sh".into(),
            outdated: false,
        }
    }

    fn overlay() -> Overlay {
        Overlay::new(vec![info("1", "a"), info("2", "b")], "1")
    }

    const DOWN: &[u8] = b"\x1b[B";
    const RIGHT: &[u8] = b"\x1b[C";

    #[test]
    fn kuerzel() {
        assert_eq!(overlay().input(b"d"), Some(Outcome::Detach));
        assert_eq!(overlay().input(b"a"), Some(Outcome::SendPrefix));
        assert_eq!(overlay().input(b"\x1b"), Some(Outcome::Close));
        let mut kill = overlay();
        assert_eq!(kill.input(b"ky"), None);
        assert_eq!(kill.input(b"y"), Some(Outcome::Kill("1".into())));
        let mut keep = overlay();
        keep.input(b"k");
        assert_eq!(keep.input(b"\r"), Some(Outcome::Close));
    }

    #[test]
    fn alles_geht_mit_pfeiltasten() {
        let mut menu = overlay();
        menu.input(DOWN);
        assert_eq!(menu.input(b"\r"), Some(Outcome::Switch("2".into())));

        menu.input(RIGHT);
        menu.input(RIGHT);
        assert_eq!(menu.input(b"\r"), None);
        menu.input(RIGHT);
        assert_eq!(menu.input(b"\r"), Some(Outcome::Kill("2".into())));

        menu.input(DOWN);
        menu.input(b"\r");
        menu.input(b"neu");
        assert_eq!(menu.input(b"\r"), Some(Outcome::New(Some("neu".into()))));
    }

    #[test]
    fn umbenennen_darf_kuerzelbuchstaben_enthalten() {
        let mut menu = overlay();
        menu.input(RIGHT);
        menu.input(RIGHT);
        menu.input(b"\r");
        menu.input(b"dakx\x7f");
        assert_eq!(
            menu.input(b"\r"),
            Some(Outcome::Rename("1".into(), "dak".into()))
        );
    }

    #[test]
    fn kleine_terminals_zeigen_die_wahl() {
        let sessions = (0..30).map(|i| info(&i.to_string(), "x")).collect();
        let screen = Overlay::new(sessions, "25").render(12, 40);
        assert!(screen.contains("▸"), "{screen:?}");
        assert!(screen.contains("  25  "), "{screen:?}");
        assert!(screen.contains("\x1b[12;"));
        assert!(!screen.contains("\x1b[13;"));
    }

    #[test]
    fn ziffern_wechseln_zur_session() {
        let sessions = vec![info("1", "a"), info("2", "b"), info("10", "j")];
        let mut menu = Overlay::new(sessions, "1");
        assert_eq!(menu.input(b"2"), Some(Outcome::Switch("2".into())));
        assert_eq!(menu.input(b"0"), Some(Outcome::Switch("10".into())));
        assert_eq!(menu.input(b"1"), Some(Outcome::Close));
        assert_eq!(menu.input(b"7"), None);
        assert!(menu.message.contains("keine Session 7"));
    }

    #[test]
    fn der_kasten_ist_buendig() {
        let sessions = vec![info("1", "ein sehr langer Name mit 漢字"), info("2", "b")];
        let screen = Overlay::new(sessions, "1").render(20, 60);
        let mut terminal = vt100::Parser::new(
            std::num::NonZeroU16::new(20).unwrap(),
            std::num::NonZeroU16::new(60).unwrap(),
            0,
        );
        terminal.process(screen.as_bytes());
        let ends: Vec<usize> = terminal
            .screen()
            .rows(0, 60)
            .map(|row| width(row.trim_end()))
            .filter(|end| *end > 0)
            .collect();
        assert_eq!(ends.len(), 11);
        assert!(ends.iter().all(|end| *end == ends[0]), "{ends:?}");
    }

    #[test]
    fn die_gewaehlte_zeile_ist_hinterlegt() {
        let screen = overlay().render(20, 60);
        assert!(screen.contains(&format!("{} ▸", paint(HIGHLIGHT, PINK))));
        assert_eq!(screen.matches('▸').count(), 1);
    }

    #[test]
    fn keine_farbsequenz_ist_fuer_konsole_zu_lang() {
        let mut menu = overlay();
        for input in [&b""[..], RIGHT, b"k"] {
            menu.input(input);
            for sequence in menu.render(20, 60).split("\x1b[").skip(1) {
                let parameters = &sequence[..sequence.find(['m', 'H']).unwrap()];
                assert!(parameters.split(';').count() <= 16, "{parameters}");
            }
        }
    }
}
