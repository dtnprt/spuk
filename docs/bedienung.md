# Bedienung

## Kommandozeile

| Befehl | Wirkung |
|---|---|
| `spuk` | neue unbenannte Session (automatisch nummeriert) |
| `spuk -S name` | neue benannte Session |
| `spuk befehl [argumente]` | neue Session mit diesem Befehl, benannt nach dem Programm (`vim`) |
| `spuk -S name befehl [argumente]` | dasselbe mit eigenem Namen |
| `spuk -ls` | Sessions auflisten: Nummer, Name, PID, Zustand und Befehl |
| `spuk -r [name]` | wieder verbinden; passen mehrere getrennte Sessions, erscheint eine Auswahl |
| `spuk -d -r name` | anderswo detachen und hier verbinden |
| `spuk -R name` | mit einer getrennten Session dieses Namens verbinden, sonst eine anlegen |
| `spuk -d -R name` | wie `-R`, übernimmt aber eine anderswo verbundene Session |
| `spuk -d name` | Session von außen detachen |
| `spuk -S name -X quit` | Session killen |

## Liste

    NR  NAME       PID  ZUSTAND    BEFEHL
     1  1        41200  getrennt   zsh
     2  vim      41388  verbunden  vim /tmp/foo

- **NR:** jede Session bekommt beim Start die kleinste freie Nummer ab 1 und behält sie. Sie gilt bei `-r`, `-d` und `-S … -X quit` anstelle des Namens.
- **PID und BEFEHL:** der Prozess im Vordergrund der Session, der Befehl auf 50 Zeichen gekürzt.

## Befehle

Die Session endet mit dem Befehl. Er wird direkt gestartet, nicht über die Shell: Aliase, Pipes und Ähnliches brauchen etwa `spuk sh -c '…'`.

## Tasten in der Session

`Ctrl+A` öffnet das Overlay. Es zeigt die Sessions und alle Möglichkeiten und lässt sich vollständig mit Pfeiltasten bedienen. Der Inhalt der Session bleibt dahinter sichtbar, steht aber still, bis das Menü geschlossen ist.

    ╭ SPUK ───────────────────────────────────────────────╮
    │   NR  NAME  ZUSTAND    BEFEHL                       │
    │    1  1     getrennt   zsh                          │
    │ ▸  2  vim   aktuell    vim /tmp/foo                 │
    │    +  neue Session                                  │
    │                                                     │
    │  Zurück    Trennen    Umbenennen    Killen          │
    ├─────────────────────────────────────────────────────┤
    │ ↑↓ Session   ←→ Aktion   Enter OK   Esc zurück      │
    │ 1-9,0 wechseln   d trennen   k killen   a Ctrl+A    │
    ╰─────────────────────────────────────────────────────╯

Overlay und Auswahlmenü verwenden das Farbschema Monokai. Dafür muss das Terminal 24-Bit-Farben darstellen können.

| Taste im Overlay | Wirkung |
|---|---|
| `↑` / `↓` | Session wählen |
| `←` / `→` | Aktion wählen |
| `Enter` | Aktion ausführen |
| `Esc` | zurück |
| `1` bis `9`, `0` | zur Session 1 bis 9 oder 10 wechseln, also etwa `Ctrl+A`, `3` |
| `d` oder `Ctrl+D` | eigene Session trennen |
| `k` oder `Ctrl+K` | eigene Session killen (Rückfrage) |
| `a` | `Ctrl+A` an die Shell senden |

Die gewohnten Folgen wie `Ctrl+A`, `d` funktionieren also weiter. Bei der Rückfrage zum Killen ist *Nein* vorausgewählt, `y` bestätigt direkt. Auch das Schließen des Terminalfensters trennt nur. Programme, die ein erweitertes Tastaturprotokoll einschalten, können `Ctrl+A` anders kodieren; dann öffnet sich das Overlay nicht.

## Aus einer Session heraus

Sessions werden nie verschachtelt. Ruft man in einer Session `spuk`, `spuk befehl`, `-S`, `-r` oder `-R` auf, entsteht die neue Session daneben, und das Terminal wechselt dorthin. Endet eine Session, zu der man gewechselt hat, geht es zur vorherigen zurück.

Erkannt wird das an den Umgebungsvariablen und daran, dass der Aufruf von der Session abstammt. Ein aus einer Session gestartetes Terminalfenster zählt daher nicht.

## Beim Anmelden per SSH

Ans Ende von `~/.zshrc` (für `~/.bashrc` ebenso) auf dem entfernten Rechner:

```sh
if [[ $- == *i* && -n $SSH_CONNECTION && -z $SPUK ]] && command -v spuk >/dev/null; then
    spuk -d -R default && exit
fi
```

Trennen beendet damit auch die SSH-Verbindung. Scheitert spuk, bleibt man in der normalen Shell. `-d` übernimmt `default` von einer anderen, etwa abgerissenen Verbindung; mit `spuk -R default` bekommt jede weitere Anmeldung stattdessen eine eigene Session.

## Namen und Nummern

Namen dürfen mehrfach vorkommen, die Nummer ist eindeutig. Meint `-r`, `-d` oder `-S … -X quit` mehrere Sessions, erscheint ein Auswahlmenü (`↑`, `↓`, `Enter`, `Esc`). `-r` und `-d` bieten dabei nur die Sessions an, bei denen der Befehl möglich ist.

Namen haben höchstens 64 Bytes, beginnen nicht mit `-` und sind keine reinen Zahlen. In der Session stehen `SPUK` (Name beim Start), `SPUK_NR` (Nummer) und `SPUK_PID` (Daemon) in der Umgebung.

## Wiederherstellung

Beim Anlegen einer Session wird der bisherige Inhalt des Terminals ins Scrollback geschoben.

Beim Reattach kommen Bildschirm, Cursor, Farben, Fenstertitel und bis zu 2000 Zeilen Scrollback zurück. Der bisherige Inhalt des Terminals wird dabei ins Scrollback geschoben; verbindet man sich im selben Fenster erneut, steht der Verlauf dort doppelt. Beim Trennen verlässt spuk den Vollbildmodus und schaltet Mausmeldungen und Ähnliches ab.

Nicht wiederhergestellt werden unter anderem Bilder, Hyperlinks, besondere Unterstreichungen, Zeichensatzumschaltungen und erweiterte Tastaturprotokolle.

## Fenstertitel

Der Fenstertitel zeigt Nummer und Name der Session, etwa `SPUK 2 bau`, bei unbenannten nur `SPUK 3`. Ändern Shell oder Programme den Titel, steht die Kennung davor: `SPUK 2 bau: vim foo`.

In Konsole stellt spuk zusätzlich den Reiter auf den Fenstertitel um. Beim Beenden setzt es das Standardformat `%d : %n`; ein eigenes Reiterformat gilt erst wieder in einem neuen Reiter.

## Statuszeile (ausgeblendet)

Der Code liegt in `src/statusline.rs` und ist über `STATUS_LINE` in `src/client.rs` abgeschaltet, weil die Zeile beim Zurückscrollen mit der Maus verschwindet.
