//! Windows: Unix domain sockets (Windows 10 1809 or later) and ConPTY.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, BufRead, BufReader, Read};
use std::net::Shutdown;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use crossterm::terminal;
use portable_pty::MasterPty;
use uds_windows::{UnixListener, UnixStream};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE,
    SetHandleInformation,
};
use windows_sys::Win32::System::Console::{
    CONSOLE_MODE, ENABLE_PROCESSED_OUTPUT, ENABLE_VIRTUAL_TERMINAL_INPUT,
    ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode, GetStdHandle, ReadConsoleW,
    STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetConsoleCtrlHandler, SetConsoleMode,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, DETACHED_PROCESS,
    OpenProcess, PROCESS_TERMINATE, TerminateProcess,
};

use super::{Claim, Nesting};
use crate::cli::DAEMON_FLAG;

pub type Listener = UnixListener;
pub type Stream = UnixStream;

/// Directory of the sockets. It inherits the permissions of the user profile,
/// which keep other users out.
fn socket_dir() -> Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .filter(|dir| !dir.is_empty())
        .context("LOCALAPPDATA is not set")?;
    let dir = PathBuf::from(base).join("spuk");
    fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
    Ok(dir)
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 10 && name.bytes().all(|byte| byte.is_ascii_digit())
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

/// Claims the smallest free number; the socket is named after it.
pub fn claim() -> Result<Claim> {
    for number in 1..10_000u32 {
        let id = number.to_string();
        let path = socket_path(&id)?;
        // Removes the socket if it is stale.
        let _ = connect_path(&path);
        match UnixListener::bind(&path) {
            Ok(listener) => {
                return Ok(Claim {
                    id,
                    number,
                    listener,
                });
            }
            Err(error) if error.kind() == io::ErrorKind::AddrInUse => {}
            Err(error) => return Err(error.into()),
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

/// The daemon must not keep the caller's handles open, or for example an SSH
/// connection could not end while the session lives.
fn keep_standard_handles_private() {
    for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: only changes a flag of a handle this process owns; invalid
        // handles are rejected by the call.
        unsafe {
            SetHandleInformation(GetStdHandle(which), HANDLE_FLAG_INHERIT, 0);
        }
    }
}

fn start(rows: u16, cols: u16, session: Option<&str>, command: &[OsString]) -> io::Result<Child> {
    let spawn = |flags| {
        Command::new(std::env::current_exe()?)
            .args([DAEMON_FLAG, &rows.to_string(), &cols.to_string()])
            .arg(session.unwrap_or_default())
            .args(command)
            .creation_flags(flags)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
    };
    let detached = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
    // Leaving the job keeps the daemon alive when, say, an SSH connection ends.
    // Not every job allows that.
    match spawn(detached | CREATE_BREAKAWAY_FROM_JOB) {
        Err(error) if error.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => spawn(detached),
        result => result,
    }
}

/// Starts spuk again as a daemon and waits until the session is ready.
pub fn spawn_daemon(
    rows: u16,
    cols: u16,
    session: Option<&str>,
    command: &[OsString],
) -> Result<String> {
    keep_standard_handles_private();
    let mut daemon = start(rows, cols, session, command).context("cannot start the daemon")?;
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

/// Detaching is already done by the flags the daemon was started with. One of
/// them, the new process group, switches `Ctrl+C` off, and every program in
/// the session would inherit that. So it is switched on again.
pub fn detach_from_terminal() -> Result<()> {
    // SAFETY: without a handler the call only changes a flag of this process.
    if unsafe { SetConsoleCtrlHandler(None, 0) } == 0 {
        return Err(io::Error::last_os_error()).context("cannot enable Ctrl+C");
    }
    Ok(())
}

/// Windows has no polite way to ask a console program from outside, so both
/// steps terminate.
pub fn end_process(pid: u32, _force: bool) {
    // SAFETY: the handle is checked and closed again.
    unsafe {
        let process = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if !process.is_null() {
            TerminateProcess(process, 1);
            CloseHandle(process);
        }
    }
}

/// Has `shell` started anything that still runs?
pub fn busy(_master: &dyn MasterPty, shell: u32) -> bool {
    parents().values().any(|parent| *parent == shell)
}

/// Windows does not tell the working directory of another process.
pub fn working_directory(_pid: u32) -> Option<String> {
    None
}

/// Runs a command line of the user in `cmd`, without waiting for it.
pub fn run_in_shell(line: &str, environment: &[(&str, &str)]) {
    let child = Command::new("cmd.exe")
        .arg("/C")
        // `cmd` has quoting rules of its own: the line goes to it as it is.
        .raw_arg(line)
        .envs(environment.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    if let Ok(mut child) = child {
        thread::spawn(move || child.wait());
    }
}

/// ConPTY asks the terminal to encode keys in a format of its own, in which
/// the prefix key would go unnoticed. The request must not reach the user's
/// terminal; ordinary escape sequences work just as well.
pub fn clean_output(mut bytes: Vec<u8>) -> Vec<u8> {
    const REQUEST: &[u8] = b"\x1b[?9001h";
    while let Some(at) = bytes
        .windows(REQUEST.len())
        .position(|part| part == REQUEST)
    {
        bytes.drain(at..at + REQUEST.len());
    }
    bytes
}

/// How lists show the program a session was started with: without its path,
/// which tends to be long on Windows.
pub fn listed_program(program: &OsStr) -> Cow<'_, str> {
    Path::new(program)
        .file_name()
        .unwrap_or(program)
        .to_string_lossy()
}

/// ConPTY has no foreground process group; lists show the initial command.
pub fn foreground_command(_master: &dyn MasterPty) -> Option<(u32, String)> {
    None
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

/// Every process with its parent.
fn parents() -> HashMap<u32, u32> {
    let mut parents = HashMap::new();
    // SAFETY: the entry has its size set as required, and the snapshot is
    // checked and closed again.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return parents;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry);
        while more != 0 {
            parents.insert(entry.th32ProcessID, entry.th32ParentProcessID);
            more = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
    }
    parents
}

/// Is `ancestor` an ancestor of this process?
fn descends_from(ancestor: u32) -> bool {
    let parents = parents();
    let mut pid = std::process::id();
    // Process ids are reused, so the chain might even form a circle.
    for _ in 0..parents.len() {
        if pid == ancestor {
            return true;
        }
        let Some(&parent) = parents.get(&pid) else {
            return false;
        };
        pid = parent;
    }
    false
}

pub fn default_shell() -> OsString {
    let path = std::env::var_os("PATH").unwrap_or_default();
    ["pwsh.exe", "powershell.exe"]
        .iter()
        .find_map(|shell| {
            std::env::split_paths(&path)
                .map(|dir| dir.join(shell))
                .find(|file| file.is_file())
        })
        .map(PathBuf::into_os_string)
        .or_else(|| std::env::var_os("COMSPEC"))
        .unwrap_or_else(|| "cmd.exe".into())
}

fn console_mode(which: u32) -> Option<CONSOLE_MODE> {
    let mut mode = 0;
    // SAFETY: `mode` is a valid place for the result; a handle that is no
    // console makes the call fail.
    let ok = unsafe { GetConsoleMode(GetStdHandle(which), &mut mode) };
    (ok != 0).then_some(mode)
}

fn set_console_mode(which: u32, mode: CONSOLE_MODE) {
    // SAFETY: a handle that is no console makes the call fail.
    unsafe {
        SetConsoleMode(GetStdHandle(which), mode);
    }
}

/// Lets the console interpret escape sequences.
pub fn enable_ansi() {
    if let Some(mode) = console_mode(STD_OUTPUT_HANDLE) {
        set_console_mode(
            STD_OUTPUT_HANDLE,
            mode | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING,
        );
    }
}

/// Raw mode with keys arriving as escape sequences. Restores the console on
/// the way out, also after errors.
pub struct RawMode {
    input: Option<CONSOLE_MODE>,
    output: Option<CONSOLE_MODE>,
}

impl RawMode {
    pub fn enable() -> io::Result<Self> {
        let saved = Self {
            input: console_mode(STD_INPUT_HANDLE),
            output: console_mode(STD_OUTPUT_HANDLE),
        };
        terminal::enable_raw_mode()?;
        if let Some(mode) = console_mode(STD_INPUT_HANDLE) {
            set_console_mode(STD_INPUT_HANDLE, mode | ENABLE_VIRTUAL_TERMINAL_INPUT);
        }
        enable_ansi();
        Ok(saved)
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
        if let Some(mode) = self.input {
            set_console_mode(STD_INPUT_HANDLE, mode);
        }
        if let Some(mode) = self.output {
            set_console_mode(STD_OUTPUT_HANDLE, mode);
        }
    }
}

/// Keyboard input as UTF-8. The standard library would treat `Ctrl+Z` as the
/// end of the input.
#[derive(Default)]
pub struct Input {
    /// First half of a character outside the basic plane.
    high: Option<u16>,
    pending: Vec<u8>,
}

impl Read for Input {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while self.pending.is_empty() {
            let mut units = [0u16; 1024];
            let start = usize::from(self.high.is_some());
            if let Some(high) = self.high.take() {
                units[0] = high;
            }
            let mut count = 0;
            // SAFETY: the buffer is valid for the number of units passed.
            let ok = unsafe {
                ReadConsoleW(
                    GetStdHandle(STD_INPUT_HANDLE),
                    units[start..].as_mut_ptr().cast(),
                    (units.len() - start) as u32,
                    &mut count,
                    std::ptr::null(),
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut end = start + count as usize;
            if end > 0 && (0xd800..0xdc00).contains(&units[end - 1]) {
                end -= 1;
                self.high = Some(units[end]);
            }
            self.pending = String::from_utf16_lossy(&units[..end]).into_bytes();
        }
        let n = buffer.len().min(self.pending.len());
        buffer[..n].copy_from_slice(&self.pending[..n]);
        self.pending.drain(..n);
        Ok(n)
    }
}

pub fn input() -> Input {
    Input::default()
}

/// Calls `on_resize` whenever the terminal changes its size. Windows has no
/// signal for that.
pub fn watch_resize(mut on_resize: impl FnMut() + Send + 'static) -> io::Result<()> {
    let mut last = terminal::size()?;
    thread::spawn(move || {
        loop {
            thread::sleep(Duration::from_millis(200));
            if let Ok(size) = terminal::size()
                && size != last
            {
                last = size;
                on_resize();
            }
        }
    });
    Ok(())
}

/// Closing the console ends this process at once; the daemon notices the broken
/// connection. There is nothing left to restore then.
pub fn watch_terminate(_on_terminate: impl FnMut() + Send + 'static) -> io::Result<()> {
    Ok(())
}
