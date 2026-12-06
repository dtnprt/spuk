//! Starts spuk in a PTY of its own and operates it like a user.
#![cfg(unix)]

use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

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

/// A runtime directory of its own, so that real sessions stay untouched.
struct Runtime(PathBuf);

impl Runtime {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("spk-{tag}-{}", std::process::id()));
        std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        // Most tests use the keys of screen; the file also keeps the settings
        // of whoever runs the tests out of them.
        std::fs::write(dir.join(".spuk.conf"), "prefix = ctrl+a\n").unwrap();
        Self(dir)
    }

    /// With these settings instead, or without a file.
    fn settings(self, text: Option<&str>) -> Self {
        let file = self.0.join(".spuk.conf");
        match text {
            Some(text) => std::fs::write(file, text).unwrap(),
            None => std::fs::remove_file(file).unwrap(),
        }
        self
    }

    fn spuk(&self, args: &[&str]) -> Terminal {
        Terminal::start(&self.0, args)
    }

    /// Lines of `-ls`: number, name, PID, state, command.
    fn rows(&self) -> Vec<[String; 5]> {
        self.full_list()
            .lines()
            .skip(1)
            .map(|line| {
                let mut words = line.split_whitespace().map(str::to_owned);
                let mut next = || words.next().unwrap_or_default();
                let fixed = [next(), next(), next(), next()];
                let [number, name, pid, state] = fixed;
                // Age, news and directory.
                let _ = (next(), next(), next());
                let command = words.collect::<Vec<_>>().join(" ");
                [number, name, pid, state, command]
            })
            .collect()
    }

    /// Only name and state per session.
    fn list(&self) -> String {
        let full = self.full_list();
        if !full.trim_start().starts_with("NR") {
            return full;
        }
        self.rows()
            .iter()
            .map(|row| format!("{}\t{}\n", row[1], row[3]))
            .collect()
    }

    fn full_list(&self) -> String {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_spuk"))
            .arg("-ls")
            .env("XDG_RUNTIME_DIR", &self.0)
            .env_remove("SPUK")
            .env_remove("SPUK_NR")
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    }

    fn wait_for_list(&self, expected: &str) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.list() != expected {
            assert!(Instant::now() < deadline, "-ls shows {:?}", self.list());
            thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Terminal {
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    writer: Box<dyn Write + Send>,
    output: Receiver<Vec<u8>>,
    seen: String,
    /// What a real terminal would show.
    screen: vt100::Parser,
}

impl Terminal {
    fn start(runtime: &Path, args: &[&str]) -> Self {
        Self::start_sized(runtime, args, size(30, 100))
    }

    fn start_sized(runtime: &Path, args: &[&str], terminal: PtySize) -> Self {
        let pair = native_pty_system().openpty(terminal).unwrap();
        let mut command = CommandBuilder::new(env!("CARGO_BIN_EXE_spuk"));
        command.args(args);
        command.env("XDG_RUNTIME_DIR", runtime);
        command.env("HOME", runtime);
        command.env("SHELL", "/bin/sh");
        command.env("PS1", "$ ");
        command.env("TERM", "xterm-256color");
        // Programs under test must not touch the real configuration.
        command.env("XDG_CONFIG_HOME", runtime);
        command.env("KONSOLE_VERSION", "260803");
        // The tests may run inside a spuk session themselves.
        for name in ["SPUK", "SPUK_NR", "SPUK_PID"] {
            command.env_remove(name);
        }
        command.cwd("/usr");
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
            seen: String::new(),
            screen: vt100::Parser::new(nonzero(30), nonzero(100), 0),
        }
    }

    fn send(&mut self, text: &str) {
        self.writer.write_all(text.as_bytes()).unwrap();
    }

    /// Waits for `text` and consumes the output up to it.
    fn expect(&mut self, text: &str) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(at) = self.seen.find(text) {
                self.seen.drain(..at + text.len());
                return;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            match self.output.recv_timeout(left) {
                Ok(bytes) => self.receive(&bytes),
                Err(_) => panic!("{text:?} not found in {:?}", self.seen),
            }
        }
    }

    fn receive(&mut self, bytes: &[u8]) {
        self.screen.process(bytes);
        self.seen.push_str(&String::from_utf8_lossy(bytes));
    }

    /// Waits until the visible screen satisfies `ready`.
    fn wait_screen(&mut self, what: &str, ready: impl Fn(&vt100::Screen) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ready(self.screen.screen()) {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.output.recv_timeout(left) {
                Ok(bytes) => self.receive(&bytes),
                Err(_) => panic!("{what}: screen is\n{}", self.screen.screen().contents()),
            }
        }
    }

    fn resize(&mut self, rows: u16, cols: u16) {
        self.screen
            .screen_mut()
            .set_size(nonzero(rows), nonzero(cols));
        self.master.resize(size(rows, cols)).unwrap();
    }

    fn exit_code(&mut self) -> u32 {
        self.child.wait().unwrap().exit_code()
    }
}

#[test]
fn passthrough_size_and_exit_code() {
    let runtime = Runtime::new("a");
    let mut terminal = runtime.spuk(&[]);
    terminal.expect("\x1b]30;%w\x07\x1b]0;SPUK 1\x07");
    terminal.send("stty size; pwd; echo $SPUK\r");
    terminal.expect("30 100\r\n/usr\r\n1\r\n");

    terminal.master.resize(size(40, 120)).unwrap();
    thread::sleep(Duration::from_millis(500));
    terminal.send("stty size\r");
    terminal.expect("40 120");

    terminal.send("printf '\\033]0;hello\\007'\r");
    terminal.expect("\x1b]0;SPUK 1: hello\x07");

    terminal.send("exit 7\r");
    terminal.expect("\x1b]30;%d : %n\x07");
    assert_eq!(terminal.exit_code(), 7);
    runtime.wait_for_list("No sessions.\n");
}

