//! Der Daemon einer Session: hält PTY und Shell und bedient höchstens einen
//! verbundenen Client.

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};

use crate::platform::{self, Claim, Stream};
use crate::protocol::Message;
use crate::session::check_name;
use crate::terminal::{Splitter, Terminal, Vt100};

/// So viel Ausgabe wird höchstens aufgehoben, bis der erste Client da ist.
const BACKLOG_LIMIT: usize = 256 * 1024;
/// Größere Ausgaben werden auf mehrere Nachrichten verteilt.
const CHUNK: usize = 64 * 1024;

struct Client {
    id: u64,
    sender: SyncSender<Message>,
    stream: Stream,
}

struct State {
    terminal: Box<dyn Terminal>,
    client: Option<Client>,
    backlog: Vec<u8>,
    attach_count: u64,
    /// Wird beim Schreiben der letzten Nachricht an den Client erfüllt.
    writer_done: Option<Receiver<()>>,
}

struct Session {
    number: u32,
    name: Mutex<String>,
    state: Mutex<State>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    input: Mutex<Box<dyn Write + Send>>,
    shell_pid: Option<u32>,
    /// Womit die Session gestartet wurde.
    started_with: String,
    shell_exited: AtomicBool,
    killed: AtomicBool,
}

fn pty_size(rows: u16, cols: u16) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// Name einer Session, die einen Befehl ausführt: der Programmname, soweit er
/// als Sessionname taugt.
fn name_for(program: &OsString) -> Option<String> {
    let file = Path::new(program).file_name().unwrap_or(program);
    let name: String = file
        .to_string_lossy()
        .trim_start_matches('-')
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let name = &name[..name.floor_char_boundary(64)];
    check_name(name).is_ok().then(|| name.to_owned())
}

/// Startet Shell oder Befehl und Socket, meldet dem Aufrufer die Adresse und
/// läuft, bis die Session endet.
pub fn run(rows: u16, cols: u16, name: Option<String>, command: &[OsString]) -> Result<()> {
    platform::detach_from_terminal()?;
    if let Some(name) = &name {
        check_name(name)?;
    }
    let claim = platform::claim()?;
    let id = claim.id.clone();
    let name = name
        .or_else(|| command.first().and_then(name_for))
        .unwrap_or_else(|| id.clone());
    let result = serve(claim, name, rows, cols, command);
    platform::remove(&id);
    result
}

fn serve(claim: Claim, name: String, rows: u16, cols: u16, argv: &[OsString]) -> Result<()> {
    let Claim {
        id,
        number,
        listener,
    } = claim;
    let pair = native_pty_system().openpty(pty_size(rows, cols))?;
    let shell = platform::default_shell();
    let (program, args) = argv.split_first().unwrap_or((&shell, &[]));
    let mut command = CommandBuilder::new(program);
    command.args(args);
    command.cwd(std::env::current_dir()?);
    command.env("SPUK", &name);
    command.env("SPUK_NR", &id);
    command.env("SPUK_PID", std::process::id().to_string());
    let mut child = pair
        .slave
        .spawn_command(command)
        .with_context(|| format!("{} lässt sich nicht starten", program.to_string_lossy()))?;
    drop(pair.slave);

    let reader = pair.master.try_clone_reader()?;
    let session = Arc::new(Session {
        number,
        name: Mutex::new(name),
        state: Mutex::new(State {
            terminal: Box::new(Vt100::new(rows, cols)),
            client: None,
            backlog: Vec::new(),
            attach_count: 0,
            writer_done: None,
        }),
        input: Mutex::new(pair.master.take_writer()?),
        master: Mutex::new(pair.master),
        shell_pid: child.process_id(),
        started_with: std::iter::once(program)
            .chain(args)
            .map(|arg| arg.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" "),
        shell_exited: AtomicBool::new(false),
        killed: AtomicBool::new(false),
    });

    // Erst jetzt ist die Session benutzbar.
    let mut stdout = io::stdout();
    writeln!(stdout, "{id}")?;
    stdout.flush()?;

    let (drained, output_done) = mpsc::channel();
    let output = Arc::clone(&session);
    thread::spawn(move || {
        forward_output(&output, reader);
        let _ = drained.send(());
    });

    let accepting = Arc::clone(&session);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let session = Arc::clone(&accepting);
            thread::spawn(move || handle(&session, stream));
        }
    });

    let code = u8::try_from(child.wait()?.exit_code()).unwrap_or(1);
    session.shell_exited.store(true, Ordering::SeqCst);
    // Hintergrundprozesse können das PTY offen halten, daher nicht endlos warten.
    let _ = output_done.recv_timeout(Duration::from_millis(500));

    // Endet die Shell sofort, soll der erste Client das noch erfahren.
    let deadline = Instant::now() + Duration::from_secs(2);
    while !session.killed.load(Ordering::SeqCst)
        && session.state.lock().unwrap().attach_count == 0
        && Instant::now() < deadline
    {
        thread::sleep(Duration::from_millis(10));
    }

    let (client, writer_done) = {
        let mut state = session.state.lock().unwrap();
        (state.client.take(), state.writer_done.take())
    };
    if let Some(client) = client {
        let _ = client.sender.send(Message::Exit(code));
    }
    if let Some(done) = writer_done {
        let _ = done.recv_timeout(Duration::from_secs(2));
    }
    Ok(())
}

