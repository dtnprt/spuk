mod cli;
mod client;
mod daemon;
mod keys;
mod overlay;
mod picker;
mod platform;
mod protocol;
mod session;
mod statusline;
mod terminal;
mod theme;
mod title;

use std::process::ExitCode;

fn main() -> ExitCode {
    let command = match cli::parse(std::env::args_os().skip(1)) {
        Ok(command) => command,
        Err(message) => {
            eprintln!("spuk: {message}");
            return ExitCode::from(2);
        }
    };
    let result = match command {
        cli::Command::New { name, command } => client::new_session(name, &command),
        cli::Command::Version => {
            println!("spuk {}", env!("CARGO_PKG_VERSION"));
            Ok(0)
        }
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