#[test]
fn a_terminal_without_a_size_gets_the_usual_one() {
    let runtime = Runtime::new("z0");
    let mut terminal = Terminal::start_sized(&runtime.0, &["-S", "blind"], size(0, 0));
    terminal.expect("$ ");
    terminal.send("stty size\r");
    terminal.expect("24 80");
}

#[test]
fn the_menu_goes_through_the_sessions_and_stays() {
    let runtime = Runtime::new("z1");
    let mut other = runtime.spuk(&["-S", "target"]);
    other.expect("$ ");
    other.send("echo here-is-$((40+2))\r");
    other.expect("here-is-42");
    other.send("\x01d");
    other.expect("detached");

    let mut terminal = runtime.spuk(&["-S", "start"]);
    terminal.expect("$ ");
    terminal.send("\x01");
    terminal.expect("Detach");
    // Ctrl+Down: the next session, its screen shows through, the menu stays.
    terminal.send("\x1b[1;5B");
    terminal.expect("SPUK 1 target");
    terminal.expect("here-is-42");
    runtime.wait_for_list("target\tattached\nstart\tdetached\n");
    // The prefix key goes on, Ctrl+Up goes back.
    terminal.send("\x01");
    terminal.expect("SPUK 2 start");
    runtime.wait_for_list("target\tdetached\nstart\tattached\n");
    terminal.send("\x1b[1;5A");
    terminal.expect("SPUK 1 target");
    terminal.send("\x1b");
    terminal.expect("\x1b[?1049l");
    runtime.wait_for_list("target\tattached\nstart\tdetached\n");
}

#[test]
fn session_survives_the_terminal() {
    let runtime = Runtime::new("b");
    let mut first = runtime.spuk(&[]);
    first.expect("$ ");
    first.send("X=42; (sleep 1; echo late$X) &\r");
    first.expect("$ ");
    runtime.wait_for_list("1\tattached\n");

    let mut intruder = runtime.spuk(&["-r", "1"]);
    intruder.expect("already attached");
    assert_eq!(intruder.exit_code(), 1);

    // Like closing the window.
    first.child.kill().unwrap();
    first.child.wait().unwrap();
    runtime.wait_for_list("1\tdetached\n");

    let mut second = runtime.spuk(&[]);
    second.expect("SPUK 2");
    second.child.kill().unwrap();
    runtime.wait_for_list("1\tdetached\n2\tdetached\n");
    let mut ambiguous = runtime.spuk(&["-r"]);
    ambiguous.expect("Which session?");
    ambiguous.send("\x1b");
    assert_eq!(ambiguous.exit_code(), 1);

    thread::sleep(Duration::from_millis(1200));
    let mut again = runtime.spuk(&["-r", "1"]);
    // Output from the detached time is part of the restored picture.
    again.expect("late42");
    again.send("echo value=$X; stty size\r");
    again.expect("value=42\r\n30 100");
    again.send("exit\r");
    assert_eq!(again.exit_code(), 0);
    runtime.wait_for_list("2\tdetached\n");

    let mut last = runtime.spuk(&["-r"]);
    last.expect("SPUK 2");
    last.send("exit\r");
    assert_eq!(last.exit_code(), 0);
    runtime.wait_for_list("No sessions.\n");
}

#[test]
fn keys_and_switches() {
    let runtime = Runtime::new("c");
    let mut first = runtime.spuk(&["-S", "build"]);
    first.expect("SPUK 1 build");
    first.expect("$ ");

    // Ctrl+A a gives the shell a real Ctrl+A.
    first.send("head -c2 | od -An -tx1\r");
    thread::sleep(Duration::from_millis(300));
    first.send("\x01a");
    first.expect("\x1b[?1049l");
    first.send("\r");
    first.expect("01 0a");

    // Ctrl+A shows the options, Esc goes back.
    first.send("\x01");
    first.expect("\x1b[?1049h");
    // The picture of the session stays behind the menu.
    first.expect("od -An");
    first.expect("detach");
    first.send("\x1b");
    first.expect("\x1b[?1049l");

    first.send("\x01d");
    first.expect("detached from session build");
    assert_eq!(first.exit_code(), 0);
    assert_eq!(runtime.list(), "build\tdetached\n");

    // Attached elsewhere: -d -r takes over. The screen is back.
    let mut second = runtime.spuk(&["-r", "build"]);
    second.expect("SPUK 1 build");
    second.expect("01 0a");
    let mut third = runtime.spuk(&["-d", "-r", "build"]);
    second.expect("detached from session build");
    assert_eq!(second.exit_code(), 0);
    third.expect("SPUK 1 build");

    // Detach from outside.
    let mut detacher = runtime.spuk(&["-d", "build"]);
    detacher.expect("Session build detached.");
    third.expect("detached from session build");
    assert_eq!(third.exit_code(), 0);

    // Kill: say no first, then confirm.
    let mut fourth = runtime.spuk(&["-r"]);
    fourth.expect("SPUK 1 build");
    fourth.send("\x01k");
    fourth.expect("Kill session");
    fourth.send("n");
    fourth.expect("\x1b[?1049l");
    fourth.send("echo still$((1+1))here\r");
    fourth.expect("still2here");
    fourth.send("\x01k");
    fourth.expect("Kill session");
    fourth.send("y");
    fourth.expect("session build ended");
    assert_eq!(fourth.exit_code(), 0);
    runtime.wait_for_list("No sessions.\n");
}

