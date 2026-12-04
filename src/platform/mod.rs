//! Gemeinsame Schnittstelle für alles Plattformspezifische.
//!
//! Jede Plattform stellt bereit:
//! - `Listener`, `Stream`: IPC zwischen Client und Daemon
//! - `claim(Wanted) -> Claim`, `release_number(n)`, `connect(name)`, `disconnect(&Stream)`, `remove(name)`
//! - `session_names()`
//! - `spawn_daemon(rows, cols, name, command) -> name`, `detach_from_terminal()`
//! - `end_process(pid, force)`
//! - `default_shell()`, `foreground_command(pty)`
//! - `watch_resize(FnMut())`, `watch_terminate(FnMut())`

/// Wie eine neue Session heißen soll.
// Der Windows-Platzhalter wertet die Felder noch nicht aus.
#[cfg_attr(windows, allow(dead_code))]
pub enum Wanted {
    /// Wie ihre Nummer.
    Numbered,
    /// Genau so.
    Exact(String),
    /// So, bei Belegung mit angehängter Zahl.
    Like(String),
}

/// Belegter Name samt Nummer.
pub struct Claim {
    pub name: String,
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
