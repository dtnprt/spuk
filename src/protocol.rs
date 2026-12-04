//! Nachrichten zwischen Client und Daemon: Typ (1 Byte), Länge (4 Byte,
//! Big Endian), Nutzdaten.

use std::io::{self, Read, Write};

const MAX_PAYLOAD: usize = 1 << 20;

#[derive(Debug, PartialEq)]
pub enum Message {
    /// Client will das Terminal der Session übernehmen.
    Attach {
        rows: u16,
        cols: u16,
    },
    /// Zusage des Daemons.
    Attached,
    /// Absage: Es ist schon ein Client verbunden.
    Busy,
    Input(Vec<u8>),
    Output(Vec<u8>),
    Resize {
        rows: u16,
        cols: u16,
    },
    /// Die Shell hat sich beendet.
    Exit(u8),
    /// Frage nach dem Zustand.
    Query,
    Status {
        attached: bool,
        /// Fehlt bei Sessions, die eine ältere Version gestartet hat.
        number: Option<u32>,
        /// Prozess, zu dem `command` gehört; 0, wenn unbekannt.
        pid: u32,
        command: String,
    },
    /// Bitte, den verbundenen Client zu trennen.
    Detach,
    /// Der Client wurde getrennt, oder der Auftrag dazu ist erledigt.
    Detached,
    /// Session beenden.
    Kill,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "ungültige Nachricht")
}

fn size(rows: u16, cols: u16) -> Vec<u8> {
    [rows.to_be_bytes(), cols.to_be_bytes()].concat()
}

impl Message {
    pub fn write(&self, to: &mut impl Write) -> io::Result<()> {
        let (kind, payload) = match self {
            Self::Attach { rows, cols } => (1, size(*rows, *cols)),
            Self::Attached => (2, Vec::new()),
            Self::Busy => (3, Vec::new()),
            Self::Input(bytes) => (4, bytes.clone()),
            Self::Output(bytes) => (5, bytes.clone()),
            Self::Resize { rows, cols } => (6, size(*rows, *cols)),
            Self::Exit(code) => (7, vec![*code]),
            Self::Query => (8, Vec::new()),
            Self::Status {
                attached,
                number,
                pid,
                command,
            } => (
                13,
                [
                    &[u8::from(*attached)][..],
                    &number.unwrap_or(u32::MAX).to_be_bytes(),
                    &pid.to_be_bytes(),
                    command.as_bytes(),
                ]
                .concat(),
            ),
            Self::Detach => (10, Vec::new()),
            Self::Detached => (11, Vec::new()),
            Self::Kill => (12, Vec::new()),
        };
        let length = u32::try_from(payload.len()).map_err(|_| invalid())?;
        let mut frame = vec![kind];
        frame.extend_from_slice(&length.to_be_bytes());
        frame.extend_from_slice(&payload);
        to.write_all(&frame)?;
        to.flush()
    }

    pub fn read(from: &mut impl Read) -> io::Result<Self> {
        let mut header = [0; 5];
        from.read_exact(&mut header)?;
        let length = u32::from_be_bytes([header[1], header[2], header[3], header[4]]) as usize;
        if length > MAX_PAYLOAD {
            return Err(invalid());
        }
        let mut payload = vec![0; length];
        from.read_exact(&mut payload)?;
        let size = || match payload[..] {
            [a, b, c, d] => Ok((u16::from_be_bytes([a, b]), u16::from_be_bytes([c, d]))),
            _ => Err(invalid()),
        };
        let byte = || payload.first().copied().ok_or_else(invalid);
        Ok(match header[0] {
            1 => size().map(|(rows, cols)| Self::Attach { rows, cols })?,
            2 => Self::Attached,
            3 => Self::Busy,
            4 => Self::Input(payload),
            5 => Self::Output(payload),
            6 => size().map(|(rows, cols)| Self::Resize { rows, cols })?,
            7 => Self::Exit(byte()?),
            8 => Self::Query,
            // Ältere Sessions melden weder Nummer noch PID.
            9 => Self::Status {
                attached: byte()? != 0,
                number: None,
                pid: 0,
                command: String::from_utf8_lossy(&payload[1..]).into_owned(),
            },
            10 => Self::Detach,
            11 => Self::Detached,
            12 => Self::Kill,
            13 => {
                let word = |at: usize| {
                    payload
                        .get(at..at + 4)
                        .and_then(|bytes| bytes.try_into().ok())
                        .map(u32::from_be_bytes)
                        .ok_or_else(invalid)
                };
                Self::Status {
                    attached: byte()? != 0,
                    number: Some(word(1)?).filter(|number| *number != u32::MAX),
                    pid: word(5)?,
                    command: String::from_utf8_lossy(&payload[9..]).into_owned(),
                }
            }
            _ => return Err(invalid()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hin_und_zurueck() {
        let messages = [
            Message::Attach {
                rows: 300,
                cols: 80,
            },
            Message::Input(b"ls\r".to_vec()),
            Message::Output(Vec::new()),
            Message::Exit(7),
            Message::Detach,
            Message::Detached,
            Message::Kill,
            Message::Status {
                attached: true,
                number: Some(3),
                pid: 4711,
                command: "vim ä".into(),
            },
        ];
        let mut buffer = Vec::new();
        for message in &messages {
            message.write(&mut buffer).unwrap();
        }
        let mut reader = buffer.as_slice();
        for message in messages {
            assert_eq!(Message::read(&mut reader).unwrap(), message);
        }
    }

    #[test]
    fn uebergrosse_laenge_wird_abgelehnt() {
        assert!(Message::read(&mut [4, 255, 255, 255, 255].as_slice()).is_err());
    }
}
