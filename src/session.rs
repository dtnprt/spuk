//! Finding and querying sessions and giving them orders.

use std::io;
use std::time::Duration;

use anyhow::{Context, Result, bail};

use crate::help;
use crate::platform::{self, Stream};
use crate::protocol::{Details, Message};

/// How many characters of a command a list shows.
const COMMAND_WIDTH: usize = 50;

#[derive(Debug, Clone, PartialEq)]
pub struct Info {
    /// Address of the session; with current versions the number.
    pub id: String,
    pub number: Option<u32>,
    pub name: String,
    pub pid: u32,
    pub attached: bool,
    pub command: String,
    /// Older versions support neither renaming nor repainting.
    pub outdated: bool,
    /// Missing for sessions started by an older version.
    pub details: Option<Details>,
}

impl Info {
    pub fn number_text(&self) -> String {
        self.number
            .map_or_else(|| "-".to_owned(), |number| number.to_string())
    }

    /// Does the session run another version than this one?
    pub fn old_version(&self) -> bool {
        self.details
            .as_ref()
            .is_none_or(|details| details.version != help::NUMBER)
    }

    /// What happened since somebody looked: `bell`, `output` or nothing.
    pub fn news(&self) -> Option<&'static str> {
        let details = self.details.as_ref().filter(|_| !self.attached)?;
        if details.bell {
            Some("bell")
        } else {
            details.output.then_some("output")
        }
    }

    /// How long the session has existed.
    pub fn age(&self) -> Option<String> {
        self.details.as_ref().map(|details| duration(details.age))
    }

    /// The working directory, with `~` for the home directory.
    pub fn directory(&self) -> Option<String> {
        let directory = &self.details.as_ref()?.directory;
        if directory.is_empty() {
            return None;
        }
        let path = std::path::Path::new(directory);
        let below = std::env::home_dir().and_then(|home| path.strip_prefix(home).ok());
        Some(match below {
            Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
            Some(rest) => format!("~/{}", rest.display()),
            None => directory.clone(),
        })
    }
}

/// Seconds in the largest unit that fits.
fn duration(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m", seconds / 60),
        3600..86400 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86400),
    }
}

/// Checks a name given by the user.
pub fn check_name(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > 64 || name.starts_with('-') {
        bail!("a name has 1 to 64 bytes and does not start with -");
    }
    if name.chars().any(char::is_control) {
        bail!("a name must not contain control characters");
    }
    if name.bytes().all(|byte| byte.is_ascii_digit()) {
        bail!("plain numbers are reserved for session numbers");
    }
    Ok(())
}

/// All reachable sessions, sorted by number.
pub fn all() -> Result<Vec<Info>> {
    let mut sessions: Vec<Info> = platform::session_ids()?
        .into_iter()
        .filter_map(query)
        .map(|mut session| {
            session.details = inspect(&session.id);
            session
        })
        .collect();
    sessions.sort_by_key(|session| session.number.unwrap_or(u32::MAX));
    Ok(sessions)
}

pub fn open(id: &str) -> Result<Stream> {
    platform::connect(id).with_context(|| format!("cannot reach session {id}"))
}

fn request(id: &str, message: &Message) -> Result<(Stream, io::Result<Message>)> {
    let mut stream = open(id)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    message.write(&mut stream)?;
    let reply = Message::read(&mut stream);
    Ok((stream, reply))
}

pub fn query(id: String) -> Option<Info> {
    let mut stream = platform::connect(&id).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(1))).ok()?;
    Message::Query.write(&mut stream).ok()?;
    match Message::read(&mut stream) {
        Ok(Message::Status {
            attached,
            number,
            name,
            pid,
            command,
        }) => Some(Info {
            number: number.or_else(|| id.parse().ok()),
            outdated: name.is_none(),
            name: name.unwrap_or_else(|| id.clone()),
            id,
            pid,
            attached,
            command,
            details: None,
        }),
        _ => None,
    }
}

