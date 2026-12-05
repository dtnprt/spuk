use std::borrow::Cow;
use std::ffi::{OsStr, OsString};
use std::fs::{self, DirBuilder};
use std::io::{self, BufRead, BufReader, Read};
use std::net::Shutdown;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

use anyhow::{Context, Result, bail};
use crossterm::terminal;
use portable_pty::MasterPty;
use rustix::process::{Pid, Signal, kill_process};
use signal_hook::consts::{SIGHUP, SIGTERM, SIGWINCH};
use signal_hook::iterator::Signals;

use super::{Claim, Nesting};
use crate::cli::DAEMON_FLAG;

pub type Listener = UnixListener;
pub type Stream = UnixStream;

/// Directory of the sockets. Other users must not have access.
fn socket_dir() -> Result<PathBuf> {
    let uid = rustix::process::getuid().as_raw();
    let dir = match std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty()) {
        Some(runtime) => PathBuf::from(runtime).join("spuk"),
        None => PathBuf::from(format!("/tmp/spuk-{uid}")),
    };
    match DirBuilder::new().mode(0o700).create(&dir) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => {
            return Err(error).with_context(|| format!("cannot create {}", dir.display()));
        }
        _ => {}
    }
    let info = fs::symlink_metadata(&dir)?;
    if !info.is_dir() || info.uid() != uid || info.mode() & 0o077 != 0 {
        bail!("{} is not private (owner, permissions)", dir.display());
    }
    Ok(dir)
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with(['.', '-'])
        && !name.contains('/')
        && !name.chars().any(char::is_control)
}

fn socket_path(name: &str) -> Result<PathBuf> {
    if !valid_name(name) {
        bail!("invalid session name: {name}");
    }
    Ok(socket_dir()?.join(name))
}

/// Connects to a session. Stale sockets are removed on the way.
pub fn connect(name: &str) -> Result<Stream> {
    Ok(connect_path(&socket_path(name)?)?)
}

fn connect_path(path: &Path) -> io::Result<Stream> {
    UnixStream::connect(path).inspect_err(|error| {
        if error.kind() == io::ErrorKind::ConnectionRefused {
            let _ = fs::remove_file(path);
        }
    })
}

pub fn disconnect(stream: &Stream) {
    let _ = stream.shutdown(Shutdown::Both);
}

