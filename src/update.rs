//! `--update`: runs the install script of the website for the place this
//! program lies in.

use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};

use crate::help::WEBSITE;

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
    println!("Running sessions keep their version until they are restarted.");
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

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