#[test]
fn equal_names_offer_a_choice() {
    let runtime = Runtime::new("g");
    for marker in ["one", "two"] {
        let script = format!("echo i-am-{marker}; sleep 30");
        let mut terminal = runtime.spuk(&["-S", "vim", "sh", "-c", &script]);
        terminal.expect(&format!("i-am-{marker}\r"));
        terminal.send("\x01d");
        terminal.expect("detached");
    }
    assert_eq!(runtime.list(), "vim\tdetached\nvim\tdetached\n");

    let mut second = runtime.spuk(&["-r", "vim"]);
    second.expect("Which session?");
    second.send("\x1b[B");
    second.send("\r");
    second.expect("i-am-two");

    // Only one is still detached: no question.
    let mut first = runtime.spuk(&["-r", "vim"]);
    first.expect("i-am-one");

    let mut quit = runtime.spuk(&["-S", "vim", "-X", "quit"]);
    quit.expect("Which session?");
    quit.send("\r");
    quit.expect("Session vim terminated.");
    first.expect("session vim ended");
    let mut last = runtime.spuk(&["-S", "2", "-X", "quit"]);
    assert_eq!(last.exit_code(), 0);
    runtime.wait_for_list("No sessions.\n");
}

#[test]
fn overlay_switches_renames_and_creates() {
    let runtime = Runtime::new("h");
    let mut other = runtime.spuk(&["-S", "target"]);
    other.expect("$ ");
    other.send("echo here-is-$((40+2))\r");
    other.expect("here-is-42");
    other.send("\x01d");
    other.expect("detached");

    let mut terminal = runtime.spuk(&["-S", "start"]);
    terminal.expect("$ ");
    // One row up is "target", Enter switches.
    terminal.send("\x01");
    terminal.expect("Detach");
    terminal.send("\x1b[A");
    // The selected button has a green background.
    terminal.expect("48;2;166;226;46m Switch ");
    terminal.send("\r");
    terminal.expect("SPUK 1 target");
    terminal.expect("here-is-42");
    runtime.wait_for_list("target\tattached\nstart\tdetached\n");

    // Rename the own session.
    terminal.send("\x01");
    terminal.expect("Detach");
    terminal.send("\x1b[C\x1b[C\r");
    terminal.expect("New name");
    terminal.send("done\r");
    terminal.expect("SPUK 1 done");
    terminal.send("\x1b");
    runtime.wait_for_list("done\tattached\nstart\tdetached\n");

    // New session from the menu.
    terminal.send("\x01");
    terminal.expect("Detach");
    terminal.send("\x1b[B\x1b[B\r");
    terminal.expect("Name of the new session");
    terminal.send("fresh\r");
    terminal.expect("SPUK 3 fresh");
    terminal.expect("$ ");
    runtime.wait_for_list("done\tdetached\nstart\tdetached\nfresh\tattached\n");

    // Ctrl+A and a digit switch directly, back and forth.
    terminal.send("\x011");
    terminal.expect("SPUK 1 done");
    terminal.send("\x013");
    terminal.expect("SPUK 3 fresh");
    terminal.send("\x017");
    terminal.expect("no session 7");
    terminal.send("\x1b");
    terminal.expect("\x1b[?1049l");

    // Ctrl+A n opens another one without asking.
    terminal.send("\x01n");
    terminal.expect("SPUK 4\x07");
    terminal.expect("$ ");
    runtime.wait_for_list("done\tdetached\nstart\tdetached\nfresh\tdetached\n4\tattached\n");

    for number in ["1", "2", "3", "4"] {
        let mut quit = runtime.spuk(&["-S", number, "-X", "quit"]);
        assert_eq!(quit.exit_code(), 0);
    }
    runtime.wait_for_list("No sessions.\n");
}

#[test]
fn quit_ends_stubborn_shells_too() {
    let runtime = Runtime::new("d");
    let mut terminal = runtime.spuk(&["-S", "stubborn"]);
    terminal.expect("$ ");
    terminal.send("trap '' HUP; echo ready$((1+1))\r");
    terminal.expect("ready2");

    let mut quit = runtime.spuk(&["-S", "stubborn", "-X", "quit"]);
    quit.expect("Session stubborn terminated.");
    assert_eq!(quit.exit_code(), 0);
    terminal.expect("session stubborn ended");
    runtime.wait_for_list("No sessions.\n");
}

#[test]
fn full_screen_is_left_on_detach_and_restored() {
    let runtime = Runtime::new("e");
    let mut first = runtime.spuk(&["-S", "full"]);
    first.expect("$ ");
    first.send("printf '\\033[?1049h\\033[?1000hMIDDLE'; sleep 30\r");
    first.expect("\x1b[?1000hMIDDLE");
    first.send("\x01d");
    first.expect("\x1b[?1049l");
    first.expect("\x1b[?1000l");
    first.expect("detached");
    assert_eq!(first.exit_code(), 0);

    let mut second = runtime.spuk(&["-r", "full"]);
    second.expect("\x1b[?1049h");
    second.expect("MIDDLE");
    second.expect("\x1b[?1000h");
    let mut quit = runtime.spuk(&["-S", "full", "-X", "quit"]);
    assert_eq!(quit.exit_code(), 0);
    runtime.wait_for_list("No sessions.\n");
}

