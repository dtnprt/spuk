//! Startet spuk in einem eigenen PTY und bedient es wie ein Benutzer.
#![cfg(unix)]

use std::io::{Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

fn size(rows: u16, cols: u16) -> PtySize {
    PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// Eigenes Laufzeitverzeichnis, damit echte Sessions unberührt bleiben.
struct Runtime(PathBuf);

impl Runtime {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("spk-{tag}-{}", std::process::id()));
        std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        Self(dir)
    }

    fn spuk(&self, args: &[&str]) -> Terminal {
        Terminal::start(&self.0, args)
    }

    /// Zeilen von `-ls`: Nummer, Name, PID, Zustand, Befehl.
    fn rows(&self) -> Vec<[String; 5]> {
        self.full_list()
            .lines()
            .skip(1)
            .map(|line| {
                let mut words = line.split_whitespace().map(str::to_owned);
                let mut next = || words.next().unwrap_or_default();
                let fixed = [next(), next(), next(), next()];
                let [number, name, pid, state] = fixed;
                let command = words.collect::<Vec<_>>().join(" ");
                [number, name, pid, state, command]
            })
            .collect()
    }

    /// Nur Name und Zustand je Session.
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
            assert!(Instant::now() < deadline, "-ls zeigt {:?}", self.list());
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
}

impl Terminal {
    fn start(runtime: &Path, args: &[&str]) -> Self {
        let pair = native_pty_system().openpty(size(30, 100)).unwrap();
        let mut command = CommandBuilder::new(env!("CARGO_BIN_EXE_spuk"));
        command.args(args);
        command.env("XDG_RUNTIME_DIR", runtime);
        command.env("SHELL", "/bin/sh");
        command.env("PS1", "$ ");
        command.env("KONSOLE_VERSION", "260803");
        // Die Tests dürfen auch in einer spuk-Session laufen.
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
        }
    }

    fn send(&mut self, text: &str) {
        self.writer.write_all(text.as_bytes()).unwrap();
    }

    /// Wartet auf `text` und verbraucht die Ausgabe bis dahin.
    fn expect(&mut self, text: &str) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(at) = self.seen.find(text) {
                self.seen.drain(..at + text.len());
                return;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            match self.output.recv_timeout(left) {
                Ok(bytes) => self.seen.push_str(&String::from_utf8_lossy(&bytes)),
                Err(_) => panic!("{text:?} nicht gefunden in {:?}", self.seen),
            }
        }
    }

    fn exit_code(&mut self) -> u32 {
        self.child.wait().unwrap().exit_code()
    }
}

#[test]
fn durchreichen_groesse_und_exit_code() {
    let runtime = Runtime::new("a");
    let mut terminal = runtime.spuk(&[]);
    terminal.expect("\x1b]30;%w\x07\x1b]0;SPUK 1\x07");
    terminal.send("stty size; pwd; echo $SPUK\r");
    terminal.expect("30 100\r\n/usr\r\n1\r\n");

    terminal.master.resize(size(40, 120)).unwrap();
    thread::sleep(Duration::from_millis(500));
    terminal.send("stty size\r");
    terminal.expect("40 120");

    terminal.send("printf '\\033]0;hallo\\007'\r");
    terminal.expect("\x1b]0;SPUK 1: hallo\x07");

    terminal.send("exit 7\r");
    terminal.expect("\x1b]30;%d : %n\x07");
    assert_eq!(terminal.exit_code(), 7);
    runtime.wait_for_list("Keine Sessions.\n");
}

#[test]
fn session_ueberlebt_das_terminal() {
    let runtime = Runtime::new("b");
    let mut first = runtime.spuk(&[]);
    first.expect("$ ");
    first.send("X=42; (sleep 1; echo spaet$X) &\r");
    first.expect("$ ");
    runtime.wait_for_list("1\tverbunden\n");

    let mut intruder = runtime.spuk(&["-r", "1"]);
    intruder.expect("bereits verbunden");
    assert_eq!(intruder.exit_code(), 1);

    // Wie beim Schließen des Fensters.
    first.child.kill().unwrap();
    first.child.wait().unwrap();
    runtime.wait_for_list("1\tgetrennt\n");

    let mut second = runtime.spuk(&[]);
    second.expect("SPUK 2");
    second.child.kill().unwrap();
    runtime.wait_for_list("1\tgetrennt\n2\tgetrennt\n");
    let mut ambiguous = runtime.spuk(&["-r"]);
    ambiguous.expect("Welche Session?");
    ambiguous.send("\x1b");
    assert_eq!(ambiguous.exit_code(), 1);

    thread::sleep(Duration::from_millis(1200));
    let mut again = runtime.spuk(&["-r", "1"]);
    // Ausgabe aus der getrennten Zeit ist im wiederhergestellten Bild.
    again.expect("spaet42");
    again.send("echo wert=$X; stty size\r");
    again.expect("wert=42\r\n30 100");
    again.send("exit\r");
    assert_eq!(again.exit_code(), 0);
    runtime.wait_for_list("2\tgetrennt\n");

    let mut last = runtime.spuk(&["-r"]);
    last.expect("SPUK 2");
    last.send("exit\r");
    assert_eq!(last.exit_code(), 0);
    runtime.wait_for_list("Keine Sessions.\n");
}

