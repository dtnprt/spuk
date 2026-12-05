//! Messages between client and daemon: type (1 byte), length (4 bytes, big
//! endian), payload.

use std::io::{self, Read, Write};

const MAX_PAYLOAD: usize = 1 << 20;

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// The client wants to take over the terminal of the session.
    Attach {
        rows: u16,
        cols: u16,
    },
    /// The daemon agrees.
    Attached,
    /// Refused: a client is already attached.
    Busy,
    Input(Vec<u8>),
    Output(Vec<u8>),
    Resize {
        rows: u16,
        cols: u16,
    },
    /// The shell has exited.
    Exit(u8),
    /// Question about the state.
    Query,
    Status {
        attached: bool,
        /// Missing for sessions started by an older version.
        number: Option<u32>,
        /// Also missing for older versions.
        name: Option<String>,
        /// Process `command` belongs to; 0 if unknown.
        pid: u32,
        command: String,
    },
    /// Request to detach the attached client.
    Detach,
    /// The client was detached, or the order to do so is done.
    Detached,
    /// End the session.
    Kill,
    /// Send the visible screen again.
    Redraw,
    /// The answer to that.
    Screen(Vec<u8>),
    Rename(String),
    /// Send the attached client to another session; `fresh` is one that was just
    /// created.
    Switch {
        id: String,
        fresh: bool,
    },
    /// Question about everything `Status` does not tell. Older versions close
    /// the connection instead of answering.
    Inspect,
    Details(Details),
    /// Input from outside, without attaching.
    Stuff(Vec<u8>),
    /// Request for the screen as plain text, optionally with the scrollback.
    Hardcopy {
        scrollback: bool,
    },
    /// A piece of that text; `Done` follows the last one.
    Text(Vec<u8>),
    /// Write all further output into this file; an empty path stops that.
    Log(String),
    Done,
    Failed(String),
    /// The client wants to look on without taking over.
    Watch,
}

/// The state of a session beyond what `Status` carries.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Details {
    pub version: String,
    /// Seconds since the session was started.
    pub age: u64,
    /// Milliseconds since the last output.
    pub idle: u64,
    /// Output or a bell since the last client left.
    pub output: bool,
    pub bell: bool,
    pub watchers: u32,
    /// Working directory in the foreground; empty if unknown.
    pub directory: String,
}

impl Details {
    fn encode(&self) -> Vec<u8> {
        let version = self.version.as_bytes();
        let version = &version[..version.len().min(255)];
        [
            &[u8::from(self.output) | u8::from(self.bell) << 1][..],
            &self.age.to_be_bytes(),
            &self.idle.to_be_bytes(),
            &self.watchers.to_be_bytes(),
            &[version.len() as u8],
            version,
            self.directory.as_bytes(),
        ]
        .concat()
    }

