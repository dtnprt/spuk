use std::ffi::OsString;
use std::fs::{self, DirBuilder};
use std::io::{self, BufRead, BufReader, Read};
use std::net::Shutdown;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

use anyhow::{Context, Result, bail};
use portable_pty::MasterPty;
use rustix::process::{Pid, Signal, kill_process};
use signal_hook::consts::{SIGHUP, SIGTERM, SIGWINCH};
use signal_hook::iterator::Signals;

use super::{Claim, Wanted};
use crate::cli::DAEMON_FLAG;

pub type Listener = UnixListener;
pub type Stream = UnixStream;

/// Verzeichnis der Sockets. Andere Benutzer dürfen keinen Zugriff haben.
fn socket_dir() -> Result<PathBuf> {
    let uid = rustix::process::getuid().as_raw();
    let dir = match std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty()) {
        Some(runtime) => PathBuf::from(runtime).join("spuk"),
        None => PathBuf::from(format!("/tmp/spuk-{uid}")),
    };
    match DirBuilder::new().mode(0o700).create(&dir) {
        Err(error) if error.kind() != io::ErrorKind::AlreadyExists => {
            return Err(error).with_context(|| format!("{} nicht anlegbar", dir.display()));
        }
        _ => {}
    }
    let info = fs::symlink_metadata(&dir)?;
    if !info.is_dir() || info.uid() != uid || info.mode() & 0o077 != 0 {
        bail!("{} ist nicht privat (Eigentümer, Rechte)", dir.display());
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
        bail!("ungültiger Sessionname: {name}");
    }
    Ok(socket_dir()?.join(name))
}

/// Verbindet sich mit einer Session. Verwaiste Sockets werden dabei entfernt.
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

/// Belegt den Socket, sofern kein laufender Prozess ihn hält.
fn try_listen(path: &Path) -> Result<Option<Listener>> {
    // Entfernt den Socket, falls er verwaist ist.
    let _ = connect_path(path);
    match UnixListener::bind(path) {
        Ok(listener) => Ok(Some(listener)),
        Err(error) if error.kind() == io::ErrorKind::AddrInUse => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Der Socket, der eine Sessionnummer reserviert. Der Punkt hält ihn aus der
/// Liste der Sessions heraus.
fn number_path(number: u32) -> Result<PathBuf> {
    Ok(socket_dir()?.join(format!(".n{number}")))
}

/// Belegt die kleinste freie Nummer und dazu den Namen.
pub fn claim(wanted: Wanted) -> Result<Claim> {
    if let Wanted::Exact(name) = &wanted
        && name.bytes().all(|byte| byte.is_ascii_digit())
    {
        bail!("reine Zahlen sind als Name den Sessionnummern vorbehalten");
    }
    for number in 0..10_000 {
        let Some(reservation) = try_listen(&number_path(number)?)? else {
            continue;
        };
        // Ältere Sessions heißen wie eine Nummer, ohne sie zu reservieren.
        if connect(&number.to_string()).is_ok() {
            release_number(number);
            continue;
        }
        let claimed = match &wanted {
            Wanted::Numbered => try_listen(&socket_path(&number.to_string())?)
                .map(|listener| listener.map(|listener| (number.to_string(), listener))),
            Wanted::Exact(name) => listen(name).map(|listener| Some((name.clone(), listener))),
            Wanted::Like(base) => listen_unique(base).map(Some),
        };
        match claimed {
            Ok(Some((name, listener))) => {
                // Verbindungen annehmen, sonst läuft die Warteschlange voll.
                thread::spawn(move || reservation.incoming().for_each(drop));
                return Ok(Claim {
                    name,
                    number,
                    listener,
                });
            }
            Ok(None) => release_number(number),
            Err(error) => {
                release_number(number);
                return Err(error);
            }
        }
    }
    bail!("keine freie Sessionnummer")
}

pub fn release_number(number: u32) {
    if let Ok(path) = number_path(number) {
        let _ = fs::remove_file(path);
    }
}

fn listen(name: &str) -> Result<Listener> {
    try_listen(&socket_path(name)?)?.with_context(|| format!("Session {name} existiert bereits"))
}

/// Belegt `base`, oder `base-2`, `base-3` und so weiter.
fn listen_unique(base: &str) -> Result<(String, Listener)> {
    for number in 1..10_000 {
        let name = match number {
            1 => base.to_owned(),
            _ => format!("{base}-{number}"),
        };
        if let Some(listener) = try_listen(&socket_path(&name)?)? {
            return Ok((name, listener));
        }
    }
    bail!("kein freier Sessionname für {base}")
}

pub fn remove(name: &str) {
    if let Ok(path) = socket_path(name) {
        let _ = fs::remove_file(path);
    }
}

/// Namen aller vorhandenen Session-Sockets.
pub fn session_names() -> Result<Vec<String>> {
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

/// Startet spuk erneut als Daemon und wartet, bis die Session bereit ist.
pub fn spawn_daemon(
    rows: u16,
    cols: u16,
    session: Option<&str>,
    command: &[OsString],
) -> Result<String> {
    if let Some(session) = session {
        socket_path(session)?;
    }
    let mut daemon = Command::new(std::env::current_exe()?)
        .args([DAEMON_FLAG, &rows.to_string(), &cols.to_string()])
        .arg(session.unwrap_or_default())
        .args(command)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Daemon lässt sich nicht starten")?;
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
            "Session nicht gestartet: {}",
            message.trim().trim_start_matches("spuk: ")
        );
    }
    Ok(name.trim_end().to_owned())
}

/// Eigene Prozess-Session: Das Schließen des Terminals trifft den Daemon nicht.
pub fn detach_from_terminal() -> Result<()> {
    rustix::process::setsid().context("setsid fehlgeschlagen")?;
    Ok(())
}

/// Schickt `SIGHUP`, mit `force` `SIGKILL`.
pub fn end_process(pid: u32, force: bool) {
    let signal = if force { Signal::KILL } else { Signal::HUP };
    if let Some(pid) = i32::try_from(pid).ok().and_then(Pid::from_raw) {
        let _ = kill_process(pid, signal);
    }
}

/// Kommandozeile des Prozesses im Vordergrund des PTY, mit gekürztem
/// Programmpfad. Ohne `/proc` gibt es keine Antwort.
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

pub fn default_shell() -> OsString {
    std::env::var_os("SHELL")
        .filter(|shell| !shell.is_empty())
        .unwrap_or_else(|| "/bin/sh".into())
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

/// Ruft `on_resize` bei jeder Größenänderung des Terminals auf.
pub fn watch_resize(on_resize: impl FnMut() + Send + 'static) -> io::Result<()> {
    watch(&[SIGWINCH], on_resize)
}

/// Ruft `on_terminate` auf, wenn der Prozess enden soll oder das Terminal wegfällt.
pub fn watch_terminate(on_terminate: impl FnMut() + Send + 'static) -> io::Result<()> {
    watch(&[SIGTERM, SIGHUP], on_terminate)
}