#[test]
fn command_in_a_new_session() {
    let runtime = Runtime::new("f");
    let mut first = runtime.spuk(&["sh", "-c", "echo name=$SPUK arg=$0; sleep 30", "-x y"]);
    first.expect("SPUK 1 sh\x07");
    first.expect("name=sh arg=-x y");
    first.send("\x01d");
    first.expect("detached");

    // The list shows what is running. Some `sh` replace themselves with the last
    // command, so only that one counts.
    let row = runtime.rows().remove(0);
    assert_eq!(row[..2], ["1", "sh"]);
    assert!(row[4].contains("sleep 30"), "{row:?}");
    assert!(row[2].parse::<u32>().unwrap() > 1);
    let mut shell = runtime.spuk(&["-S", "z"]);
    shell.expect("$ ");
    assert_eq!(runtime.rows()[1][4], "sh");
    shell.send("sleep 20\r");
    let deadline = Instant::now() + Duration::from_secs(5);
    while runtime.rows()[1][4] != "sleep 20" {
        assert!(Instant::now() < deadline, "{:?}", runtime.rows());
        thread::sleep(Duration::from_millis(50));
    }
    // The PID belongs to the command shown.
    let pid = runtime.rows()[1][2].clone();
    let cmdline = std::fs::read_to_string(format!("/proc/{pid}/cmdline")).unwrap();
    assert!(cmdline.starts_with("sleep"), "{cmdline:?}");

    // The number can be used instead of the name.
    let mut detach = runtime.spuk(&["-d", "2"]);
    detach.expect("Session z detached.");
    shell.expect("detached");
    let mut quit = runtime.spuk(&["-S", "2", "-X", "quit"]);
    quit.expect("Session z terminated.");
    assert_eq!(quit.exit_code(), 0);

    let mut digits = runtime.spuk(&["-S", "7"]);
    digits.expect("reserved");
    assert_eq!(digits.exit_code(), 1);

    // The same command again: same name, another number.
    let mut second = runtime.spuk(&["/bin/sh", "-c", "echo name=$SPUK; sleep 30"]);
    second.expect("name=sh\r");
    second.send("\x01d");
    second.expect("detached");

    // A name of one's own takes precedence. Short commands still show output.
    let mut third = runtime.spuk(&["-S", "short", "sh", "-c", "echo finished; exit 3"]);
    third.expect("finished");
    third.expect("session short ended");
    assert_eq!(third.exit_code(), 3);

    let mut missing = runtime.spuk(&["does-not-exist"]);
    missing.expect("session not started");
    assert_eq!(missing.exit_code(), 1);

    for name in ["1", "2"] {
        let mut quit = runtime.spuk(&["-S", name, "-X", "quit"]);
        assert_eq!(quit.exit_code(), 0);
    }
    runtime.wait_for_list("No sessions.\n");
}

#[test]
fn inside_a_session_we_switch_instead_of_nesting() {
    let runtime = Runtime::new("i");
    let spuk = env!("CARGO_BIN_EXE_spuk");

    // Like logging in via SSH: create it, because there is no "default" yet.
    let mut terminal = runtime.spuk(&["-d", "-R", "default"]);
    terminal.expect("SPUK 1 default");
    terminal.expect("$ ");

    terminal.send(&format!("{spuk} -S second\r"));
    terminal.expect("SPUK 2 second");
    terminal.expect("$ ");
    runtime.wait_for_list("default\tdetached\nsecond\tattached\n");

    terminal.send(&format!("{spuk} -R second\r"));
    terminal.expect("already is session second");

    // Back with -r, there again with -R.
    terminal.send(&format!("{spuk} -r default\r"));
    terminal.expect("SPUK 1 default");
    runtime.wait_for_list("default\tattached\nsecond\tdetached\n");
    terminal.send(&format!("{spuk} -R second\r"));
    terminal.expect("SPUK 2 second");

    // When a session ends, we return to the previous one.
    terminal.send("exit\r");
    terminal.expect("SPUK 1 default");
    runtime.wait_for_list("default\tattached\n");

    // A command runs alongside as well, not inside.
    terminal.send(&format!("{spuk} sh -c 'echo nr=$SPUK_NR; sleep 1'\r"));
    terminal.expect("SPUK 2 sh");
    terminal.expect("nr=2");
    terminal.expect("SPUK 1 default");

    // A second login takes over "default".
    let mut again = runtime.spuk(&["-d", "-R", "default"]);
    again.expect("SPUK 1 default");
    terminal.expect("detached from session default");
    assert_eq!(terminal.exit_code(), 0);

    again.send("exit\r");
    assert_eq!(again.exit_code(), 0);
    runtime.wait_for_list("No sessions.\n");
}

fn installed(program: &str) -> bool {
    let found = std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()));
    if !found {
        eprintln!("{program} is not installed, test skipped");
    }
    found
}

