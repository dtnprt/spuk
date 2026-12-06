//! Connects the user's terminal to a session and carries out what the command
//! line or the overlay asks for.

use std::ffi::OsString;
use std::io::{self, IsTerminal, Read, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use crossterm::terminal;

use crate::keys::{Prefix, incomplete, next_key, split_prefix};
use crate::overlay::{Outcome, Overlay, listing, overview};
use crate::picker::pick;
use crate::platform::{self, Nesting, Stream};
use crate::protocol::Message;
use crate::scrollback;
use crate::session::{self, Info};
use crate::terminal::Modes;
use crate::title::Title;

/// How long the beginning of an escape sequence waits for its rest.
const SEQUENCE_WAIT: Duration = Duration::from_millis(100);

/// The size the shell sees, rows first.
fn child_size() -> io::Result<(u16, u16)> {
    let (cols, rows) = terminal::size()?;
    Ok(crate::daemon::known_size(rows, cols))
}

pub fn show(bytes: &[u8]) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    stdout.write_all(bytes)?;
    stdout.flush()
}

pub fn require_terminal() -> Result<()> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        bail!("input and output must be a terminal");
    }
    Ok(())
}

fn spawn(name: Option<&str>, command: &[OsString]) -> Result<String> {
    let (rows, cols) = child_size()?;
    platform::spawn_daemon(rows, cols, name, command)
}

/// The session this call runs in. Sessions are never nested: from inside, the
/// outer client switches instead.
fn surrounding() -> Result<Option<String>> {
    match platform::nesting() {
        Nesting::Outside => Ok(None),
        Nesting::Inside(id) => Ok(Some(id)),
        Nesting::Outdated => bail!(
            "this session runs an older version; please restart it \
             (otherwise there would be a session inside a session)"
        ),
    }
}

/// Shows the session: by attaching from outside, by switching from inside a
/// session.
fn go_to(id: &str, fresh: bool, prefix: Prefix) -> Result<u8> {
    match surrounding()? {
        None => attach(id, fresh, prefix),
        Some(current) => {
            if !session::switch_client(&current, id, fresh)? {
                println!("Nobody is attached. Session {id} is running detached.");
            }
            Ok(0)
        }
    }
}

/// Starts a new session and shows it.
pub fn new_session(name: Option<String>, command: &[OsString], prefix: Prefix) -> Result<u8> {
    require_terminal()?;
    surrounding()?;
    let id = spawn(name.as_deref(), command)?;
    go_to(&id, true, prefix)
}

/// The sessions `wanted` may refer to: one number, or all sessions with this
/// name.
fn matching(wanted: &str) -> Result<Vec<Info>> {
    let mut sessions = session::all()?;
    let number = wanted.parse::<u32>().ok();
    sessions.retain(|s| match number {
        Some(number) => s.number == Some(number),
        None => s.name == wanted,
    });
    if sessions.is_empty() {
        bail!("no session {wanted}");
    }
    Ok(sessions)
}

/// Like `matching`, but the beginning of a name will do if it fits only one
/// name. Orders for scripts insist on the whole name.
fn abbreviated(wanted: &str) -> Result<Vec<Info>> {
    fitting(wanted, session::all()?)
}

