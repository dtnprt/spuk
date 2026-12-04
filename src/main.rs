mod cli;
mod client;
mod daemon;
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

const VERSION: &str = concat!("spuk ", env!("CARGO_PKG_VERSION"));
const WEBSITE: &str = "https://dtnprt.github.io/spuk/";

const HELP: &str = "\
Usage:
  spuk                              new unnamed session
  spuk -S name [command...]         new named session
  spuk command [arguments...]       new session running this command
  spuk -ls                          list sessions
  spuk -r [name|number]             reattach
  spuk -d -r [name|number]          detach elsewhere and attach here
  spuk -R name                      attach, or create
  spuk -d -R name                   take over, or create
  spuk -d name|number               detach from outside
  spuk -S name|number -X quit       end a session
  spuk -h, --help                   show this help
  spuk -v, --version                show the version

Keys inside a session:
  Ctrl+A            menu (arrow keys, Enter, Esc)
  Ctrl+A d          detach
  Ctrl+A k          kill the session
  Ctrl+A a          send Ctrl+A to the shell
  Ctrl+A 1-9, 0     switch to session 1-9 or 10
";

/// Prints `text`, on a terminal below the logo. Redirected output stays plain.
fn show(text: &str) -> anyhow::Result<u8> {
    let mut out = std::io::stdout().lock();
    let logo = if out.is_terminal() {
        logo::render()
    } else {
        String::new()
    };
    // A closed pipe, as with `spuk -h | head -1`, is not an error.
    match out.write_all([logo.as_str(), text].concat().as_bytes()) {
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
        cli::Command::Help => show(&[VERSION, "\n", WEBSITE, "\n\n", HELP].concat()),
        cli::Command::Version => show(&[VERSION, "\n", WEBSITE, "\n"].concat()),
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