#[test]
fn vim_survives_menu_detach_and_resize() {
    if !installed("vim") {
        return;
    }
    let runtime = Runtime::new("j");
    let file = runtime.0.join("text");
    std::fs::write(&file, "first line\nsecond line äöü 漢字\n").unwrap();
    let path = file.to_str().unwrap();

    let mut first = runtime.spuk(&["-S", "ed", "vim", "--clean", "-n", path]);
    first.wait_screen("vim starts", |s| {
        s.alternate_screen() && s.contents().contains("second line äöü 漢字")
    });
    first.send("Goinserted\x1b");
    first.wait_screen("text is inserted", |s| {
        s.contents().contains("inserted") && !s.contents().contains("INSERT")
    });
    // The ruler shows the cursor position once vim is done.
    first.wait_screen("cursor settles", |s| s.cursor_position() == (2, 7));
    let before = first.screen.screen().contents();

    // The menu is drawn over vim, closing it restores the picture.
    first.send("\x01");
    first.wait_screen("menu opens", |s| s.contents().contains("SPUK"));
    first.send("\x1b");
    first.wait_screen("menu closes", |s| {
        s.contents() == before && s.cursor_position() == (2, 7)
    });

    first.send("\x01d");
    first.wait_screen("detached", |s| {
        !s.alternate_screen() && s.contents().contains("detached from session ed")
    });
    assert_eq!(first.exit_code(), 0);

    let mut second = runtime.spuk(&["-r", "ed"]);
    second.wait_screen("picture returns", |s| {
        s.alternate_screen() && s.contents() == before && s.cursor_position() == (2, 7)
    });

    // vim learns about the new size and puts its messages into the last row.
    second.resize(20, 60);
    second.wait_screen("vim repaints", |s| {
        s.rows(0, 60).last().is_some_and(|row| row.contains("3,8"))
    });
    second.send(":echo &lines &columns\r");
    second.wait_screen("resized", |s| {
        s.rows(0, 60)
            .last()
            .is_some_and(|row| row.starts_with("20 60"))
    });

    second.send(":wq\r");
    second.wait_screen("vim ends", |s| {
        !s.alternate_screen() && s.contents().contains("session ed ended")
    });
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .ends_with("inserted\n")
    );
    runtime.wait_for_list("No sessions.\n");
}

#[test]
fn htop_survives_menu_and_detach() {
    if !installed("htop") {
        return;
    }
    let runtime = Runtime::new("k");
    // The function key bar fills the last row.
    let running = |s: &vt100::Screen| {
        s.alternate_screen()
            && s.contents().contains("PID")
            && s.rows(0, 100)
                .last()
                .is_some_and(|row| row.contains("Quit"))
    };

    let mut first = runtime.spuk(&["-S", "top", "htop"]);
    first.wait_screen("htop starts", running);
    first.send("\x01");
    first.wait_screen("menu opens", |s| s.contents().contains("1-9,0 switch"));
    first.send("\x1b");
    first.wait_screen("menu closes", |s| {
        running(s) && !s.contents().contains("1-9,0 switch")
    });

    first.send("\x01d");
    first.wait_screen("detached", |s| {
        !s.alternate_screen() && s.contents().contains("detached from session top")
    });
    assert_eq!(
        first.screen.screen().mouse_protocol_mode(),
        vt100::MouseProtocolMode::None
    );

    let mut second = runtime.spuk(&["-r", "top"]);
    second.wait_screen("htop returns", running);
    assert!(!second.screen.screen().contents().contains("1-9,0 switch"));
    second.send("q");
    second.wait_screen("htop ends", |s| {
        !s.alternate_screen() && s.contents().contains("session top ended")
    });
    runtime.wait_for_list("No sessions.\n");
}

#[test]
fn the_list_is_coloured_on_a_terminal_only() {
    let runtime = Runtime::new("m");
    assert_eq!(runtime.list(), "No sessions.\n");
    let mut terminal = runtime.spuk(&["-ls"]);
    // Purple frame on the background of the terminal.
    terminal.expect("\x1b[0;49m\x1b[38;2;174;129;255m");
    terminal.expect("No sessions.");
    assert_eq!(terminal.exit_code(), 0);
}

#[test]
fn help_and_version_show_the_logo_on_a_terminal() {
    let runtime = Runtime::new("l");
    let version = concat!("spuk ", env!("CARGO_PKG_VERSION"));
    for (switch, last) in [("-v", version), ("--help", "switch to session 1-9 or 10")] {
        let mut terminal = runtime.spuk(&[switch]);
        terminal.expect("\x1b[38;2;166;226;46m");
        terminal.expect(version);
        terminal.expect(last.strip_prefix(version).unwrap_or(last));
        assert_eq!(terminal.exit_code(), 0);
    }

    let piped = std::process::Command::new(env!("CARGO_BIN_EXE_spuk"))
        .arg("-v")
        .output()
        .unwrap();
    let website = "https://dtnprt.github.io/spuk/";
    assert_eq!(piped.stdout, format!("{version}\n{website}\n").as_bytes());
}

#[test]
fn pkgbuild_has_the_current_version() {
    let line = concat!("_version=", env!("CARGO_PKG_VERSION"), "\n");
    assert!(include_str!("../packaging/arch/PKGBUILD").contains(line));
}

/// What programs such as Claude Code send to have `Ctrl+A` and others encoded:
/// the kitty keyboard protocol and `modifyOtherKeys`.
const EXTENDED: &str = "printf '\\033[>5u\\033[>4;2m'; echo on$((1+1))\r";

