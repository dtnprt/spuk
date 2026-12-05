//! Starts spuk in a pseudo console of its own and operates it like a user.
#![cfg(windows)]

use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

const SPUK: &str = env!("CARGO_BIN_EXE_spuk");
const PATIENCE: Duration = Duration::from_secs(20);

fn nonzero(value: u16) -> NonZeroU16 {
    NonZeroU16::new(value).unwrap()
}

fn size(rows: u16, cols: u16) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// A directory of its own for the sockets, so that real sessions stay
/// untouched.
struct Runtime(PathBuf);

impl Runtime {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("spk-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn spuk(&self, args: &[&str]) -> Terminal {
        Terminal::start(&self.0, args)
    }

    fn run(&self, args: &[&str]) -> String {
        let output = std::process::Command::new(SPUK)
            .args(args)
            .env("LOCALAPPDATA", &self.0)
            .env("USERPROFILE", &self.0)
            .env_remove("SPUK")
            .env_remove("SPUK_NR")
            .env_remove("SPUK_PID")
            .output()
            .unwrap();
        String::from_utf8_lossy(&[output.stdout, output.stderr].concat()).into_owned()
    }

    /// Name and state per session.
    fn list(&self) -> String {
        let full = self.run(&["-ls"]);
        if !full.trim_start().starts_with("NR") {
            return full;
        }
        full.lines()
            .skip(1)
            .map(|line| {
                let words: Vec<&str> = line.split_whitespace().collect();
                format!("{}\t{}\n", words[1], words[3])
            })
            .collect()
    }

