# Windows

spuk runs on Windows with the same structure as on Linux: one daemon per session, and a client in your console. This is new and less tried out than the Linux version.

## Requirements

- Windows 10 1809 or later (for ConPTY and Unix domain sockets)
- A terminal that understands escape sequences and 24 bit colours, such as Windows Terminal

## Installation

In PowerShell, without administrator rights:

```powershell
irm https://dtnprt.github.io/spuk/install.ps1 | iex
```

[install.ps1](../install.ps1) puts `spuk.exe` of the newest release into `%LOCALAPPDATA%\Programs\spuk` and adds that directory to your `PATH`.

By hand: each release has a zip with `spuk.exe`. It needs no further libraries; put it into a directory in your `PATH`.

## Building

Natively, with Rust (MSVC toolchain) and the C++ workload of the Visual Studio Build Tools:

```
cargo install --git https://github.com/dtnprt/spuk
```

## Tested

On Windows 11 (build 26300) with the MSVC toolchain, through pseudo consoles and over SSH: unit tests and the tests in `tests/windows.rs`, and a session surviving a cut SSH connection.

Not tested yet: how it looks and feels in Windows Terminal or the classic console window, older versions of Windows, the GNU toolchain (its bundled tools are not enough to build).

## Differences from Linux

| Topic | Linux | Windows |
|---|---|---|
| pseudo terminal | PTY | ConPTY |
| IPC | Unix socket | Unix socket via `uds_windows` |
| socket directory | `$XDG_RUNTIME_DIR/spuk` | `%LOCALAPPDATA%\spuk` |
| access protection | directory mode `0700` | permissions of the user profile |
| daemon | `setsid` | `DETACHED_PROCESS`, leaving the job if allowed |
| resizing | `SIGWINCH` | the size is checked five times a second |
| default shell | `$SHELL` | `pwsh`, `powershell` or `cmd` |

## Limitations

- `-ls` shows the command and PID the session was started with (the program without its path), not what is running in the foreground, and no working directory.
- A `finished` notification counts anything the shell has started and that still runs, also in the background.
- Killing a session terminates its shell at once.
- ConPTY asks the terminal for a keyboard encoding of its own. spuk drops that request, because the prefix key would go unnoticed. Combinations that ordinary escape sequences cannot express therefore arrive differently:

  | Key | Arrives as |
  |---|---|
  | `Shift+Enter` | `Enter` |
  | `Ctrl+Tab` | `Tab` |
  | `Ctrl+1` and the like | the digit alone |
  | `Ctrl+Shift+P` and the like | without `Shift` |
  | `Ctrl+Space` | `Ctrl+Shift+2`, the same null character, which some programs tell apart |

  Arrow, function and editing keys, also with `Shift` or `Ctrl`, `Ctrl` with a letter, `Alt` combinations, `Ctrl+Enter`, `Ctrl+Backspace` and non-ASCII characters arrive unchanged.
- ConPTY re-encodes output; scrollback and restoring may differ from Linux.