#[test]
fn encoded_ctrl_a_opens_the_menu() {
    // Kitty, with Caps Lock and Num Lock, with an event type, with the key of
    // the base layout, and `modifyOtherKeys`.
    for (tag, prefix) in [
        "\x1b[97;5u",
        "\x1b[97;197u",
        "\x1b[97;5:1u",
        "\x1b[1092::97;5u",
        "\x1b[27;5;97~",
    ]
    .iter()
    .enumerate()
    {
        let runtime = Runtime::new(&format!("n{tag}"));
        let mut terminal = runtime.spuk(&[]);
        terminal.expect("$ ");
        terminal.send(EXTENDED);
        terminal.expect("on2");
        terminal.send(prefix);
        terminal.expect(" SPUK ");
        // The release of the keys is not a key of the menu.
        terminal.send("\x1b[97;5:3u");
        terminal.send("\x1b[100u");
        terminal.expect("detached from session");
        assert_eq!(terminal.exit_code(), 0);
    }
}

#[test]
fn encoded_keys_in_the_menu_and_split_sequences() {
    let runtime = Runtime::new("o");
    let mut terminal = runtime.spuk(&["-S", "keys"]);
    terminal.expect("$ ");
    terminal.send(EXTENDED);
    terminal.expect("on2");

    // Arriving in pieces, closed again by an encoded Esc.
    for piece in ["\x1b", "[9", "7;5", "u"] {
        terminal.send(piece);
        thread::sleep(Duration::from_millis(20));
    }
    terminal.expect(" SPUK ");
    terminal.send("\x1b[27u");
    terminal.expect("\x1b[?1049l");

    // `q` closes the menu, plain and encoded.
    for q in ["q", "\x1b[113u"] {
        terminal.send("\x1b[97;5u");
        terminal.expect(" SPUK ");
        terminal.send(q);
        terminal.expect("\x1b[?1049l");
    }

    // Right arrow to "Detach", encoded Enter.
    terminal.send("\x1b[27;5;97~");
    terminal.expect(" SPUK ");
    terminal.send("\x1b[1;129C");
    terminal.send("\x1b[13u");
    terminal.expect("detached from session keys");
    assert_eq!(terminal.exit_code(), 0);
}

#[test]
fn ctrl_a_a_passes_on_the_encoding_and_other_keys_stay() {
    let runtime = Runtime::new("q");
    let mut terminal = runtime.spuk(&[]);
    terminal.expect("$ ");
    terminal.send(
        "printf '\\033[>5u'; stty raw -echo; echo go$((1+1)); head -c17 | od -An -c; stty sane\r",
    );
    terminal.expect("go2");
    // Ctrl+B, then Ctrl+A a, then a lone Esc.
    terminal.send("\x1b[98;5u");
    terminal.send("\x1b[97;133u");
    terminal.expect(" SPUK ");
    terminal.send("\x1b[97u");
    terminal.expect("\x1b[?1049l");
    terminal.send("\x1b");
    // 17 bytes: 16 in the first line of `od`, the lone Esc in the second.
    terminal.expect("033   [   9   8   ;   5   u 033   [   9   7   ;   1   3   3   u");
    terminal.expect("033");
}

#[test]
fn the_keyboard_mode_is_reset_and_restored() {
    let runtime = Runtime::new("r");
    let mut first = runtime.spuk(&["-S", "mode"]);
    first.expect("$ ");
    first.send(EXTENDED);
    first.expect("on2");
    first.send("\x1b[97;5u");
    first.expect(" SPUK ");
    first.send("d");
    // Popped and reset on the way out.
    first.expect("\x1b[<1u");
    first.expect("\x1b[>4m");
    assert_eq!(first.exit_code(), 0);

    let mut second = runtime.spuk(&["-r", "mode"]);
    second.expect("\x1b[>5u");
    second.expect("\x1b[>4;2m");

    // Switching to a new session leaves the mode behind, going back restores it.
    second.send("\x1b[97;5u");
    second.expect(" SPUK ");
    second.send("n");
    second.expect("\x1b[<1u");
    second.expect("SPUK 2");
    second.send("exit\r");
    second.expect("SPUK 1 mode");
    second.expect("\x1b[>5u");
}

#[test]
fn ctrl_space_opens_the_menu_unless_set_otherwise() {
    let runtime = Runtime::new("s").settings(None);
    let mut terminal = runtime.spuk(&["-S", "space"]);
    terminal.expect("$ ");
    // Ctrl+A belongs to the shell now; Ctrl+Space a passes on the NUL byte.
    terminal.send("stty raw -echo; echo go$((1+1)); head -c2 | od -An -tx1; stty sane\r");
    terminal.expect("go2");
    terminal.send("\x01");
    terminal.send("\0");
    terminal.expect(" SPUK ");
    terminal.send("a");
    terminal.expect("01 00");
    for prefix in ["\x1b[32;5u", "\x1b[27;5;32~"] {
        terminal.send(prefix);
        terminal.expect(" SPUK ");
        terminal.send("q");
        terminal.expect("\x1b[?1049l");
    }
    terminal.send("\0d");
    terminal.expect("detached from session space");
    assert_eq!(terminal.exit_code(), 0);

    let runtime = runtime.settings(Some("prefix = ctrl+b\n"));
    let mut again = runtime.spuk(&["-r", "space"]);
    again.expect("SPUK 1 space");
    again.send("\x02d");
    again.expect("detached from session space");
    assert_eq!(again.exit_code(), 0);

    // A mistake is reported, and no session is left behind.
    let runtime = runtime.settings(Some("prefix = f1\n"));
    let mut wrong = runtime.spuk(&["-S", "never"]);
    wrong.expect("line 1: f1 cannot be the prefix");
    assert_eq!(wrong.exit_code(), 1);
    assert_eq!(runtime.list(), "space\tdetached\n");
    let mut help = runtime.spuk(&["--help"]);
    help.expect("cannot be the prefix");
    help.expect("Ctrl+Space");
    assert_eq!(help.exit_code(), 0);
    assert_eq!(runtime.spuk(&["-S", "space", "-X", "quit"]).exit_code(), 0);
}

