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
