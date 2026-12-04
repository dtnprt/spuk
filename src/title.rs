//! Kennzeichnet den Fenstertitel, damit man eine spuk-Session erkennt.

const PREFIX: &[u8] = b"SPUK: ";

/// Konsole zeigt den Fenstertitel standardmäßig nicht im Reiter. Mit `OSC 30`
/// lässt sich dessen Format setzen, `%w` steht für den Fenstertitel.
const KONSOLE_TAB: &[u8] = b"\x1b]30;%w\x07";
/// Das Standardformat von Konsole; das bisherige lässt sich nicht abfragen.
const KONSOLE_TAB_DEFAULT: &[u8] = b"\x1b]30;%d : %n\x07";

#[derive(Default)]
enum State {
    #[default]
    Ground,
    Escape,
    /// Nach `ESC ]`.
    Osc,
    /// Nach `ESC ] 0` oder `ESC ] 2`, also vor einem Fenstertitel.
    OscTitle,
}

/// Setzt `SPUK: ` vor jeden Titel, den Shell oder Programme setzen.
/// Hält nichts zurück, Sequenzen dürfen beliebig zerteilt ankommen.
#[derive(Default)]
pub struct Title {
    state: State,
}

impl Title {
    /// Merkt sich den bisherigen Titel und setzt den eigenen.
    pub fn start(name: &str, konsole: bool) -> Vec<u8> {
        let tab: &[u8] = if konsole { KONSOLE_TAB } else { b"" };
        [b"\x1b[22;0t\x1b]0;", PREFIX, name.as_bytes(), b"\x07", tab].concat()
    }

    /// Stellt den gemerkten Titel wieder her, sofern das Terminal das kann.
    pub fn finish(konsole: bool) -> Vec<u8> {
        let tab: &[u8] = if konsole { KONSOLE_TAB_DEFAULT } else { b"" };
        [tab, b"\x1b[23;0t"].concat()
    }

    pub fn output(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(bytes.len() + PREFIX.len());
        for &byte in bytes {
            out.push(byte);
            self.state = match (&self.state, byte) {
                (_, 0x1b) => State::Escape,
                (State::Escape, b']') => State::Osc,
                (State::Osc, b'0' | b'2') => State::OscTitle,
                (State::OscTitle, b';') => {
                    out.extend_from_slice(PREFIX);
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

    #[test]
    fn titel_bekommen_den_praefix() {
        let out = Title::default().output(b"a\x1b]0;eins\x07b\x1b]2;zwei\x1b\\c");
        assert_eq!(out, b"a\x1b]0;SPUK: eins\x07b\x1b]2;SPUK: zwei\x1b\\c");
    }

    #[test]
    fn andere_sequenzen_bleiben_unveraendert() {
        let input = b"\x1b]20;x\x07\x1b]7;file:///\x07\x1b[2;3H0;text";
        assert_eq!(Title::default().output(input), input);
    }

    #[test]
    fn zerteilte_sequenzen() {
        let mut title = Title::default();
        let out: Vec<u8> = b"\x1b]0;x\x07"
            .iter()
            .flat_map(|byte| title.output(&[*byte]))
            .collect();
        assert_eq!(out, b"\x1b]0;SPUK: x\x07");
    }
}