impl Runtime {
    /// Calls spuk like a script does: without a terminal.
    fn call(&self, args: &[&str]) -> (i32, String, String) {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_spuk"))
            .args(args)
            .current_dir(&self.0)
            .env("XDG_RUNTIME_DIR", &self.0)
            .env("HOME", &self.0)
            .env_remove("SPUK")
            .env_remove("SPUK_NR")
            .env_remove("SPUK_PID")
            .output()
            .unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        let code = output.status.code().unwrap_or(-1);
        (code, text(output.stdout), text(output.stderr))
    }

    /// An order that has to work.
    fn order(&self, session: &str, words: &[&str]) -> String {
        let args = [&["-S", session, "-X"], words].concat();
        let (code, out, err) = self.call(&args);
        assert_eq!(code, 0, "{words:?}: {err}");
        out
    }

    fn wait_for_file(&self, name: &str, wanted: &str) {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let text = std::fs::read_to_string(self.0.join(name)).unwrap_or_default();
            if text.contains(wanted) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "{name} lacks {wanted:?}: {text:?}"
            );
            thread::sleep(Duration::from_millis(50));
        }
    }
}

/// A detached session running `/bin/sh`.
fn detached(runtime: &Runtime, name: &str) {
    let mut terminal = runtime.spuk(&["-S", name]);
    terminal.expect("$ ");
    assert_eq!(runtime.call(&["-d", name]).0, 0);
    terminal.expect("detached from session");
    assert_eq!(terminal.exit_code(), 0);
}

#[test]
fn a_session_is_operated_from_outside() {
    let runtime = Runtime::new("t");
    detached(&runtime, "bot");

    runtime.order("bot", &["log", "all.log"]);
    runtime.order("bot", &["stuff", "echo sum=$((40+2))\\n"]);
    runtime.order("bot", &["wait", "-t", "10", "text", "sum=42"]);
    runtime.order("bot", &["wait", "-t", "10", "quiet", "1"]);
    let screen = runtime.order("bot", &["hardcopy"]);
    assert!(screen.contains("\nsum=42\n"), "{screen:?}");
    runtime.wait_for_file("all.log", "sum=42");
    runtime.order("bot", &["log", "off"]);

    // Lines that left the screen only come with the scrollback.
    runtime.order("bot", &["stuff", "seq 100; echo end$((1+1))\\n"]);
    runtime.order("bot", &["wait", "-t", "10", "text", "end2"]);
    assert!(!runtime.order("bot", &["hardcopy"]).contains("\n5\n"));
    runtime.order("bot", &["hardcopy", "-h", "all.txt"]);
    runtime.wait_for_file("all.txt", "\n5\n");
    let log = std::fs::read_to_string(runtime.0.join("all.log")).unwrap();
    assert!(!log.contains("end2"));

    let (code, _, err) = runtime.call(&["-S", "bot", "-X", "wait", "-t", "1", "text", "never"]);
    assert_eq!((code, err.as_str()), (1, "spuk: timed out\n"));

    // The list: news since the last client, the directory, JSON.
    let list = runtime.full_list();
    let row: Vec<&str> = list.lines().nth(1).unwrap().split_whitespace().collect();
    assert_eq!((row[3], row[5], row[6]), ("detached", "output", "/usr"));
    runtime.order("bot", &["sessionname", "robot"]);
    let json = runtime.call(&["-ls", "--json"]).1;
    for wanted in [
        "\"number\": 1",
        "\"name\": \"robot\"",
        "\"attached\": false",
        "\"directory\": \"/usr\"",
        "\"output\": true",
        "\"bell\": false",
    ] {
        assert!(json.contains(wanted), "{wanted}: {json}");
    }
    assert_eq!(runtime.call(&["--names"]).1, "robot\n");

    // Ctrl+C and the end.
    runtime.order("robot", &["stuff", "sleep 100\\n"]);
    thread::sleep(Duration::from_millis(500));
    runtime.order("robot", &["stuff", "^Cexit\\n"]);
    runtime.order("robot", &["wait", "-t", "10"]);
    runtime.wait_for_list("No sessions.\n");
    // Waiting for the end of what is gone already.
    let (code, _, err) = runtime.call(&["-S", "robot", "-X", "wait"]);
    assert_eq!(
        (code, err.as_str()),
        (0, "spuk: no session robot, nothing to wait for\n")
    );
    assert_eq!(runtime.call(&["-S", "robot", "-X", "hardcopy"]).0, 1);
}

#[test]
fn watching_changes_nothing() {
    let runtime = Runtime::new("u");
    let mut owner = runtime.spuk(&["-S", "show"]);
    owner.expect("$ ");
    owner.send("echo before$((1+1))\r");
    owner.expect("before2");

    let mut watcher = runtime.spuk(&["--watch", "show"]);
    watcher.expect("(watching)");
    watcher.expect("before2");
    owner.send("echo live$((2+2)); stty size\r");
    watcher.expect("live4");
    // What the watcher types goes nowhere.
    watcher.send("echo intruder\r");
    thread::sleep(Duration::from_millis(300));
    assert!(!runtime.order("show", &["hardcopy"]).contains("intruder"));
    assert!(
        runtime
            .call(&["-ls", "--json"])
            .1
            .contains("\"watchers\": 1")
    );
    watcher.send("q");
    watcher.expect("stopped watching session show");
    assert_eq!(watcher.exit_code(), 0);

    let mut second = runtime.spuk(&["--watch"]);
    second.expect("live4");
    owner.send("exit\r");
    second.expect("session show ended");
    assert_eq!(second.exit_code(), 0);
}

