//! The daemon of a session: holds PTY and shell and serves at most one
//! attached client.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};

use crate::config::{self, Config};
use crate::help;
use crate::platform::{self, Claim, Stream};
use crate::protocol::{Details, Message};
use crate::session::check_name;
use crate::terminal::{Splitter, Terminal, Vt100};

/// At most this much output is kept until the first client arrives.
const BACKLOG_LIMIT: usize = 256 * 1024;
/// Larger output is split into several messages.
const CHUNK: usize = 64 * 1024;

struct Client {
    id: u64,
    sender: SyncSender<Message>,
    stream: Stream,
}

/// Somebody looking on.
struct Watcher {
    id: u64,
    sender: SyncSender<Message>,
    stream: Stream,
    /// Resolves once the last message has been written.
    done: Receiver<()>,
}

struct State {
    watchers: Vec<Watcher>,
    watch_count: u64,
    /// All output goes into this file as well.
    log: Option<File>,
    last_output: Instant,
    /// Output or a bell since the last client left.
    unseen_output: bool,
    unseen_bell: bool,
    terminal: Box<dyn Terminal>,
    client: Option<Client>,
    backlog: Vec<u8>,
    attach_count: u64,
    /// Resolves once the last message to the client has been written.
    writer_done: Option<Receiver<()>>,
    /// Resolves once that client has closed its connection.
    client_gone: Option<Receiver<()>>,
}

struct Session {
    number: u32,
    name: Mutex<String>,
    state: Mutex<State>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    input: Mutex<Box<dyn Write + Send>>,
    shell_pid: Option<u32>,
    /// What the session was started with.
    started_with: String,
    shell_exited: AtomicBool,
    killed: AtomicBool,
    created: Instant,
    config: Config,
}

/// A size with 0 rows or columns means "unknown" (a pseudo terminal that was
/// never sized); use 24x80 instead.
pub fn known_size(rows: u16, cols: u16) -> (u16, u16) {
    if rows == 0 || cols == 0 {
        (24, 80)
    } else {
        (rows, cols)
    }
}

fn pty_size(rows: u16, cols: u16) -> PtySize {
    let (rows, cols) = known_size(rows, cols);
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// Name of a session running a command: the program name, as far as it is
/// usable as a session name.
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

/// Starts shell or command and socket, reports the address to the caller and
/// runs until the session ends.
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
    let (rows, cols) = known_size(rows, cols);
    let Claim {
        id,
        number,
        listener,
    } = claim;
    // A mistake in the settings has been reported by the client already.
    let config = config::load().unwrap_or_default();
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
        .with_context(|| format!("cannot start {}", program.to_string_lossy()))?;
    drop(pair.slave);

    let reader = pair.master.try_clone_reader()?;
    let session = Arc::new(Session {
        number,
        name: Mutex::new(name),
        state: Mutex::new(State {
            terminal: Box::new(Vt100::new(rows, cols, config.scrollback)),
            watchers: Vec::new(),
            watch_count: 0,
            log: None,
            last_output: Instant::now(),
            unseen_output: false,
            unseen_bell: false,
            client: None,
            backlog: Vec::new(),
            attach_count: 0,
            writer_done: None,
            client_gone: None,
        }),
        input: Mutex::new(pair.master.take_writer()?),
        master: Mutex::new(pair.master),
        shell_pid: child.process_id(),
        started_with: std::iter::once(platform::listed_program(program))
            .chain(args.iter().map(|arg| arg.to_string_lossy()))
            .collect::<Vec<_>>()
            .join(" "),
        shell_exited: AtomicBool::new(false),
        killed: AtomicBool::new(false),
        created: Instant::now(),
        config,
    });

    // Only now the session is usable.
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

    if session.config.notify.is_some() {
        let watched = Arc::clone(&session);
        thread::spawn(move || report_finished(&watched));
    }

    let code = u8::try_from(child.wait()?.exit_code()).unwrap_or(1);
    session.shell_exited.store(true, Ordering::SeqCst);
    // Background processes may keep the PTY open, so do not wait forever.
    let _ = output_done.recv_timeout(Duration::from_millis(500));

    // If the shell exits at once, the first client should still learn about it.
    let deadline = Instant::now() + Duration::from_secs(2);
    while !session.killed.load(Ordering::SeqCst)
        && session.state.lock().unwrap().attach_count == 0
        && Instant::now() < deadline
    {
        thread::sleep(Duration::from_millis(10));
    }

    let (client, writer_done, client_gone, watchers) = {
        let mut state = session.state.lock().unwrap();
        (
            state.client.take(),
            state.writer_done.take(),
            state.client_gone.take(),
            std::mem::take(&mut state.watchers),
        )
    };
    if client.is_none() && !session.killed.load(Ordering::SeqCst) {
        notify(&session, "ended");
    }
    for watcher in watchers {
        let _ = watcher.sender.try_send(Message::Exit(code));
        drop(watcher.sender);
        let _ = watcher.done.recv_timeout(Duration::from_millis(500));
    }
    if let Some(client) = &client {
        let _ = client.sender.send(Message::Exit(code));
    }
    let attached = client.is_some();
    // Without its sender the writer ends after the last message.
    drop(client.map(|client| client.sender));
    if let Some(done) = writer_done {
        let _ = done.recv_timeout(Duration::from_secs(2));
    }
    // Exiting while the client still reads can discard what it has not read
    // yet, notably on Windows. So the client closes first.
    if attached && let Some(gone) = client_gone {
        let _ = gone.recv_timeout(Duration::from_secs(2));
    }
    Ok(())
}

