//! Saving the scrollback of a session into a file, from the menu.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::session;

/// A file in the home directory that does not exist yet.
pub fn suggestion(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"/\:*?"<>| "#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut file = format!("~/spuk-{name}.txt");
    let mut number = 1;
    while path(&file).exists() && number < 1000 {
        number += 1;
        file = format!("~/spuk-{name}-{number}.txt");
    }
    file
}

/// `~` means the home directory, and relative paths start there as well.
fn path(typed: &str) -> PathBuf {
    let home = std::env::home_dir().unwrap_or_default();
    match typed.strip_prefix('~') {
        Some("") => home,
        Some(rest) if rest.starts_with(std::path::is_separator) => {
            home.join(rest.trim_start_matches(std::path::is_separator))
        }
        _ => home.join(typed),
    }
}

/// Nothing is overwritten, and what went over a terminal is nobody else's
/// business.
fn create(path: &Path) -> std::io::Result<File> {
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// Writes scrollback and screen into the file and says what has been done.
pub fn save(id: &str, typed: &str) -> Result<String> {
    let text = session::hardcopy(id, true)?;
    let path = path(typed);
    create(&path)
        .and_then(|mut file| file.write_all(&text))
        .with_context(|| format!("cannot write {typed}"))?;
    let lines = text.iter().filter(|byte| **byte == b'\n').count();
    Ok(format!("Saved {lines} lines to {typed}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_start_at_home() {
        let home = std::env::home_dir().unwrap_or_default();
        assert_eq!(path("~/a.txt"), home.join("a.txt"));
        assert_eq!(path("a.txt"), home.join("a.txt"));
        assert_eq!(path("~"), home);
        assert!(suggestion("a/b c").starts_with("~/spuk-a_b_c"));
    }
}
