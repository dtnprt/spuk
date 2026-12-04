# Roadmap

- [x] 1. Modulstruktur mit `platform/`, dann PTY und Raw-Mode: Shell starten und durchreichen, inklusive Größenänderung
- [x] 2. Daemon und Socket: Sessions überleben das Schließen des Terminals
- [x] 3. Kommandozeile und Tasten laut [Bedienung](bedienung.md)
- [x] 4. Bildschirminhalt beim Reattach wiederherstellen
- [ ] 5. Overlay mit Pfeiltasten
- [ ] 6. Feinschliff: verwaiste Sockets, Integrationstests, Test mit `vim` und `htop`, PKGBUILD
- [ ] 7. Windows-Unterstützung laut [Windows](windows.md)

Nach Meilenstein 3 ist spuk benutzbar.

## Später

- [ ] Statuszeile wieder aufgreifen (Code vorhanden, abgeschaltet)