pub fn inspect(id: &str) -> Option<Details> {
    match request(id, &Message::Inspect).ok()?.1 {
        Ok(Message::Details(details)) => Some(details),
        _ => None,
    }
}

/// Reads the answer to an order that only newer sessions understand.
fn answer(reply: io::Result<Message>) -> Result<Message> {
    match reply {
        Ok(Message::Failed(reason)) => bail!(reason),
        Ok(message) => Ok(message),
        Err(_) => bail!("the session cannot do this (older version?)"),
    }
}

fn order(id: &str, message: &Message) -> Result<()> {
    match answer(request(id, message)?.1)? {
        Message::Done => Ok(()),
        _ => bail!("unexpected reply from the session"),
    }
}

/// Types into the session.
pub fn stuff(id: &str, input: &[u8]) -> Result<()> {
    for piece in input.chunks(64 * 1024) {
        order(id, &Message::Stuff(piece.to_vec()))?;
    }
    Ok(())
}

/// The screen as text.
pub fn hardcopy(id: &str, scrollback: bool) -> Result<Vec<u8>> {
    let (mut stream, mut reply) = request(id, &Message::Hardcopy { scrollback })?;
    let mut text = Vec::new();
    loop {
        match answer(reply)? {
            Message::Text(piece) => text.extend(piece),
            Message::Done => return Ok(text),
            _ => bail!("unexpected reply from the session"),
        }
        reply = Message::read(&mut stream);
    }
}

/// Starts writing the output into the file, or stops with an empty path.
pub fn log(id: &str, path: &str) -> Result<()> {
    order(id, &Message::Log(path.to_owned()))
}

/// Detaches the client. Returns `false` if none was attached.
pub fn detach(id: &str) -> Result<bool> {
    Ok(request(id, &Message::Detach)?.1? == Message::Detached)
}

/// Sends the client of session `from` to session `to`. Returns `false` if
/// nobody is attached there.
pub fn switch_client(from: &str, to: &str, fresh: bool) -> Result<bool> {
    let message = Message::Switch {
        id: to.to_owned(),
        fresh,
    };
    Ok(request(from, &message)?.1? == message)
}

/// Ends the session and waits until it is gone.
pub fn kill(id: &str) -> Result<()> {
    // The daemon closes the connection by exiting. Windows reports that as a
    // reset.
    match request(id, &Message::Kill)?.1 {
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::UnexpectedEof | io::ErrorKind::ConnectionReset
            ) =>
        {
            Ok(())
        }
        _ => bail!("the session does not respond"),
    }
}

pub fn rename(id: &str, name: &str) -> Result<()> {
    check_name(name)?;
    match request(id, &Message::Rename(name.to_owned()))?.1 {
        Ok(Message::Status { .. }) => Ok(()),
        _ => bail!("the session cannot be renamed (older version?)"),
    }
}

/// Turns a command into a short line without control characters.
pub fn shorten(command: &str) -> String {
    let clean: String = command
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if clean.chars().count() <= COMMAND_WIDTH {
        return clean;
    }
    let start: String = clean.chars().take(COMMAND_WIDTH - 1).collect();
    format!("{start}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_shortened() {
        assert_eq!(shorten("vim a\nb\x1b"), "vim a b ");
        let long = shorten(&"ä".repeat(80));
        assert_eq!(long.chars().count(), COMMAND_WIDTH);
        assert!(long.ends_with('…'));
    }

    #[test]
    fn durations() {
        let shown: Vec<String> = [0, 59, 60, 3599, 3600, 90_000].map(duration).into();
        assert_eq!(shown, ["0s", "59s", "1m", "59m", "1h", "1d"]);
    }

    #[test]
    fn names() {
        assert!(check_name("my build/2").is_ok());
        for bad in ["", "-x", "12", "a\x1bb"] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
    }
}
