//! Keys: finding the prefix key in the input and reading input for the overlay.
//!
//! Programs may switch the terminal to the kitty keyboard protocol or to
//! `modifyOtherKeys` of xterm. Keys then arrive as escape sequences, which are
//! understood here as well.

/// The key that opens the menu: `Ctrl` with a character.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Prefix {
    /// What a terminal sends without an extended keyboard protocol.
    byte: u8,
    /// The character, as the extended protocols report it.
    code: u8,
}

impl Default for Prefix {
    /// `Ctrl+Space`.
    fn default() -> Self {
        Self {
            byte: 0,
            code: b' ',
        }
    }
}

impl Prefix {
    /// Reads `ctrl+space`, `ctrl+a` and the like. Combinations that terminals
    /// send as `Backspace`, `Tab`, `Enter` or `Esc` are refused.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.to_ascii_lowercase();
        let key = text.strip_prefix("ctrl+")?;
        if key == "space" {
            return Some(Self::default());
        }
        let &[code] = key.as_bytes() else {
            return None;
        };
        let allowed = matches!(code, b'a'..=b'z' | b'\\' | b']')
            && !matches!(code, b'h' | b'i' | b'j' | b'm');
        allowed.then_some(Self {
            byte: code & 0x1f,
            code,
        })
    }

    pub fn name(self) -> String {
        match self.code {
            b' ' => "Ctrl+Space".to_owned(),
            code => format!("Ctrl+{}", char::from(code.to_ascii_uppercase())),
        }
    }
}

/// Incomplete sequences longer than this are no keys.
const MAX_SEQUENCE: usize = 40;

const SHIFT: u32 = 1;
const CTRL: u32 = 4;
/// Caps Lock and Num Lock, which do not change what a key means here.
const LOCKS: u32 = 64 | 128;
/// The event type of a released key.
const RELEASE: u32 = 3;

/// A key reported as an escape sequence.
struct Encoded {
    code: u32,
    shifted: Option<u32>,
    /// The key at this place in the standard (US) layout.
    base: Option<u32>,
    /// Without the locks.
    modifiers: u32,
    released: bool,
}

/// The modifiers and whether the key was released: `modifiers[:event]`.
fn modifiers(field: Option<&str>) -> Option<(u32, bool)> {
    let mut parts = field.unwrap_or("").split(':');
    let value = match parts.next()? {
        "" => 1,
        value => value.parse::<u32>().ok()?,
    };
    let event = parts.next().and_then(|event| event.parse::<u32>().ok());
    Some((value.checked_sub(1)? & !LOCKS, event == Some(RELEASE)))
}

/// Reads `CSI code[:shifted[:base]] [; modifiers[:event] [; text]] u` and
/// `CSI 27 ; modifiers ; code ~`; `parameters` is what stands between `CSI` and
/// `last`.
fn encoded(parameters: &[u8], last: u8) -> Option<Encoded> {
    let mut fields = std::str::from_utf8(parameters).ok()?.split(';');
    let first = fields.next()?;
    match last {
        b'u' => {
            let mut codes = first.split(':');
            let code = codes.next()?.parse().ok()?;
            let shifted = codes.next().and_then(|c| c.parse().ok());
            let base = codes.next().and_then(|c| c.parse().ok());
            let (modifiers, released) = modifiers(fields.next())?;
            Some(Encoded {
                code,
                shifted,
                base,
                modifiers,
                released,
            })
        }
        b'~' if first == "27" => {
            let (modifiers, released) = modifiers(fields.next())?;
            Some(Encoded {
                code: fields.next()?.parse().ok()?,
                shifted: None,
                base: None,
                modifiers,
                released,
            })
        }
        _ => None,
    }
}

impl Encoded {
    fn is(&self, prefix: Prefix) -> bool {
        let wanted = u32::from(prefix.code);
        // With a non-Latin layout, `Ctrl` goes by the place of the key.
        let same = self.code == wanted
            || self.code == u32::from(prefix.code.to_ascii_uppercase())
            || (self.code > 127 && self.base == Some(wanted));
        !self.released && self.modifiers == CTRL && same
    }

    fn key(&self) -> Option<Key> {
        if self.released {
            return None;
        }
        let code = match (self.code, self.base) {
            (128.., Some(base)) if self.modifiers == CTRL => base,
            _ => self.code,
        };
        if self.modifiers == CTRL {
            let letter = char::from_u32(code)?.to_ascii_lowercase();
            return letter.is_ascii_lowercase().then_some(Key::Ctrl(letter));
        }
        if self.modifiers & !SHIFT != 0 {
            return None;
        }
        Some(match code {
            13 | 57414 => Key::Enter,
            27 => Key::Escape,
            8 | 127 => Key::Backspace,
            // The keypad.
            57399..=57408 => Key::Char(char::from_digit(code - 57399, 10)?),
            57417 => Key::Left,
            57418 => Key::Right,
            57419 => Key::Up,
            57420 => Key::Down,
            // Other keys without a character, such as `Ctrl` on its own.
            0..=31 | 57344..=63743 => return None,
            _ if self.modifiers == SHIFT => {
                let shifted = self.shifted.and_then(char::from_u32);
                Key::Char(shifted.or_else(|| Some(char::from_u32(code)?.to_ascii_uppercase()))?)
            }
            _ => Key::Char(char::from_u32(code)?),
        })
    }
}