#[test]
fn tasten_und_schalter() {
    let runtime = Runtime::new("c");
    let mut first = runtime.spuk(&["-S", "bau"]);
    first.expect("SPUK 1 bau");
    first.expect("$ ");

    // Ctrl+A a liefert der Shell ein echtes Ctrl+A.
    first.send("head -c2 | od -An -tx1\r");
    thread::sleep(Duration::from_millis(300));
    first.send("\x01a");
    first.expect("\x1b[?1049l");
    first.send("\r");
    first.expect("01 0a");

    // Ctrl+A zeigt die Möglichkeiten, Esc führt zurück.
    first.send("\x01");
    first.expect("\x1b[?1049h");
    // Hinter dem Menü steht das Bild der Session.
    first.expect("od -An");
    first.expect("trennen");
    first.send("\x1b");
    first.expect("\x1b[?1049l");

    first.send("\x01d");
    first.expect("von Session bau getrennt");
    assert_eq!(first.exit_code(), 0);
    assert_eq!(runtime.list(), "bau\tgetrennt\n");

    // Anderswo verbunden: -d -r übernimmt. Der Bildschirm ist wieder da.
    let mut second = runtime.spuk(&["-r", "bau"]);
    second.expect("SPUK 1 bau");
    second.expect("01 0a");
    let mut third = runtime.spuk(&["-d", "-r", "bau"]);
    second.expect("von Session bau getrennt");
    assert_eq!(second.exit_code(), 0);
    third.expect("SPUK 1 bau");

    // Von außen trennen.
    let mut detacher = runtime.spuk(&["-d", "bau"]);
    detacher.expect("Session bau getrennt.");
    third.expect("von Session bau getrennt");
    assert_eq!(third.exit_code(), 0);

    // Killen: erst verneinen, dann bestätigen.
    let mut fourth = runtime.spuk(&["-r"]);
    fourth.expect("SPUK 1 bau");
    fourth.send("\x01k");
    fourth.expect("killen?");
    fourth.send("n");
    fourth.expect("\x1b[?1049l");
    fourth.send("echo noch$((1+1))da\r");
    fourth.expect("noch2da");
    fourth.send("\x01k");
    fourth.expect("killen?");
    fourth.send("y");
    fourth.expect("Session bau beendet");
    assert_eq!(fourth.exit_code(), 0);
    runtime.wait_for_list("Keine Sessions.\n");
}

#[test]
fn gleiche_namen_werden_zur_auswahl_gestellt() {
    let runtime = Runtime::new("g");
    for marker in ["eins", "zwei"] {
        let script = format!("echo ich-bin-{marker}; sleep 30");
        let mut terminal = runtime.spuk(&["-S", "vim", "sh", "-c", &script]);
        terminal.expect(&format!("ich-bin-{marker}\r"));
        terminal.send("\x01d");
        terminal.expect("getrennt");
    }
    assert_eq!(runtime.list(), "vim\tgetrennt\nvim\tgetrennt\n");

    let mut second = runtime.spuk(&["-r", "vim"]);
    second.expect("Welche Session?");
    second.send("\x1b[B");
    second.send("\r");
    second.expect("ich-bin-zwei");

    // Nur noch eine ist getrennt: keine Rückfrage.
    let mut first = runtime.spuk(&["-r", "vim"]);
    first.expect("ich-bin-eins");

    let mut quit = runtime.spuk(&["-S", "vim", "-X", "quit"]);
    quit.expect("Welche Session?");
    quit.send("\r");
    quit.expect("Session vim beendet.");
    first.expect("Session vim beendet");
    let mut last = runtime.spuk(&["-S", "2", "-X", "quit"]);
    assert_eq!(last.exit_code(), 0);
    runtime.wait_for_list("Keine Sessions.\n");
}