    fn decode(payload: &[u8]) -> Option<Self> {
        let number = |at: usize| {
            Some(u64::from_be_bytes(
                payload.get(at..at + 8)?.try_into().ok()?,
            ))
        };
        let flags = *payload.first()?;
        let watchers = u32::from_be_bytes(payload.get(17..21)?.try_into().ok()?);
        let end = 22 + usize::from(*payload.get(21)?);
        Some(Self {
            output: flags & 1 != 0,
            bell: flags & 2 != 0,
            age: number(1)?,
            idle: number(9)?,
            watchers,
            version: String::from_utf8_lossy(payload.get(22..end)?).into_owned(),
            directory: String::from_utf8_lossy(payload.get(end..)?).into_owned(),
        })
    }
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid message")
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
                name,
                pid,
                command,
            } => {
                let name = name.as_deref().unwrap_or_default().as_bytes();
                let length = u16::try_from(name.len()).map_err(|_| invalid())?;
                (
                    14,
                    [
                        &[u8::from(*attached)][..],
                        &number.unwrap_or(u32::MAX).to_be_bytes(),
                        &pid.to_be_bytes(),
                        &length.to_be_bytes(),
                        name,
                        command.as_bytes(),
                    ]
                    .concat(),
                )
            }
            Self::Detach => (10, Vec::new()),
            Self::Detached => (11, Vec::new()),
            Self::Kill => (12, Vec::new()),
            Self::Redraw => (15, Vec::new()),
            Self::Screen(bytes) => (18, bytes.clone()),
            Self::Rename(name) => (16, name.as_bytes().to_vec()),
            Self::Switch { id, fresh } => (17, [&[u8::from(*fresh)], id.as_bytes()].concat()),
            Self::Inspect => (19, Vec::new()),
            Self::Details(details) => (20, details.encode()),
            Self::Stuff(bytes) => (21, bytes.clone()),
            Self::Hardcopy { scrollback } => (22, vec![u8::from(*scrollback)]),
            Self::Text(bytes) => (23, bytes.clone()),
            Self::Log(path) => (24, path.as_bytes().to_vec()),
            Self::Done => (25, Vec::new()),
            Self::Failed(reason) => (26, reason.as_bytes().to_vec()),
            Self::Watch => (27, Vec::new()),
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
            // Older sessions report less: 9 without number and PID, 13 without name.
            9 => Self::Status {
                attached: byte()? != 0,
                number: None,
                name: None,
                pid: 0,
                command: String::from_utf8_lossy(&payload[1..]).into_owned(),
            },
            10 => Self::Detach,
            11 => Self::Detached,
            12 => Self::Kill,
            kind @ (13 | 14) => {
                let bytes =
                    |at: usize, count: usize| payload.get(at..at + count).ok_or_else(invalid);
                let word = |at| {
                    bytes(at, 4)
                        .and_then(|b| b.try_into().map_err(|_| invalid()))
                        .map(u32::from_be_bytes)
                };
                let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
                let (name, rest) = if kind == 14 {
                    let length = bytes(9, 2)?;
                    let length = usize::from(u16::from_be_bytes([length[0], length[1]]));
                    (Some(text(bytes(11, length)?)), 11 + length)
                } else {
                    (None, 9)
                };
                Self::Status {
                    attached: byte()? != 0,
                    number: Some(word(1)?).filter(|number| *number != u32::MAX),
                    name,
                    pid: word(5)?,
                    command: text(payload.get(rest..).ok_or_else(invalid)?),
                }
            }
            15 => Self::Redraw,
            18 => Self::Screen(payload),
            16 => Self::Rename(String::from_utf8_lossy(&payload).into_owned()),
            17 => Self::Switch {
                fresh: byte()? != 0,
                id: String::from_utf8_lossy(&payload[1..]).into_owned(),
            },
            19 => Self::Inspect,
            20 => Self::Details(Details::decode(&payload).ok_or_else(invalid)?),
            21 => Self::Stuff(payload),
            22 => Self::Hardcopy {
                scrollback: byte()? != 0,
            },
            23 => Self::Text(payload),
            24 => Self::Log(String::from_utf8_lossy(&payload).into_owned()),
            25 => Self::Done,
            26 => Self::Failed(String::from_utf8_lossy(&payload).into_owned()),
            27 => Self::Watch,
            _ => return Err(invalid()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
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
            Message::Switch {
                id: "12".into(),
                fresh: true,
            },
            Message::Status {
                attached: true,
                number: Some(3),
                name: Some("bäu".into()),
                pid: 4711,
                command: "vim ä".into(),
            },
            Message::Inspect,
            Message::Details(Details {
                version: "1.0".into(),
                age: 5,
                idle: 70_000,
                output: false,
                bell: true,
                watchers: 2,
                directory: "/tmp/ä b".into(),
            }),
            Message::Stuff(b"ls\r".to_vec()),
            Message::Hardcopy { scrollback: true },
            Message::Text(b"x".to_vec()),
            Message::Log("/tmp/log".into()),
            Message::Done,
            Message::Failed("no".into()),
            Message::Watch,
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
    fn oversized_length_is_rejected() {
        assert!(Message::read(&mut [4, 255, 255, 255, 255].as_slice()).is_err());
    }
}
