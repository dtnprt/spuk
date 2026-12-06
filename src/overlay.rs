//! The menu behind the prefix key and the choice between ambiguous names. Only state
//! and rendering live here; the client carries things out.

use unicode_width::UnicodeWidthChar;

use crate::keys::{Key, next_key};
use crate::scrollback;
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
    /// Write the scrollback of this session into the file.
    Save(String, String),
    /// Go to this session and keep the menu open.
    Peek(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Action {
    Back,
    Switch,
    Detach,
    Rename,
    Save,
    Kill,
}

impl Action {
    fn label(self) -> &'static str {
        match self {
            Self::Back => "Back",
            Self::Switch => "Switch",
            Self::Detach => "Detach",
            Self::Rename => "Rename",
            Self::Save => "Save",
            Self::Kill => "Kill",
        }
    }
}

enum View {
    List,
    /// `shortcut`: opened with the `k` key, answering no then closes everything.
    Confirm {
        yes: bool,
        shortcut: bool,
    },
    /// Only the sessions matching the text are offered.
    Filter(String),
    /// Entering the file the scrollback goes into.
    Save {
        target: String,
        file: String,
    },
    /// Entering a name; `target` is missing for a new session.
    Name {
        target: Option<String>,
        text: String,
    },
}

pub struct Overlay {
    sessions: Vec<Info>,
    current: String,
    /// Index into `sessions`; behind them lies the entry for a new session.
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

    /// The session behind the menu has changed.
    pub fn set_current(&mut self, id: &str) {
        self.current = id.to_owned();
        if let Some(at) = self.sessions.iter().position(|s| s.id == id) {
            self.selected = at;
        }
        self.action = 0;
    }

    /// Goes to the next or previous session and keeps the menu open. Sessions
    /// that another terminal shows are skipped.
    pub fn neighbour(&mut self, back: bool) -> Option<Outcome> {
        if !matches!(self.view, View::List) {
            return None;
        }
        let count = self.sessions.len();
        let at = self.sessions.iter().position(|s| s.id == self.current)?;
        let found = (1..count)
            .map(|step| (at + if back { count - step } else { step }) % count)
            .map(|i| &self.sessions[i])
            .find(|s| !s.attached);
        match found {
            Some(session) => Some(Outcome::Peek(session.id.clone())),
            None => {
                self.message = "There is no other session.".to_owned();
                None
            }
        }
    }

    /// New list, keeping the same session selected if possible.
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

    /// The sessions on offer, as indices into `sessions`.
    fn visible(&self) -> Vec<usize> {
        let wanted = match &self.view {
            View::Filter(text) => text.to_lowercase(),
            _ => String::new(),
        };
        (0..self.sessions.len())
            .filter(|i| {
                let s = &self.sessions[*i];
                let directory = s.directory().unwrap_or_default();
                [&s.number_text(), &s.name, &s.command, &directory]
                    .iter()
                    .any(|field| field.to_lowercase().contains(&wanted))
            })
            .collect()
    }

    fn filter_key(&mut self, key: Key) -> Option<Outcome> {
        let View::Filter(text) = &mut self.view else {
            return None;
        };
        match key {
            Key::Char(c) if text.len() < 64 => text.push(c),
            Key::Backspace => {
                if text.pop().is_none() {
                    self.view = View::List;
                }
            }
            Key::Escape => self.view = View::List,
            Key::Up | Key::Down => {
                let visible = self.visible();
                if let Some(at) = visible.iter().position(|i| *i == self.selected) {
                    let step = if key == Key::Up { visible.len() - 1 } else { 1 };
                    self.selected = visible[(at + step) % visible.len()];
                }
            }
            Key::Enter => {
                if !self.visible().contains(&self.selected) {
                    return None;
                }
                let id = self.sessions[self.selected].id.clone();
                return Some(if id == self.current {
                    Outcome::Close
                } else {
                    Outcome::Switch(id)
                });
            }
            _ => {}
        }
        // The choice stays on something that is shown.
        let visible = self.visible();
        if !visible.contains(&self.selected)
            && let Some(first) = visible.first()
        {
            self.selected = *first;
        }
        self.action = 0;
        None
    }