#[test]
fn overlay_wechselt_benennt_um_und_legt_an() {
    let runtime = Runtime::new("h");
    let mut other = runtime.spuk(&["-S", "ziel"]);
    other.expect("$ ");
    other.send("echo hier-ist-$((40+2))\r");
    other.expect("hier-ist-42");
    other.send("\x01d");
    other.expect("getrennt");

    let mut terminal = runtime.spuk(&["-S", "start"]);
    terminal.expect("$ ");
    // Eine Zeile nach oben liegt "ziel", Enter wechselt.
    terminal.send("\x01");
    terminal.expect("Trennen");
    terminal.send("\x1b[A");
    // Der gewählte Knopf ist grün hinterlegt.
    terminal.expect("48;2;166;226;46m Wechseln ");
    terminal.send("\r");
    terminal.expect("SPUK 1 ziel");
    terminal.expect("hier-ist-42");
    runtime.wait_for_list("ziel\tverbunden\nstart\tgetrennt\n");

    // Umbenennen der eigenen Session.
    terminal.send("\x01");
    terminal.expect("Trennen");
    terminal.send("\x1b[C\x1b[C\r");
    terminal.expect("Neuer Name");
    terminal.send("fertig\r");
    terminal.expect("SPUK 1 fertig");
    terminal.send("\x1b");
    runtime.wait_for_list("fertig\tverbunden\nstart\tgetrennt\n");

    // Neue Session aus dem Menü.
    terminal.send("\x01");
    terminal.expect("Trennen");
    terminal.send("\x1b[B\x1b[B\r");
    terminal.expect("Name der neuen Session");
    terminal.send("frisch\r");
    terminal.expect("SPUK 3 frisch");
    terminal.expect("$ ");
    runtime.wait_for_list("fertig\tgetrennt\nstart\tgetrennt\nfrisch\tverbunden\n");

    // Ctrl+A und eine Ziffer wechseln direkt, hin und zurück.
    terminal.send("\x011");
    terminal.expect("SPUK 1 fertig");
    terminal.send("\x013");
    terminal.expect("SPUK 3 frisch");
    terminal.send("\x017");
    terminal.expect("keine Session 7");
    terminal.send("\x1b");
    terminal.expect("\x1b[?1049l");

    for number in ["1", "2", "3"] {
        let mut quit = runtime.spuk(&["-S", number, "-X", "quit"]);
        assert_eq!(quit.exit_code(), 0);
    }
    runtime.wait_for_list("Keine Sessions.\n");
}

#[test]
fn quit_beendet_auch_sture_shells() {
    let runtime = Runtime::new("d");
    let mut terminal = runtime.spuk(&["-S", "stur"]);
    terminal.expect("$ ");
    terminal.send("trap '' HUP; echo bereit$((1+1))\r");
    terminal.expect("bereit2");

    let mut quit = runtime.spuk(&["-S", "stur", "-X", "quit"]);
    quit.expect("Session stur beendet.");
    assert_eq!(quit.exit_code(), 0);
    terminal.expect("Session stur beendet");
    runtime.wait_for_list("Keine Sessions.\n");
}

#[test]
fn vollbild_wird_beim_trennen_verlassen_und_wiederhergestellt() {
    let runtime = Runtime::new("e");
    let mut first = runtime.spuk(&["-S", "voll"]);
    first.expect("$ ");
    first.send("printf '\\033[?1049h\\033[?1000hMITTE'; sleep 30\r");
    first.expect("\x1b[?1000hMITTE");
    first.send("\x01d");
    first.expect("\x1b[?1049l");
    first.expect("\x1b[?1000l");
    first.expect("getrennt");
    assert_eq!(first.exit_code(), 0);

    let mut second = runtime.spuk(&["-r", "voll"]);
    second.expect("\x1b[?1049h");
    second.expect("MITTE");
    second.expect("\x1b[?1000h");
    let mut quit = runtime.spuk(&["-S", "voll", "-X", "quit"]);
    assert_eq!(quit.exit_code(), 0);
    runtime.wait_for_list("Keine Sessions.\n");
}

