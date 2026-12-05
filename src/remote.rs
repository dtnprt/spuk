//! The orders of `-X`: operating a session from outside.

use std::ffi::OsStr;
use std::io::{self, Write};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

use crate::cli::{Order, Until};
use crate::client;
use crate::session::{self, Info};

const PAUSE: Duration = Duration::from_millis(100);

/// Turns the notation of `stuff` into the bytes a keyboard would send: `\n` and
/// `\r` for `Enter`, `\t`, `\e`, `\\`, `\xHH`, and `^C` for `Ctrl+C`.
fn typed(text: &str) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n' | 'r') => out.push(b'\r'),
                Some('t') => out.push(b'\t'),
                Some('e') => out.push(0x1b),
                Some(c @ ('\\' | '^')) => out.push(c as u8),
                Some('x') => {
                    let digits: String = chars.by_ref().take(2).collect();
                    let byte = u8::from_str_radix(&digits, 16)
                        .ok()
                        .filter(|_| digits.len() == 2);
                    out.push(byte.with_context(|| format!("not a byte: \\x{digits}"))?);
                }
                other => bail!(
                    "unknown escape \\{}; a backslash is written \\\\",
                    other.map(String::from).unwrap_or_default()
                ),
            },
            '^' => match chars.next() {
                Some(c @ ('@'..='_' | 'a'..='z')) => out.push(c as u8 & 0x1f),
                Some('?') => out.push(0x7f),
                _ => bail!("^ stands before a letter; the character itself is written \\^"),
            },
            c => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    Ok(out)
}

fn hardcopy(target: &Info, scrollback: bool, file: Option<&OsStr>) -> Result<()> {
    let text = session::hardcopy(&target.id, scrollback)?;
    match file {
        Some(file) => std::fs::write(file, text)
            .with_context(|| format!("cannot write {}", file.to_string_lossy()))?,
        None => match io::stdout().write_all(&text) {
            Err(error) if error.kind() != io::ErrorKind::BrokenPipe => return Err(error.into()),
            _ => {}
        },
    }
    Ok(())
}

fn wait(target: &Info, until: &Until, timeout: Option<u64>) -> Result<u8> {
    let start = Instant::now();
    loop {
        let alive = session::query(target.id.clone()).is_some();
        let met = match until {
            Until::End => !alive,
            _ if !alive => bail!("session {} ended", target.name),
            Until::Text(text) => {
                let screen = session::hardcopy(&target.id, true)?;
                String::from_utf8_lossy(&screen).contains(text)
            }
            Until::Quiet(seconds) => {
                // The quiet has to fall into the time of waiting: right after
                // typing nothing may have happened yet.
                let wanted = Duration::from_secs(*seconds);
                let details = session::inspect(&target.id)
                    .context("the session cannot do this (older version?)")?;
                start.elapsed() >= wanted && Duration::from_millis(details.idle) >= wanted
            }
        };
        if met {
            return Ok(0);
        }
        if timeout.is_some_and(|seconds| start.elapsed() >= Duration::from_secs(seconds)) {
            eprintln!("spuk: timed out");
            return Ok(1);
        }
        thread::sleep(PAUSE);
    }
}

pub fn run(wanted: &str, order: Order) -> Result<u8> {
    match order {
        Order::Quit => return client::quit(wanted),
        Order::Detach => return client::detach(wanted, false),
        _ => {}
    }
    // A mistake in the text shows before anything is chosen.
    let input = match &order {
        Order::Stuff(text) => typed(text)?,
        _ => Vec::new(),
    };
    let target = match client::select(wanted) {
        Ok(Some(target)) => target,
        Ok(None) => return Ok(1),
        // A short command may have ended before anybody waits for it. Asking
        // only after the failure leaves no gap in which it could end.
        Err(_)
            if matches!(
                order,
                Order::Wait {
                    until: Until::End,
                    ..
                }
            ) && !client::exists(wanted) =>
        {
            eprintln!("spuk: no session {wanted}, nothing to wait for");
            return Ok(0);
        }
        Err(error) => return Err(error),
    };
    match order {
        Order::Quit | Order::Detach => {}
        Order::Stuff(_) => session::stuff(&target.id, &input)?,
        Order::Hardcopy { scrollback, file } => hardcopy(&target, scrollback, file.as_deref())?,
        Order::Wait { until, timeout } => return wait(&target, &until, timeout),
        Order::Rename(name) => session::rename(&target.id, &name)?,
        Order::Log(file) => {
            // The session has a working directory of its own.
            let path = match file {
                Some(file) => std::path::absolute(file)?
                    .into_os_string()
                    .into_string()
                    .ok()
                    .context("the file name is not valid Unicode")?,
                None => String::new(),
            };
            session::log(&target.id, &path)?;
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notation_of_stuff() {
        assert_eq!(
            typed("ls ä\\n\\t\\e[A\\\\\\^^C^[^?\\x00").unwrap(),
            "ls ä\r\t\x1b[A\\^\x03\x1b\x7f\0".as_bytes()
        );
        for wrong in ["\\q", "\\", "^", "^1", "\\x4", "\\xzz"] {
            assert!(typed(wrong).is_err(), "{wrong:?}");
        }
    }
}