/// Claims the socket unless a running process holds it.
fn try_listen(path: &Path) -> Result<Option<Listener>> {
    // Removes the socket if it is stale.
    let _ = connect_path(path);
    match UnixListener::bind(path) {
        Ok(listener) => Ok(Some(listener)),
        Err(error) if error.kind() == io::ErrorKind::AddrInUse => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Claims the smallest free number; the socket is named after it.
pub fn claim() -> Result<Claim> {
    for number in 1..10_000u32 {
        let id = number.to_string();
        // A previous version reserved numbers of named sessions like this.
        if connect_path(&socket_dir()?.join(format!(".n{number}"))).is_ok() {
            continue;
        }
        if let Some(listener) = try_listen(&socket_path(&id)?)? {
            return Ok(Claim {
                id,
                number,
                listener,
            });
        }
    }
    bail!("no free session number")
}

pub fn remove(name: &str) {
    if let Ok(path) = socket_path(name) {
        let _ = fs::remove_file(path);
    }
}

/// Addresses of all existing session sockets.
pub fn session_ids() -> Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(socket_dir()?)? {
        if let Ok(name) = entry?.file_name().into_string()
            && valid_name(&name)
        {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

/// Starts spuk again as a daemon and waits until the session is ready.
pub fn spawn_daemon(
    rows: u16,
    cols: u16,
    session: Option<&str>,
    command: &[OsString],
) -> Result<String> {
    let mut daemon = Command::new(std::env::current_exe()?)
        .args([DAEMON_FLAG, &rows.to_string(), &cols.to_string()])
        .arg(session.unwrap_or_default())
        .args(command)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("cannot start the daemon")?;
    let mut name = String::new();
    if let Some(stdout) = daemon.stdout.take() {
        BufReader::new(stdout).read_line(&mut name)?;
    }
    if !name.ends_with('\n') {
        let mut message = String::new();
        if let Some(mut stderr) = daemon.stderr.take() {
            stderr.read_to_string(&mut message)?;
        }
        bail!(
            "session not started: {}",
            message.trim().trim_start_matches("spuk: ")
        );
    }
    Ok(name.trim_end().to_owned())
}

/// A process session of its own: closing the terminal does not hit the daemon.
pub fn detach_from_terminal() -> Result<()> {
    rustix::process::setsid().context("setsid failed")?;
    Ok(())
}

/// Sends `SIGHUP`, with `force` `SIGKILL`.
pub fn end_process(pid: u32, force: bool) {
    let signal = if force { Signal::KILL } else { Signal::HUP };
    if let Some(pid) = i32::try_from(pid).ok().and_then(Pid::from_raw) {
        let _ = kill_process(pid, signal);
    }
}

/// Command line of the foreground process of the PTY, with a shortened program
/// path. Without `/proc` there is no answer.
pub fn foreground_command(master: &dyn MasterPty) -> Option<(u32, String)> {
    let pid = master.process_group_leader()?;
    let raw = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let mut args = raw
        .split(|byte| *byte == 0)
        .map(|arg| String::from_utf8_lossy(arg).into_owned());
    let program = args.next().filter(|program| !program.is_empty())?;
    let program = program.rsplit('/').next().unwrap_or(&program).to_owned();
    let line: Vec<String> = std::iter::once(program).chain(args).collect();
    Some((
        u32::try_from(pid).ok()?,
        line.join(" ").trim_end().to_owned(),
    ))
}

/// Is something else than `shell` running in the foreground of the PTY?
pub fn busy(master: &dyn MasterPty, shell: u32) -> bool {
    master
        .process_group_leader()
        .is_some_and(|pid| u32::try_from(pid) != Ok(shell))
}

/// Working directory of a process. Without `/proc` there is no answer.
pub fn working_directory(pid: u32) -> Option<String> {
    let path = fs::read_link(format!("/proc/{pid}/cwd")).ok()?;
    Some(path.to_string_lossy().into_owned())
}

/// Runs a command line of the user in the shell, without waiting for it.
pub fn run_in_shell(line: &str, environment: &[(&str, &str)]) {
    let child = Command::new("/bin/sh")
        .args(["-c", line])
        .envs(environment.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if let Ok(mut child) = child {
        thread::spawn(move || child.wait());
    }
}

/// The environment alone is not enough: a terminal window started from a
/// session inherits it but does not run inside the session.
pub fn nesting() -> Nesting {
    let var = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
    match (var("SPUK"), var("SPUK_NR"), var("SPUK_PID")) {
        (None, None, _) => Nesting::Outside,
        (_, Some(id), Some(pid)) => match pid.parse() {
            Ok(pid) if descends_from(pid) => Nesting::Inside(id),
            _ => Nesting::Outside,
        },
        _ => Nesting::Outdated,
    }
}

/// Is `ancestor` an ancestor of this process? Without `/proc` this is
/// assumed.
fn descends_from(ancestor: u32) -> bool {
    if fs::metadata("/proc/self/stat").is_err() {
        return true;
    }
    let mut pid = std::process::id();
    while pid > 1 {
        if pid == ancestor {
            return true;
        }
        // The field after the state, behind the program name in parentheses.
        let parent = fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|stat| {
                stat.rsplit_once(')')?
                    .1
                    .split_whitespace()
                    .nth(1)?
                    .parse()
                    .ok()
            });
        let Some(parent) = parent else {
            return false;
        };
        pid = parent;
    }
    false
}

pub fn default_shell() -> OsString {
    std::env::var_os("SHELL")
        .filter(|shell| !shell.is_empty())
        .unwrap_or_else(|| "/bin/sh".into())
}

/// How lists show the program a session was started with, as long as the
/// foreground process is unknown.
pub fn listed_program(program: &OsStr) -> Cow<'_, str> {
    program.to_string_lossy()
}

/// Output of a Unix pseudo terminal is passed on as it is.
pub fn clean_output(bytes: Vec<u8>) -> Vec<u8> {
    bytes
}

/// Unix terminals understand escape sequences anyway.
pub fn enable_ansi() {}

/// Raw mode. Restores the terminal on the way out, also after errors.
pub struct RawMode;

impl RawMode {
    pub fn enable() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        Ok(Self)
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
    }
}

/// Keyboard input.
pub fn input() -> io::Stdin {
    io::stdin()
}

fn watch(signals: &[i32], mut on_signal: impl FnMut() + Send + 'static) -> io::Result<()> {
    let mut signals = Signals::new(signals)?;
    thread::spawn(move || {
        for _ in signals.forever() {
            on_signal();
        }
    });
    Ok(())
}

/// Calls `on_resize` whenever the terminal changes its size.
pub fn watch_resize(on_resize: impl FnMut() + Send + 'static) -> io::Result<()> {
    watch(&[SIGWINCH], on_resize)
}

/// Calls `on_terminate` when the process should end or the terminal is gone.
pub fn watch_terminate(on_terminate: impl FnMut() + Send + 'static) -> io::Result<()> {
    watch(&[SIGTERM, SIGHUP], on_terminate)
}
