//! `--update`: runs the install script of the website for the place this
//! program lies in.

use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};

use crate::help::WEBSITE;
use crate::session::{self, Info};

/// Installations somebody else looks after are left alone.
fn foreign(program: &Path) -> Option<&'static str> {
    let text = program.to_string_lossy().replace('\\', "/");
    if text.contains("/.cargo/") {
        Some(
            "spuk was installed with Cargo; update it with: cargo install --git https://github.com/dtnprt/spuk",
        )
    } else if text.starts_with("/usr/") && !text.starts_with("/usr/local/") {
        Some("spuk was installed by the package manager; update it there")
    } else {
        None
    }
}

pub fn run() -> Result<u8> {
    let program = std::env::current_exe().context("where is this program?")?;
    if let Some(reason) = foreign(&program) {
        bail!(reason);
    }
    let directory = program.parent().context("where is this program?")?;
    let mut installer = if cfg!(windows) {
        let script = format!("irm {WEBSITE}install.ps1 | iex");
        let mut command = Command::new("powershell.exe");
        command.args(["-NoProfile", "-Command", &script]);
        command
    } else {
        // The whole script is fetched before any of it runs.
        let script = format!(
            "set -e; if command -v curl >/dev/null; \
             then s=$(curl -fsSL --proto '=https' {WEBSITE}install.sh); \
             else s=$(wget -qO- --https-only {WEBSITE}install.sh); fi; \
             printf '%s\\n' \"$s\" | sh"
        );
        let mut command = Command::new("/bin/sh");
        command.args(["-c", &script]);
        command
    };
    let status = installer
        .env("SPUK_INSTALL_DIR", directory)
        .env_remove("SPUK_VERSION")
        .stdin(Stdio::null())
        .status()
        .context("cannot run the installer")?;
    if !status.success() {
        bail!("the update failed");
    }
    match (installed(&program), session::all()) {
        (Some(version), Ok(sessions)) => {
            if let Some(old) = older(&sessions, &version) {
                println!("Still running an older version: {old}");
                println!("They get {version} when they are restarted.");
            }
        }
        _ => println!("Running sessions keep their version until they are restarted."),
    }
    Ok(0)
}

/// The version of the program that lies there now.
fn installed(program: &Path) -> Option<String> {
    let output = Command::new(program).arg("-v").output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    Some(text.lines().next()?.strip_prefix("spuk ")?.to_owned())
}

/// The sessions that do not run `version`, with their numbers.
fn older(sessions: &[Info], version: &str) -> Option<String> {
    let old: Vec<String> = sessions
        .iter()
        .filter(|s| s.details.as_ref().is_none_or(|d| d.version != version))
        .map(|s| format!("{} ({})", s.name, s.number_text()))
        .collect();
    Some(old.join(", ")).filter(|old| !old.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Details;

    #[test]
    fn sessions_of_other_versions_are_named() {
        let session = |number, name: &str, version: Option<&str>| Info {
            id: name.to_owned(),
            number: Some(number),
            name: name.to_owned(),
            pid: 0,
            attached: false,
            command: String::new(),
            outdated: false,
            details: version.map(|version| Details {
                version: version.to_owned(),
                ..Details::default()
            }),
        };
        let sessions = [
            session(1, "a", Some("2")),
            session(2, "b", Some("1")),
            session(3, "c", None),
        ];
        assert_eq!(older(&sessions, "2").as_deref(), Some("b (2), c (3)"));
        assert_eq!(older(&sessions[..1], "2"), None);
    }

    #[test]
    fn only_own_installations_are_updated() {
        for path in [
            "/home/a/.local/bin/spuk",
            "/usr/local/bin/spuk",
            "C:\\x\\spuk.exe",
        ] {
            assert!(foreign(Path::new(path)).is_none(), "{path}");
        }
        for path in ["/usr/bin/spuk", "/home/a/.cargo/bin/spuk"] {
            assert!(foreign(Path::new(path)).is_some(), "{path}");
        }
    }
}