    fn wait_for_list(&self, expected: &str) {
        let deadline = Instant::now() + PATIENCE;
        while self.list() != expected {
            assert!(Instant::now() < deadline, "-ls shows {:?}", self.list());
            thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        // Sessions left behind by a failed test would live on.
        for number in 1..=5 {
            self.run(&["-S", &number.to_string(), "-X", "quit"]);
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Terminal {
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    writer: Box<dyn Write + Send>,
    output: Receiver<Vec<u8>>,
    screen: vt100::Parser,
}

impl Terminal {
    fn start(runtime: &Path, args: &[&str]) -> Self {
        let pair = native_pty_system().openpty(size(30, 100)).unwrap();
        let mut command = CommandBuilder::new(SPUK);
        command.args(args);
        command.env("LOCALAPPDATA", runtime);
        // No settings of whoever runs the tests.
        command.env("USERPROFILE", runtime);
        // The tests may run inside a spuk session themselves.
        for name in ["SPUK", "SPUK_NR", "SPUK_PID"] {
            command.env_remove(name);
        }
        command.cwd(std::env::temp_dir());
        let child = pair.slave.spawn_command(command).unwrap();
        drop(pair.slave);

        let mut reader = pair.master.try_clone_reader().unwrap();
        let writer = pair.master.take_writer().unwrap();
        let (sender, output) = mpsc::channel();
        thread::spawn(move || {
            let mut buffer = [0; 4096];
            while let Ok(n @ 1..) = reader.read(&mut buffer) {
                if sender.send(buffer[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        Self {
            master: pair.master,
            child,
            writer,
            output,
            screen: vt100::Parser::new(nonzero(30), nonzero(100), 0),
        }
    }

    fn send(&mut self, text: &str) {
        self.writer.write_all(text.as_bytes()).unwrap();
        self.writer.flush().unwrap();
    }

    fn receive(&mut self, bytes: &[u8]) {
        self.screen.process(bytes);
        // Pseudo consoles ask for the cursor position and wait for the answer.
        if bytes.windows(4).any(|part| part == b"\x1b[6n") {
            let (row, column) = self.screen.screen().cursor_position();
            self.send(&format!("\x1b[{};{}R", row + 1, column + 1));
        }
    }

    /// Waits until the visible screen satisfies `ready`.
    fn wait_screen(&mut self, what: &str, ready: impl Fn(&vt100::Screen) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !ready(self.screen.screen()) {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.output.recv_timeout(left) {
                Ok(bytes) => self.receive(&bytes),
                Err(_) => panic!("{what}: screen is\n{}", self.screen.screen().contents()),
            }
        }
    }

    fn wait_text(&mut self, text: &str) {
        self.wait_screen(text, |screen| screen.contents().contains(text));
    }

    fn resize(&mut self, rows: u16, cols: u16) {
        self.screen
            .screen_mut()
            .set_size(nonzero(rows), nonzero(cols));
        self.master.resize(size(rows, cols)).unwrap();
    }

    /// Keeps reading until spuk has ended.
    fn exit_code(&mut self) -> u32 {
        let deadline = Instant::now() + PATIENCE;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status.exit_code();
            }
            assert!(
                Instant::now() < deadline,
                "spuk does not end: screen is\n{}",
                self.screen.screen().contents()
            );
            if let Ok(bytes) = self.output.recv_timeout(Duration::from_millis(50)) {
                self.receive(&bytes);
            }
        }
    }
}

#[test]
fn session_survives_detach_and_reattach() {
    let runtime = Runtime::new("a");
    let mut first = runtime.spuk(&["-S", "build", "cmd.exe"]);
    first.wait_text(">");
    first.send("set X=42\r");
    first.send("echo value=%X% nr=%SPUK_NR%\r");
    first.wait_text("value=42 nr=1");

    first.send("\0d");
    first.wait_text("detached from session build");
    assert_eq!(first.exit_code(), 0);
    runtime.wait_for_list("build\tdetached\n");

    let mut second = runtime.spuk(&["-r", "build"]);
    second.wait_text("value=42 nr=1");
    second.send("echo again=%X%\r");
    second.wait_text("again=42");
    runtime.wait_for_list("build\tattached\n");

    // The menu opens and closes again, with the picture behind it.
    second.send("\0");
    second.wait_text("1-9,0 switch");
    second.send("\x1b");
    second.wait_screen("menu closes", |s| {
        !s.contents().contains("1-9,0 switch") && s.contents().contains("again=42")
    });

    second.resize(25, 77);
    thread::sleep(Duration::from_millis(800));
    second.send("powershell -NoProfile -Command \"'width=' + [Console]::WindowWidth\"\r");
    second.wait_text("width=77");

    second.send("exit\r");
    second.wait_text("session build ended");
    assert_eq!(second.exit_code(), 0);
    runtime.wait_for_list("No sessions.\n");
}

#[test]
fn switching_instead_of_nesting_and_killing() {
    let runtime = Runtime::new("b");
    let mut terminal = runtime.spuk(&["-S", "outer", "cmd.exe"]);
    terminal.wait_text(">");
    terminal.send(&format!(
        "\"{SPUK}\" -S inner cmd.exe /k echo in-%SPUK_NR%\r"
    ));
    terminal.wait_text("in-1");
    runtime.wait_for_list("outer\tdetached\ninner\tattached\n");

    terminal.send("\x001");
    runtime.wait_for_list("outer\tattached\ninner\tdetached\n");
    terminal.send("\x002");
    runtime.wait_for_list("outer\tdetached\ninner\tattached\n");

    // Killing from the menu: confirm, then back to the previous session.
    terminal.send("\0k");
    terminal.wait_text("Kill session");
    terminal.send("y");
    runtime.wait_for_list("outer\tattached\n");

    let said = runtime.run(&["-S", "outer", "-X", "quit"]);
    assert!(said.contains("Session outer terminated."), "{said}");
    terminal.wait_text("session outer ended");
    runtime.wait_for_list("No sessions.\n");
}

#[test]
fn without_a_command_a_shell_starts() {
    let runtime = Runtime::new("d");
    let mut terminal = runtime.spuk(&[]);
    // PowerShell, if present.
    terminal.wait_text("PS ");
    terminal.send("echo sum=$(40+2)\r");
    terminal.wait_text("sum=42");
    terminal.send("exit\r");
    assert_eq!(terminal.exit_code(), 0);
    runtime.wait_for_list("No sessions.\n");
}

#[test]
fn the_list_shows_programs_without_their_path() {
    let runtime = Runtime::new("e");
    let cmd = std::env::var("COMSPEC").unwrap();
    assert!(cmd.contains('\\'), "{cmd}");
    let mut given = runtime.spuk(&["-S", "given", &cmd, "/k", "echo ready"]);
    given.wait_text("ready");
    let mut shell = runtime.spuk(&["-S", "shell"]);
    shell.wait_text("PS ");

    let list = runtime.run(&["-ls"]);
    let command = |name: &str| {
        let line = list.lines().find(|line| line.contains(name)).unwrap();
        line.split_whitespace()
            .skip(7)
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_eq!(command(" given ").to_lowercase(), "cmd.exe /k echo ready");
    assert!(
        ["pwsh.exe", "powershell.exe"].contains(&command(" shell ").to_lowercase().as_str()),
        "{list}"
    );
}

#[test]
fn ctrl_c_interrupts_a_command() {
    let runtime = Runtime::new("f");
    for (name, shell, prompt) in [("cmd", "cmd.exe", ">"), ("ps", "powershell.exe", "PS ")] {
        let mut terminal = runtime.spuk(&["-S", name, shell]);
        terminal.wait_text(prompt);
        terminal.send("ping -t 127.0.0.1\r");
        terminal.wait_text("TTL=");
        terminal.send("\x03");
        // Only a shell that is back at its prompt computes the answer.
        let (question, answer) = match name {
            "cmd" => ("set /a 6000+7\r", "6007"),
            _ => ("6000+7\r", "6007"),
        };
        thread::sleep(Duration::from_millis(1000));
        terminal.send(question);
        terminal.wait_text(answer);
        terminal.send("exit\r");
        terminal.exit_code();
    }
}

#[test]
fn ctrl_c_ends_a_command_run_directly() {
    let runtime = Runtime::new("g");
    let mut terminal = runtime.spuk(&["ping", "-t", "127.0.0.1"]);
    terminal.wait_text("TTL=");
    terminal.send("\x03");
    terminal.wait_text("session ping ended");
    terminal.exit_code();
    runtime.wait_for_list("No sessions.\n");
}

#[test]
fn exit_code_and_closed_terminal() {
    let runtime = Runtime::new("c");
    let mut short = runtime.spuk(&["cmd.exe", "/c", "echo done & exit 7"]);
    assert_eq!(short.exit_code(), 7);
    runtime.wait_for_list("No sessions.\n");

    let mut closed = runtime.spuk(&["-S", "kept", "cmd.exe"]);
    closed.wait_text(">");
    // Like closing the window.
    closed.child.kill().unwrap();
    drop(closed);
    runtime.wait_for_list("kept\tdetached\n");
}

#[test]
fn a_session_is_operated_from_outside_and_watched() {
    let runtime = Runtime::new("g");
    // `cmd` as the shell, and a note about finished commands.
    std::fs::write(
        runtime.0.join(".spuk.conf"),
        "notify_after = 1\nnotify = echo %SPUK_EVENT% %SPUK_SESSION%>>\"%USERPROFILE%\\events\"\n",
    )
    .unwrap();
    let mut owner = runtime.spuk(&["-S", "bot", "cmd.exe"]);
    owner.wait_text(">");
    let mut watcher = runtime.spuk(&["--watch", "bot"]);
    watcher.wait_text(">");

    let order = |words: &[&str]| runtime.run(&[&["-S", "bot", "-X"], words].concat());
    assert_eq!(order(&["stuff", "set /a 40+2\\n"]), "");
    assert_eq!(order(&["wait", "-t", "15", "text", "42"]), "");
    watcher.wait_text("42");
    let screen = order(&["hardcopy"]);
    assert!(screen.contains("42"), "{screen}");
    watcher.send("q");
    watcher.wait_text("stopped watching session bot");
    assert_eq!(watcher.exit_code(), 0);

    // Something running for a while ends while nobody is attached.
    assert!(runtime.run(&["-d", "bot"]).contains("detached"));
    assert_eq!(owner.exit_code(), 0);
    assert_eq!(order(&["stuff", "ping -n 4 127.0.0.1 >nul\\n"]), "");
    let events = runtime.0.join("events");
    let deadline = Instant::now() + PATIENCE;
    while !std::fs::read_to_string(&events)
        .unwrap_or_default()
        .contains("finished bot")
    {
        assert!(Instant::now() < deadline, "no notification");
        thread::sleep(Duration::from_millis(200));
    }

    let list = runtime.run(&["-ls", "--json"]);
    assert!(list.contains("\"name\": \"bot\""), "{list}");
    assert_eq!(order(&["stuff", "exit\\n"]), "");
    assert_eq!(order(&["wait", "-t", "15"]), "");
}
