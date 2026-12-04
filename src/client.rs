//! Verbindet das eigene Terminal mit einer Session.

use std::ffi::OsString;
use std::io::{self, IsTerminal, Read, Write};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use crossterm::terminal;

use crate::keys::{Action, Keys};
use crate::platform::{self, Stream};
use crate::protocol::Message;
use crate::statusline::{StatusLine, child_rows};
use crate::terminal::Modes;
use crate::title::Title;

/// Die Statuszeile ist vorerst ausgeblendet: Sie scrollt mit dem Scrollback weg.
const STATUS_LINE: bool = false;

/// Stellt das Terminal beim Verlassen wieder her, auch bei Fehlern.
struct RawMode;

impl RawMode {
    fn enable() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        Ok(Self)
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
    }
}

/// Die Größe, die die Shell sieht: gegebenenfalls ohne die Statuszeile.
fn child_size(rows: u16, cols: u16) -> (u16, u16) {
    let rows = if STATUS_LINE { child_rows(rows) } else { rows };
    (rows, cols)
}

fn show(bytes: &[u8]) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    stdout.write_all(bytes)?;
    stdout.flush()
}

fn require_terminal() -> Result<()> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        bail!("Ein- und Ausgabe müssen ein Terminal sein");
    }
    Ok(())
}

/// Startet eine neue Session und verbindet sich mit ihr.
pub fn new_session(name: Option<String>, command: &[OsString]) -> Result<u8> {
    require_terminal()?;
    let (cols, rows) = terminal::size()?;
    let (rows, cols) = child_size(rows, cols);
    let name = platform::spawn_daemon(rows, cols, name.as_deref(), command)?;
    attach(&name)
}

/// Verbindet sich wieder. Ohne Namen muss die Wahl eindeutig sein: eine
/// getrennte Session, mit `take_over` auch eine einzige verbundene.
pub fn resume(name: Option<String>, take_over: bool) -> Result<u8> {
    require_terminal()?;
    let name = match name {
        Some(name) => name,
        None => {
            let mut candidates: Vec<String> = sessions()?
                .into_iter()
                .filter(|session| take_over || !session.attached)
                .map(|session| session.name)
                .collect();
            match candidates.len() {
                0 => bail!("keine passende Session"),
                1 => candidates.remove(0),
                _ => bail!(
                    "mehrere Sessions, bitte eine wählen: {}",
                    candidates.join(", ")
                ),
            }
        }
    };
    let name = resolve(name)?;
    if std::env::var("SPUK").is_ok_and(|current| current == name) {
        bail!("das ist bereits die Session {name}");
    }
    if take_over {
        request_detach(&name)?;
    }
    attach(&name)
}

fn open(name: &str) -> Result<Stream> {
    platform::connect(name).with_context(|| format!("Session {name} nicht erreichbar"))
}

/// Liefert `false`, wenn niemand verbunden war.
fn request_detach(name: &str) -> Result<bool> {
    let mut stream = open(name)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    Message::Detach.write(&mut stream)?;
    Ok(Message::read(&mut stream)? == Message::Detached)
}

/// Akzeptiert statt des Namens auch die Nummer aus der Liste.
fn resolve(wanted: String) -> Result<String> {
    let Ok(number) = wanted.parse::<u32>() else {
        return Ok(wanted);
    };
    if platform::session_names()?.contains(&wanted) {
        return Ok(wanted);
    }
    let found = sessions()?
        .into_iter()
        .find(|session| session.number == Some(number));
    Ok(found.map_or(wanted, |session| session.name))
}

pub fn detach(name: &str) -> Result<u8> {
    let name = &resolve(name.to_owned())?;
    if request_detach(name)? {
        println!("Session {name} getrennt.");
        Ok(0)
    } else {
        bail!("Session {name} ist nicht verbunden")
    }
}

pub fn quit(name: &str) -> Result<u8> {
    let name = &resolve(name.to_owned())?;
    let mut stream = open(name)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    Message::Kill.write(&mut stream)?;
    // Der Daemon schließt die Verbindung, indem er endet.
    match Message::read(&mut stream) {
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
            println!("Session {name} beendet.");
            Ok(0)
        }
        _ => bail!("Session {name} reagiert nicht"),
    }
}

/// So viele Zeichen eines Befehls zeigt die Liste.
const COMMAND_WIDTH: usize = 50;

