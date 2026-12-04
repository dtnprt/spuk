# Windows

**Ergebnis:** machbar, mit demselben Aufbau (Daemon und Client). Die plattformabhängigen Teile gehören hinter eigene Module.

## Geprüft am 2026-12-04

Ein Testprogramm mit `portable-pty` 0.9.0, `interprocess` 2.4.11, `vt100` 0.18.1, `crossterm` und `ratatui` (nur als Abhängigkeit):

- `cargo check --target x86_64-pc-windows-gnu`: erfolgreich
- `cargo build` für dieses Ziel: scheitert auf dem Entwicklungsrechner, weil `x86_64-w64-mingw32-dlltool` fehlt
- Nicht geprüft: Linken und Ausführen, weder unter Wine noch unter Windows

## Unterschiede

| Thema | Linux | Windows |
|---|---|---|
| Pseudoterminal | PTY | ConPTY (ab Windows 10 1809), über `portable-pty` |
| IPC | Unix-Socket | Named Pipe, über `interprocess` |
| Session-Liste | Socket-Verzeichnis | Pipes mit festem Präfix oder Registrierungsdateien in `%LOCALAPPDATA%\spuk` |
| Zugriffsschutz | Verzeichnisrechte | eigene ACL für die Pipe, nur für den aktuellen Benutzer |
| Daemon | `fork`/`setsid` | eigener Prozess mit `DETACHED_PROCESS` |
| Größenänderung | `SIGWINCH` | Konsolen-Ereignisse |
| Standard-Shell | `$SHELL` | `pwsh`, sonst `powershell` oder `cmd` |

## Risiken

- Über SSH oder in manchen Terminals kann ein Job-Objekt den Daemon beim Trennen mitbeenden. Früh testen.
- ConPTY gibt Ausgaben neu kodiert weiter; Scrollback und Wiederherstellung können abweichen.
- `Ctrl+A` ist in PSReadLine teils belegt; `Ctrl+A`, `a` reicht es durch.

## Bauen

- Cross-Build unter Linux: `mingw-w64-gcc` installieren, `rustup target add x86_64-pc-windows-gnu`, dann `cargo build --release --target x86_64-pc-windows-gnu`
- MSVC-Ziel: nativ unter Windows oder in CI auf einem Windows-Runner (empfohlen, weil dort auch getestet werden kann)

## Folgen für den Entwurf

- `portable-pty` und `interprocess` ersetzen die direkte Nutzung von PTY und Unix-Sockets.
- Zugriffsrechte, Daemon-Start und Größenänderung liegen von Anfang an in Plattform-Modulen, siehe [Architektur](architektur.md#module).
