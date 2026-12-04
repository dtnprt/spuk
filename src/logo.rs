//! The logo for `--help` and `--version`: the ghost as pixels, two of them per
//! character cell, next to the name.

use crate::theme::{CYAN, ORANGE, PINK, TEXT, YELLOW};

/// `G` body, `K` eyes and mouth, `W` glints, `P` cheeks, `.` transparent.
const GHOST: [&str; 14] = [
    ".....GGGGGG.....",
    "...GGGGGGGGGG...",
    "..GGGGGGGGGGGG..",
    "..GGWKGGGGWKGG..",
    "..GGKKGGGGKKGG..",
    "..GGKKGGGGKKGG..",
    "..GGGGGGGGGGGG..",
    "GGGPPGKGGKGPPGGG",
    ".GGGGGGKKGGGGGG.",
    "..GGGGGGGGGGGG..",
    "..GGGGGGGGGGGG..",
    "..GGGGGGGGGGGG..",
    "..GG..GGGG..GG..",
    "..G....GG....G..",
];

/// The text line next to which the name stands.
const NAME_LINE: usize = 3;

fn rgb(pixel: u8) -> Option<&'static str> {
    match pixel {
        b'G' => Some("166;226;46"),
        b'K' => Some("39;40;34"),
        b'W' => Some("248;248;242"),
        b'P' => Some("249;38;114"),
        _ => None,
    }
}

/// One character cell showing two pixels on top of each other.
fn cell(top: u8, bottom: u8) -> String {
    match (rgb(top), rgb(bottom)) {
        (None, None) => " ".to_owned(),
        (Some(top), Some(bottom)) if top == bottom => format!("\x1b[38;2;{top}m█\x1b[0m"),
        (Some(top), Some(bottom)) => format!("\x1b[38;2;{top};48;2;{bottom}m▀\x1b[0m"),
        (Some(top), None) => format!("\x1b[38;2;{top}m▀\x1b[0m"),
        (None, Some(bottom)) => format!("\x1b[38;2;{bottom}m▄\x1b[0m"),
    }
}

fn name() -> String {
    let letters: String = [("s", PINK), ("p", ORANGE), ("u", YELLOW), ("k", CYAN)]
        .iter()
        .map(|(letter, colour)| format!("\x1b[1m\x1b[{colour}m{letter} "))
        .collect();
    format!("{letters}\x1b[0m\x1b[{TEXT}m▁\x1b[0m")
}

pub fn render() -> String {
    let mut out = String::from("\n");
    for (line, rows) in GHOST.chunks(2).enumerate() {
        out.push_str("  ");
        for (top, bottom) in rows[0].bytes().zip(rows[1].bytes()) {
            out.push_str(&cell(top, bottom));
        }
        if line == NAME_LINE {
            out.push_str("    ");
            out.push_str(&name());
        }
        out.push('\n');
    }
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ghost_is_complete() {
        assert!(GHOST.iter().all(|row| row.len() == GHOST[0].len()));
        assert_eq!(render().lines().count(), GHOST.len() / 2 + 2);
    }

    #[test]
    fn no_colour_sequence_is_too_long_for_konsole() {
        for sequence in render().split("\x1b[").skip(1) {
            let parameters = sequence.split('m').next().unwrap();
            assert!(parameters.split(';').count() <= 16, "{parameters}");
        }
    }
}
