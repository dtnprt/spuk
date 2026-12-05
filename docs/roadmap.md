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

## Ideas

Not decided yet.

Handling:

- [ ] Configurable prefix key; `Ctrl+A` is "beginning of line" in the shell
- [ ] `Ctrl+A Ctrl+A` jumps to the previous session
- [ ] Rename from the command line, shell completion for session names
- [ ] Filter the list in the menu by typing
- [ ] Configurable length of the scrollback (2000 lines now)

Overview:

- [ ] Mark sessions with new output or a bell
- [ ] Notify when something in a detached session has finished
- [ ] Working directory and age in the list; mark sessions running an older version
- [ ] `-ls` as JSON

Scripting and sharing:

- [ ] Send input to a session from outside (`-X stuff`, as in screen)
- [ ] Write the output of a session into a log, or save its screen
- [ ] Watch a session read-only from a second terminal

Distribution:

- [ ] `spuk --update`
- [ ] Binaries for Linux on ARM64
- [ ] Build releases with GitHub Actions, including the tests on Windows
- [ ] macOS
