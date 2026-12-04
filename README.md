# spuk

Terminal-Sessions, die weiterleben: attach, detach, list und kill mit der Bedienung von GNU screen, dazu ein kleines Overlay. Neubau in Rust, inspiriert von [zmx](https://github.com/neurosnap/zmx).

**Status:** Meilenstein 4 ist fertig, spuk ist benutzbar: Sessions mit allen Schaltern und `Ctrl+A`-Tasten, Bildschirm und Scrollback kommen beim Reattach zurück. Das Overlay fehlt noch.\n\n```bash
cargo run      # ausprobieren, beenden mit exit
cargo test
```

## Dokumentation

- [Bedienung](docs/bedienung.md)
- [Architektur](docs/architektur.md)
- [Roadmap](docs/roadmap.md)
- [Windows](docs/windows.md)

## Nicht-Ziele

Keine Fenster oder Splits. In der ersten Version auch keine gleichzeitigen Clients, kein Scrollback-Export und keine Befehle ohne Attach.

## Lizenz

[MIT](LICENSE)