pub fn list() -> Result<u8> {
    let sessions = sessions()?;
    if sessions.is_empty() {
        println!("Keine Sessions.");
        return Ok(0);
    }
    let width = sessions
        .iter()
        .map(|session| session.name.chars().count())
        .fold("NAME".len(), usize::max);
    let row = |number: &str, name: &str, pid: &str, state: &str, command: &str| {
        let line = format!("{number:>3}  {name:<width$}  {pid:>7}  {state:<9}  {command}");
        println!("{}", line.trim_end());
    };
    row("NR", "NAME", "PID", "ZUSTAND", "BEFEHL");
    for session in sessions {
        let number = session
            .number
            .map_or("-".to_owned(), |number| number.to_string());
        let pid = match session.pid {
            0 => "-".to_owned(),
            pid => pid.to_string(),
        };
        let state = if session.attached {
            "verbunden"
        } else {
            "getrennt"
        };
        let command = shorten(&session.command);
        row(&number, &session.name, &pid, state, &command);
    }
    Ok(0)
}

/// Macht aus einem Befehl eine kurze Zeile ohne Steuerzeichen.
fn shorten(command: &str) -> String {
    let clean: String = command
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if clean.chars().count() <= COMMAND_WIDTH {
        return clean;
    }
    let start: String = clean.chars().take(COMMAND_WIDTH - 1).collect();
    format!("{start}…")
}

struct Info {
    name: String,
    number: Option<u32>,
    pid: u32,
    attached: bool,
    command: String,
}

/// Alle erreichbaren Sessions mit ihrem Zustand, nach Nummer sortiert.
fn sessions() -> Result<Vec<Info>> {
    let mut sessions: Vec<Info> = platform::session_names()?
        .into_iter()
        .filter_map(query)
        .collect();
    sessions.sort_by_key(|session| session.number.unwrap_or(u32::MAX));
    Ok(sessions)
}

fn query(name: String) -> Option<Info> {
    let mut stream = platform::connect(&name).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(1))).ok()?;
    Message::Query.write(&mut stream).ok()?;
    match Message::read(&mut stream) {
        Ok(Message::Status {
            attached,
            number,
            pid,
            command,
        }) => Some(Info {
            name,
            number,
            pid,
            attached,
            command,
        }),
        _ => None,
    }
}

fn send(stream: &Mutex<Stream>, message: &Message) -> io::Result<()> {
    message.write(&mut *stream.lock().unwrap())
}