fn fitting(wanted: &str, mut sessions: Vec<Info>) -> Result<Vec<Info>> {
    if let Ok(number) = wanted.parse::<u32>() {
        sessions.retain(|s| s.number == Some(number));
    } else if sessions.iter().any(|s| s.name == wanted) {
        sessions.retain(|s| s.name == wanted);
    } else {
        sessions.retain(|s| !wanted.is_empty() && s.name.starts_with(wanted));
        let mut names: Vec<&str> = sessions.iter().map(|s| s.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        if names.len() > 1 {
            bail!("several sessions start with {wanted}: {}", names.join(", "));
        }
    }
    if sessions.is_empty() {
        bail!("no session {wanted}");
    }
    Ok(sessions)
}

/// The session a person means; the name may be abbreviated.
pub fn select_abbreviated(wanted: &str) -> Result<Option<Info>> {
    choose(abbreviated(wanted)?)
}

/// Is there any session `wanted` may refer to?
pub fn exists(wanted: &str) -> bool {
    matching(wanted).is_ok()
}

/// The session `wanted` means; with several the user decides.
pub fn select(wanted: &str) -> Result<Option<Info>> {
    choose(matching(wanted)?)
}

/// Is `id` the session this call runs in?
pub fn is_surrounding(id: &str) -> Result<bool> {
    Ok(surrounding()?.is_some_and(|current| current == id))
}

/// The names of all sessions, one per line, for shell completion.
pub fn names() -> Result<u8> {
    for session in session::all()? {
        println!("{}", session.name);
    }
    Ok(0)
}

/// With several candidates the user decides.
pub fn choose(mut candidates: Vec<Info>) -> Result<Option<Info>> {
    if candidates.len() < 2 {
        return Ok(candidates.pop());
    }
    let chosen = pick(&candidates)?;
    Ok(candidates
        .into_iter()
        .find(|s| Some(&s.id) == chosen.as_ref()))
}

/// Reattaches. With `take_over`, attached sessions qualify as well.
pub fn resume(wanted: Option<String>, take_over: bool, prefix: Prefix) -> Result<u8> {
    require_terminal()?;
    let current = surrounding()?;
    let mut candidates = match &wanted {
        Some(wanted) => abbreviated(wanted)?,
        None => session::all()?,
    };
    let own = candidates.iter().find(|s| Some(&s.id) == current.as_ref());
    let own = own.map(|s| s.name.clone());
    candidates.retain(|s| Some(&s.id) != current.as_ref());
    if let Some(name) = own
        && candidates.is_empty()
    {
        bail!("this already is session {name}");
    }
    candidates.retain(|s| take_over || !s.attached);
    if candidates.is_empty() {
        match wanted {
            Some(wanted) => bail!("session {wanted} is already attached"),
            None => bail!("no matching session"),
        }
    }
    resume_one(candidates, take_over, prefix)
}

fn resume_one(candidates: Vec<Info>, take_over: bool, prefix: Prefix) -> Result<u8> {
    let Some(target) = choose(candidates)? else {
        return Ok(1);
    };
    if take_over {
        session::detach(&target.id)?;
    }
    go_to(&target.id, false, prefix)
}

/// Attaches to the session of this name or creates it. Without `take_over`,
/// attached sessions are left alone.
pub fn resume_or_new(name: &str, take_over: bool, prefix: Prefix) -> Result<u8> {
    require_terminal()?;
    let current = surrounding()?;
    let mut candidates = session::all()?;
    candidates.retain(|s| s.name == name);
    if candidates.iter().any(|s| Some(&s.id) == current.as_ref()) {
        bail!("this already is session {name}");
    }
    // A detached session is preferred over pushing somebody out.
    if candidates.iter().any(|s| !s.attached) || !take_over {
        candidates.retain(|s| !s.attached);
    }
    if candidates.is_empty() {
        return new_session(Some(name.to_owned()), &[], prefix);
    }
    resume_one(candidates, take_over, prefix)
}

pub fn detach(wanted: &str, abbreviate: bool) -> Result<u8> {
    let mut candidates = if abbreviate {
        abbreviated(wanted)?
    } else {
        matching(wanted)?
    };
    candidates.retain(|s| s.attached);
    if candidates.is_empty() {
        bail!("session {wanted} is not attached");
    }
    let Some(target) = choose(candidates)? else {
        return Ok(1);
    };
    if !session::detach(&target.id)? {
        bail!("session {} is not attached", target.name);
    }
    println!("Session {} detached.", target.name);
    Ok(0)
}

pub fn quit(wanted: &str) -> Result<u8> {
    let Some(target) = choose(matching(wanted)?)? else {
        return Ok(1);
    };
    session::kill(&target.id)?;
    println!("Session {} terminated.", target.name);
    Ok(0)
}

pub fn list(json: bool) -> Result<u8> {
    let sessions = session::all()?;
    if json {
        show(crate::json::sessions(&sessions).as_bytes())?;
        return Ok(0);
    }
    if io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none() {
        let current = match platform::nesting() {
            Nesting::Inside(id) => Some(id),
            _ => None,
        };
        let cols = terminal::size().map_or(80, |(cols, _)| cols);
        show(listing(&sessions, current.as_deref(), cols).as_bytes())?;
        return Ok(0);
    }
    if sessions.is_empty() {
        println!("No sessions.");
        return Ok(0);
    }
    for line in overview(&sessions) {
        println!("{line}");
    }
    Ok(0)
}

enum Event {
    Input(Vec<u8>),
    Resize,
    Terminate,
    /// Message of the connection with this serial number, `None` if it broke.
    Server(u64, Option<Message>),
}

/// The connection to a session.
struct Link {
    serial: u64,
    info: Info,
    /// A separate thread writes, so the event loop never blocks on the
    /// socket.
    outgoing: Sender<Message>,
    stream: Stream,
}

impl Link {
    fn open(id: &str, serial: u64, events: &SyncSender<Event>) -> Result<Self> {
        let info =
            session::query(id.to_owned()).with_context(|| format!("cannot reach session {id}"))?;
        let mut stream = session::open(id)?;
        let (rows, cols) = child_size()?;
        Message::Attach { rows, cols }.write(&mut stream)?;
        match Message::read(&mut stream)? {
            Message::Attached => {}
            Message::Busy => bail!("session {} is already attached", info.name),
            _ => bail!("unexpected reply from session {}", info.name),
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
        // A broken connection shows up when reading.
        let _ = self.outgoing.send(message);
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        platform::disconnect(&self.stream);
    }
}

/// An open overlay.
struct Menu {
    overlay: Overlay,
    /// No key has been pressed in it yet: the prefix key now means the previous
    /// session.
    fresh: bool,
    /// The session was in full screen mode: the menu is drawn over it, and the
    /// picture has to be restored afterwards.
    over_fullscreen: bool,
    /// Output that arrived in the meantime.
    held: Vec<u8>,
    /// The picture of the session behind the menu.
    background: Vec<u8>,
}

/// Pushes the previous content into the scrollback. A new session comes without
/// a snapshot; this way its picture and the terminal match from the start.
pub fn make_room() -> io::Result<()> {
    let (cols, rows) = terminal::size()?;
    let newlines = "\n".repeat(rows.into());
    show(format!("\x1b[0m\x1b[{rows};{cols}H{newlines}\x1b[H").as_bytes())
}

/// How the connection ended.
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
    konsole: bool,
    /// The session was killed from here.
    killed: bool,
    /// Sessions shown before, the latest one last.
    visited: Vec<String>,
    /// The key that opens the menu.
    prefix: Prefix,
    /// The last press of it, as the terminal encoded it.
    pressed: Vec<u8>,
    /// Input that may be the beginning of an encoded key, and until when to
    /// wait for the rest.
    pending: Option<(Vec<u8>, Instant)>,
}

impl Client {
    /// Title and state for a freshly attached session.
    fn enter(&mut self) -> io::Result<()> {
        self.modes = Modes::new();
        self.show_title()
    }

    /// Number and name of the session go into the window title.
    fn show_title(&mut self) -> io::Result<()> {
        self.title = Title::new(self.link.info.number, &self.link.info.name);
        show(&self.title.show())
    }

    fn leave(&mut self) -> io::Result<()> {
        show(&self.modes.reset())
    }

    fn output(&mut self, bytes: &[u8]) -> io::Result<()> {
        if let Some(menu) = &mut self.menu {
            menu.held.extend_from_slice(bytes);
            return Ok(());
        }
        self.modes.process(bytes);
        show(&self.title.output(bytes))
    }

    fn open_menu(&mut self) -> Result<()> {
        let over_fullscreen = self.modes.fullscreen();
        let mut overlay = Overlay::new(session::all()?, &self.link.info.id);
        if self.link.info.outdated {
            overlay.message = "This session runs an older version.".to_owned();
        }
        if !over_fullscreen {
            show(b"\x1b[?1049h")?;
        }
        self.menu = Some(Menu {
            overlay,
            fresh: true,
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
        // The picture starts by clearing the screen itself. Without a picture,
        // leave what is there; only older sessions never deliver one.
        let clear: &[u8] = if self.link.info.outdated {
            b"\x1b[0m\x1b[2J"
        } else {
            b""
        };
        // `?2026` holds back the display until everything is drawn.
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

    /// Changes the size briefly so that full screen programs repaint.
    fn wiggle(&self) -> io::Result<()> {
        let (rows, cols) = child_size()?;
        let smaller = rows.saturating_sub(1).max(1);
        self.link.send(Message::Resize {
            rows: smaller,
            cols,
        });
        thread::sleep(Duration::from_millis(50));
        self.link.send(Message::Resize { rows, cols });
        Ok(())
    }

    fn switch(&mut self, id: &str) -> Result<()> {
        // Attach first: if that fails, nothing changes.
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

    /// Goes to the session while the menu stays open on top of it.
    fn peek(&mut self, id: &str) -> Result<()> {
        // Attach first: if that fails, nothing changes.
        let link = Link::open(id, self.link.serial + 1, &self.events)?;
        self.leave()?;
        let previous = std::mem::replace(&mut self.link, link).info.id.clone();
        self.visited.retain(|seen| *seen != previous && seen != id);
        self.visited.push(previous);
        self.killed = false;
        self.enter()?;
        if let Some(menu) = &mut self.menu {
            // What the old session printed does not belong to the new one. The
            // terminal is on an alternate screen either way, which closing the
            // menu leaves; the session paints its picture afterwards.
            menu.held.clear();
            menu.background.clear();
            menu.over_fullscreen = false;
            menu.overlay.set_current(id);
        }
        if !self.link.info.outdated {
            self.link.send(Message::Redraw);
        }
        Ok(())
    }

    /// The picture of the session has arrived: as background of the menu or, after
    /// closing it over a full screen program, to restore that program.
    fn screen(&mut self, bytes: Vec<u8>) -> io::Result<()> {
        if let Some(menu) = &mut self.menu {
            menu.background = bytes;
            self.draw_menu()
        } else if self.modes.fullscreen() {
            show(&bytes)
        } else {
            // The normal screen is back already.
            Ok(())
        }
    }

    /// Switches to a session that was just created.
    fn switch_fresh(&mut self, id: &str) -> Result<()> {
        self.switch(id)?;
        Ok(make_room()?)
    }

    fn new_from_menu(&mut self, name: Option<&str>) -> Result<()> {
        let id = spawn(name, &[])?;
        self.switch_fresh(&id)
    }

    /// A switch requested by a call inside the session.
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

    /// Goes back to the previous session after this one ended, if it still exists
    /// and is free.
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
        // What the menu has to say if all went well.
        let mut done = None;
        let result = match outcome {
            Outcome::Save(id, file) => {
                scrollback::save(&id, &file).map(|message| done = Some(message))
            }
            Outcome::Close => return Ok(self.close_menu()?),
            Outcome::SendPrefix => {
                self.close_menu()?;
                self.link.send(Message::Input(self.pressed.clone()));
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
            Outcome::Peek(id) => self.peek(&id),
            Outcome::New(name) => self.new_from_menu(name.as_deref()),
            Outcome::Rename(id, name) => session::rename(&id, &name).and_then(|()| {
                if id == current {
                    self.link.info.name = name;
                    self.show_title()?;
                }
                Ok(())
            }),
        };
        // If the menu stays open, it shows the new state and possible errors.
        if let Some(menu) = &mut self.menu {
            menu.overlay.refresh(session::all()?);
            if let Some(message) = done {
                menu.overlay.message = message;
            }
            if let Err(error) = result {
                menu.overlay.message = format!("{error:#}");
            }
        } else {
            result?;
        }
        Ok(())
    }

    /// Input from the terminal. Encoded keys may arrive in pieces.
    fn input(&mut self, bytes: &[u8]) -> Result<()> {
        let mut data = self.pending.take().map_or_else(Vec::new, |(data, _)| data);
        data.extend_from_slice(bytes);
        // A menu on the alternate screen of its own is outside the modes of the
        // session.
        let own_screen = self.menu.as_ref().is_some_and(|m| !m.over_fullscreen);
        let escape_encoded = !own_screen && self.modes.escape_encoded();
        let rest = data.split_off(data.len() - incomplete(&data, escape_encoded));
        if !rest.is_empty() {
            self.pending = Some((rest, Instant::now() + SEQUENCE_WAIT));
        }
        if data.is_empty() {
            return Ok(());
        }
        self.keys(&data)
    }

    /// Nothing more has arrived: the input is what it is, such as `Esc`.
    fn flush_input(&mut self) -> Result<()> {
        match self.pending.take() {
            Some((data, _)) => self.keys(&data),
            None => Ok(()),
        }
    }

    fn keys(&mut self, mut bytes: &[u8]) -> Result<()> {
        if self.menu.is_none() {
            let split = split_prefix(bytes, self.prefix);
            let forward = split.as_ref().map_or(bytes, |split| split.before);
            if !forward.is_empty() {
                self.link.send(Message::Input(forward.to_vec()));
            }
            let Some(split) = split else {
                return Ok(());
            };
            self.pressed = split.prefix.to_vec();
            self.open_menu()?;
            bytes = split.after;
        }
        // The prefix key in the menu goes on to the next session.
        if let Some(menu) = self.menu.as_mut().filter(|menu| !menu.fresh)
            && let Some(split) = split_prefix(bytes, self.prefix)
            && next_key(split.before).is_none()
        {
            bytes = split.after;
            let outcome = menu.overlay.neighbour(false);
            if let Some(outcome) = outcome {
                self.act(outcome)?;
            }
            if bytes.is_empty() {
                return Ok(self.draw_menu()?);
            }
        }
        if let Some(menu) = self.menu.as_mut().filter(|menu| menu.fresh) {
            let again =
                split_prefix(bytes, self.prefix).is_some_and(|s| next_key(s.before).is_none());
            if again {
                menu.fresh = false;
                return self.previous_session();
            }
            // Released keys are no key.
            menu.fresh = next_key(bytes).is_none();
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

    /// Back to the session shown before this one.
    fn previous_session(&mut self) -> Result<()> {
        let sessions = session::all()?;
        let previous = self
            .visited
            .iter()
            .rev()
            .find(|id| sessions.iter().any(|s| &s.id == *id))
            .cloned();
        match previous {
            Some(id) => self.act(Outcome::Switch(id))?,
            None => {
                if let Some(menu) = &mut self.menu {
                    menu.overlay.message = "There is no previous session.".to_owned();
                }
            }
        }
        Ok(self.draw_menu()?)
    }

    fn run(&mut self, events: &Receiver<Event>) -> Result<End> {
        loop {
            let event = match &self.pending {
                None => events.recv()?,
                Some((_, until)) => {
                    match events.recv_timeout(until.saturating_duration_since(Instant::now())) {
                        Ok(event) => event,
                        Err(RecvTimeoutError::Timeout) => {
                            self.flush_input()?;
                            continue;
                        }
                        Err(error) => return Err(error.into()),
                    }
                }
            };
            match event {
                Event::Input(bytes) => self.input(&bytes)?,
                Event::Resize => {
                    let (rows, cols) = child_size()?;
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

fn attach(id: &str, fresh: bool, prefix: Prefix) -> Result<u8> {
    let (events, receiver) = mpsc::sync_channel(64);
    let link = Link::open(id, 0, &events)?;
    let raw = platform::RawMode::enable()?;

    // The terminal has to be restored even if spuk is terminated.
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
        let mut stdin = platform::input();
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
        konsole: std::env::var_os("KONSOLE_VERSION").is_some(),
        killed: false,
        visited: Vec::new(),
        prefix,
        pressed: Vec::new(),
        pending: None,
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
            println!("\n[spuk: detached from session {name}]");
            Ok(0)
        }
        End::Exit(code) => {
            println!("[spuk: session {name} ended]");
            Ok(if client.killed { 0 } else { code })
        }
        End::Lost => bail!("lost the connection to the session"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_may_be_abbreviated() {
        let sessions = || {
            ["claude", "clang", "dev", "develop"]
                .iter()
                .enumerate()
                .map(|(i, name)| Info {
                    id: i.to_string(),
                    number: Some(i as u32 + 1),
                    name: (*name).to_owned(),
                    pid: 0,
                    attached: false,
                    command: String::new(),
                    outdated: false,
                    details: None,
                })
                .collect()
        };
        let names = |wanted: &str| -> Vec<String> {
            fitting(wanted, sessions())
                .map(|found| found.into_iter().map(|s| s.name).collect())
                .unwrap_or_else(|error| vec![error.to_string()])
        };
        assert_eq!(names("clau"), ["claude"]);
        // The whole name counts before a beginning.
        assert_eq!(names("dev"), ["dev"]);
        assert_eq!(names("deve"), ["develop"]);
        assert_eq!(
            names("cla"),
            ["several sessions start with cla: clang, claude"]
        );
        assert_eq!(names("2"), ["clang"]);
        assert_eq!(names("x"), ["no session x"]);
        assert_eq!(names(""), ["no session "]);
    }
}
