//! Kennzeichnet den Fenstertitel mit Nummer und Name der Session.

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

/// Setzt die Kennung der Session vor jeden Titel, den Shell oder Programme
/// setzen. Hält nichts zurück, Sequenzen dürfen beliebig zerteilt ankommen.
#[derive(Default)]
pub struct Title {
    state: State,
    label: String,
}

impl Title {
    /// `SPUK 2 bau`; bei unbenannten Sessions nur `SPUK 2`.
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

    /// Setzt die Kennung allein als Titel.
    pub fn show(&self) -> Vec<u8> {
        [b"\x1b]0;", self.label.as_bytes(), b"\x07"].concat()
    }

    /// Merkt sich den bisherigen Titel des Terminals.
    pub fn start(konsole: bool) -> Vec<u8> {
        let tab: &[u8] = if konsole { KONSOLE_TAB } else { b"" };
        [b"\x1b[22;0t", tab].concat()
    }

    /// Stellt den gemerkten Titel wieder her, sofern das Terminal das kann.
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
        Title::new(Some(2), "bau")
    }

    #[test]
    fn kennung_mit_nummer_und_name() {
        assert_eq!(title().show(), b"\x1b]0;SPUK 2 bau\x07");
        assert_eq!(Title::new(Some(3), "3").show(), b"\x1b]0;SPUK 3\x07");
        assert_eq!(Title::new(None, "alt").show(), b"\x1b]0;SPUK alt\x07");
    }

    #[test]
    fn titel_bekommen_die_kennung() {
        let out = title().output(b"a\x1b]0;eins\x07b\x1b]2;zwei\x1b\\c");
        assert_eq!(
            out,
            b"a\x1b]0;SPUK 2 bau: eins\x07b\x1b]2;SPUK 2 bau: zwei\x1b\\c"
        );
    }

    #[test]
    fn andere_sequenzen_bleiben_unveraendert() {
        let input = b"\x1b]20;x\x07\x1b]7;file:///\x07\x1b[2;3H0;text";
        assert_eq!(title().output(input), input);
    }

    #[test]
    fn zerteilte_sequenzen() {
        let mut title = title();
        let out: Vec<u8> = b"\x1b]0;x\x07"
            .iter()
            .flat_map(|byte| title.output(&[*byte]))
            .collect();
        assert_eq!(out, b"\x1b]0;SPUK 2 bau: x\x07");
    }
}
