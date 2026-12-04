//! Argument parser for the screen-like switches.

use std::ffi::OsString;

/// Internal switch spuk uses to start itself as a daemon.
pub const DAEMON_FLAG: &str = "--daemon";

#[derive(Debug, PartialEq)]
pub enum Command {
    /// New session, optionally with a name and a command. Without a command it
    /// runs the shell.
    New {
        name: Option<String>,
        command: Vec<OsString>,
    },
    /// Print how to call spuk.
    Help,
    /// Print the version.
    Version,
    /// List sessions.
    List,
    /// Reattach, optionally after detaching the other client.
    Resume { name: Option<String>, detach: bool },
    /// Reattach, or create a session of this name.
    ResumeOrNew { name: String, detach: bool },
    /// Detach from outside.
    Detach(String),
    /// Kill a session.
    Quit(String),
    /// Daemon of a new session with this initial size.
    Daemon {
        rows: u16,
        cols: u16,
        name: Option<String>,
        command: Vec<OsString>,
    },
}

pub fn parse(args: impl Iterator<Item = OsString>) -> Result<Command, String> {
    // Commands keep their original bytes, for example in file names.
    let raw: Vec<OsString> = args.collect();
    let args: Vec<String> = raw
        .iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let owned = |name: &str| name.to_owned();
    let resume = |name: Option<&str>, detach| Command::Resume {
        name: name.map(owned),
        detach,
    };
    let new = |name: Option<&str>, from: usize| Command::New {
        name: name.map(owned),
        command: raw[from..].to_vec(),
    };
    Ok(match args.as_slice() {
        [] => new(None, 0),
        ["-h" | "-help" | "--help"] => Command::Help,
        ["-v" | "--version"] => Command::Version,
        ["-ls"] => Command::List,
        ["-r"] => resume(None, false),
        ["-r", name] => resume(Some(name), false),
        ["-d", "-r"] => resume(None, true),
        ["-d", "-r", name] => resume(Some(name), true),
        ["-R", name] => Command::ResumeOrNew {
            name: owned(name),
            detach: false,
        },
        ["-d", "-R", name] => Command::ResumeOrNew {
            name: owned(name),
            detach: true,
        },
        ["-d", name] => Command::Detach(owned(name)),
        ["-S", name, "-X", "quit"] => Command::Quit(owned(name)),
        ["-S", name] => new(Some(name), 2),
        ["-S", name, command, ..] if !command.starts_with('-') => new(Some(name), 2),
        [DAEMON_FLAG, rows, cols, name, ..] => match (rows.parse(), cols.parse()) {
            (Ok(rows), Ok(cols)) => Command::Daemon {
                rows,
                cols,
                name: Some(owned(name)).filter(|name| !name.is_empty()),
                command: raw[4..].to_vec(),
            },
            _ => return Err(owned("invalid size")),
        },
        [command, ..] if !command.starts_with('-') => new(None, 0),
        _ => return Err(format!("unknown invocation: {}", args.join(" "))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_str(args: &[&str]) -> Result<Command, String> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn switches() {
        let name = || Some("x".to_owned());
        let new = |name, command: &[&str]| {
            Ok(Command::New {
                name,
                command: command.iter().map(OsString::from).collect(),
            })
        };
        assert_eq!(parse_str(&[]), new(None, &[]));
        assert_eq!(parse_str(&["-S", "x"]), new(name(), &[]));
        assert_eq!(
            parse_str(&["vim", "-R", "/tmp/foo"]),
            new(None, &["vim", "-R", "/tmp/foo"])
        );
        assert_eq!(
            parse_str(&["-S", "x", "top", "-d", "1"]),
            new(name(), &["top", "-d", "1"])
        );
        assert_eq!(parse_str(&["-ls"]), Ok(Command::List));
        assert_eq!(parse_str(&["--version"]), Ok(Command::Version));
        assert_eq!(parse_str(&["-h"]), Ok(Command::Help));
        assert_eq!(parse_str(&["--help"]), Ok(Command::Help));
        assert_eq!(
            parse_str(&["-r", "x"]),
            Ok(Command::Resume {
                name: name(),
                detach: false
            })
        );
        assert_eq!(
            parse_str(&["-d", "-r"]),
            Ok(Command::Resume {
                name: None,
                detach: true
            })
        );
        assert_eq!(parse_str(&["-d", "x"]), Ok(Command::Detach("x".into())));
        assert_eq!(
            parse_str(&["-d", "-R", "x"]),
            Ok(Command::ResumeOrNew {
                name: "x".into(),
                detach: true
            })
        );
        assert_eq!(
            parse_str(&["-S", "x", "-X", "quit"]),
            Ok(Command::Quit("x".into()))
        );
    }

    #[test]
    fn unknown_switch_is_an_error() {
        assert!(parse_str(&["-x"]).is_err());
        assert!(parse_str(&["-S", "x", "-X", "foo"]).is_err());
    }
}
