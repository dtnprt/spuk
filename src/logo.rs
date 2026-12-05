//! The logo for `--help` and `--version`: the ghost as pixels, two of them per
//! character cell, next to the name drawn the same way, and the website as text.

use crate::help::WEBSITE;
use crate::theme::CYAN;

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

/// The name as in the logo, row by row beside the ghost: `S`, `O`, `Y` and `C`
/// are the four letters, `T` the cursor, `.` transparent.
const NAME: [&str; 14] = [
    "............................................",
    "..............................C.............",
    "..............................C.............",
    ".SSSSSS...O.OOOO....Y.....Y...C.............",
    "S.........OO....O...Y.....Y...C....C........",
    "S.........O.....O...Y.....Y...C...C.........",
    ".SSSSS....O.....O...Y.....Y...C..C..........",
    "......S...O.....O...Y.....Y...CCC...........",
    "......S...O.....O...Y.....Y...C..C..........",
    "......S...O.....O...Y.....Y...C...C.........",
    "SSSSSS....OOOOOO.....YYYYYY...C....C...TTTT.",
    "..........O.................................",
    "..........O.................................",
    "..........O.................................",
];

/// Columns between the ghost and the name.
const GAP: &str = "....";

/// Where the website is written: the text line, and the column within `NAME`.
const SITE_LINE: usize = 6;
const SITE_COLUMN: usize = 13;

fn rgb(pixel: u8) -> Option<&'static str> {
    match pixel {
        b'G' => Some("166;226;46"),
        b'K' => Some("39;40;34"),
        b'W' => Some("248;248;242"),
        b'P' | b'S' => Some("249;38;114"),
        b'O' => Some("253;151;31"),
        b'Y' => Some("230;219;116"),
        b'C' => Some("102;217;239"),
        b'T' => Some("248;248;242"),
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

pub fn render() -> String {
    let rows: Vec<String> = GHOST
        .iter()
        .zip(NAME)
        .map(|(ghost, name)| format!("{ghost}{GAP}{name}"))
        .collect();
    let mut out = String::from("\n");
    let site = GHOST[0].len() + GAP.len() + SITE_COLUMN;
    for (line, pair) in rows.chunks(2).enumerate() {
        out.push_str("  ");
        let mut cells: Vec<String> = pair[0]
            .bytes()
            .zip(pair[1].bytes())
            .map(|(top, bottom)| cell(top, bottom))
            .collect();
        if line == SITE_LINE {
            // The text takes the place of as many cells as it is long.
            let text = format!("\x1b[{CYAN}m{WEBSITE}\x1b[0m");
            cells.splice(site..site + WEBSITE.len(), [text]);
        }
        out.push_str(&cells.concat());
        out.push('\n');
    }
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logo_is_complete() {
        assert!(GHOST.iter().all(|row| row.len() == GHOST[0].len()));
        assert!(NAME.iter().all(|row| row.len() == NAME[0].len()));
        // It has to fit into a terminal of 80 columns.
        assert!(2 + GHOST[0].len() + GAP.len() + NAME[0].len() <= 80);
        assert_eq!(render().lines().count(), GHOST.len() / 2 + 2);
    }

    #[test]
    fn the_website_covers_no_pixels() {
        let columns = SITE_COLUMN..SITE_COLUMN + WEBSITE.len();
        for row in &NAME[2 * SITE_LINE..2 * SITE_LINE + 2] {
            assert!(row[columns.clone()].bytes().all(|pixel| pixel == b'.'));
        }
        assert!(render().contains(WEBSITE));
    }

    #[test]
    fn no_colour_sequence_is_too_long_for_konsole() {
        for sequence in render().split("\x1b[").skip(1) {
            let parameters = sequence.split('m').next().unwrap();
            assert!(parameters.split(';').count() <= 16, "{parameters}");
        }
    }
}