fn attach(name: &str) -> Result<u8> {
    let mut stream = open(name)?;
    let (cols, rows) = terminal::size()?;
    let (child_height, child_width) = child_size(rows, cols);
    Message::Attach {
        rows: child_height,
        cols: child_width,
    }
    .write(&mut stream)?;
    match Message::read(&mut stream)? {
        Message::Attached => {}
        Message::Busy => bail!("Session {name} ist bereits verbunden"),
        _ => bail!("unerwartete Antwort der Session {name}"),
    }

    let writer = Arc::new(Mutex::new(stream.try_clone()?));
    let raw = RawMode::enable()?;

    // Wird spuk beendet, soll das Terminal trotzdem wiederhergestellt werden.
    let closing = stream.try_clone()?;
    platform::watch_terminate(move || platform::disconnect(&closing))?;

    let konsole = std::env::var_os("KONSOLE_VERSION").is_some();
    show(&Title::start(name, konsole))?;
    let mut status = STATUS_LINE.then(|| StatusLine::new(rows, cols, format!(" spuk | {name}")));
    if let Some(status) = &mut status {
        show(&status.start())?;
    }
    let status = Arc::new(Mutex::new(status));

    let resized = Arc::clone(&status);
    let resize_writer = Arc::clone(&writer);
    platform::watch_resize(move || {
        if let Ok((cols, rows)) = terminal::size() {
            if let Some(status) = resized.lock().unwrap().as_mut() {
                let _ = show(&status.resize(rows, cols));
            }
            let (rows, cols) = child_size(rows, cols);
            let _ = send(&resize_writer, &Message::Resize { rows, cols });
        }
    })?;

    let prompt = Arc::new(Mutex::new(Prompt::default()));
    let asking = Arc::clone(&prompt);
    let question = format!("spuk: Session {name} killen? (y/n) ");
    thread::spawn(move || {
        let mut keys = Keys::default();
        let mut stdin = io::stdin().lock();
        let mut buffer = [0; 4096];
        loop {
            match stdin.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => {
                    let sent =
                        keys.input(&buffer[..n])
                            .into_iter()
                            .try_for_each(|action| match action {
                                Action::Forward(bytes) => send(&writer, &Message::Input(bytes)),
                                Action::Detach => send(&writer, &Message::Detach),
                                Action::AskKill => asking.lock().unwrap().open(&question),
                                Action::Kill => {
                                    asking.lock().unwrap().killing = true;
                                    send(&writer, &Message::Kill)
                                }
                                Action::KeepAlive => {
                                    asking.lock().unwrap().close()?;
                                    redraw(&writer)
                                }
                            });
                    if sent.is_err() {
                        break;
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
    });

    let mut title = Title::default();
    let mut modes = Modes::new();
    let end = loop {
        match Message::read(&mut stream) {
            Ok(Message::Output(bytes)) => {
                modes.process(&bytes);
                let mut bytes = title.output(&bytes);
                // Die Sperre bleibt bis nach dem Schreiben, damit die Reihenfolge stimmt.
                let mut status = status.lock().unwrap();
                if let Some(status) = status.as_mut() {
                    bytes = status.output(&bytes);
                }
                prompt.lock().unwrap().output(bytes)?;
            }
            Ok(Message::Exit(code)) => break End::Exit(code),
            Ok(Message::Detached) => break End::Detached,
            Ok(_) => {}
            Err(_) => break End::Lost,
        }
    };

    let killed = {
        let mut prompt = prompt.lock().unwrap();
        prompt.close()?;
        prompt.killing
    };
    if let Some(status) = status.lock().unwrap().as_mut() {
        show(&status.finish())?;
    }
    show(&modes.reset())?;
    show(&Title::finish(konsole))?;
    drop(raw);
    match end {
        End::Detached => {
            println!("\n[spuk: von Session {name} getrennt]");
            Ok(0)
        }
        End::Exit(code) => {
            println!("[spuk: Session {name} beendet]");
            Ok(if killed { 0 } else { code })
        }
        End::Lost => bail!("Verbindung zur Session verloren"),
    }
}

/// Wie die Verbindung zur Session geendet hat.
enum End {
    Exit(u8),
    Detached,
    Lost,
}

/// Die Rückfrage unter der Cursorzeile. Solange sie offen ist, wird die
/// Ausgabe der Session zurückgehalten.
#[derive(Default)]
struct Prompt {
    held: Option<Vec<u8>>,
    killing: bool,
}

impl Prompt {
    fn open(&mut self, question: &str) -> io::Result<()> {
        self.held = Some(Vec::new());
        // Erst Platz schaffen, dann den Cursor merken, damit Scrollen nicht stört.
        show(format!("\x1bD\x1bM\x1b7\x1bE\x1b[0m\x1b[2K{question}").as_bytes())
    }

    fn close(&mut self) -> io::Result<()> {
        match self.held.take() {
            Some(held) => {
                show(b"\r\x1b[2K\x1b8")?;
                show(&held)
            }
            None => Ok(()),
        }
    }

    fn output(&mut self, bytes: Vec<u8>) -> io::Result<()> {
        match &mut self.held {
            Some(held) => {
                held.extend(bytes);
                Ok(())
            }
            None => show(&bytes),
        }
    }
}

/// Ändert kurz die Größe, damit Vollbildprogramme neu zeichnen.
fn redraw(writer: &Mutex<Stream>) -> io::Result<()> {
    let (cols, rows) = terminal::size()?;
    let (rows, cols) = child_size(rows, cols);
    let smaller = rows.saturating_sub(1).max(1);
    send(
        writer,
        &Message::Resize {
            rows: smaller,
            cols,
        },
    )?;
    thread::sleep(Duration::from_millis(50));
    send(writer, &Message::Resize { rows, cols })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn befehle_werden_gekuerzt() {
        assert_eq!(shorten("vim a\nb\x1b"), "vim a b ");
        let long = shorten(&"ä".repeat(80));
        assert_eq!(long.chars().count(), COMMAND_WIDTH);
        assert!(long.ends_with('…'));
    }
}
