//! Platzhalter bis Meilenstein 7.

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::time::Duration;

use anyhow::{Result, bail};
use portable_pty::MasterPty;

use super::{Claim, Wanted};

const UNSUPPORTED: &str = "Windows wird noch nicht unterstützt";

fn unsupported() -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, UNSUPPORTED)
}

pub struct Stream;

impl Stream {
    pub fn try_clone(&self) -> io::Result<Self> {
        Err(unsupported())
    }

    pub fn set_read_timeout(&self, _timeout: Option<Duration>) -> io::Result<()> {
        Err(unsupported())
    }
}

impl Read for Stream {
    fn read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
        Err(unsupported())
    }
}

impl Write for Stream {
    fn write(&mut self, _buffer: &[u8]) -> io::Result<usize> {
        Err(unsupported())
    }

    fn flush(&mut self) -> io::Result<()> {
        Err(unsupported())
    }
}

pub struct Listener;

impl Listener {
    pub fn incoming(&self) -> impl Iterator<Item = io::Result<Stream>> {
        std::iter::empty()
    }
}

pub fn connect(_name: &str) -> Result<Stream> {
    bail!(UNSUPPORTED)
}

pub fn disconnect(_stream: &Stream) {}

pub fn claim(_wanted: Wanted) -> Result<Claim> {
    bail!(UNSUPPORTED)
}

pub fn release_number(_number: u32) {}

pub fn remove(_name: &str) {}

pub fn session_names() -> Result<Vec<String>> {
    bail!(UNSUPPORTED)
}

pub fn spawn_daemon(
    _rows: u16,
    _cols: u16,
    _session: Option<&str>,
    _command: &[OsString],
) -> Result<String> {
    bail!(UNSUPPORTED)
}

pub fn detach_from_terminal() -> Result<()> {
    bail!(UNSUPPORTED)
}

pub fn end_process(_pid: u32, _force: bool) {}

pub fn foreground_command(_master: &dyn MasterPty) -> Option<(u32, String)> {
    None
}

pub fn default_shell() -> OsString {
    "powershell.exe".into()
}

pub fn watch_resize(_on_resize: impl FnMut() + Send + 'static) -> io::Result<()> {
    Err(unsupported())
}

pub fn watch_terminate(_on_terminate: impl FnMut() + Send + 'static) -> io::Result<()> {
    Err(unsupported())
}
