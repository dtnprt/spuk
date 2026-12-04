# spuk

Terminal-Sessions, die weiterleben: attach, detach, list und kill mit der Bedienung von GNU screen, dazu ein kleines Overlay. Neubau in Rust, inspiriert von [zmx](https://github.com/neurosnap/zmx).

**Status:** Meilenstein 5 ist fertig: Sessions mit allen Schaltern, Wiederherstellung beim Reattach und das Overlay hinter `Ctrl+A`.

Das ist eine Vorabversion für Linux.

## Installation

Das Archiv aus den [Releases](https://github.com/dtnprt/spuk/releases) enthält eine statisch gelinkte Binary für Linux (x86_64):

```bash
tar xzf spuk-*-x86_64-linux.tar.gz
install -Dm755 spuk-*-x86_64-linux/spuk ~/.local/bin/spuk
```

Oder selbst bauen:

```bash
cargo install --git https://github.com/dtnprt/spuk
```

## Befehle

| Befehl | Wirkung |
|---|---|
| `spuk` | neue unbenannte Session |
| `spuk -S name` | neue benannte Session |
| `spuk befehl [argumente]` | neue Session mit diesem Befehl |
| `spuk -ls` | Sessions auflisten |
| `spuk -r [name oder nummer]` | wieder verbinden |
| `spuk -d -r name` | anderswo trennen und hier verbinden |
| `spuk -R name` | verbinden, sonst anlegen (`-d -R` übernimmt) |
| `spuk -d name` | von außen trennen |
| `spuk -S name -X quit` | Session beenden |

## Tasten in der Session

`Ctrl+A` öffnet das Menü, das sich mit Pfeiltasten, `Enter` und `Esc` bedienen lässt.

| Taste nach `Ctrl+A` | Wirkung |
|---|---|
| `d` | trennen |
| `k` | Session killen (mit Rückfrage) |
| `a` | `Ctrl+A` an die Shell senden |
| `1` bis `9`, `0` | zur Session 1 bis 9 oder 10 wechseln |

Mehr dazu, etwa zum Autostart beim Anmelden per SSH, steht in der [Bedienung](docs/bedienung.md#beim-anmelden-per-ssh).

Entwickeln und testen mit `cargo run` und `cargo test`.

## Dokumentation

- [Bedienung](docs/bedienung.md)
- [Architektur](docs/architektur.md)
- [Roadmap](docs/roadmap.md)
- [Windows](docs/windows.md)

## Nicht-Ziele

Keine Fenster oder Splits. In der ersten Version auch keine gleichzeitigen Clients, kein Scrollback-Export und keine Befehle ohne Attach.

## Lizenz

[MIT](LICENSE)
