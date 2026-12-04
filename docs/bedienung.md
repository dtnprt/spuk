# Bedienung

## Kommandozeile

| Befehl | Wirkung |
|---|---|
| `spuk` | neue unbenannte Session (automatisch nummeriert) |
| `spuk -S name` | neue benannte Session |
| `spuk befehl [argumente]` | neue Session mit diesem Befehl, benannt nach dem Programm (`vim`, bei Belegung `vim-2`) |
| `spuk -S name befehl [argumente]` | dasselbe mit eigenem Namen |
| `spuk -ls` | Sessions auflisten: Nummer, Name, PID, Zustand und Befehl |
| `spuk -r [name]` | wieder verbinden; ohne Namen nur, wenn genau eine Session getrennt ist |
| `spuk -d -r name` | anderswo detachen und hier verbinden |
| `spuk -d name` | Session von außen detachen |
| `spuk -S name -X quit` | Session killen |

## Liste

    NR  NAME       PID  ZUSTAND    BEFEHL
     0  0        41200  getrennt   zsh
     1  vim      41388  verbunden  vim /tmp/foo

- **NR:** jede Session bekommt beim Start die kleinste freie Nummer und behält sie. Sie gilt bei `-r`, `-d` und `-S … -X quit` anstelle des Namens.
- **PID und BEFEHL:** der Prozess im Vordergrund der Session, der Befehl auf 50 Zeichen gekürzt.

Reine Zahlen lassen sich nicht als Name vergeben.

## Befehle

Die Session endet mit dem Befehl. Er wird direkt gestartet, nicht über die Shell: Aliase, Pipes und Ähnliches brauchen etwa `spuk sh -c '…'`.

## Stand

Alle Schalter und Tasten unten funktionieren, außer `Ctrl+A`, `"` (Overlay, Meilenstein 5). Auch das Schließen des Terminalfensters trennt nur. Programme, die ein erweitertes Tastaturprotokoll einschalten, können `Ctrl+A` anders kodieren; dann greifen die Kürzel nicht.

Sessionnamen haben höchstens 64 Bytes, enthalten kein `/` und beginnen nicht mit `.` oder `-`.

Beim Reattach kommen Bildschirm, Cursor, Farben, Fenstertitel und bis zu 2000 Zeilen Scrollback zurück. Der bisherige Inhalt des Terminals wird dabei ins Scrollback geschoben; verbindet man sich im selben Fenster erneut, steht der Verlauf dort doppelt. Beim Trennen verlässt spuk den Vollbildmodus und schaltet Mausmeldungen und Ähnliches ab. In der Session enthält die Umgebungsvariable `SPUK` den Namen, mit dem sie gestartet wurde.

Nicht wiederhergestellt werden unter anderem Bilder, Hyperlinks, besondere Unterstreichungen, Zeichensatzumschaltungen und erweiterte Tastaturprotokolle.

## Fenstertitel

Der Fenstertitel beginnt in einer Session mit `SPUK:`, auch wenn Shell oder Programme ihn ändern.

In Konsole stellt spuk zusätzlich den Reiter auf den Fenstertitel um. Beim Beenden setzt es das Standardformat `%d : %n`; ein eigenes Reiterformat gilt erst wieder in einem neuen Reiter.

## Statuszeile (ausgeblendet)

Der Code liegt in `src/statusline.rs` und ist über `STATUS_LINE` in `src/client.rs` abgeschaltet, weil die Zeile beim Zurückscrollen mit der Maus verschwindet.

## Tasten in der Session

| Taste | Wirkung |
|---|---|
| `Ctrl+A`, `d` oder `Ctrl+D` | detach |
| `Ctrl+A`, `k` | Session killen (Rückfrage `y/n`) |
| `Ctrl+A`, `a` | `Ctrl+A` an die Shell senden |
| `Ctrl+A`, `"` | Overlay öffnen |

## Overlay

Das Overlay wird vollständig mit Pfeiltasten bedient. Nach `Ctrl+A`, `"` sind keine weiteren Tastenkürzel nötig.

    ┌ spuk ───────────────────────────────────────┐
    │   0       getrennt                          │
    │ > build   aktuell                           │
    │   logs    getrennt                          │
    │   + neue Session                            │
    │                                             │
    │  [Wechseln]  Umbenennen   Killen            │
    └─ ↑↓ Session  ←→ Aktion  Enter OK  Esc zurück ┘

| Taste | Wirkung |
|---|---|
| `↑` / `↓` | Session wählen |
| `←` / `→` | Aktion wählen |
| `Enter` | Aktion ausführen |
| `Esc` | Overlay schließen |

- Beim Wechsel der Zeile steht die Aktion wieder auf *Wechseln*.
- *Killen* fragt nach; vorausgewählt ist *Nein*.
- *Umbenennen* und *neue Session* öffnen ein Eingabefeld. Bei einer neuen Session darf es leer bleiben.
