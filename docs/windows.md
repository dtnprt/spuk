# Windows

**Result:** feasible with the same structure (daemon and client). The platform dependent parts belong into modules of their own.

## Checked on 2026-12-04

A test program with `portable-pty` 0.9.0, `interprocess` 2.4.11, `vt100` 0.18.1, `crossterm` and `ratatui` (as a dependency only):

- `cargo check --target x86_64-pc-windows-gnu`: successful
- `cargo build` for this target: fails on the development machine because `x86_64-w64-mingw32-dlltool` is missing
- Not checked: linking and running, neither under Wine nor on Windows

## Differences

| Topic | Linux | Windows |
|---|---|---|
| pseudo terminal | PTY | ConPTY (Windows 10 1809 or later) via `portable-pty` |
| IPC | Unix socket | named pipe via `interprocess` |
| session list | socket directory | pipes with a fixed prefix or registry files in `%LOCALAPPDATA%\spuk` |
| access protection | directory permissions | an ACL on the pipe, current user only |
| daemon | `fork`/`setsid` | separate process with `DETACHED_PROCESS` |
| resizing | `SIGWINCH` | console events |
| default shell | `$SHELL` | `pwsh`, otherwise `powershell` or `cmd` |

## Risks

- Over SSH or in some terminals a job object may take the daemon down on disconnect. Test early.
- ConPTY re-encodes output; scrollback and restoring may differ.
- `Ctrl+A` is partly taken in PSReadLine; `Ctrl+A`, `a` passes it through.

## Building

- Cross build on Linux: install `mingw-w64-gcc`, `rustup target add x86_64-pc-windows-gnu`, then `cargo build --release --target x86_64-pc-windows-gnu`
- MSVC target: natively on Windows or in CI on a Windows runner (recommended, because it can be tested there too)

## Consequences for the design

- Windows uses `portable-pty` and `interprocess`.
- Permissions, daemon start and resizing live in platform modules from the start, see [Architecture](architecture.md#modules).
