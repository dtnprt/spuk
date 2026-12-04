# Architektur

## Prozesse

- **Daemon (einer pro Session):** hält PTY und Shell, führt den Terminal-Zustand mit und lauscht auf einem Unix-Socket.
- **Client:** setzt das Terminal in den Raw-Mode, reicht Ein- und Ausgabe durch und wertet `Ctrl+A` aus. Das Overlay läuft im Client; ein Sessionwechsel ist ein Reconnect.

## Sockets

Ablage in `$XDG_RUNTIME_DIR/spuk/`, Verzeichnisrechte `0700`. Ohne `XDG_RUNTIME_DIR` wird `/tmp/spuk-<uid>/` verwendet, nach Prüfung von Eigentümer und Rechten. Verwaiste Sockets werden beim Auflisten entfernt.

## Protokoll

Binäre Nachrichten: Typ, Länge, Nutzdaten.

| Nachricht | Richtung | Zweck |
|---|---|---|
| `Input` | Client → Daemon | Tastatureingaben |
| `Output` | Daemon → Client | Terminalausgabe |
| `Resize` | Client → Daemon | neue Fenstergröße |
| `Detach` / `Detached` | beide | Verbindung trennen, Bestätigung |
| `Kill` | Client → Daemon | Session beenden |
| `Rename` | Client → Daemon | Session umbenennen |
| `Redraw` / `Screen` | beide | sichtbaren Bildschirm anfordern und liefern |
| `Switch` | Aufruf → Daemon → Client | zu einer anderen Session wechseln |
| `Query` / `Status` | beide | Zustand abfragen |
| `Attach` / `Attached` / `Busy` | beide | Session übernehmen, Zu- oder Absage |
| `Exit` | Daemon → Client | Exit-Code der Shell |

## Crates (geplant)

- `portable-pty`: PTY und ConPTY
- `interprocess`: Named Pipes unter Windows (unter Unix genügt die Standardbibliothek)
- `rustix`: Unix-spezifische Teile (siehe [Windows](windows.md))
- `crossterm`: Raw-Mode und Terminalgröße; das Overlay zeichnet spuk selbst
- `vt100`: Terminal-Zustand, hinter einem eigenen Trait, damit später `libghostty-vt` möglich ist
- eigener Argument-Parser wegen screen-Schaltern wie `-ls`

## Module

Plattformspezifisches ist von Anfang an getrennt. Außerhalb von `platform/` gibt es kein `#[cfg(unix)]` oder `#[cfg(windows)]`.

    src/
      main.rs
      cli.rs          Argument-Parser
      client.rs       Ein- und Ausgabe
      keys.rs         Tasten
      session.rs      Sessions abfragen und beauftragen
      picker.rs       Auswahlmenü der Kommandozeile
      daemon.rs       Session-Verwaltung
      protocol.rs     Nachrichten
      terminal.rs     Terminal-Zustand (Trait)
      overlay.rs      Overlay
      theme.rs        Farben
      statusline.rs   Statuszeile (ausgeblendet)
      title.rs        Fenstertitel
      platform/
        mod.rs        gemeinsame Schnittstelle
        unix.rs
        windows.rs

| Aufgabe in `platform` | Unix | Windows |
|---|---|---|
| Daemon losgelöst starten | `setsid` | `DETACHED_PROCESS` |
| IPC-Adressen und Session-Liste | Socket-Verzeichnis | Pipe-Namen |
| Zugriffsschutz | Verzeichnisrechte | ACL |
| Größenänderung melden | `SIGWINCH` | Konsolen-Ereignisse |
| Standard-Shell | `$SHELL` | `pwsh`, `powershell`, `cmd` |

`windows.rs` ist bis Meilenstein 7 nur ein Platzhalter.

## Overlay

Hinter dem Menü bleibt das Bild der Session sichtbar; der Daemon liefert es auf `Redraw` als `Screen`. Läuft die Session auf dem normalen Bildschirm, zeichnet spuk Bild und Menü auf den alternativen, und das Terminal stellt danach alles selbst wieder her. Läuft sie im Vollbild, zeichnet spuk darüber und holt anschließend das Bild erneut. Ausgabe wird währenddessen zurückgehalten.

Die Sockets heißen wie die Sessionnummer; der Name liegt im Daemon.
