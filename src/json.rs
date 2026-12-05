//! `-ls --json`: the sessions for programs.

use std::fmt::Write;

use crate::session::Info;

fn text(value: &str) -> String {
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// One object per session; what an older session does not tell is `null`.
pub fn sessions(sessions: &[Info]) -> String {
    let objects: Vec<String> = sessions
        .iter()
        .map(|s| {
            let details = s.details.as_ref();
            let known = |value: Option<String>| value.unwrap_or_else(|| "null".to_owned());
            let directory = details.map(|d| &d.directory).filter(|d| !d.is_empty());
            let fields = [
                ("number", known(s.number.map(|n| n.to_string()))),
                ("name", text(&s.name)),
                (
                    "pid",
                    known(Some(s.pid).filter(|p| *p != 0).map(|p| p.to_string())),
                ),
                ("attached", s.attached.to_string()),
                ("command", text(&s.command)),
                ("directory", known(directory.map(|d| text(d)))),
                ("version", known(details.map(|d| text(&d.version)))),
                ("age_seconds", known(details.map(|d| d.age.to_string()))),
                ("idle_ms", known(details.map(|d| d.idle.to_string()))),
                ("output", known(details.map(|d| d.output.to_string()))),
                ("bell", known(details.map(|d| d.bell.to_string()))),
                ("watchers", known(details.map(|d| d.watchers.to_string()))),
            ];
            let fields: Vec<String> = fields
                .iter()
                .map(|(name, value)| format!("{}: {value}", text(name)))
                .collect();
            format!("  {{{}}}", fields.join(", "))
        })
        .collect();
    if objects.is_empty() {
        return "[]\n".to_owned();
    }
    format!("[\n{}\n]\n", objects.join(",\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_are_escaped() {
        assert_eq!(text("a\"b\\c\n\x1bä"), "\"a\\\"b\\\\c\\n\\u001bä\"");
        assert_eq!(sessions(&[]), "[]\n");
    }
}
