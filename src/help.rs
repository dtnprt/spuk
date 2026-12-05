//! The texts of `--help` and `--version`, in Monokai on a terminal.

use crate::theme::{CYAN, GREEN, ORANGE, PINK, PURPLE, STRONG, TEXT, YELLOW};

pub const VERSION: &str = concat!("spuk ", env!("CARGO_PKG_VERSION"));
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
  spuk -h, --help                   show this help
  spuk -v, --version                show the version

Keys inside a session:
  Ctrl+A            menu (arrow keys, Enter, Esc or q)
  Ctrl+A d          detach
  Ctrl+A k          kill the session
  Ctrl+A n          new session
  Ctrl+A a          send Ctrl+A to the shell
  Ctrl+A 1-9, 0     switch to session 1-9 or 10
";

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
        let text = [VERSION, "\n", WEBSITE, "\n\n", USAGE].concat();
        let coloured = colour(&text);
        assert_eq!(plain(&coloured), text);
        assert!(coloured.contains(&paint(PINK, "Usage:")));
        assert!(coloured.contains(&paint(ORANGE, "-ls")));
        assert!(coloured.contains(&paint(YELLOW, "Ctrl+A")));
        assert!(!coloured.contains("[48;"));
    }
}
