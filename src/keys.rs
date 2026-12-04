//! Tasten: `Ctrl+A` in den Eingaben finden und Eingaben für das Overlay lesen.

pub const PREFIX: u8 = 0x01;

/// Teilt Eingaben am ersten `Ctrl+A`: was an die Shell geht und, falls das
/// Overlay aufgehen soll, was danach schon getippt wurde.
pub fn split_prefix(bytes: &[u8]) -> (&[u8], Option<&[u8]>) {
    match bytes.iter().position(|byte| *byte == PREFIX) {
        Some(at) => (&bytes[..at], Some(&bytes[at + 1..])),
        None => (bytes, None),
    }
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Escape,
    Backspace,
    Ctrl(char),
    Char(char),
}

/// Liest die erste Taste und liefert den Rest. Unbekannte Sequenzen, etwa
/// Mausmeldungen, werden übersprungen.
pub fn next_key(mut bytes: &[u8]) -> Option<(Key, &[u8])> {
    loop {
        let (&first, rest) = bytes.split_first()?;
        let key = match first {
            0x1b => match rest {
                [b'[' | b'O', tail @ ..] => {
                    let end = tail.iter().position(|b| (0x40..=0x7e).contains(b))?;
                    let (parameters, after) = (&tail[..end], &tail[end + 1..]);
                    let key = match tail[end] {
                        b'A' => Key::Up,
                        b'B' => Key::Down,
                        b'C' => Key::Right,
                        b'D' => Key::Left,
                        b'M' if parameters.is_empty() => {
                            bytes = after.get(3..).unwrap_or_default();
                            continue;
                        }
                        _ => {
                            bytes = after;
                            continue;
                        }
                    };
                    return Some((key, after));
                }
                _ => Key::Escape,
            },
            b'\r' | b'\n' => Key::Enter,
            0x08 | 0x7f => Key::Backspace,
            1..=26 => Key::Ctrl(char::from(b'a' + first - 1)),
            0..=31 => {
                bytes = rest;
                continue;
            }
            _ => {
                let length = match first {
                    0xc0..=0xdf => 2,
                    0xe0..=0xef => 3,
                    0xf0..=0xf7 => 4,
                    _ => 1,
                }
                .min(bytes.len());
                let (head, after) = bytes.split_at(length);
                match std::str::from_utf8(head)
                    .ok()
                    .and_then(|s| s.chars().next())
                {
                    Some(c) => return Some((Key::Char(c), after)),
                    None => {
                        bytes = after;
                        continue;
                    }
                }
            }
        };
        return Some((key, rest));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(mut bytes: &[u8]) -> Vec<Key> {
        let mut keys = Vec::new();
        while let Some((key, rest)) = next_key(bytes) {
            keys.push(key);
            bytes = rest;
        }
        keys
    }

    #[test]
    fn prefix_teilt_die_eingabe() {
        assert_eq!(split_prefix(b"ls"), (&b"ls"[..], None));
        assert_eq!(split_prefix(b"x\x01d"), (&b"x"[..], Some(&b"d"[..])));
    }

    #[test]
    fn tasten() {
        assert_eq!(
            all("\x1b[A\x1bOB\x1b[C\x1b[D\rä\x04\x7f".as_bytes()),
            [
                Key::Up,
                Key::Down,
                Key::Right,
                Key::Left,
                Key::Enter,
                Key::Char('ä'),
                Key::Ctrl('d'),
                Key::Backspace
            ]
        );
        assert_eq!(all(b"\x1b"), [Key::Escape]);
        assert_eq!(all(b"\x1b[<0;3;4M\x1b[M !!x"), [Key::Char('x')]);
    }
}