/// The parameters and the last byte of the control sequence `bytes` start with,
/// and its length.
fn control(bytes: &[u8]) -> Option<(&[u8], u8, usize)> {
    let tail = bytes.strip_prefix(b"\x1b[")?;
    let end = tail.iter().position(|b| !(0x20..=0x3f).contains(b))?;
    (0x40..=0x7e)
        .contains(&tail[end])
        .then(|| (&tail[..end], tail[end], end + 3))
}

/// The length of the prefix key that `bytes` start with.
fn prefix_length(bytes: &[u8], prefix: Prefix) -> Option<usize> {
    if bytes.first() == Some(&prefix.byte) {
        return Some(1);
    }
    let (parameters, last, length) = control(bytes)?;
    encoded(parameters, last)?.is(prefix).then_some(length)
}

/// The input split at the prefix key.
#[derive(Debug, PartialEq)]
pub struct Split<'a> {
    pub before: &'a [u8],
    /// The key as it arrived, which is how the program in the session expects
    /// it.
    pub prefix: &'a [u8],
    pub after: &'a [u8],
}

/// Splits the input at the first prefix key.
pub fn split_prefix(bytes: &[u8], prefix: Prefix) -> Option<Split<'_>> {
    (0..bytes.len()).find_map(|at| {
        let end = at + prefix_length(&bytes[at..], prefix)?;
        Some(Split {
            before: &bytes[..at],
            prefix: &bytes[at..end],
            after: &bytes[end..],
        })
    })
}