fn forward_output(session: &Session, mut reader: Box<dyn Read + Send>) {
    let mut splitter = Splitter::default();
    let mut buffer = [0; 8192];
    loop {
        let bytes = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => platform::clean_output(splitter.push(&buffer[..n])),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        if bytes.is_empty() {
            continue;
        }
        // State and receiver belong together: whatever a new client does not get
        // with the snapshot is sent to it afterwards.
        let (sender, rang) = {
            let mut state = session.state.lock().unwrap();
            state.terminal.process(&bytes);
            if state.attach_count == 0 {
                state.backlog.extend_from_slice(&bytes);
                let excess = state.backlog.len().saturating_sub(BACKLOG_LIMIT);
                state.backlog.drain(..excess);
            }
            if let Some(log) = &mut state.log
                && log.write_all(&bytes).is_err()
            {
                state.log = None;
            }
            // Whoever cannot keep up is dropped rather than holding up the rest.
            state.watchers.retain(|watcher| {
                let kept = watcher
                    .sender
                    .try_send(Message::Output(bytes.clone()))
                    .is_ok();
                if !kept {
                    platform::disconnect(&watcher.stream);
                }
                kept
            });
            let bell = state.terminal.take_bell();
            state.last_output = Instant::now();
            let sender = state.client.as_ref().map(|client| client.sender.clone());
            let alone = sender.is_none();
            // One message per absence is enough.
            let rang = alone && bell && !state.unseen_bell;
            state.unseen_output |= alone;
            state.unseen_bell |= alone && bell;
            (sender, rang)
        };
        if rang {
            notify(session, "bell");
        }
        // Outside the lock: a slow client only slows down the output.
        if let Some(sender) = sender {
            let _ = sender.send(Message::Output(bytes));
        }
    }
}

/// Runs the command of the user for something that happened while nobody was
/// attached.
fn notify(session: &Session, event: &str) {
    let Some(command) = &session.config.notify else {
        return;
    };
    let name = session.name.lock().unwrap().clone();
    // Not `SPUK`: the command does not run inside the session.
    platform::run_in_shell(
        command,
        &[
            ("SPUK_EVENT", event),
            ("SPUK_SESSION", &name),
            ("SPUK_NUMBER", &session.number.to_string()),
        ],
    );
}

/// Reports when something that ran for a while in the shell has finished.
fn report_finished(session: &Session) {
    let Some(shell) = session.shell_pid else {
        return;
    };
    let worth = Duration::from_secs(session.config.notify_after);
    let mut since = None;
    while !session.shell_exited.load(Ordering::SeqCst) {
        let busy = platform::busy(&**session.master.lock().unwrap(), shell);
        if busy {
            since.get_or_insert_with(Instant::now);
        } else if since
            .take()
            .is_some_and(|start: Instant| start.elapsed() >= worth)
            && session.state.lock().unwrap().client.is_none()
        {
            notify(session, "finished");
        }
        thread::sleep(Duration::from_millis(500));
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
        Ok(Message::Watch) => watch(session, stream),
        Ok(Message::Inspect) => {
            let _ = Message::Details(details(session)).write(&mut stream);
        }
        Ok(Message::Stuff(bytes)) => {
            let reply = match type_in(session, &bytes) {
                Ok(()) => Message::Done,
                Err(error) => Message::Failed(error.to_string()),
            };
            let _ = reply.write(&mut stream);
        }
        Ok(Message::Hardcopy { scrollback }) => {
            let text = session.state.lock().unwrap().terminal.text(scrollback);
            for piece in text.as_bytes().chunks(CHUNK) {
                if Message::Text(piece.to_vec()).write(&mut stream).is_err() {
                    return;
                }
            }
            let _ = Message::Done.write(&mut stream);
        }
        Ok(Message::Log(path)) => {
            let reply = match open_log(&path) {
                Ok(log) => {
                    session.state.lock().unwrap().log = log;
                    Message::Done
                }
                Err(error) => Message::Failed(format!("cannot write {path}: {error}")),
            };
            let _ = reply.write(&mut stream);
        }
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
            // The connection stays open until the daemon exits: that is how the caller
            // learns that the session is really gone.
            let _ = Message::read(&mut stream);
        }
        _ => {}
    }
}

