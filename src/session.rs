//! Finding and querying sessions and giving them orders.

use std::io;
use std::time::Duration;

use anyhow::{Context, Result, bail};

use crate::platform::{self, Stream};
use crate::protocol::Message;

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
}

impl Info {
    pub fn number_text(&self) -> String {
        self.number
            .map_or_else(|| "-".to_owned(), |number| number.to_string())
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
        }),
        _ => None,
    }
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
    fn names() {
        assert!(check_name("my build/2").is_ok());
        for bad in ["", "-x", "12", "a\x1bb"] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
    }
}
