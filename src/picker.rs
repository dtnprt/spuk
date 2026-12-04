//! Auswahlmenü auf der Kommandozeile, wenn ein Aufruf mehrere Sessions meint.

use std::io::{self, IsTerminal, Read, Write};

use anyhow::{Result, bail};
use crossterm::terminal;

use crate::keys::{Key, next_key};
use crate::overlay::{fit, table, window};
use crate::session::Info;
use crate::theme::{CYAN, HIGHLIGHT, PINK, STRONG, paint};

/// Lässt eine der Sessions wählen. `None` heißt abgebrochen.
pub fn pick(sessions: &[Info]) -> Result<Option<String>> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        let numbers: Vec<String> = sessions.iter().map(Info::number_text).collect();
        bail!(
            "mehrere Sessions, bitte eine Nummer angeben: {}",
            numbers.join(", ")
        );
    }
    terminal::enable_raw_mode()?;
    let chosen = run(sessions);
    terminal::disable_raw_mode()?;
    chosen
}

fn run(sessions: &[Info]) -> Result<Option<String>> {
    let mut lines = table(
        sessions,
        |s| {
            if s.attached { "verbunden" } else { "getrennt" }
        },
    );
    let header = lines.remove(0);
    let (mut selected, mut drawn) = (0, 0);
    let mut stdout = io::stdout();
    let mut stdin = io::stdin().lock();
    let mut buffer = [0; 64];
    loop {
        let (cols, rows) = terminal::size()?;
        let room = usize::from(rows).saturating_sub(4).max(1);
        let mut menu = vec![
            format!("\x1b[{PINK}mWelche Session?\x1b[0m (↑↓, Enter, Esc)"),
            format!("\x1b[{CYAN}m{}\x1b[0m", fit(&format!("   {header}"), cols)),
        ];
        menu.extend(window(&lines, selected, room).iter().map(|line| {
            let line = fit(line, cols);
            if line.starts_with(" >") {
                format!("{}{line}\x1b[K\x1b[0m", paint(HIGHLIGHT, STRONG))
            } else {
                line
            }
        }));
        erase(&mut stdout, drawn)?;
        for line in &menu {
            write!(stdout, "{line}\r\n")?;
        }
        stdout.flush()?;
        drawn = menu.len();

        let n = stdin.read(&mut buffer)?;
        let mut bytes = &buffer[..n];
        let mut done = (n == 0).then_some(None);
        while let Some((key, rest)) = next_key(bytes)
            && done.is_none()
        {
            bytes = rest;
            match key {
                Key::Up => selected = (selected + sessions.len() - 1) % sessions.len(),
                Key::Down => selected = (selected + 1) % sessions.len(),
                Key::Enter => done = Some(Some(sessions[selected].id.clone())),
                Key::Escape | Key::Char('q') | Key::Ctrl('c') => done = Some(None),
                _ => {}
            }
        }
        if let Some(choice) = done {
            erase(&mut stdout, drawn)?;
            stdout.flush()?;
            return Ok(choice);
        }
    }
}

/// Löscht die zuletzt gezeichneten Zeilen.
fn erase(out: &mut impl Write, lines: usize) -> io::Result<()> {
    if lines > 0 {
        write!(out, "\x1b[{lines}A\r\x1b[J")?;
    }
    Ok(())
}
