# Changelog

Releases are listed with the newest first. The release notes on GitHub describe the whole feature set of each pre-release; this file lists what changed from one to the next.

## 0.1.0-pre.26 (2026-12-06)

- `Ctrl+Space` in the menu always goes to the next session and keeps the menu open; pressing it twice no longer jumps to the previous session and closes the menu
- (pre.25 was tagged but never published: its tests failed on formatting)

## 0.1.0-pre.24 (2026-12-06)

- In the menu, `Ctrl+Space` again or `Ctrl+↓` goes to the next session, `Ctrl+↑` to the previous one. The menu stays open over the session, so its screen shows through; `Esc` closes it there. Sessions that another terminal shows are skipped
- A terminal size of 0 rows or columns counts as unknown and becomes 24x80, instead of putting the first output at zero width

## 0.1.0-pre.23 (2026-12-05)

- `-r`, `-d` and `--watch` take the beginning of a name if it fits only one session
- `--update` names the sessions still running an older version
- Two lines of keys in the menu instead of three
- An exclamation mark in front of sessions that rang
- The switched off status line is removed

## 0.1.0-pre.22 (2026-12-05)

- `Ctrl+Space` then `s`, or the button `Save`, writes scrollback and screen into a file; the history behind full screen programs is saved as well
- The scrollback is 10000 lines by default
- Waiting for the end of a session that just ends no longer fails

## 0.1.0-pre.21 (2026-12-05)

- The bell stands in front of the session in the menu and in `-ls`

## 0.1.0-pre.20 (2026-12-05)

- A bell in the menu for sessions that rang
- Releases are built and published by GitHub Actions, including Linux on ARM64 and experimental macOS builds

## Before

- pre.19: the prefix key with extended keyboard protocols, `q` closes the menu, the own session stands out
- pre.18: the name in the logo as pixels, with the website beside it
- pre.17: `Ctrl+A n` opens a new session, `Ctrl+C` works on Windows
- pre.15: `-ls` without background, program names on Windows, coloured help
- pre.12: Windows support, themed `-ls`, website link, install script
- pre.9: logo, shown by `--help` and `--version`
- pre.4: PKGBUILD, `.deb` build script, tests with `vim` and `htop`
- pre.2: everything in English, `--version`
