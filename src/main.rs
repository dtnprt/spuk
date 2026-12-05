mod cli;
mod client;
mod completion;
mod config;
mod daemon;
mod help;
mod json;
mod keyboard;
mod keys;
mod logo;
mod overlay;
mod picker;
mod platform;
mod protocol;
mod remote;
mod scrollback;
mod session;
mod statusline;
mod terminal;
mod theme;
mod title;
mod update;
mod watch;

use std::io::{IsTerminal, Write};
use std::process::ExitCode;

use help::{VERSION, WEBSITE, usage};

/// Prints the version and `text`, on a terminal in colour below the logo.
/// Redirected output stays plain, and `NO_COLOR` keeps the text so. The website
/// is part of the logo; without it, it follows the version.
fn show(text: &str) -> anyhow::Result<u8> {
    let mut out = std::io::stdout().lock();
    let (logo, text) = if !out.is_terminal() {
        (String::new(), [VERSION, "\n", WEBSITE, "\n", text].concat())
    } else {
        let text = [VERSION, "\n", text].concat();
        if std::env::var_os("NO_COLOR").is_some() {
            (logo::render(), text)
        } else {
            (logo::render(), help::colour(&text))
        }
    };
    // A closed pipe, as with `spuk -h | head -1`, is not an error.
    match out.write_all([logo, text].concat().as_bytes()) {
        Err(error) if error.kind() != std::io::ErrorKind::BrokenPipe => Err(error.into()),
        _ => Ok(0),
    }
}

fn main() -> ExitCode {
    platform::enable_ansi();
    let command = match cli::parse(std::env::args_os().skip(1)) {
        Ok(command) => command,
        Err(message) => {
            eprintln!("spuk: {message}");
            return ExitCode::from(2);
        }
    };
    // Read before anything happens: a mistake in the settings must not leave a
    // session behind that nobody is attached to.
    let prefix = || config::load().map(|config| config.prefix);
    let result = match command {
        cli::Command::New { name, command } => {
            prefix().and_then(|prefix| client::new_session(name, &command, prefix))
        }
        cli::Command::Help => {
            let prefix = prefix().unwrap_or_else(|error| {
                eprintln!("spuk: {error:#}");
                keys::Prefix::default()
            });
            show(&["\n", &usage(prefix)].concat())
        }
        cli::Command::Version => show(""),
        cli::Command::List { json } => client::list(json),
        cli::Command::Resume { name, detach } => {
            prefix().and_then(|prefix| client::resume(name, detach, prefix))
        }
        cli::Command::ResumeOrNew { name, detach } => {
            prefix().and_then(|prefix| client::resume_or_new(&name, detach, prefix))
        }
        cli::Command::Detach(name) => client::detach(&name),
        cli::Command::Control { name, order } => remote::run(&name, order),
        cli::Command::Watch(name) => prefix().and_then(|prefix| watch::watch(name, prefix)),
        cli::Command::Update => update::run(),
        cli::Command::Completion(shell) => completion::script(&shell).and_then(|script| {
            client::show(script.as_bytes())?;
            Ok(0)
        }),
        cli::Command::Names => client::names(),
        cli::Command::Daemon {
            rows,
            cols,
            name,
            command,
        } => daemon::run(rows, cols, name, &command).map(|()| 0),
    };
    match result {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("spuk: {error:#}");
            ExitCode::FAILURE
        }
    }
}
