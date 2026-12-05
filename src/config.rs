//! The settings of the user in `~/.spuk.conf` (`%USERPROFILE%\.spuk.conf` on
//! Windows): lines of `name = value`, comments start with `#`.

use std::io;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};

use crate::keys::Prefix;

const FILE: &str = ".spuk.conf";

/// The longest scrollback that can be set.
const MAX_SCROLLBACK: usize = 100_000;

#[derive(Debug, PartialEq)]
pub struct Config {
    /// The key that opens the menu.
    pub prefix: Prefix,
    /// Lines of scrollback a session keeps.
    pub scrollback: usize,
    /// Command to run when something happens in a detached session.
    pub notify: Option<String>,
    /// Seconds something has to have run for its end to be worth a message.
    pub notify_after: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            prefix: Prefix::default(),
            scrollback: 10_000,
            notify: None,
            notify_after: 10,
        }
    }
}

fn path() -> Option<PathBuf> {
    std::env::home_dir()
        .filter(|home| !home.as_os_str().is_empty())
        .map(|home| home.join(FILE))
}

/// Reads the settings; without a file everything keeps its default.
pub fn load() -> Result<Config> {
    let Some(path) = path() else {
        return Ok(Config::default());
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => parse(&text).with_context(|| path.display().to_string()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Config::default()),
        Err(error) => Err(error).with_context(|| format!("cannot read {}", path.display())),
    }
}

fn parse(text: &str) -> Result<Config> {
    let mut config = Config::default();
    // Editors on Windows like to put a byte order mark in front.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for (number, line) in (1..).zip(text.lines()) {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            bail!("line {number}: expected name = value");
        };
        match name.trim() {
            "prefix" => {
                let value = value.trim();
                let Some(prefix) = Prefix::parse(value) else {
                    bail!(
                        "line {number}: {value} cannot be the prefix; \
                         use ctrl+space, ctrl+\\, ctrl+] or ctrl+ a letter other than h, i, j, m"
                    );
                };
                config.prefix = prefix;
            }
            "scrollback" => {
                config.scrollback = value
                    .trim()
                    .parse()
                    .ok()
                    .filter(|lines| *lines <= MAX_SCROLLBACK)
                    .with_context(|| {
                        format!("line {number}: scrollback is a number up to {MAX_SCROLLBACK}")
                    })?;
            }
            "notify" => {
                config.notify = Some(value.trim().to_owned()).filter(|command| !command.is_empty());
            }
            "notify_after" => {
                config.notify_after = value.trim().parse().ok().with_context(|| {
                    format!("line {number}: notify_after is a number of seconds")
                })?;
            }
            other => bail!("line {number}: unknown setting {other}"),
        }
    }
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings() {
        assert_eq!(parse("").unwrap().prefix.name(), "Ctrl+Space");
        let config = parse("\u{feff}# mine\r\n\r\n prefix=Ctrl+A \r\n").unwrap();
        assert_eq!(config.prefix.name(), "Ctrl+A");
        let config = parse("scrollback = 50\nnotify = say \"a=b\"\nnotify_after=3").unwrap();
        assert_eq!(config.scrollback, 50);
        assert_eq!(config.notify.as_deref(), Some("say \"a=b\""));
        assert_eq!(config.notify_after, 3);
        for (value, name) in [("ctrl+space", "Ctrl+Space"), ("ctrl+\\", "Ctrl+\\")] {
            let config = parse(&format!("prefix = {value}")).unwrap();
            assert_eq!(config.prefix.name(), name);
        }
        for wrong in [
            "prefix = a",
            "prefix = ctrl+i",
            "prefix = ctrl+m",
            "prefix = ctrl+ab",
            "prefix",
            "colour = red",
            "scrollback = many",
            "scrollback = 100001",
            "notify_after = -1",
        ] {
            let message = parse(wrong).unwrap_err().to_string();
            assert!(message.starts_with("line 1: "), "{wrong}: {message}");
        }
    }
}
