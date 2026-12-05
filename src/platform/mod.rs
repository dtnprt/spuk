//! Common interface for everything platform specific.
//!
//! Each platform provides:
//! - `Listener`, `Stream`: IPC between client and daemon
//! - `claim() -> Claim`, `connect(id)`, `disconnect(&Stream)`, `remove(id)`, `nesting()`
//! - `session_ids()`
//! - `spawn_daemon(rows, cols, name, command) -> name`, `detach_from_terminal()`
//! - `end_process(pid, force)`
//! - `default_shell()`, `foreground_command(pty)`, `working_directory(pid)`, `busy(pty, shell)`, `run_in_shell(line, environment)`
//! - `watch_resize(FnMut())`, `watch_terminate(FnMut())`
//! - `enable_ansi()`, `RawMode::enable()`, `input() -> impl Read`, `clean_output(bytes)`, `listed_program(program)`

/// Whether this process itself runs inside a session.
#[derive(Debug, PartialEq)]
pub enum Nesting {
    Outside,
    Inside(String),
    /// Inside a session of an older version that cannot switch.
    Outdated,
}

/// A claimed session number with its socket.
pub struct Claim {
    pub id: String,
    pub number: u32,
    pub listener: Listener,
}

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;