fn attach(session: &Session, mut stream: Stream, rows: u16, cols: u16) {
    let (rows, cols) = known_size(rows, cols);
    let (Ok(mut output), Ok(control)) = (stream.try_clone(), stream.try_clone()) else {
        return;
    };
    let (sender, messages) = mpsc::sync_channel::<Message>(64);
    let (done, writer_done) = mpsc::channel();
    // Dropped on return, that is once the client has closed the connection.
    let (_connected, client_gone) = mpsc::channel::<()>();
    let (id, initial, fullscreen) = {
        let mut state = session.state.lock().unwrap();
        if state.client.is_some() {
            drop(state);
            let _ = Message::Busy.write(&mut stream);
            return;
        }
        state.attach_count += 1;
        state.unseen_output = false;
        state.unseen_bell = false;
        let id = state.attach_count;
        state.terminal.resize(rows, cols);
        // The first client gets the output unchanged, later ones a snapshot.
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
        state.client_gone = Some(client_gone);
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

    // A different size for a moment, so that full screen programs repaint.
    if fullscreen {
        resize_pty(session, rows.saturating_sub(1).max(1), cols);
        thread::sleep(Duration::from_millis(50));
    }
    resize_pty(session, rows, cols);

    loop {
        match Message::read(&mut stream) {
            Ok(Message::Input(bytes)) => {
                if type_in(session, &bytes).is_err() {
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

/// Passes input on to the program.
fn type_in(session: &Session, bytes: &[u8]) -> io::Result<()> {
    let mut input = session.input.lock().unwrap();
    input.write_all(bytes)?;
    input.flush()
}

fn open_log(path: &str) -> io::Result<Option<File>> {
    if path.is_empty() {
        return Ok(None);
    }
    let mut options = File::options();
    options.append(true).create(true);
    // What goes over a terminal is nobody else's business.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path).map(Some)
}

/// Sends a copy of the output until the other side goes away.
fn watch(session: &Session, mut stream: Stream) {
    let (Ok(mut output), Ok(control)) = (stream.try_clone(), stream.try_clone()) else {
        return;
    };
    let (sender, messages) = mpsc::sync_channel::<Message>(256);
    let (done, writer_done) = mpsc::channel();
    let (id, initial) = {
        let mut state = session.state.lock().unwrap();
        state.watch_count += 1;
        let id = state.watch_count;
        let initial = state.terminal.snapshot();
        state.watchers.push(Watcher {
            id,
            sender,
            stream: control,
            done: writer_done,
        });
        (id, initial)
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
    // Whatever is sent from there is ignored: watching changes nothing.
    while Message::read(&mut stream).is_ok() {}
    session
        .state
        .lock()
        .unwrap()
        .watchers
        .retain(|watcher| watcher.id != id);
}

fn details(session: &Session) -> Details {
    let (pid, _) = current_command(session);
    let state = session.state.lock().unwrap();
    Details {
        version: help::NUMBER.to_owned(),
        age: session.created.elapsed().as_secs(),
        idle: u64::try_from(state.last_output.elapsed().as_millis()).unwrap_or(u64::MAX),
        output: state.unseen_output,
        bell: state.unseen_bell,
        watchers: u32::try_from(state.watchers.len()).unwrap_or(u32::MAX),
        directory: platform::working_directory(pid).unwrap_or_default(),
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

/// Sends the visible screen to the client.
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

/// What is running in the foreground, otherwise the initial command.
fn current_command(session: &Session) -> (u32, String) {
    platform::foreground_command(&**session.master.lock().unwrap()).unwrap_or_else(|| {
        let pid = session.shell_pid.unwrap_or(0);
        (pid, session.started_with.clone())
    })
}

/// Detaches the client. Returns `false` if none was attached.
fn detach(session: &Session) -> bool {
    let Some(client) = session.state.lock().unwrap().client.take() else {
        return false;
    };
    // A hanging client must not hold up the daemon.
    if client.sender.try_send(Message::Detached).is_err() {
        platform::disconnect(&client.stream);
    }
    true
}

/// Ends the shell: politely first, by force after a second.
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
    let (rows, cols) = known_size(rows, cols);
    session.state.lock().unwrap().terminal.resize(rows, cols);
    resize_pty(session, rows, cols);
}

fn resize_pty(session: &Session, rows: u16, cols: u16) {
    let _ = session.master.lock().unwrap().resize(pty_size(rows, cols));
}
