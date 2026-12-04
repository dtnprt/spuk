//! Verbindet das eigene Terminal mit einer Session und führt aus, was auf der
//! Kommandozeile oder im Overlay verlangt wird.

use std::ffi::OsString;
use std::io::{self, IsTerminal, Read, Write};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::thread;

use anyhow::{Context, Result, bail};
use crossterm::terminal;

use crate::keys::{PREFIX, split_prefix};
use crate::overlay::{Outcome, Overlay, table};
use crate::picker::pick;
use crate::platform::{self, Nesting, Stream};
use crate::protocol::Message;
use crate::session::{self, Info};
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
fn child_size() -> io::Result<(u16, u16)> {
    let (cols, rows) = terminal::size()?;
    let rows = if STATUS_LINE { child_rows(rows) } else { rows };
    Ok((rows, cols))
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

fn spawn(name: Option<&str>, command: &[OsString]) -> Result<String> {
    let (rows, cols) = child_size()?;
    platform::spawn_daemon(rows, cols, name, command)
}

/// Die Session, in der dieser Aufruf läuft. Verschachtelt wird nie: Von dort
/// aus wechselt stattdessen der äußere Client.
fn surrounding() -> Result<Option<String>> {
    match platform::nesting() {
        Nesting::Outside => Ok(None),
        Nesting::Inside(id) => Ok(Some(id)),
        Nesting::Outdated => bail!(
            "diese Session läuft mit einer älteren Version; bitte neu starten \
             (sonst entstünde eine Session in der Session)"
        ),
    }
}

/// Zeigt die Session: von außen durch Verbinden, aus einer Session heraus
/// durch Wechseln.
fn go_to(id: &str, fresh: bool) -> Result<u8> {
    match surrounding()? {
        None => attach(id, fresh),
        Some(current) => {
            if !session::switch_client(&current, id, fresh)? {
                println!("Niemand ist verbunden. Session {id} läuft getrennt.");
            }
            Ok(0)
        }
    }
}

/// Startet eine neue Session und zeigt sie.
pub fn new_session(name: Option<String>, command: &[OsString]) -> Result<u8> {
    require_terminal()?;
    surrounding()?;
    let id = spawn(name.as_deref(), command)?;
    go_to(&id, true)
}

/// Welche Sessions mit `wanted` gemeint sein können: eine Nummer oder alle
/// mit diesem Namen.
fn matching(wanted: &str) -> Result<Vec<Info>> {
    let mut sessions = session::all()?;
    let number = wanted.parse::<u32>().ok();
    sessions.retain(|s| match number {
        Some(number) => s.number == Some(number),
        None => s.name == wanted,
    });
    if sessions.is_empty() {
        bail!("keine Session {wanted}");
    }
    Ok(sessions)
}

/// Bei mehreren Kandidaten entscheidet der Benutzer.
fn choose(mut candidates: Vec<Info>) -> Result<Option<Info>> {
    if candidates.len() < 2 {
        return Ok(candidates.pop());
    }
    let chosen = pick(&candidates)?;
    Ok(candidates
        .into_iter()
        .find(|s| Some(&s.id) == chosen.as_ref()))
}

/// Verbindet sich wieder. Mit `take_over` kommen auch verbundene Sessions in
/// Frage.
pub fn resume(wanted: Option<String>, take_over: bool) -> Result<u8> {
    require_terminal()?;
    let current = surrounding()?;
    let mut candidates = match &wanted {
        Some(wanted) => matching(wanted)?,
        None => session::all()?,
    };
    let own = candidates.iter().find(|s| Some(&s.id) == current.as_ref());
    let own = own.map(|s| s.name.clone());
    candidates.retain(|s| Some(&s.id) != current.as_ref());
    if let Some(name) = own
        && candidates.is_empty()
    {
        bail!("das ist bereits die Session {name}");
    }
    candidates.retain(|s| take_over || !s.attached);
    if candidates.is_empty() {
        match wanted {
            Some(wanted) => bail!("Session {wanted} ist bereits verbunden"),
            None => bail!("keine passende Session"),
        }
    }
    resume_one(candidates, take_over)
}

fn resume_one(candidates: Vec<Info>, take_over: bool) -> Result<u8> {
    let Some(target) = choose(candidates)? else {
        return Ok(1);
    };
    if take_over {
        session::detach(&target.id)?;
    }
    go_to(&target.id, false)
}

/// Verbindet sich mit der Session dieses Namens oder legt sie an. Ohne
/// `take_over` bleiben verbundene Sessions unangetastet.
pub fn resume_or_new(name: &str, take_over: bool) -> Result<u8> {
    require_terminal()?;
    let current = surrounding()?;
    let mut candidates = session::all()?;
    candidates.retain(|s| s.name == name);
    if candidates.iter().any(|s| Some(&s.id) == current.as_ref()) {
        bail!("das ist bereits die Session {name}");
    }
    // Eine getrennte Session geht vor, bevor jemand verdrängt wird.
    if candidates.iter().any(|s| !s.attached) || !take_over {
        candidates.retain(|s| !s.attached);
    }
    if candidates.is_empty() {
        return new_session(Some(name.to_owned()), &[]);
    }
    resume_one(candidates, take_over)
}

pub fn detach(wanted: &str) -> Result<u8> {
    let mut candidates = matching(wanted)?;
    candidates.retain(|s| s.attached);
    if candidates.is_empty() {
        bail!("Session {wanted} ist nicht verbunden");
    }
    let Some(target) = choose(candidates)? else {
        return Ok(1);
    };
    if !session::detach(&target.id)? {
        bail!("Session {} ist nicht verbunden", target.name);
    }
    println!("Session {} getrennt.", target.name);
    Ok(0)
}

pub fn quit(wanted: &str) -> Result<u8> {
    let Some(target) = choose(matching(wanted)?)? else {
        return Ok(1);
    };
    session::kill(&target.id)?;
    println!("Session {} beendet.", target.name);
    Ok(0)
}

pub fn list() -> Result<u8> {
    let sessions = session::all()?;
    if sessions.is_empty() {
        println!("Keine Sessions.");
        return Ok(0);
    }
    let lines = table(
        &sessions,
        |s| {
            if s.attached { "verbunden" } else { "getrennt" }
        },
    );
    for line in lines {
        println!("{line}");
    }
    Ok(0)
}

enum Event {
    Input(Vec<u8>),
    Resize,
    Terminate,
    /// Nachricht der Verbindung mit dieser laufenden Nummer, `None` bei Abriss.
    Server(u64, Option<Message>),
}

/// Die Verbindung zu einer Session.
struct Link {
    serial: u64,
    info: Info,
    /// Ein eigener Thread schreibt, damit die Ereignisschleife nie am Socket
    /// hängt.
    outgoing: Sender<Message>,
    stream: Stream,
}

impl Link {
    fn open(id: &str, serial: u64, events: &SyncSender<Event>) -> Result<Self> {
        let info = session::query(id.to_owned())
            .with_context(|| format!("Session {id} nicht erreichbar"))?;
        let mut stream = session::open(id)?;
        let (rows, cols) = child_size()?;
        Message::Attach { rows, cols }.write(&mut stream)?;
        match Message::read(&mut stream)? {
            Message::Attached => {}
            Message::Busy => bail!("Session {} ist bereits verbunden", info.name),
            _ => bail!("unerwartete Antwort der Session {}", info.name),
        }
        let mut reader = stream.try_clone()?;
        let events = events.clone();
        thread::spawn(move || {
            loop {
                let message = Message::read(&mut reader).ok();
                let lost = message.is_none();
                if events.send(Event::Server(serial, message)).is_err() || lost {
                    break;
                }
            }
        });
        let mut writer = stream.try_clone()?;
        let (outgoing, queue) = mpsc::channel::<Message>();
        thread::spawn(move || {
            for message in queue {
                if message.write(&mut writer).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            serial,
            info,
            outgoing,
            stream,
        })
    }

    fn send(&self, message: Message) {
        // Ein Abriss fällt beim Lesen auf.
        let _ = self.outgoing.send(message);
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        platform::disconnect(&self.stream);
    }
}

/// Ein offenes Overlay.
struct Menu {
    overlay: Overlay,
    /// Die Session lief im Vollbild: Dann wird über ihr Bild gezeichnet, und
    /// es muss danach wiederhergestellt werden.
    over_fullscreen: bool,
    /// Ausgabe, die währenddessen ankam.
    held: Vec<u8>,
    /// Das Bild der Session, vor dem das Menü steht.
    background: Vec<u8>,
}

/// Schiebt den bisherigen Inhalt ins Scrollback. Eine neue Session bringt kein
/// Abbild mit; so stimmen ihr Bild und das Terminal von Anfang an überein.
fn make_room() -> io::Result<()> {
    let (cols, rows) = terminal::size()?;
    let newlines = "\n".repeat(rows.into());
    show(format!("\x1b[0m\x1b[{rows};{cols}H{newlines}\x1b[H").as_bytes())
}

/// Wie die Verbindung geendet hat.
enum End {
    Exit(u8),
    Detached,
    Lost,
}

struct Client {
    link: Link,
    events: SyncSender<Event>,
    menu: Option<Menu>,
    title: Title,
    modes: Modes,
    status: Option<StatusLine>,
    konsole: bool,
    /// Die Session wurde von hier aus gekillt.
    killed: bool,
    /// Zuvor gezeigte Sessions, die letzte zuhinterst.
    visited: Vec<String>,
}

impl Client {
    /// Titel und Zustand für eine frisch verbundene Session.
    fn enter(&mut self) -> io::Result<()> {
        self.modes = Modes::new();
        self.show_title()?;
        if STATUS_LINE {
            let (cols, rows) = terminal::size()?;
            let label = format!(" spuk | {}", self.link.info.name);
            let mut status = StatusLine::new(rows, cols, label);
            show(&status.start())?;
            self.status = Some(status);
        }
        Ok(())
    }

    /// Nummer und Name der Session kommen in den Fenstertitel.
    fn show_title(&mut self) -> io::Result<()> {
        self.title = Title::new(self.link.info.number, &self.link.info.name);
        show(&self.title.show())
    }

    fn leave(&mut self) -> io::Result<()> {
        if let Some(mut status) = self.status.take() {
            show(&status.finish())?;
        }
        show(&self.modes.reset())
    }

    fn output(&mut self, bytes: &[u8]) -> io::Result<()> {
        if let Some(menu) = &mut self.menu {
            menu.held.extend_from_slice(bytes);
            return Ok(());
        }
        self.modes.process(bytes);
        let mut bytes = self.title.output(bytes);
        if let Some(status) = &mut self.status {
            bytes = status.output(&bytes);
        }
        show(&bytes)
    }

    fn open_menu(&mut self) -> Result<()> {
        let over_fullscreen = self.modes.fullscreen();
        let mut overlay = Overlay::new(session::all()?, &self.link.info.id);
        if self.link.info.outdated {
            overlay.message = "Diese Session läuft mit einer älteren Version.".to_owned();
        }
        if !over_fullscreen {
            show(b"\x1b[?1049h")?;
        }
        self.menu = Some(Menu {
            overlay,
            over_fullscreen,
            held: Vec::new(),
            background: Vec::new(),
        });
        if !self.link.info.outdated {
            self.link.send(Message::Redraw);
        }
        Ok(())
    }

    fn draw_menu(&self) -> io::Result<()> {
        let Some(menu) = &self.menu else {
            return Ok(());
        };
        let (cols, rows) = terminal::size()?;
        // Das Bild beginnt selbst mit dem Löschen. Ohne Bild bleibt stehen,
        // was da ist; nur ältere Sessions liefern nie eines.
        let clear: &[u8] = if self.link.info.outdated {
            b"\x1b[0m\x1b[2J"
        } else {
            b""
        };
        // `?2026` hält die Anzeige an, bis alles gezeichnet ist.
        show(
            &[
                b"\x1b[?2026h",
                clear,
                &menu.background,
                b"\x1b[?25l\x1b[0m",
                menu.overlay.render(rows, cols).as_bytes(),
                b"\x1b[?2026l",
            ]
            .concat(),
        )
    }

    fn close_menu(&mut self) -> io::Result<()> {
        let Some(menu) = self.menu.take() else {
            return Ok(());
        };
        if !menu.over_fullscreen {
            show(b"\x1b[?1049l")?;
        }
        show(&self.modes.cursor())?;
        self.output(&menu.held)?;
        if menu.over_fullscreen {
            if self.link.info.outdated {
                self.wiggle()?;
            } else {
                self.link.send(Message::Redraw);
            }
        }
        Ok(())
    }

    /// Ändert kurz die Größe, damit Vollbildprogramme neu zeichnen.
    fn wiggle(&self) -> io::Result<()> {
        let (rows, cols) = child_size()?;
        let smaller = rows.saturating_sub(1).max(1);
        self.link.send(Message::Resize {
            rows: smaller,
            cols,
        });
        thread::sleep(std::time::Duration::from_millis(50));
        self.link.send(Message::Resize { rows, cols });
        Ok(())
    }

    fn switch(&mut self, id: &str) -> Result<()> {
        // Erst verbinden: Scheitert das, bleibt alles beim Alten.
        let link = Link::open(id, self.link.serial + 1, &self.events)?;
        if let Some(menu) = self.menu.take()
            && !menu.over_fullscreen
        {
            show(b"\x1b[?1049l")?;
        }
        self.leave()?;
        let previous = std::mem::replace(&mut self.link, link).info.id.clone();
        self.visited.retain(|seen| *seen != previous && seen != id);
        self.visited.push(previous);
        self.killed = false;
        self.enter()?;
        Ok(())
    }

    /// Das Bild der Session ist da: als Hintergrund des Menüs oder, nach dem
    /// Schließen über einem Vollbildprogramm, um dieses wiederherzustellen.
    fn screen(&mut self, bytes: Vec<u8>) -> io::Result<()> {
        if let Some(menu) = &mut self.menu {
            menu.background = bytes;
            self.draw_menu()
        } else if self.modes.fullscreen() {
            show(&bytes)
        } else {
            // Der normale Bildschirm ist schon wieder da.
            Ok(())
        }
    }

    /// Wechselt zu einer eben angelegten Session.
    fn switch_fresh(&mut self, id: &str) -> Result<()> {
        self.switch(id)?;
        Ok(make_room()?)
    }

    fn new_from_menu(&mut self, name: Option<&str>) -> Result<()> {
        let id = spawn(name, &[])?;
        self.switch_fresh(&id)
    }

    /// Ein Wechsel, den ein Aufruf innerhalb der Session verlangt.
    fn switch_on_request(&mut self, id: &str, fresh: bool) -> Result<()> {
        self.close_menu()?;
        let result = if fresh {
            self.switch_fresh(id)
        } else {
            self.switch(id)
        };
        if let Err(error) = result {
            self.open_menu()?;
            if let Some(menu) = &mut self.menu {
                menu.overlay.message = format!("{error:#}");
            }
            self.draw_menu()?;
        }
        Ok(())
    }

    /// Nach dem Ende der Session zurück zur vorherigen, sofern es sie noch
    /// gibt und sie frei ist.
    fn go_back(&mut self) -> Result<bool> {
        while let Some(id) = self.visited.pop() {
            self.close_menu()?;
            let ended = self.link.info.id.clone();
            if self.switch(&id).is_ok() {
                self.visited.retain(|seen| *seen != ended);
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn act(&mut self, outcome: Outcome) -> Result<()> {
        let current = self.link.info.id.clone();
        let result = match outcome {
            Outcome::Close => return Ok(self.close_menu()?),
            Outcome::SendPrefix => {
                self.close_menu()?;
                self.link.send(Message::Input(vec![PREFIX]));
                return Ok(());
            }
            Outcome::Detach => {
                self.close_menu()?;
                self.link.send(Message::Detach);
                return Ok(());
            }
            Outcome::Kill(id) if id == current => {
                self.close_menu()?;
                self.killed = true;
                self.link.send(Message::Kill);
                return Ok(());
            }
            Outcome::Kill(id) => session::kill(&id),
            Outcome::Switch(id) if id == current => return Ok(self.close_menu()?),
            Outcome::Switch(id) => self.switch(&id),
            Outcome::New(name) => self.new_from_menu(name.as_deref()),
            Outcome::Rename(id, name) => session::rename(&id, &name).and_then(|()| {
                if id == current {
                    self.link.info.name = name;
                    self.show_title()?;
                }
                Ok(())
            }),
        };
        // Bleibt das Menü offen, zeigt es den neuen Stand und etwaige Fehler.
        if let Some(menu) = &mut self.menu {
            menu.overlay.refresh(session::all()?);
            if let Err(error) = result {
                menu.overlay.message = format!("{error:#}");
            }
        } else {
            result?;
        }
        Ok(())
    }

    fn input(&mut self, mut bytes: &[u8]) -> Result<()> {
        if self.menu.is_none() {
            let (forward, rest) = split_prefix(bytes);
            if !forward.is_empty() {
                self.link.send(Message::Input(forward.to_vec()));
            }
            let Some(rest) = rest else {
                return Ok(());
            };
            self.open_menu()?;
            bytes = rest;
        }
        let outcome = self
            .menu
            .as_mut()
            .and_then(|menu| menu.overlay.input(bytes));
        if let Some(outcome) = outcome {
            self.act(outcome)?;
        }
        Ok(self.draw_menu()?)
    }

    fn run(&mut self, events: &Receiver<Event>) -> Result<End> {
        loop {
            match events.recv()? {
                Event::Input(bytes) => self.input(&bytes)?,
                Event::Resize => {
                    let (rows, cols) = child_size()?;
                    if let Some(status) = &mut self.status {
                        let (cols, rows) = terminal::size()?;
                        show(&status.resize(rows, cols))?;
                    }
                    self.link.send(Message::Resize { rows, cols });
                    if self.menu.is_some() && !self.link.info.outdated {
                        self.link.send(Message::Redraw);
                    }
                    self.draw_menu()?;
                }
                Event::Terminate => return Ok(End::Lost),
                Event::Server(serial, _) if serial != self.link.serial => {}
                Event::Server(_, message) => match message {
                    Some(Message::Output(bytes)) => self.output(&bytes)?,
                    Some(Message::Screen(bytes)) => self.screen(bytes)?,
                    Some(Message::Exit(code)) => {
                        if !self.go_back()? {
                            return Ok(End::Exit(code));
                        }
                    }
                    Some(Message::Switch { id, fresh }) => self.switch_on_request(&id, fresh)?,
                    Some(Message::Detached) => return Ok(End::Detached),
                    Some(_) => {}
                    None => return Ok(End::Lost),
                },
            }
        }
    }
}

fn attach(id: &str, fresh: bool) -> Result<u8> {
    let (events, receiver) = mpsc::sync_channel(64);
    let link = Link::open(id, 0, &events)?;
    let raw = RawMode::enable()?;

    // Wird spuk beendet, soll das Terminal trotzdem wiederhergestellt werden.
    let terminating = events.clone();
    platform::watch_terminate(move || {
        let _ = terminating.send(Event::Terminate);
    })?;
    let resized = events.clone();
    platform::watch_resize(move || {
        let _ = resized.send(Event::Resize);
    })?;
    let typed = events.clone();
    thread::spawn(move || {
        let mut stdin = io::stdin().lock();
        let mut buffer = [0; 4096];
        loop {
            match stdin.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => {
                    if typed.send(Event::Input(buffer[..n].to_vec())).is_err() {
                        break;
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
    });

    let mut client = Client {
        link,
        events,
        menu: None,
        title: Title::default(),
        modes: Modes::new(),
        status: None,
        konsole: std::env::var_os("KONSOLE_VERSION").is_some(),
        killed: false,
        visited: Vec::new(),
    };
    show(&Title::start(client.konsole))?;
    client.enter()?;
    if fresh {
        make_room()?;
    }
    let end = client.run(&receiver);

    client.close_menu()?;
    client.leave()?;
    show(&Title::finish(client.konsole))?;
    drop(raw);
    let name = &client.link.info.name;
    match end? {
        End::Detached => {
            println!("\n[spuk: von Session {name} getrennt]");
            Ok(0)
        }
        End::Exit(code) => {
            println!("[spuk: Session {name} beendet]");
            Ok(if client.killed { 0 } else { code })
        }
        End::Lost => bail!("Verbindung zur Session verloren"),
    }
}