#[test]
fn the_prefix_twice_goes_back_and_forth() {
    let runtime = Runtime::new("v");
    let mut terminal = runtime.spuk(&["-S", "one"]);
    terminal.expect("$ ");
    terminal.send("\x01\x01");
    terminal.expect("no previous session");
    terminal.send("n");
    terminal.expect("SPUK 2");
    terminal.expect("$ ");
    terminal.send("\x01");
    terminal.expect(" SPUK ");
    terminal.send("\x01");
    terminal.expect("SPUK 1 one");
    terminal.send("\x01\x01");
    terminal.expect("SPUK 2");
    // After another key the prefix means nothing special.
    terminal.send("\x01\x1b[B\x01q");
    terminal.expect("\x1b[?1049l");
    runtime.wait_for_list("one\tdetached\n2\tattached\n");
    // Filtering and Enter.
    terminal.send("\x01/one\r");
    terminal.expect("SPUK 1 one");
    for number in ["1", "2"] {
        runtime.order(number, &["quit"]);
    }
}

#[test]
fn the_user_is_notified_about_detached_sessions() {
    let runtime = Runtime::new("w").settings(Some(
        "prefix = ctrl+a\nscrollback = 10\nnotify_after = 1\n\
         notify = echo \"$SPUK_EVENT $SPUK_SESSION $SPUK_NUMBER\" >> \"$HOME/events\"\n",
    ));
    detached(&runtime, "job");

    runtime.order("job", &["stuff", "printf '\\\\a'\\n"]);
    runtime.wait_for_file("events", "bell job 1\n");
    assert!(runtime.full_list().contains(" bell "));

    runtime.order("job", &["stuff", "sleep 2\\n"]);
    runtime.wait_for_file("events", "finished job 1\n");

    // The configured length of the scrollback.
    runtime.order("job", &["stuff", "seq 200; echo end$((1+1))\\n"]);
    runtime.order("job", &["wait", "-t", "10", "text", "end2"]);
    let all = runtime.order("job", &["hardcopy", "-h"]);
    let lines = all.lines().count();
    assert!((30..=40).contains(&lines), "{lines}: {all:?}");

    runtime.order("job", &["stuff", "exit\\n"]);
    runtime.wait_for_file("events", "ended job 1\n");
}

#[test]
fn completion_scripts_are_valid() {
    let runtime = Runtime::new("x");
    for (shell, check) in [("bash", "-n"), ("zsh", "-n"), ("fish", "--no-execute")] {
        let (code, script, _) = runtime.call(&["--completion", shell]);
        assert_eq!(code, 0);
        if installed(shell) {
            let file = runtime.0.join(shell);
            std::fs::write(&file, script).unwrap();
            let status = std::process::Command::new(shell)
                .arg(check)
                .arg(file)
                .status()
                .unwrap();
            assert!(status.success(), "{shell}");
        }
    }
    assert!(
        runtime
            .call(&["--completion", "powershell"])
            .1
            .contains("Register-ArgumentCompleter")
    );
    assert_eq!(runtime.call(&["--completion", "tcsh"]).0, 1);
}

#[test]
fn the_menu_saves_the_scrollback() {
    let runtime = Runtime::new("y");
    let mut terminal = runtime.spuk(&["-S", "keep"]);
    terminal.expect("$ ");
    terminal.send("seq 3000; echo end$((1+1))\r");
    terminal.expect("end2");
    terminal.send("\x01s");
    terminal.expect("~/spuk-keep.txt");
    terminal.send("\r");
    terminal.expect("Saved ");
    let saved = std::fs::read_to_string(runtime.0.join("spuk-keep.txt")).unwrap();
    // More than the 2000 lines of earlier versions.
    assert!(saved.contains("\n1\n2\n") && saved.contains("\n3000\nend2\n"));
    // Nothing is overwritten.
    terminal.send("s");
    terminal.expect("~/spuk-keep-2.txt");
    terminal.send("\x15spuk-keep.txt\r");
    terminal.expect("cannot write");
    assert_eq!(runtime.call(&["-S", "keep", "-X", "quit"]).0, 0);
}

#[test]
fn names_are_abbreviated_and_exit_leads_back() {
    let runtime = Runtime::new("z");
    let mut terminal = runtime.spuk(&["-S", "notebook"]);
    terminal.expect("$ ");
    terminal.send("\x01n");
    terminal.expect("SPUK 2");
    terminal.expect("$ ");
    // The end of a session switched to leads back.
    terminal.send("exit\r");
    terminal.expect("SPUK 1 notebook");
    assert_eq!(runtime.call(&["-d", "note"]).0, 0);
    terminal.expect("detached from session notebook");
    // Orders insist on the whole name.
    assert_eq!(runtime.call(&["-S", "note", "-X", "quit"]).0, 1);
    let mut again = runtime.spuk(&["-r", "note"]);
    again.expect("SPUK 1 notebook");
    again.send("exit\r");
    again.expect("session notebook ended");
}