fn forward_output(session: &Session, mut reader: Box<dyn Read + Send>) {
    let mut splitter = Splitter::default();
    let mut buffer = [0; 8192];
    loop {
        let bytes = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => splitter.push(&buffer[..n]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        if bytes.is_empty() {
            continue;
        }
        // Zustand und Empfänger gehören zusammen: Was ein neuer Client nicht
        // im Abbild bekommt, wird ihm danach geschickt.
        let sender = {
            let mut state = session.state.lock().unwrap();
            state.terminal.process(&bytes);
            if state.attach_count == 0 {
                state.backlog.extend_from_slice(&bytes);
                let excess = state.backlog.len().saturating_sub(BACKLOG_LIMIT);
                state.backlog.drain(..excess);
            }
            state.client.as_ref().map(|client| client.sender.clone())
        };
        // Außerhalb der Sperre: Ein langsamer Client bremst nur die Ausgabe.
        if let Some(sender) = sender {
            let _ = sender.send(Message::Output(bytes));
        }
    }
}

fn handle(session: &Session, mut stream: Stream) {
    match Message::read(&mut stream) {
        Ok(Message::Query) => {
            let _ = status(session).write(&mut stream);
        }
        Ok(Message::Switch { id, fresh }) => {
            let message = Message::Switch { id, fresh };
            let sender = {
                let state = session.state.lock().unwrap();
                state.client.as_ref().map(|client| client.sender.clone())
            };
            let reply = match sender {
                Some(sender) if sender.send(message.clone()).is_ok() => message,
                _ => status(session),
            };
            let _ = reply.write(&mut stream);
        }
        Ok(Message::Rename(name)) => {
            if check_name(&name).is_ok() {
                *session.name.lock().unwrap() = name;
                let _ = status(session).write(&mut stream);
            }
        }
        Ok(Message::Attach { rows, cols }) => attach(session, stream, rows, cols),
        Ok(Message::Detach) => {
            let reply = if detach(session) {
                Message::Detached
            } else {
                status(session)
            };
            let _ = reply.write(&mut stream);
        }
        Ok(Message::Kill) => {
            kill(session);
            // Die Verbindung bleibt offen, bis der Daemon endet: So erfährt
            // der Aufrufer, wann die Session wirklich weg ist.
            let _ = Message::read(&mut stream);
        }
        _ => {}
    }
}

fn attach(session: &Session, mut stream: Stream, rows: u16, cols: u16) {
    let (Ok(mut output), Ok(control)) = (stream.try_clone(), stream.try_clone()) else {
        return;
    };
    let (sender, messages) = mpsc::sync_channel::<Message>(64);
    let (done, writer_done) = mpsc::channel();
    let (id, initial, fullscreen) = {
        let mut state = session.state.lock().unwrap();
        if state.client.is_some() {
            drop(state);
            let _ = Message::Busy.write(&mut stream);
            return;
        }
        state.attach_count += 1;
        let id = state.attach_count;
        state.terminal.resize(rows, cols);
        // Der erste Client bekommt die Ausgabe unverändert, spätere ein Abbild.
        let initial = if id == 1 {
            std::mem::take(&mut state.backlog)
        } else {
            state.terminal.snapshot()
        };
        state.client = Some(Client {
            id,
            sender,
            stream: control,
        });
        state.writer_done = Some(writer_done);
        (id, initial, id > 1 && state.terminal.fullscreen())
    };
    thread::spawn(move || {
        let initial = initial
            .chunks(CHUNK)
            .map(|chunk| Message::Output(chunk.to_vec()));
        for message in std::iter::once(Message::Attached)
            .chain(initial)
            .chain(messages)
        {
            if message.write(&mut output).is_err() {
                break;
            }
        }
        let _ = done.send(());
    });

    // Kurz eine andere Größe, damit Vollbildprogramme neu zeichnen.
    if fullscreen {
        resize_pty(session, rows.saturating_sub(1).max(1), cols);
        thread::sleep(Duration::from_millis(50));
    }
    resize_pty(session, rows, cols);

    loop {
        match Message::read(&mut stream) {
            Ok(Message::Input(bytes)) => {
                let mut input = session.input.lock().unwrap();
                if input
                    .write_all(&bytes)
                    .and_then(|()| input.flush())
                    .is_err()
                {
                    break;
                }
            }
            Ok(Message::Resize { rows, cols }) => resize(session, rows, cols),
            Ok(Message::Detach) => {
                detach(session);
            }
            Ok(Message::Kill) => kill(session),
            Ok(Message::Redraw) => redraw(session),
            _ => break,
        }
    }

    let mut state = session.state.lock().unwrap();
    if state.client.as_ref().is_some_and(|client| client.id == id) {
        state.client = None;
    }
}

fn status(session: &Session) -> Message {
    let attached = session.state.lock().unwrap().client.is_some();
    let (pid, command) = current_command(session);
    Message::Status {
        attached,
        number: Some(session.number),
        name: Some(session.name.lock().unwrap().clone()),
        pid,
        command,
    }
}

/// Schickt dem Client den sichtbaren Bildschirm.
fn redraw(session: &Session) {
    let (screen, sender) = {
        let state = session.state.lock().unwrap();
        let sender = state.client.as_ref().map(|client| client.sender.clone());
        (state.terminal.redraw(), sender)
    };
    if let Some(sender) = sender {
        let _ = sender.send(Message::Screen(screen));
    }
}

/// Was gerade im Vordergrund läuft, sonst der Startbefehl.
fn current_command(session: &Session) -> (u32, String) {
    platform::foreground_command(&**session.master.lock().unwrap()).unwrap_or_else(|| {
        let pid = session.shell_pid.unwrap_or(0);
        (pid, session.started_with.clone())
    })
}

/// Trennt den verbundenen Client. Liefert `false`, wenn keiner verbunden war.
fn detach(session: &Session) -> bool {
    let Some(client) = session.state.lock().unwrap().client.take() else {
        return false;
    };
    // Ein hängender Client darf den Daemon nicht aufhalten.
    if client.sender.try_send(Message::Detached).is_err() {
        platform::disconnect(&client.stream);
    }
    true
}

/// Beendet die Shell: erst höflich, nach einer Sekunde mit Gewalt.
fn kill(session: &Session) {
    session.killed.store(true, Ordering::SeqCst);
    let Some(pid) = session.shell_pid else {
        return;
    };
    for force in [false, true] {
        if session.shell_exited.load(Ordering::SeqCst) {
            return;
        }
        platform::end_process(pid, force);
        let deadline = Instant::now() + Duration::from_secs(1);
        while !session.shell_exited.load(Ordering::SeqCst) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
    }
}

fn resize(session: &Session, rows: u16, cols: u16) {
    session.state.lock().unwrap().terminal.resize(rows, cols);
    resize_pty(session, rows, cols);
}

fn resize_pty(session: &Session, rows: u16, cols: u16) {
    let _ = session.master.lock().unwrap().resize(pty_size(rows, cols));
}
