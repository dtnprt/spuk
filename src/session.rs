//! Sessions finden, abfragen und beauftragen.

use std::io;
use std::time::Duration;

use anyhow::{Context, Result, bail};

use crate::platform::{self, Stream};
use crate::protocol::Message;

/// So viele Zeichen eines Befehls zeigt eine Liste.
const COMMAND_WIDTH: usize = 50;

#[derive(Debug, Clone, PartialEq)]
pub struct Info {
    /// Adresse der Session; bei aktuellen Versionen die Nummer.
    pub id: String,
    pub number: Option<u32>,
    pub name: String,
    pub pid: u32,
    pub attached: bool,
    pub command: String,
    /// Ältere Versionen kennen weder Umbenennen noch Neuzeichnen.
    pub outdated: bool,
}

impl Info {
    pub fn number_text(&self) -> String {
        self.number
            .map_or_else(|| "-".to_owned(), |number| number.to_string())
    }
}

/// Prüft einen vom Benutzer vergebenen Namen.
pub fn check_name(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > 64 || name.starts_with('-') {
        bail!("ein Name hat 1 bis 64 Bytes und beginnt nicht mit -");
    }
    if name.chars().any(char::is_control) {
        bail!("ein Name enthält keine Steuerzeichen");
    }
    if name.bytes().all(|byte| byte.is_ascii_digit()) {
        bail!("reine Zahlen sind als Name den Sessionnummern vorbehalten");
    }
    Ok(())
}

/// Alle erreichbaren Sessions, nach Nummer sortiert.
pub fn all() -> Result<Vec<Info>> {
    let mut sessions: Vec<Info> = platform::session_ids()?
        .into_iter()
        .filter_map(query)
        .collect();
    sessions.sort_by_key(|session| session.number.unwrap_or(u32::MAX));
    Ok(sessions)
}

pub fn open(id: &str) -> Result<Stream> {
    platform::connect(id).with_context(|| format!("Session {id} nicht erreichbar"))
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

/// Trennt den verbundenen Client. Liefert `false`, wenn keiner verbunden war.
pub fn detach(id: &str) -> Result<bool> {
    Ok(request(id, &Message::Detach)?.1? == Message::Detached)
}

/// Schickt den Client der Session `from` zur Session `to`. Liefert `false`,
/// wenn dort niemand verbunden ist.
pub fn switch_client(from: &str, to: &str, fresh: bool) -> Result<bool> {
    let message = Message::Switch {
        id: to.to_owned(),
        fresh,
    };
    Ok(request(from, &message)?.1? == message)
}

/// Beendet die Session und wartet, bis sie weg ist.
pub fn kill(id: &str) -> Result<()> {
    // Der Daemon schließt die Verbindung, indem er endet.
    match request(id, &Message::Kill)?.1 {
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(()),
        _ => bail!("die Session reagiert nicht"),
    }
}

pub fn rename(id: &str, name: &str) -> Result<()> {
    check_name(name)?;
    match request(id, &Message::Rename(name.to_owned()))?.1 {
        Ok(Message::Status { .. }) => Ok(()),
        _ => bail!("die Session lässt sich nicht umbenennen (ältere Version?)"),
    }
}

/// Macht aus einem Befehl eine kurze Zeile ohne Steuerzeichen.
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
    fn befehle_werden_gekuerzt() {
        assert_eq!(shorten("vim a\nb\x1b"), "vim a b ");
        let long = shorten(&"ä".repeat(80));
        assert_eq!(long.chars().count(), COMMAND_WIDTH);
        assert!(long.ends_with('…'));
    }

    #[test]
    fn namen() {
        assert!(check_name("mein bau/2").is_ok());
        for bad in ["", "-x", "12", "a\x1bb"] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
    }
}