    fn actions(&self) -> &'static [Action] {
        match self.sessions.get(self.selected) {
            Some(session) if session.id == self.current => &[
                Action::Back,
                Action::Detach,
                Action::Rename,
                Action::Save,
                Action::Kill,
            ],
            Some(_) => &[Action::Switch, Action::Rename, Action::Save, Action::Kill],
            None => &[],
        }
    }

    /// Processes input until there is something to do.
    pub fn input(&mut self, mut bytes: &[u8]) -> Option<Outcome> {
        while let Some((key, rest)) = next_key(bytes) {
            bytes = rest;
            let confirming = matches!(self.view, View::Confirm { .. });
            if let Some(outcome) = self.key(key) {
                return Some(outcome);
            }
            // Type-ahead must not answer a confirmation.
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
            View::Filter(_) => return self.filter_key(key),
            View::Confirm { yes, shortcut } => {
                let answer = match key {
                    Key::Left | Key::Right | Key::Up | Key::Down => {
                        *yes = !*yes;
                        return None;
                    }
                    Key::Char('y' | 'Y') => true,
                    Key::Enter => *yes,
                    Key::Char('n' | 'N') | Key::Escape => false,
                    Key::Char('q' | 'Q') => {
                        self.view = View::List;
                        return Some(Outcome::Close);
                    }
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
            View::Save { target, file } => match key {
                Key::Char(c) if file.len() + c.len_utf8() <= 240 => file.push(c),
                Key::Backspace => {
                    file.pop();
                }
                Key::Ctrl('u') => file.clear(),
                Key::Escape => self.view = View::List,
                Key::Enter if !file.is_empty() => {
                    return Some(Outcome::Save(target.clone(), file.clone()));
                }
                _ => {}
            },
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
            Key::CtrlUp | Key::CtrlDown => return self.neighbour(key == Key::CtrlUp),
            Key::Left => self.action = self.action.saturating_sub(1),
            Key::Right => {
                self.action = (self.action + 1).min(self.actions().len().saturating_sub(1));
            }
            Key::Enter => return self.activate(),
            Key::Escape | Key::Char('q' | 'Q') => return Some(Outcome::Close),
            Key::Char('/') => {
                self.view = View::Filter(String::new());
                // From the entry for a new session back to a session.
                self.selected = self.selected.min(self.sessions.len().saturating_sub(1));
            }
            Key::Char(digit @ '0'..='9') => return self.jump(digit),
            Key::Char('d') | Key::Ctrl('d') => return Some(Outcome::Detach),
            Key::Char('a') => return Some(Outcome::SendPrefix),
            // At once and unnamed; the entry in the list asks for a name.
            Key::Char('n' | 'N') | Key::Ctrl('n') => return Some(Outcome::New(None)),
            Key::Char('s' | 'S') | Key::Ctrl('s') => {
                self.selected = self.sessions.iter().position(|s| s.id == self.current)?;
                self.ask_for_file();
            }
            Key::Char('k') | Key::Ctrl('k') => {
                // The key always means the own session.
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

    /// The keys `1` to `9` mean the sessions with that number, `0` the tenth
    /// one.
    fn jump(&mut self, digit: char) -> Option<Outcome> {
        let number = match digit.to_digit(10)? {
            0 => 10,
            number => number,
        };
        match self.sessions.iter().find(|s| s.number == Some(number)) {
            Some(session) if session.id == self.current => Some(Outcome::Close),
            Some(session) => Some(Outcome::Switch(session.id.clone())),
            None => {
                self.message = format!("There is no session {number}.");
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
            Action::Save => self.ask_for_file(),
            Action::Kill => {
                self.view = View::Confirm {
                    yes: false,
                    shortcut: false,
                };
            }
        }
        None
    }

    /// Asks where the scrollback of the selected session shall go.
    fn ask_for_file(&mut self) {
        if let Some(session) = self.sessions.get(self.selected) {
            self.view = View::Save {
                target: session.id.clone(),
                file: scrollback::suggestion(&session.name),
            };
        }
    }

    /// What the list has no column for, about the selected session.
    fn about(&self) -> Vec<Part> {
        let Some(s) = self.sessions.get(self.selected) else {
            return Vec::new();
        };
        let mut facts = Vec::new();
        facts.extend(s.directory());
        facts.extend(s.age().map(|age| format!("started {age} ago")));
        match s.details.as_ref() {
            Some(details) if details.watchers > 0 => {
                facts.push(format!("{} watching", details.watchers));
            }
            _ => {}
        }
        if s.old_version() {
            facts.push("older version".to_owned());
        }
        vec![(COMMENT, format!("   {}", facts.join(" · ")))]
    }

    /// The line below the list: buttons, confirmation or input field.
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
            View::List => vec![gap(), button("New session", true, BUTTON)],
            View::Filter(text) => vec![
                (CYAN, " Filter: ".to_owned()),
                (YELLOW, text.clone()),
                (BUTTON, " ".to_owned()),
                (
                    ORANGE,
                    if self.visible().is_empty() {
                        "  nothing matches".to_owned()
                    } else {
                        String::new()
                    },
                ),
            ],
            View::Confirm { yes, .. } => {
                let name = self
                    .sessions
                    .get(self.selected)
                    .map_or("", |s| s.name.as_str());
                vec![
                    (ORANGE, format!(" Kill session {name}?  ")),
                    button("No", !yes, BUTTON),
                    gap(),
                    button("Yes", *yes, DANGER),
                ]
            }
            View::Save { file, .. } => {
                // Of a long path the end is what is being typed.
                let skip = file.chars().count().saturating_sub(60);
                vec![
                    (CYAN, " Save to: ".to_owned()),
                    (YELLOW, file.chars().skip(skip).collect()),
                    (BUTTON, " ".to_owned()),
                ]
            }
            View::Name { target, text } => {
                let question = match target {
                    None => "Name of the new session",
                    Some(_) => "New name",
                };
                vec![
                    (CYAN, format!(" {question}: ")),
                    (YELLOW, text.clone()),
                    (BUTTON, " ".to_owned()),
                ]
            }
        }
    }

    /// The lines of key and effect below the menu.
    fn hints(&self) -> Vec<Vec<Part>> {
        let keys = |pairs: &[(&str, &str)]| -> Vec<Part> {
            pairs
                .iter()
                .flat_map(|(key, effect)| {
                    [(CYAN, format!(" {key}")), (COMMENT, format!(" {effect}  "))]
                })
                .collect()
        };
        match self.view {
            // Only what is needed all the time; the rest is in `--help`.
            View::List => vec![
                keys(&[
                    ("↑↓", "session"),
                    ("←→", "action"),
                    ("Enter", "OK"),
                    ("Esc/q", "back"),
                ]),
                keys(&[
                    ("d", "detach"),
                    ("k", "kill"),
                    ("s", "save"),
                    ("n", "new"),
                    ("/", "filter"),
                    ("1-9,0", "switch"),
                ]),
            ],
            View::Confirm { .. } => vec![
                keys(&[("←→", "choose"), ("Enter", "OK"), ("Esc", "back")]),
                keys(&[("y", "yes"), ("n", "no"), ("q", "close")]),
            ],
            View::Filter(_) => vec![
                keys(&[("↑↓", "session"), ("Enter", "switch"), ("Esc", "back")]),
                Vec::new(),
            ],
            View::Save { .. } => vec![
                keys(&[("Enter", "save"), ("Ctrl+U", "clear"), ("Esc", "back")]),
                keys(&[("", "The scrollback and the screen, as text.")]),
            ],
            View::Name { target: None, .. } => vec![
                keys(&[("Enter", "OK"), ("Esc", "back")]),
                keys(&[("", "The name may stay empty.")]),
            ],
            View::Name { .. } => vec![keys(&[("Enter", "OK"), ("Esc", "back")]), Vec::new()],
        }
    }

    /// Draws the menu as a box in the middle of the screen.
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
            "     NR  {}  {:<9}  COMMAND",
            column("NAME", name_width),
            "STATE"
        );
        let mut entries: Vec<Vec<Part>> = self
            .sessions
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let own = s.id == self.current;
                let (style, state) = if own {
                    (BUTTON, " current ")
                } else if s.attached {
                    (ORANGE, "attached")
                } else {
                    match s.news() {
                        Some("output") => (CYAN, "output *"),
                        _ if s.old_version() => (COMMENT, "old"),
                        _ => (COMMENT, "detached"),
                    }
                };
                // Comment grey would hardly be readable on the highlighted row.
                let quiet = |style| {
                    if i == self.selected && style == COMMENT {
                        TEXT
                    } else {
                        style
                    }
                };
                vec![
                    (PINK, marker(i == self.selected)),
                    (ORANGE, bell(s)),
                    (PURPLE, format!("{:>3}  ", s.number_text())),
                    (
                        if own { CURRENT } else { STRONG },
                        format!("{}  ", column(&s.name, name_width)),
                    ),
                    (quiet(style), column(state, 9)),
                    (TEXT, "  ".to_owned()),
                    (YELLOW, shorten(&s.command)),
                ]
            })
            .collect();
        // With a filter only what matches is shown, and nothing new offered.
        let mut shown = self.visible();
        if !matches!(self.view, View::Filter(_)) {
            shown.push(self.sessions.len());
            entries.push(vec![
                (PINK, marker(self.selected == self.sessions.len())),
                (GREEN, "    +  new session".to_owned()),
            ]);
        }

        let hints = self.hints();
        let footer = 6 + hints.len() + usize::from(!self.message.is_empty());
        let room = rows.saturating_sub(footer).max(1);
        let position = shown.iter().position(|i| *i == self.selected);
        let first = (position.unwrap_or(0) + 1).saturating_sub(room);

        let mut lines = vec![border('╭', " SPUK ", '╮', inner, BACKGROUND)];
        lines.push(boxed(&[(CYAN, header)], inner, BACKGROUND, BACKGROUND));
        for &i in shown.iter().skip(first).take(room) {
            let entry = &entries[i];
            let background = if i == self.selected {
                HIGHLIGHT
            } else {
                BACKGROUND
            };
            lines.push(boxed(entry, inner, BACKGROUND, background));
        }
        lines.push(boxed(&self.about(), inner, BACKGROUND, BACKGROUND));
        lines.push(boxed(&self.controls(), inner, BACKGROUND, BACKGROUND));
        if !self.message.is_empty() {
            let message = format!(" ! {}", self.message);
            lines.push(boxed(&[(ORANGE, message)], inner, BACKGROUND, BACKGROUND));
        }
        lines.push(border('├', "", '┤', inner, BACKGROUND));
        for hint in hints {
            lines.push(boxed(&hint, inner, BACKGROUND, BACKGROUND));
        }
        lines.push(border('╰', "", '╯', inner, BACKGROUND));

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

/// In front of a session that rang while nobody was attached; two columns.
fn bell(session: &Info) -> String {
    if session.news() == Some("bell") {
        " !".to_owned()
    } else {
        "  ".to_owned()
    }
}

fn marker(chosen: bool) -> String {
    if chosen { " ▸" } else { "  " }.to_owned()
}

/// A piece of text with its style.
type Part = (&'static str, String);

fn width(text: &str) -> usize {
    text.chars().filter_map(UnicodeWidthChar::width).sum()
}

/// As much of `text` as fits into `room` columns.
fn clip(text: &str, room: usize) -> String {
    let mut used = 0;
    text.chars()
        .take_while(|c| {
            used += c.width().unwrap_or(0);
            used <= room
        })
        .collect()
}

/// Cut and padded to exactly `room` columns.
fn column(text: &str, room: usize) -> String {
    let text = clip(text, room);
    let gap = room - width(&text);
    text + &" ".repeat(gap)
}

/// One line inside the box: its sides on `ground`, the content on `background`.
fn boxed(parts: &[Part], inner: usize, ground: &str, background: &str) -> String {
    let side = format!("{}│", paint(ground, PURPLE));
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

fn border(left: char, title: &str, right: char, inner: usize, ground: &str) -> String {
    let title = clip(title, inner);
    let rest = "─".repeat(inner - width(&title));
    let frame = paint(ground, PURPLE);
    let accent = paint(ground, PINK);
    format!("{frame}{left}{accent}{title}{frame}{rest}{right}\x1b[0m")
}

/// Columns of the session list, the first line is the header.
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
    let mut lines = vec![row("NR", "NAME", "PID", "STATE", "COMMAND")];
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

/// Longer directories are cut at the front.
fn short_directory(session: &Info) -> String {
    const ROOM: usize = 30;
    let Some(directory) = session.directory() else {
        return "-".to_owned();
    };
    let clean: Vec<char> = directory
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if clean.len() <= ROOM {
        return clean.into_iter().collect();
    }
    let end: String = clean[clean.len() - ROOM + 1..].iter().collect();
    format!("…{end}")
}

/// The table of `-ls` without colours.
pub fn overview(sessions: &[Info]) -> Vec<String> {
    if sessions.is_empty() {
        return Vec::new();
    }
    let longest = |header: &str, cells: &[String]| {
        cells
            .iter()
            .map(|cell| width(cell))
            .fold(header.len(), usize::max)
    };
    let names: Vec<String> = sessions.iter().map(|s| s.name.clone()).collect();
    let directories: Vec<String> = sessions.iter().map(short_directory).collect();
    let (name_width, directory_width) =
        (longest("NAME", &names), longest("DIRECTORY", &directories));
    let row = |cells: [&str; 8]| {
        let [number, name, pid, state, age, news, directory, command] = cells;
        format!(
            "{number:>3}  {}  {pid:>7}  {state:<8}  {age:>4}  {news:<6}  {}  {command}",
            column(name, name_width),
            column(directory, directory_width)
        )
        .trim_end()
        .to_owned()
    };
    let mut lines = vec![row([
        "NR",
        "NAME",
        "PID",
        "STATE",
        "AGE",
        "NEWS",
        "DIRECTORY",
        "COMMAND",
    ])];
    lines.extend(sessions.iter().zip(&directories).map(|(s, directory)| {
        let pid = match s.pid {
            0 => "-".to_owned(),
            pid => pid.to_string(),
        };
        row([
            &s.number_text(),
            &s.name,
            &pid,
            if s.attached { "attached" } else { "detached" },
            &s.age().unwrap_or_else(|| "-".to_owned()),
            news_or_old(s),
            directory,
            &shorten(&s.command),
        ])
    }));
    lines
}

fn news_or_old(session: &Info) -> &'static str {
    match session.news() {
        Some(news) => news,
        None if session.old_version() => "old",
        None => "-",
    }
}

/// The list of `-ls` on a terminal: the box and colours of the overlay, but
/// without a background, which would stand out on transparent terminals.
/// `current` is the session the call comes from.
pub fn listing(sessions: &[Info], current: Option<&str>, cols: u16) -> String {
    let name_width = sessions
        .iter()
        .map(|s| width(&s.name))
        .fold("NAME".len(), usize::max)
        .min(24);
    let name = |text: &str| format!("{}  ", column(text, name_width));
    let mut lines: Vec<Vec<Part>> = vec![vec![(
        CYAN,
        format!(
            "   NR  {}    PID  {:<9}   AGE  NEWS    COMMAND ",
            name("NAME"),
            "STATE"
        ),
    )]];
    lines.extend(sessions.iter().map(|s| {
        let (style, state) = if current == Some(s.id.as_str()) {
            (GREEN, "current")
        } else if s.attached {
            (ORANGE, "attached")
        } else {
            (COMMENT, "detached")
        };
        let pid = match s.pid {
            0 => "-".to_owned(),
            pid => pid.to_string(),
        };
        vec![
            (ORANGE, bell(s)),
            (PURPLE, format!("{:>3}  ", s.number_text())),
            (STRONG, name(&s.name)),
            (TEXT, format!("{pid:>7}  ")),
            (style, format!("{state:<9}  ")),
            (
                TEXT,
                format!("{:>4}  ", s.age().unwrap_or_else(|| "-".to_owned())),
            ),
            // The bell stands in front already.
            (
                ORANGE,
                format!(
                    "{:<6}  ",
                    match news_or_old(s) {
                        "bell" => "-",
                        news => news,
                    }
                ),
            ),
            (YELLOW, format!("{} ", shorten(&s.command))),
            (COMMENT, format!(" {} ", short_directory(s))),
        ]
    }));
    if sessions.is_empty() {
        lines = vec![vec![(TEXT, "  No sessions. ".to_owned())]];
    }
    let widest = lines
        .iter()
        .map(|parts| parts.iter().map(|(_, text)| width(text)).sum())
        .max()
        .unwrap_or(0);
    let inner = widest
        .max(24)
        .min(usize::from(cols).saturating_sub(2).max(1));
    let mut out = vec![border('╭', " SPUK ", '╮', inner, TERMINAL)];
    out.extend(
        lines
            .iter()
            .map(|parts| boxed(parts, inner, TERMINAL, TERMINAL)),
    );
    out.push(border('╰', "", '╯', inner, TERMINAL));
    out.join("\n") + "\n"
}

/// The visible part of a list with the choice marked.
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

/// Cuts to the width so that nothing wraps.
pub fn fit(line: &str, cols: u16) -> String {
    line.chars()
        .take(usize::from(cols).saturating_sub(1))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Details;

    fn info(id: &str, name: &str) -> Info {
        Info {
            id: id.into(),
            number: id.parse().ok(),
            name: name.into(),
            pid: 1,
            attached: false,
            command: "sh".into(),
            outdated: false,
            details: Some(Details {
                version: crate::help::NUMBER.into(),
                age: 90,
                directory: format!("/srv/{name}"),
                ..Details::default()
            }),
        }
    }

    fn overlay() -> Overlay {
        Overlay::new(vec![info("1", "a"), info("2", "b")], "1")
    }

    const DOWN: &[u8] = b"\x1b[B";
    const RIGHT: &[u8] = b"\x1b[C";

    #[test]
    fn the_listing_is_a_box_with_aligned_columns() {
        let sessions = vec![info("1", "a"), info("2", "a rather long name 漢字")];
        let plain = |cols| -> Vec<String> {
            listing(&sessions, Some("2"), cols)
                .lines()
                .map(|line| {
                    let mut parts = line.split('\x1b');
                    let first = parts.next().unwrap().to_owned();
                    parts.fold(first, |text, part| {
                        text + part.split_once('m').map_or("", |(_, rest)| rest)
                    })
                })
                .collect()
        };
        let lines = plain(100);
        assert!(
            lines.iter().all(|line| width(line) == width(&lines[0])),
            "{lines:#?}"
        );
        let column = |line: &str, word: &str| width(&line[..line.find(word).unwrap()]);
        assert_eq!(column(&lines[1], "STATE"), column(&lines[2], "detached"));
        assert_eq!(column(&lines[1], "COMMAND"), column(&lines[3], "sh"));
        assert!(lines[3].contains("current"));
        assert!(plain(30).iter().all(|line| width(line) == 30));
        assert!(listing(&[], None, 80).contains("No sessions."));
        // Every parameter list that sets a background starts like this.
        let list = listing(&sessions, Some("2"), 80);
        assert!(!list.contains("[48;") && !list.contains(";48;2;39") && !list.contains("[0;48;"));
    }

    #[test]
    fn n_opens_a_new_session_at_once() {
        for key in [&b"n"[..], b"N", b"\x0e"] {
            assert_eq!(overlay().input(key), Some(Outcome::New(None)), "{key:?}");
        }
        // In the confirmation of a kill it means no.
        let mut menu = overlay();
        menu.input(b"k");
        assert_eq!(menu.input(b"n"), Some(Outcome::Close));
        assert!(overlay().render(24, 80).contains("new"));
    }

    #[test]
    fn shortcuts() {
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
    fn everything_works_with_arrow_keys() {
        let mut menu = overlay();
        menu.input(DOWN);
        assert_eq!(menu.input(b"\r"), Some(Outcome::Switch("2".into())));

        menu.input(RIGHT);
        menu.input(RIGHT);
        menu.input(RIGHT);
        assert_eq!(menu.input(b"\r"), None);
        menu.input(RIGHT);
        assert_eq!(menu.input(b"\r"), Some(Outcome::Kill("2".into())));

        menu.input(DOWN);
        menu.input(b"\r");
        menu.input(b"new");
        assert_eq!(menu.input(b"\r"), Some(Outcome::New(Some("new".into()))));
    }

    #[test]
    fn renaming_accepts_shortcut_letters() {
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
    fn small_terminals_show_the_choice() {
        let sessions = (0..30).map(|i| info(&i.to_string(), "x")).collect();
        let screen = Overlay::new(sessions, "25").render(12, 40);
        assert!(screen.contains("▸"), "{screen:?}");
        assert!(screen.contains(" 25  "), "{screen:?}");
        assert!(screen.contains("\x1b[12;"));
        assert!(!screen.contains("\x1b[13;"));
    }

    #[test]
    fn the_own_session_stands_out_and_is_chosen_first() {
        let mut menu = overlay();
        menu.input(DOWN);
        let screen = menu.render(20, 76);
        let badge = |text: &str| format!("{}{text}", paint(BACKGROUND, BUTTON));
        // In the list, although another row is selected.
        assert!(screen.contains(&badge(" current ")), "{screen:?}");
        assert!(!screen.contains("current:"), "{screen:?}");
        // A bell elsewhere does not move the choice.
        let mut sessions = vec![info("1", "a"), info("2", "b")];
        sessions[1].details.as_mut().unwrap().bell = true;
        let mut rang = Overlay::new(sessions, "1");
        assert_eq!(rang.input(b"\r"), Some(Outcome::Close));
        assert_eq!(menu.input(b"d"), Some(Outcome::Detach));
        assert_eq!(menu.input(b"q"), Some(Outcome::Close));
        assert_eq!(menu.input(b"k"), None);
        assert_eq!(menu.input(b"q"), Some(Outcome::Close));
    }

    #[test]
    fn the_scrollback_can_be_saved() {
        let mut menu = overlay();
        // The key means the own session, whatever is selected.
        menu.input(DOWN);
        assert_eq!(menu.input(b"s"), None);
        assert!(menu.render(20, 76).contains("~/spuk-a"));
        menu.input(b"\x15x.txt");
        assert_eq!(
            menu.input(b"\r"),
            Some(Outcome::Save("1".into(), "x.txt".into()))
        );
    }

    #[test]
    fn typing_filters_the_list() {
        let sessions = vec![info("1", "alpha"), info("2", "beta"), info("3", "gamma")];
        let mut menu = Overlay::new(sessions, "1");
        // Shortcut letters are only text here.
        assert_eq!(menu.input(b"/ta"), None);
        let screen = menu.render(20, 76);
        assert!(
            screen.contains("beta") && !screen.contains("gamma"),
            "{screen:?}"
        );
        assert!(!screen.contains("new session"));
        assert_eq!(menu.input(b"\r"), Some(Outcome::Switch("2".into())));
        // Backspace, Down among the matches, the directory counts as well.
        menu.input(b"\x7f\x7f/srv");
        menu.input(DOWN);
        assert_eq!(menu.input(b"\r"), Some(Outcome::Switch("3".into())));
        menu.input(b"xyz");
        assert!(menu.render(20, 76).contains("nothing matches"));
        assert_eq!(menu.input(b"\r"), None);
        assert_eq!(menu.input(b"\x1b"), None);
        assert_eq!(menu.input(b"d"), Some(Outcome::Detach));
    }

    #[test]
    fn news_and_details_are_shown() {
        let mut sessions = vec![info("1", "a"), info("2", "b"), info("3", "c")];
        sessions[1].details.as_mut().unwrap().bell = true;
        sessions[2].details = None;
        let mut menu = Overlay::new(sessions.clone(), "1");
        menu.input(DOWN);
        let screen = menu.render(20, 76);
        assert!(
            screen.contains(" !") && screen.contains("old"),
            "{screen:?}"
        );
        assert!(screen.contains("/srv/b · started 1m ago"), "{screen:?}");
        let table = overview(&sessions);
        assert!(
            table[2].contains("bell") && table[3].contains("old"),
            "{table:#?}"
        );
    }

    #[test]
    fn the_mark_of_a_bell_leaves_the_columns_aligned() {
        let mut sessions = vec![info("1", "a"), info("2", "b")];
        sessions[1].details.as_mut().unwrap().bell = true;
        let screen = Overlay::new(sessions, "1").render(20, 60);
        let mut terminal = vt100::Parser::new(
            std::num::NonZeroU16::new(20).unwrap(),
            std::num::NonZeroU16::new(60).unwrap(),
            0,
        );
        terminal.process(screen.as_bytes());
        let rows: Vec<String> = terminal.screen().rows(0, 60).collect();
        let column = |word: &str| {
            let row = rows.iter().find(|row| row.contains(word)).unwrap();
            width(&row[..row.rfind("sh").unwrap()])
        };
        assert_eq!(column("current"), column("!"));
        assert!(rows.iter().any(|row| row.contains("!  2  b")), "{rows:#?}");
        // The headings stand above their columns.
        let at = |word: &str, row_with: &str| {
            let row = rows.iter().find(|row| row.contains(row_with)).unwrap();
            width(&row[..row.find(word).unwrap()])
        };
        assert_eq!(at("NAME", "NAME"), at("b ", "!"));
        assert_eq!(at("STATE", "NAME"), at("detached", "!"));
        assert_eq!(at("COMMAND", "NAME"), at("sh", "!"));
    }

    #[test]
    fn digits_switch_sessions() {
        let sessions = vec![info("1", "a"), info("2", "b"), info("10", "j")];
        let mut menu = Overlay::new(sessions, "1");
        assert_eq!(menu.input(b"2"), Some(Outcome::Switch("2".into())));
        assert_eq!(menu.input(b"0"), Some(Outcome::Switch("10".into())));
        assert_eq!(menu.input(b"1"), Some(Outcome::Close));
        assert_eq!(menu.input(b"7"), None);
        assert!(menu.message.contains("no session 7"));
    }

    #[test]
    fn the_box_is_aligned() {
        let sessions = vec![info("1", "a very long name with 漢字"), info("2", "b")];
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
    fn the_selected_row_is_highlighted() {
        let screen = overlay().render(20, 60);
        assert!(screen.contains(&format!("{} ▸", paint(HIGHLIGHT, PINK))));
        assert_eq!(screen.matches('▸').count(), 1);
    }

    #[test]
    fn no_colour_sequence_is_too_long_for_konsole() {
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
