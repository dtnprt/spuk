//! The texts of `--help` and `--version`, in Monokai on a terminal.

use crate::keys::Prefix;
use crate::theme::{CYAN, GREEN, ORANGE, PINK, PURPLE, STRONG, TEXT, YELLOW};

pub const VERSION: &str = concat!("spuk ", env!("CARGO_PKG_VERSION"));
pub const NUMBER: &str = env!("CARGO_PKG_VERSION");
pub const WEBSITE: &str = "https://dtnprt.github.io/spuk/";

/// Headings end with a colon; entries are indented and separate the call or
/// key from its effect by at least two spaces.
pub const USAGE: &str = "\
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
  spuk -ls --json                   list sessions for programs
  spuk --watch [name|number]        look on without taking over
  spuk --update                     install the newest release
  spuk --completion shell           completion for bash, zsh, fish, powershell
  spuk -h, --help                   show this help
  spuk -v, --version                show the version

Orders for a session (spuk -S name|number -X ...):
  stuff text                        type text; \\n is Enter, ^C is Ctrl+C
  hardcopy [-h] [file]              print the screen, -h with the scrollback
  wait [-t seconds] [end]           wait until the session ends
  wait [-t seconds] text string     wait until the text appears
  wait [-t seconds] quiet seconds   wait until nothing comes any more
  sessionname new                   rename
  log file | off                    write the output into a file
  detach, quit                      detach or end the session
";

/// The calls and, with the prefix key of the user, the keys inside a session.
pub fn usage(prefix: Prefix) -> String {
    let name = prefix.name();
    let send = format!("send {name} to the shell");
    let keys = [
        ("", "menu (arrow keys, Enter, Esc or q)"),
        (" d", "detach"),
        (" k", "kill the session"),
        (" n", "new session"),
        (" a", &send),
        (" s", "save the scrollback into a file"),
        (" /", "filter the list"),
        (" 1-9, 0", "switch to session 1-9 or 10"),
    ];
    let mut text = format!("{USAGE}\nKeys inside a session:\n");
    for (key, effect) in keys {
        text.push_str(&format!("  {:<24}{effect}\n", format!("{name}{key}")));
    }
    let twice = format!("{name} {name}");
    text.push_str(&format!(
        "  {twice:<24}next session while the menu is open\n"
    ));
    text.push_str("\nSettings in ~/.spuk.conf:\n");
    for (setting, effect) in [
        ("prefix = ctrl+a", "the key instead of Ctrl+Space"),
        ("scrollback = 50000", "lines instead of 10000"),
        (
            "notify = command",
            "run when a detached session needs attention",
        ),
        (
            "notify_after = 10",
            "seconds before a finished command counts",
        ),
    ] {
        text.push_str(&format!("  {setting:<24}{effect}\n"));
    }
    text
}

/// Foreground colours only, so that the background of the terminal stays.
fn paint(style: &str, text: &str) -> String {
    format!("\x1b[{style}m{text}\x1b[0m")
}

fn word(word: &str, keys: bool) -> String {
    let style = if keys {
        YELLOW
    } else if word == "spuk" {
        GREEN
    } else if word.starts_with('-') {
        ORANGE
    } else {
        PURPLE
    };
    paint(style, word)
}

fn line(line: &str) -> String {
    if line == VERSION {
        return paint(STRONG, line);
    }
    if line == WEBSITE {
        return paint(CYAN, line);
    }
    if line.ends_with(':') {
        return paint(PINK, line);
    }
    let Some(entry) = line.strip_prefix("  ") else {
        return line.to_owned();
    };
    let (call, rest) = entry.split_at(entry.find("  ").unwrap_or(entry.len()));
    let effect = rest.trim_start();
    let gap = &rest[..rest.len() - effect.len()];
    let keys = call.starts_with("Ctrl+");
    let call: Vec<String> = call.split(' ').map(|part| word(part, keys)).collect();
    format!("  {}{gap}{}", call.join(" "), paint(TEXT, effect))
}

pub fn colour(text: &str) -> String {
    text.split('\n').map(line).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str) -> String {
        let mut parts = text.split('\x1b');
        let first = parts.next().unwrap().to_owned();
        parts.fold(first, |plain, part| {
            plain + part.split_once('m').map_or("", |(_, rest)| rest)
        })
    }

    #[test]
    fn colours_leave_the_text_as_it_is() {
        let usage = usage(Prefix::default());
        let text = [VERSION, "\n", WEBSITE, "\n\n", &usage].concat();
        let coloured = colour(&text);
        assert_eq!(plain(&coloured), text);
        assert!(coloured.contains(&paint(PINK, "Usage:")));
        assert!(coloured.contains(&paint(ORANGE, "-ls")));
        assert!(coloured.contains(&paint(YELLOW, "Ctrl+Space")));
        assert!(!coloured.contains("[48;"));
    }
}
