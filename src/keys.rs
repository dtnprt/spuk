//! Wertet `Ctrl+A` in den Eingaben aus.

const PREFIX: u8 = 0x01;
const CTRL_D: u8 = 0x04;
const CTRL_K: u8 = 0x0b;

#[derive(Debug, PartialEq)]
pub enum Action {
    /// An die Shell weiterreichen.
    Forward(Vec<u8>),
    Detach,
    /// Rückfrage zum Killen stellen.
    AskKill,
    Kill,
    /// Rückfrage verneint.
    KeepAlive,
}

#[derive(Default, Clone, Copy)]
enum State {
    #[default]
    Normal,
    Prefix,
    Confirm,
}

#[derive(Default)]
pub struct Keys {
    state: State,
}

impl Keys {
    pub fn input(&mut self, bytes: &[u8]) -> Vec<Action> {
        let mut actions = Vec::new();
        let mut forward = Vec::new();
        let flush = |forward: &mut Vec<u8>, actions: &mut Vec<Action>| {
            if !forward.is_empty() {
                actions.push(Action::Forward(std::mem::take(forward)));
            }
        };
        for &byte in bytes {
            match self.state {
                State::Normal if byte == PREFIX => self.state = State::Prefix,
                State::Normal => forward.push(byte),
                State::Prefix => {
                    self.state = State::Normal;
                    match byte {
                        b'd' | CTRL_D => {
                            flush(&mut forward, &mut actions);
                            actions.push(Action::Detach);
                            return actions;
                        }
                        b'k' | CTRL_K => {
                            flush(&mut forward, &mut actions);
                            actions.push(Action::AskKill);
                            self.state = State::Confirm;
                            // Vorab Getipptes darf die Frage nicht beantworten.
                            return actions;
                        }
                        b'a' => forward.push(PREFIX),
                        // Unbelegte Tasten werden wie bei screen verschluckt.
                        _ => {}
                    }
                }
                State::Confirm => {
                    self.state = State::Normal;
                    actions.push(if matches!(byte, b'y' | b'Y') {
                        Action::Kill
                    } else {
                        Action::KeepAlive
                    });
                    // Der Rest einer Escape-Sequenz, etwa einer Pfeiltaste,
                    // gehört zur Antwort.
                    if byte == 0x1b {
                        return actions;
                    }
                }
            }
        }
        flush(&mut forward, &mut actions);
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn forward(bytes: &[u8]) -> Action {
        Action::Forward(bytes.to_vec())
    }

    #[test]
    fn normale_eingaben_gehen_durch() {
        assert_eq!(Keys::default().input(b"ls -d\r"), [forward(b"ls -d\r")]);
    }

    #[test]
    fn detach_auch_ueber_zwei_pakete() {
        let mut keys = Keys::default();
        assert_eq!(keys.input(b"x\x01"), [forward(b"x")]);
        assert_eq!(keys.input(b"drest"), [Action::Detach]);
        assert_eq!(Keys::default().input(b"\x01\x04"), [Action::Detach]);
    }

    #[test]
    fn echtes_ctrl_a() {
        assert_eq!(Keys::default().input(b"\x01ab"), [forward(b"\x01b")]);
    }

    #[test]
    fn killen_nur_nach_ja() {
        let mut keys = Keys::default();
        assert_eq!(keys.input(b"\x01ky"), [Action::AskKill]);
        assert_eq!(keys.input(b"\x1b[A"), [Action::KeepAlive]);
        assert_eq!(keys.input(b"\x01\x0b"), [Action::AskKill]);
        assert_eq!(keys.input(b"y"), [Action::Kill]);
        assert_eq!(keys.input(b"z"), [forward(b"z")]);
        keys.input(b"\x01k");
        assert_eq!(keys.input(b"nls"), [Action::KeepAlive, forward(b"ls")]);
    }
}
