//! Looking on: the output of a session without taking it over.

use std::io::{self, Read};
use std::sync::mpsc;
use std::thread;

use anyhow::{Result, bail};

use crate::client::{self, make_room, show};
use crate::keys::{Key, Prefix, next_key, split_prefix};
use crate::platform;
use crate::protocol::Message;
use crate::session;
use crate::terminal::Modes;
use crate::title::Title;

enum Event {
    Input(Vec<u8>),
    Server(Option<Message>),
    Terminate,
}

/// Exactly one key and nothing else: answers of the terminal to questions of
/// the program arrive as input too and must not count.
fn single(bytes: &[u8]) -> Option<Key> {
    let (key, rest) = next_key(bytes)?;
    next_key(rest).is_none().then_some(key)
}

/// Does this input end watching? `q`, `Ctrl+C`, or the prefix key and `d`.
fn leaves(bytes: &[u8], prefix: Prefix, after_prefix: &mut bool) -> bool {
    if let Some(split) = split_prefix(bytes, prefix) {
        *after_prefix = true;
        return matches!(single(split.after), Some(Key::Char('d' | 'q')));
    }
    let key = single(bytes);
    let before = std::mem::replace(after_prefix, false);
    matches!(key, Some(Key::Char('q') | Key::Ctrl('c'))) || before && key == Some(Key::Char('d'))
}

pub fn watch(wanted: Option<String>, prefix: Prefix) -> Result<u8> {
    client::require_terminal()?;
    let target = match &wanted {
        Some(wanted) => client::select_abbreviated(wanted)?,
        None => client::choose(session::all()?)?,
    };
    let Some(target) = target else {
        if wanted.is_none() && session::all()?.is_empty() {
            bail!("no sessions");
        }
        return Ok(1);
    };
    if client::is_surrounding(&target.id)? {
        bail!("a session cannot watch itself");
    }
    let mut stream = session::open(&target.id)?;
    Message::Watch.write(&mut stream)?;
    if !matches!(Message::read(&mut stream), Ok(Message::Attached)) {
        bail!("the session cannot be watched (older version?)");
    }

    let (events, receiver) = mpsc::sync_channel(64);
    let raw = platform::RawMode::enable()?;
    let terminating = events.clone();
    platform::watch_terminate(move || {
        let _ = terminating.send(Event::Terminate);
    })?;
    let mut reader = stream.try_clone()?;
    let output = events.clone();
    thread::spawn(move || {
        loop {
            let message = Message::read(&mut reader).ok();
            let lost = message.is_none();
            if output.send(Event::Server(message)).is_err() || lost {
                break;
            }
        }
    });
    thread::spawn(move || {
        let mut stdin = platform::input();
        let mut buffer = [0; 256];
        while let Ok(n @ 1..) = stdin.read(&mut buffer) {
            if events.send(Event::Input(buffer[..n].to_vec())).is_err() {
                break;
            }
        }
    });

    let konsole = std::env::var_os("KONSOLE_VERSION").is_some();
    let mut title = Title::new(target.number, &format!("{} (watching)", target.name));
    let mut modes = Modes::new();
    show(&Title::start(konsole))?;
    show(&title.show())?;
    make_room()?;
    let mut after_prefix = false;
    let ended = loop {
        match receiver.recv()? {
            Event::Input(bytes) if leaves(&bytes, prefix, &mut after_prefix) => break false,
            Event::Input(_) => {}
            Event::Server(Some(Message::Output(bytes))) => {
                modes.process(&bytes);
                show(&title.output(&bytes))?;
            }
            Event::Server(Some(Message::Exit(_)) | None) => break true,
            Event::Server(Some(_)) => {}
            Event::Terminate => break false,
        }
    };
    platform::disconnect(&stream);
    show(&modes.reset())?;
    show(&Title::finish(konsole))?;
    drop(raw);
    let name = &target.name;
    if ended {
        println!("\n[spuk: session {name} ended]");
    } else {
        println!("\n[spuk: stopped watching session {name}]");
    }
    io::Write::flush(&mut io::stdout())?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_that_end_watching() {
        let prefix = Prefix::default();
        let ends = |inputs: &[&[u8]]| {
            let mut after = false;
            inputs.iter().any(|bytes| leaves(bytes, prefix, &mut after))
        };
        assert!(ends(&[b"q"]));
        assert!(ends(&[b"\x03"]));
        assert!(ends(&[b"\x1b[113u"]));
        assert!(ends(&[b"\0d"]));
        assert!(ends(&[b"\0", b"d"]));
        assert!(!ends(&[b"d", b"x", b"\0", b"x", b"d"]));
        // Answers of the terminal.
        assert!(!ends(&[b"\x1b[?62;4c", b"\x1bP>|q term\x1b\\"]));
    }
}
