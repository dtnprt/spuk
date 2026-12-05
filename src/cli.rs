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
    List { json: bool },
    /// Reattach, optionally after detaching the other client.
    Resume { name: Option<String>, detach: bool },
    /// Reattach, or create a session of this name.
    ResumeOrNew { name: String, detach: bool },
    /// Detach from outside.
    Detach(String),
    /// Give a session an order from outside.
    Control { name: String, order: Order },
    /// Look on without taking over.
    Watch(Option<String>),
    /// Install the newest release.
    Update,
    /// Print the completion script for a shell.
    Completion(String),
    /// Names of all sessions, for the completion scripts.
    Names,
    /// Daemon of a new session with this initial size.
    Daemon {
        rows: u16,
        cols: u16,
        name: Option<String>,
        command: Vec<OsString>,
    },
}

/// What `-X` asks a session to do.
#[derive(Debug, PartialEq)]
pub enum Order {
    Quit,
    Detach,
    /// Type this text.
    Stuff(String),
    /// Print the screen or write it into a file.
    Hardcopy {
        scrollback: bool,
        file: Option<OsString>,
    },
    Wait {
        until: Until,
        /// Seconds.
        timeout: Option<u64>,
    },
    Rename(String),
    /// Write the output into this file; `None` stops.
    Log(Option<OsString>),
}

#[derive(Debug, PartialEq)]
pub enum Until {
    End,
    Text(String),
    /// No output for this many seconds.
    Quiet(u64),
}

fn order(words: &[&str], raw: &[OsString]) -> Result<Order, String> {
    let usage = |text: &str| Err(format!("usage: spuk -S name -X {text}"));
    Ok(match words {
        ["quit"] => Order::Quit,
        ["detach"] => Order::Detach,
        ["stuff", text] => Order::Stuff((*text).to_owned()),
        ["stuff", ..] => return usage("stuff text"),
        ["hardcopy", rest @ ..] => {
            let scrollback = rest.first() == Some(&"-h");
            let from = 1 + usize::from(scrollback);
            if raw.len() > from + 1 {
                return usage("hardcopy [-h] [file]");
            }
            Order::Hardcopy {
                scrollback,
                file: raw.get(from).cloned(),
            }
        }
        ["wait", rest @ ..] => {
            let wrong = "wait [-t seconds] [end | text string | quiet seconds]";
            let (timeout, rest) = match rest {
                ["-t", seconds, rest @ ..] => match seconds.parse() {
                    Ok(seconds) => (Some(seconds), rest),
                    Err(_) => return usage(wrong),
                },
                _ => (None, rest),
            };
            let until = match rest {
                [] | ["end"] => Until::End,
                ["text", text] if !text.is_empty() => Until::Text((*text).to_owned()),
                ["quiet", seconds] => match seconds.parse() {
                    Ok(seconds) => Until::Quiet(seconds),
                    Err(_) => return usage(wrong),
                },
                _ => return usage(wrong),
            };
            Order::Wait { until, timeout }
        }
        ["sessionname", new] => Order::Rename((*new).to_owned()),
        ["sessionname", ..] => return usage("sessionname new"),
        ["log", "off"] => Order::Log(None),
        ["log", _] => Order::Log(Some(raw[1].clone())),
        ["log", ..] => return usage("log file | off"),
        _ => return Err(format!("unknown command: -X {}", words.join(" "))),
    })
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
        ["-ls"] => Command::List { json: false },
        ["-ls", "--json"] => Command::List { json: true },
        ["--watch"] => Command::Watch(None),
        ["--watch", name] => Command::Watch(Some(owned(name))),
        ["--update"] => Command::Update,
        ["--completion", shell] => Command::Completion(owned(shell)),
        ["--names"] => Command::Names,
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
        ["-S", name, "-X", words @ ..] => Command::Control {
            name: owned(name),
            order: order(words, &raw[3..])?,
        },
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
        assert_eq!(parse_str(&["-ls"]), Ok(Command::List { json: false }));
        assert_eq!(
            parse_str(&["-ls", "--json"]),
            Ok(Command::List { json: true })
        );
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
        let control = |order| {
            Ok(Command::Control {
                name: "x".into(),
                order,
            })
        };
        let ordered = |words: &[&str]| parse_str(&[&["-S", "x", "-X"], words].concat());
        assert_eq!(ordered(&["quit"]), control(Order::Quit));
        assert_eq!(
            ordered(&["stuff", "-v"]),
            control(Order::Stuff("-v".into()))
        );
        assert_eq!(
            ordered(&["hardcopy"]),
            control(Order::Hardcopy {
                scrollback: false,
                file: None
            })
        );
        assert_eq!(
            ordered(&["hardcopy", "-h", "out"]),
            control(Order::Hardcopy {
                scrollback: true,
                file: Some("out".into())
            })
        );
        assert_eq!(
            ordered(&["wait"]),
            control(Order::Wait {
                until: Until::End,
                timeout: None
            })
        );
        assert_eq!(
            ordered(&["wait", "-t", "9", "text", "ok"]),
            control(Order::Wait {
                until: Until::Text("ok".into()),
                timeout: Some(9)
            })
        );
        assert_eq!(ordered(&["log", "off"]), control(Order::Log(None)));
        assert_eq!(
            ordered(&["log", "f"]),
            control(Order::Log(Some("f".into())))
        );
    }

    #[test]
    fn unknown_switch_is_an_error() {
        assert!(parse_str(&["-x"]).is_err());
        for wrong in [
            &["foo"][..],
            &[],
            &["stuff"],
            &["hardcopy", "a", "b"],
            &["wait", "text"],
            &["wait", "quiet", "soon"],
            &["log"],
        ] {
            let args = [&["-S", "x", "-X"], wrong].concat();
            assert!(parse_str(&args).is_err(), "{wrong:?}");
        }
    }
}
