//! Gemeinsame Schnittstelle für alles Plattformspezifische.
//!
//! Jede Plattform stellt bereit:
//! - `Listener`, `Stream`: IPC zwischen Client und Daemon
//! - `claim() -> Claim`, `connect(id)`, `disconnect(&Stream)`, `remove(id)`, `nesting()`
//! - `session_ids()`
//! - `spawn_daemon(rows, cols, name, command) -> name`, `detach_from_terminal()`
//! - `end_process(pid, force)`
//! - `default_shell()`, `foreground_command(pty)`
//! - `watch_resize(FnMut())`, `watch_terminate(FnMut())`

/// Ob dieser Prozess selbst in einer Session läuft.
#[derive(Debug, PartialEq)]
// Der Windows-Platzhalter erkennt noch keine Sessions.
#[cfg_attr(windows, allow(dead_code))]
pub enum Nesting {
    Outside,
    Inside(String),
    /// In einer Session einer älteren Version, die keinen Wechsel kennt.
    Outdated,
}

/// Eine belegte Sessionnummer samt Socket.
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
