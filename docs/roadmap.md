# Roadmap

- [x] 1. Module structure with `platform/`, then PTY and raw mode: start a shell and pass it through, including resizing
- [x] 2. Daemon and socket: sessions survive closing the terminal
- [x] 3. Command line and keys as described in [Usage](usage.md)
- [x] 4. Restore the screen content on reattach
- [x] 5. Overlay with arrow keys
- [x] 6. Polish: tests with `vim` and `htop`, PKGBUILD, `.deb` package for Debian/Ubuntu
- [ ] 7. Windows support as described in [Windows](windows.md): implemented and tested automatically; the look in Windows Terminal is still to be checked

## Later

- [ ] Take up the status line again (code present, switched off)

## Done from the list of ideas

- [x] Configurable prefix key, `Ctrl+Space` by default
- [x] Pressing the prefix key twice jumps to the previous session
- [x] Rename from the command line, shell completion
- [x] Filter the list in the menu by typing
- [x] Configurable length of the scrollback
- [x] Mark sessions with new output or a bell; notifications
- [x] Working directory (Linux only) and age in the list; mark sessions running an older version
- [x] `-ls --json`
- [x] Send input from outside, wait, read the screen, log the output
- [x] Watch a session read-only
- [x] `spuk --update`

## Prepared, not tried out yet

- [x] Releases built by GitHub Actions
- [x] Binaries for Linux on ARM64: built and tested by the workflows, not tried by hand
- [ ] macOS: experimental. Unit tests pass, 5 of 24 end-to-end tests fail (no `/proc`, other tools, resizing `vim`); never tried by hand
