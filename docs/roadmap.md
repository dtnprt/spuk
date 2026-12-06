# Roadmap

- [x] 1. Module structure with `platform/`, then PTY and raw mode: start a shell and pass it through, including resizing
- [x] 2. Daemon and socket: sessions survive closing the terminal
- [x] 3. Command line and keys as described in [Usage](usage.md)
- [x] 4. Restore the screen content on reattach
- [x] 5. Overlay with arrow keys
- [x] 6. Polish: tests with `vim` and `htop`, PKGBUILD, `.deb` package for Debian/Ubuntu
- [ ] 7. Windows support as described in [Windows](windows.md): implemented and tested automatically; the look in Windows Terminal is still to be checked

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
- [x] Save the scrollback from the menu, 10000 lines by default
- [x] Abbreviated names with `-r`, `-d` and `--watch`
- [x] `--update` names the sessions running an older version
- [x] A calmer menu with two lines of keys
- [x] `spuk --update`

## Prepared, not tried out yet

- [x] Releases built by GitHub Actions
- [x] Binaries for Linux on ARM64: built and tested by the workflows, not tried by hand
- [ ] macOS: experimental, never tried by hand; see below

## Open

To be tried out:

- [ ] Look in Windows Terminal: the box and colours (point 7 above)
- [ ] `Ctrl+Space` in everyday use, also on Windows, where only a pseudo console has been tested; input methods or desktop shortcuts may catch it
- [ ] A notification with a real `notify-send`
- [ ] `-X stuff` into a real Claude Code
- [ ] Saving the scrollback from the menu on Windows (only the keys are tested there)
- [ ] Completion in zsh and fish in use
- [ ] Linux on ARM64 by hand

To be done:

- [ ] macOS: 4 of 25 end-to-end tests failed in pre.22 (`command_in_a_new_session`: program shown with its path; `a_session_is_operated_from_outside`: no working directory without `/proc`; `ctrl_space_opens_the_menu_unless_set_otherwise` and `keys_and_switches`: expected `od` output not found, probably its format). `vim_survives_menu_detach_and_resize` failed in pre.20 and passed in pre.22
- [ ] A terminal size of 0 rows or 0 columns is taken over unchanged: started without a real terminal (for example `ssh host 'setsid script -qfc "spuk -S name cmd" /dev/null'`, whose pseudo terminal is 0x0) the daemon runs with `--daemon 0 0`, and the first output lands in the saved screen at zero width, one character per line. Whoever attaches later sees that until the screen is redrawn. Fix: treat a size with 0 as unknown and use a fallback (24x80, or the size of the first client that attaches) in `child_size()` in `client.rs`, when creating the session and in `pty_size()` in `daemon.rs`; add an end-to-end test that starts a session under a 0x0 pseudo terminal. Workaround: `stty rows 40 cols 120` before `spuk`
- [ ] Working directory in the list on Windows
- [ ] `CHANGELOG.md`; so far changes are only described in the release notes
- [ ] Update the actions in the workflows (GitHub warns about Node.js 20 in `actions/checkout@v4`)
- [ ] Packages: AUR, winget, Scoop
- [ ] Release 0.1.0 without `pre`
