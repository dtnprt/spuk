mod cli;
mod client;
mod daemon;
mod help;
mod keyboard;
mod keys;
mod logo;
mod overlay;
mod picker;
mod platform;
mod protocol;
mod session;
mod statusline;
mod terminal;
mod theme;
mod title;

use std::io::{IsTerminal, Write};
use std::process::ExitCode;

use help::{USAGE, VERSION, WEBSITE};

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
    let result = match command {
        cli::Command::New { name, command } => client::new_session(name, &command),
        cli::Command::Help => show(&["\n", USAGE].concat()),
        cli::Command::Version => show(""),
        cli::Command::List => client::list(),
        cli::Command::Resume { name, detach } => client::resume(name, detach),
        cli::Command::ResumeOrNew { name, detach } => client::resume_or_new(&name, detach),
        cli::Command::Detach(name) => client::detach(&name),
        cli::Command::Quit(name) => client::quit(&name),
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