/// How many bytes at the end may be the beginning of an encoded key whose rest
/// is still to come. `Esc` and `Esc [` are keys of their own unless the
/// terminal has `escape_encoded`.
pub fn incomplete(bytes: &[u8], escape_encoded: bool) -> usize {
    let Some(at) = bytes.iter().rposition(|byte| *byte == 0x1b) else {
        return 0;
    };
    let tail = &bytes[at..];
    let waiting = match tail {
        [_] | [_, b'['] => escape_encoded,
        [_, b'[', first, rest @ ..] => {
            first.is_ascii_digit()
                && rest
                    .iter()
                    .all(|b| b.is_ascii_digit() || matches!(b, b';' | b':'))
        }
        _ => false,
    };
    if waiting && tail.len() <= MAX_SEQUENCE {
        tail.len()
    } else {
        0
    }
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Key {
    Up,
    Down,
    /// `Ctrl` with the arrow.
    CtrlUp,
    CtrlDown,
    Left,
    Right,
    Enter,
    Escape,
    Backspace,
    Ctrl(char),
    Char(char),
}

/// Does `1;modifiers[:event]` of an arrow include `Ctrl`?
fn ctrl(parameters: &[u8]) -> bool {
    let text = String::from_utf8_lossy(parameters);
    text.split(';')
        .nth(1)
        .and_then(|modifiers| modifiers.split(':').next())
        .and_then(|modifiers| modifiers.parse::<u32>().ok())
        .is_some_and(|modifiers| modifiers.saturating_sub(1) & 4 != 0)
}

/// Reads the first key and returns the rest. Unknown sequences, such as mouse
/// reports, and released keys are skipped.
pub fn next_key(mut bytes: &[u8]) -> Option<(Key, &[u8])> {
    loop {
        let (&first, rest) = bytes.split_first()?;
        let key = match first {
            0x1b => match rest {
                [b'[' | b'O', tail @ ..] => {
                    let end = tail.iter().position(|b| (0x40..=0x7e).contains(b))?;
                    let (parameters, after) = (&tail[..end], &tail[end + 1..]);
                    // `CSI 1 ; modifiers : event A` for an arrow.
                    let released = parameters.ends_with(b":3");
                    let key = match tail[end] {
                        b'u' | b'~' => match encoded(parameters, tail[end]).and_then(|k| k.key()) {
                            Some(key) => key,
                            None => {
                                bytes = after;
                                continue;
                            }
                        },
                        b'A' | b'B' | b'C' | b'D' if released => {
                            bytes = after;
                            continue;
                        }
                        b'A' if ctrl(parameters) => Key::CtrlUp,
                        b'B' if ctrl(parameters) => Key::CtrlDown,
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

    fn ctrl_a() -> Prefix {
        Prefix::parse("ctrl+a").unwrap()
    }

    fn all(mut bytes: &[u8]) -> Vec<Key> {
        let mut keys = Vec::new();
        while let Some((key, rest)) = next_key(bytes) {
            keys.push(key);
            bytes = rest;
        }
        keys
    }

    fn split<'a>(before: &'a [u8], prefix: &'a [u8], after: &'a [u8]) -> Option<Split<'a>> {
        Some(Split {
            before,
            prefix,
            after,
        })
    }

    #[test]
    fn prefix_splits_the_input() {
        assert_eq!(split_prefix(b"ls", ctrl_a()), None);
        assert_eq!(
            split_prefix(b"x\x01d", ctrl_a()),
            split(b"x", b"\x01", b"d")
        );
        for prefix in [
            "\x1b[97;5u",
            "\x1b[97;69u",
            "\x1b[97;133u",
            "\x1b[97;197u",
            "\x1b[97;5:1u",
            "\x1b[97;5:2u",
            "\x1b[97::97;5u",
            "\x1b[1092::97;5u",
            "\x1b[27;5;97~",
            "\x1b[27;5;65~",
        ] {
            let input = format!("x\x1b[A{prefix}d");
            let expected = split(b"x\x1b[A", prefix.as_bytes(), b"d");
            assert_eq!(
                split_prefix(input.as_bytes(), ctrl_a()),
                expected,
                "{prefix:?}"
            );
        }
        // Released, other modifiers, other keys.
        for other in [
            "\x1b[97;5:3u",
            "\x1b[97u",
            "\x1b[97;6u",
            "\x1b[97;7u",
            "\x1b[98;5u",
            "\x1b[113::97;5u",
            "\x1b[27;3;97~",
            "\x1b[5~",
            "\x1b[?5u",
            "\x1b[>5u",
            "\x1b[97;5",
        ] {
            assert_eq!(split_prefix(other.as_bytes(), ctrl_a()), None, "{other:?}");
        }
    }

    #[test]
    fn ctrl_space_is_the_default() {
        let space = Prefix::default();
        for prefix in ["\0", "\x1b[32;5u", "\x1b[32;133u", "\x1b[27;5;32~"] {
            let input = format!("x\x01{prefix}d");
            let expected = split(b"x\x01", prefix.as_bytes(), b"d");
            assert_eq!(
                split_prefix(input.as_bytes(), space),
                expected,
                "{prefix:?}"
            );
        }
        for other in [" ", "\x01", "\x1b[32u", "\x1b[32;2u", "\x1b[32;5:3u"] {
            assert_eq!(split_prefix(other.as_bytes(), space), None, "{other:?}");
        }
    }

    #[test]
    fn encoded_keys() {
        assert_eq!(
            all(
                b"\x1b[100u\x1b[100;5u\x1b[107;129u\x1b[27u\x1b[13u\x1b[127u\x1b[1;129A\x1b[1;1:3B"
            ),
            [
                Key::Char('d'),
                Key::Ctrl('d'),
                Key::Char('k'),
                Key::Escape,
                Key::Enter,
                Key::Backspace,
                Key::Up
            ]
        );
        assert_eq!(
            all(b"\x1b[100;1:3u\x1b[57442;5u\x1b[121;2u\x1b[49:33;2u\x1b[57401u\x1b[27;5;110~\x1b[100;3u"),
            [
                Key::Char('Y'),
                Key::Char('!'),
                Key::Char('2'),
                Key::Ctrl('n')
            ]
        );
    }

    #[test]
    fn beginnings_of_sequences_are_recognised() {
        for (input, extended, length) in [
            ("ab", true, 0),
            ("ab\x1b", true, 1),
            ("ab\x1b", false, 0),
            ("\x1b[", true, 2),
            ("\x1b[", false, 0),
            ("x\x1b[97;5", false, 6),
            ("\x1b[27;5;97", false, 9),
            ("\x1b[97;5u", true, 0),
            ("\x1b[<0;3", true, 0),
            ("\x1bx", true, 0),
        ] {
            assert_eq!(incomplete(input.as_bytes(), extended), length, "{input:?}");
        }
    }

    #[test]
    fn keys() {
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

    #[test]
    fn ctrl_arrows_are_told_from_arrows() {
        assert_eq!(next_key(b"\x1b[1;5B"), Some((Key::CtrlDown, &b""[..])));
        assert_eq!(next_key(b"\x1b[1;5:1A"), Some((Key::CtrlUp, &b""[..])));
        assert_eq!(next_key(b"\x1b[1;2B"), Some((Key::Down, &b""[..])));
        assert_eq!(next_key(b"\x1b[A"), Some((Key::Up, &b""[..])));
    }
}
