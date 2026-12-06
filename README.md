<p align="center"><img src="assets/spuk-logo.svg" alt="spuk" width="410"></p>

# spuk

**Website:** <https://dtnprt.github.io/spuk/>

Terminal sessions that stay alive: attach, detach, list and kill with the handling of GNU screen, plus a small overlay. A new implementation in Rust, inspired by [zmx](https://github.com/neurosnap/zmx).

This is a pre-release for Linux. Windows support is new, see [Windows](docs/windows.md).

## Installation

On Linux (x86_64), without root, into `~/.local/bin`:

```bash
curl -fsSL https://dtnprt.github.io/spuk/install.sh | sh
```

[install.sh](install.sh) downloads the newest release and checks its SHA-256 sum. `SPUK_VERSION` and `SPUK_INSTALL_DIR` choose another version or directory. To remove spuk again, delete `~/.local/bin/spuk`.

On Windows (x86_64), in PowerShell, without administrator rights, into `%LOCALAPPDATA%\Programs\spuk`:

```powershell
irm https://dtnprt.github.io/spuk/install.ps1 | iex
```

[install.ps1](install.ps1) does the same for Windows and adds that directory to your `PATH`. To remove spuk again, delete the directory.

The archive from the [releases](https://github.com/dtnprt/spuk/releases) contains a statically linked binary for Linux (x86_64):

```bash
tar xzf spuk-*-x86_64-linux.tar.gz
install -Dm755 spuk-*-x86_64-linux/spuk ~/.local/bin/spuk
```

The [releases](https://github.com/dtnprt/spuk/releases) also have a `.deb` for Debian and Ubuntu and a zip with `spuk.exe` for Windows (x86_64).

On Arch Linux and Manjaro, [packaging/arch/PKGBUILD](packaging/arch/PKGBUILD) builds a package:

```bash
git clone https://github.com/dtnprt/spuk
cd spuk/packaging/arch && makepkg -si
```

For Debian and Ubuntu, build a `.deb` in the checkout (needs `rustup target add x86_64-unknown-linux-musl`):

```bash
packaging/deb/build.sh
sudo apt install ./target/deb/spuk_*_amd64.deb
```

Or build it yourself:

```bash
cargo install --git https://github.com/dtnprt/spuk
```

## Commands

| Command | Effect |
|---|---|
| `spuk` | new unnamed session |
| `spuk -S name` | new named session |
| `spuk command [arguments]` | new session running this command |
| `spuk -ls` | list sessions |
| `spuk -r [name or number]` | reattach |
| `spuk -d -r name` | detach elsewhere and attach here |
| `spuk -R name` | attach, or create (`-d -R` takes over) |
| `spuk -d name` | detach from outside |
| `spuk -S name -X quit` | end a session |
| `spuk -S name -X stuff 'ls\n'` | type into a session from outside |
| `spuk -S name -X hardcopy` | print its screen |
| `spuk -S name -X wait text done` | wait for something to appear |
| `spuk --watch name` | look on without taking over |
| `spuk --update` | install the newest release |
| `spuk -h`, `spuk --help` | show the help |
| `spuk -v`, `spuk --version` | show the version |

## Keys inside a session

`Ctrl+Space` opens the menu, which works with the arrow keys, `Enter` and `Esc`; `q` closes it.

| Key after `Ctrl+Space` | Effect |
|---|---|
| `d` | detach |
| `k` | kill the session (asks first) |
| `n` | open a new session |
| `a` | send `Ctrl+Space` to the shell |
| `1` to `9`, `0` | switch to session 1 to 9 or 10 |
| `s` | save the scrollback into a file |
| `/` | filter the list |
| `Ctrl+Space`, `Ctrl+↓` / `Ctrl+↑` | next / previous session, the menu stays open |

More orders for scripts, notifications and further settings are in [Usage](docs/usage.md#operating-a-session-from-outside). Another key can be set in `~/.spuk.conf`, for example the one of screen with `prefix = ctrl+a`, see [Usage](docs/usage.md#settings).

For more, for example starting spuk automatically when logging in via SSH, see [Usage](docs/usage.md#when-logging-in-via-ssh).

Develop and test with `cargo run` and `cargo test`.

## Documentation

- [Usage](docs/usage.md)
- [Architecture](docs/architecture.md)
- [Roadmap](docs/roadmap.md)
- [Windows](docs/windows.md)

## License

[MIT](LICENSE)
