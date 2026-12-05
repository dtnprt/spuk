# Architecture

## Processes

- **Daemon (one per session):** holds PTY and shell, keeps track of the terminal state and listens on a Unix socket (on Windows too).
- **Client:** puts the terminal into raw mode, passes input and output through and watches for the prefix key. The overlay runs in the client; switching sessions is a reconnect.

## Sockets

They live in `$XDG_RUNTIME_DIR/spuk/` with directory mode `0700`. Without `XDG_RUNTIME_DIR`, `/tmp/spuk-<uid>/` is used after checking owner and permissions. Stale sockets are removed when listing. Sockets are named after the session number; the name lives in the daemon.

## Protocol

Binary messages: type, length, payload.

| Message | Direction | Purpose |
|---|---|---|
| `Input` | client → daemon | keyboard input |
| `Output` | daemon → client | terminal output |
| `Resize` | client → daemon | new window size |
| `Detach` / `Detached` | both | detach, confirmation |
| `Kill` | client → daemon | end the session |
| `Rename` | client → daemon | rename the session |
| `Redraw` / `Screen` | both | request and deliver the visible screen |
| `Switch` | call → daemon → client | switch to another session |
| `Query` / `Status` | both | query the state |
| `Attach` / `Attached` / `Busy` | both | take over the session, accepted or refused |
| `Exit` | daemon → client | exit code of the shell |

## Crates

- `portable-pty`: PTY (and ConPTY later)
- `rustix`, `signal-hook`: Unix specific parts
- `crossterm`: raw mode and terminal size; spuk draws the overlay itself
- `vt100`: terminal state, behind a trait of our own so that `libghostty-vt` remains an option
- `unicode-width`: alignment of the overlay
- an argument parser of our own because of screen switches such as `-ls`

On Windows, `uds_windows` provides the Unix sockets and `windows-sys` the system calls, see [Windows](windows.md).

## Modules

Platform specifics are separated from the start. Outside `platform/` there is no `#[cfg(unix)]` or `#[cfg(windows)]` (each platform has integration tests of its own).

    src/
      main.rs
      cli.rs          argument parser
      client.rs       input and output
      keys.rs         keys, also in extended encodings
      keyboard.rs     keyboard modes of a session
      config.rs       ~/.spuk.conf
      remote.rs       the orders of -X
      scrollback.rs   saving it from the menu
      watch.rs        looking on
      update.rs       --update
      completion.rs   completion scripts
      json.rs         -ls --json
      help.rs         texts of --help and --version
      logo.rs         logo for --help and --version
      session.rs      querying sessions and giving them orders
      picker.rs       selection menu on the command line
      daemon.rs       session handling
      protocol.rs     messages
      terminal.rs     terminal state (trait)
      overlay.rs      overlay
      theme.rs        colours
      statusline.rs   status line (hidden)
      title.rs        window title
      platform/
        mod.rs        common interface
        unix.rs
        windows.rs

| Task in `platform` | Unix | Windows |
|---|---|---|
| start the daemon detached | `setsid` | `DETACHED_PROCESS` |
| IPC addresses and session list | socket directory | socket directory |
| access protection | directory permissions | user profile permissions |
| report size changes | `SIGWINCH` | polling |
| default shell | `$SHELL` | `pwsh`, `powershell`, `cmd` |

## Overlay

The picture of the session stays visible behind the menu; the daemon delivers it as `Screen` in reply to `Redraw`. If the session is on the normal screen, spuk draws picture and menu on the alternate one, and the terminal restores everything by itself afterwards. If it is in full screen mode, spuk draws over it and fetches the picture again afterwards. Output is held back in the meantime.

## Versions

Daemons keep running the version they were started with. Therefore the layout of existing messages stays as it is; new questions are new messages, which older daemons answer by closing the connection.

## Releases

`.github/workflows/release.yml` builds and publishes a release for a tag `v<version>`, with `packaging/release/archive.sh`.

## Keyboard modes

The screen library does not know the kitty keyboard protocol and `modifyOtherKeys`. `keyboard.rs` follows them in the output: the daemon to switch them on again with the snapshot, the client to take them back on detach and when switching. The client recognises the prefix key as its control byte (`0x00` for `Ctrl+Space`), as `CSI 32;5u` and as `CSI 27;5;32~`, and the prefix followed by `a` passes on exactly what had arrived. The beginning of a sequence waits up to 100 ms for its rest.