#[test]
fn befehl_in_neuer_session() {
    let runtime = Runtime::new("f");
    let mut first = runtime.spuk(&["sh", "-c", "echo name=$SPUK arg=$0; sleep 30", "-x y"]);
    first.expect("SPUK 1 sh\x07");
    first.expect("name=sh arg=-x y");
    first.send("\x01d");
    first.expect("getrennt");

    // Die Liste zeigt, was gerade läuft. Manche `sh` ersetzen sich dabei durch
    // den letzten Befehl, daher zählt nur dieser.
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
    // Die PID gehört zum angezeigten Befehl.
    let pid = runtime.rows()[1][2].clone();
    let cmdline = std::fs::read_to_string(format!("/proc/{pid}/cmdline")).unwrap();
    assert!(cmdline.starts_with("sleep"), "{cmdline:?}");

    // Die Nummer taugt anstelle des Namens.
    let mut detach = runtime.spuk(&["-d", "2"]);
    detach.expect("Session z getrennt.");
    shell.expect("getrennt");
    let mut quit = runtime.spuk(&["-S", "2", "-X", "quit"]);
    quit.expect("Session z beendet.");
    assert_eq!(quit.exit_code(), 0);

    let mut digits = runtime.spuk(&["-S", "7"]);
    digits.expect("vorbehalten");
    assert_eq!(digits.exit_code(), 1);

    // Gleicher Befehl noch einmal: gleicher Name, andere Nummer.
    let mut second = runtime.spuk(&["/bin/sh", "-c", "echo name=$SPUK; sleep 30"]);
    second.expect("name=sh\r");
    second.send("\x01d");
    second.expect("getrennt");

    // Ein eigener Name hat Vorrang. Kurze Befehle zeigen noch ihre Ausgabe.
    let mut third = runtime.spuk(&["-S", "kurz", "sh", "-c", "echo fertig; exit 3"]);
    third.expect("fertig");
    third.expect("Session kurz beendet");
    assert_eq!(third.exit_code(), 3);

    let mut missing = runtime.spuk(&["gibt-es-nicht"]);
    missing.expect("Session nicht gestartet");
    assert_eq!(missing.exit_code(), 1);

    for name in ["1", "2"] {
        let mut quit = runtime.spuk(&["-S", name, "-X", "quit"]);
        assert_eq!(quit.exit_code(), 0);
    }
    runtime.wait_for_list("Keine Sessions.\n");
}

#[test]
fn aus_einer_session_wird_gewechselt_statt_verschachtelt() {
    let runtime = Runtime::new("i");
    let spuk = env!("CARGO_BIN_EXE_spuk");

    // Wie beim Anmelden per SSH: anlegen, weil es "default" noch nicht gibt.
    let mut terminal = runtime.spuk(&["-d", "-R", "default"]);
    terminal.expect("SPUK 1 default");
    terminal.expect("$ ");

    terminal.send(&format!("{spuk} -S zweite\r"));
    terminal.expect("SPUK 2 zweite");
    terminal.expect("$ ");
    runtime.wait_for_list("default\tgetrennt\nzweite\tverbunden\n");

    terminal.send(&format!("{spuk} -R zweite\r"));
    terminal.expect("bereits die Session zweite");

    // Zurück per -r, wieder hin per -R.
    terminal.send(&format!("{spuk} -r default\r"));
    terminal.expect("SPUK 1 default");
    runtime.wait_for_list("default\tverbunden\nzweite\tgetrennt\n");
    terminal.send(&format!("{spuk} -R zweite\r"));
    terminal.expect("SPUK 2 zweite");

    // Endet eine Session, geht es zur vorherigen zurück.
    terminal.send("exit\r");
    terminal.expect("SPUK 1 default");
    runtime.wait_for_list("default\tverbunden\n");

    // Auch ein Befehl läuft daneben, nicht darin.
    terminal.send(&format!("{spuk} sh -c 'echo nr=$SPUK_NR; sleep 1'\r"));
    terminal.expect("SPUK 2 sh");
    terminal.expect("nr=2");
    terminal.expect("SPUK 1 default");

    // Eine zweite Anmeldung übernimmt "default".
    let mut again = runtime.spuk(&["-d", "-R", "default"]);
    again.expect("SPUK 1 default");
    terminal.expect("von Session default getrennt");
    assert_eq!(terminal.exit_code(), 0);

    again.send("exit\r");
    assert_eq!(again.exit_code(), 0);
    runtime.wait_for_list("Keine Sessions.\n");
}
