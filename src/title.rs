//! Marks the window title with number and name of the session.

/// By default Konsole does not show the window title in its tab. `OSC 30` sets
/// the tab format, `%w` stands for the window title.
const KONSOLE_TAB: &[u8] = b"\x1b]30;%w\x07";
/// Konsole's default format; the previous one cannot be queried.
const KONSOLE_TAB_DEFAULT: &[u8] = b"\x1b]30;%d : %n\x07";

#[derive(Default)]
enum State {
    #[default]
    Ground,
    Escape,
    /// After `ESC ]`.
    Osc,
    /// After `ESC ] 0` or `ESC ] 2`, that is before a window title.
    OscTitle,
}

/// Puts the label of the session in front of every title set by the shell or
/// programs. Holds nothing back, sequences may arrive split anywhere.
#[derive(Default)]
pub struct Title {
    state: State,
    label: String,
}

impl Title {
    /// `SPUK 2 build`; just `SPUK 2` for unnamed sessions.
    pub fn new(number: Option<u32>, name: &str) -> Self {
        let number = number.map(|number| number.to_string());
        let mut label = "SPUK".to_owned();
        if let Some(number) = &number {
            label = format!("{label} {number}");
        }
        if number.as_deref() != Some(name) {
            label = format!("{label} {name}");
        }
        Self {
            state: State::default(),
            label,
        }
    }

    /// Sets the label alone as the title.
    pub fn show(&self) -> Vec<u8> {
        [b"\x1b]0;", self.label.as_bytes(), b"\x07"].concat()
    }

    /// Remembers the previous title of the terminal.
    pub fn start(konsole: bool) -> Vec<u8> {
        let tab: &[u8] = if konsole { KONSOLE_TAB } else { b"" };
        [b"\x1b[22;0t", tab].concat()
    }

    /// Restores the remembered title, if the terminal supports that.
    pub fn finish(konsole: bool) -> Vec<u8> {
        let tab: &[u8] = if konsole { KONSOLE_TAB_DEFAULT } else { b"" };
        [tab, b"\x1b[23;0t"].concat()
    }

    pub fn output(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(bytes.len() + self.label.len() + 2);
        for &byte in bytes {
            out.push(byte);
            self.state = match (&self.state, byte) {
                (_, 0x1b) => State::Escape,
                (State::Escape, b']') => State::Osc,
                (State::Osc, b'0' | b'2') => State::OscTitle,
                (State::OscTitle, b';') => {
                    out.extend_from_slice(self.label.as_bytes());
                    out.extend_from_slice(b": ");
                    State::Ground
                }
                _ => State::Ground,
            };
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn title() -> Title {
        Title::new(Some(2), "build")
    }

    #[test]
    fn label_with_number_and_name() {
        assert_eq!(title().show(), b"\x1b]0;SPUK 2 build\x07");
        assert_eq!(Title::new(Some(3), "3").show(), b"\x1b]0;SPUK 3\x07");
        assert_eq!(Title::new(None, "old").show(), b"\x1b]0;SPUK old\x07");
    }

    #[test]
    fn titles_get_the_label() {
        let out = title().output(b"a\x1b]0;one\x07b\x1b]2;two\x1b\\c");
        assert_eq!(
            out,
            b"a\x1b]0;SPUK 2 build: one\x07b\x1b]2;SPUK 2 build: two\x1b\\c"
        );
    }

    #[test]
    fn other_sequences_stay_unchanged() {
        let input = b"\x1b]20;x\x07\x1b]7;file:///\x07\x1b[2;3H0;text";
        assert_eq!(title().output(input), input);
    }

    #[test]
    fn split_sequences() {
        let mut title = title();
        let out: Vec<u8> = b"\x1b]0;x\x07"
            .iter()
            .flat_map(|byte| title.output(&[*byte]))
            .collect();
        assert_eq!(out, b"\x1b]0;SPUK 2 build: x\x07");
    }
}
