# Usage

## Command line

| Command | Effect |
|---|---|
| `spuk` | new unnamed session (numbered automatically) |
| `spuk -S name` | new named session |
| `spuk command [arguments]` | new session running this command, named after the program (`vim`) |
| `spuk -S name command [arguments]` | the same with a name of your own |
| `spuk -ls` | list sessions: number, name, PID, state and command |
| `spuk -r [name]` | reattach; if several detached sessions match, you get a menu |
| `spuk -d -r name` | detach elsewhere and attach here |
| `spuk -R name` | attach to a detached session of this name, or create one |
| `spuk -d -R name` | like `-R`, but takes over a session attached elsewhere |
| `spuk -d name` | detach a session from outside |
| `spuk -S name -X quit` | kill a session |
| `spuk -h`, `spuk --help` | show the logo and the help, in colour on a terminal |
| `spuk -v`, `spuk --version` | show the logo and the version; redirected, just the text |

## List

     NR  NAME      PID  STATE      COMMAND
      1  1       41200  detached   zsh
      2  vim     41388  attached   vim /tmp/foo

- **NR:** every session gets the smallest free number, starting at 1, and keeps it. It can be used instead of the name with `-r`, `-d` and `-S … -X quit`.
- **PID and COMMAND:** the foreground process of the session, the command cut to 50 characters. On Windows it is the program the session was started with, shown without its path.

On a terminal the list appears in a box with the Monokai colours on the background of your terminal, and the session you call it from is marked `current`. Redirected output, or with `NO_COLOR` set, it is the plain table shown above.

## Commands

The session ends with the command. The command is started directly, not through a shell: aliases, pipes and the like need something like `spuk sh -c '…'`.

## Keys inside a session

`Ctrl+A` opens the overlay. It shows the sessions and everything you can do, and works entirely with the arrow keys. The session stays visible behind it, but stands still until the menu is closed.

    ╭ SPUK ───────────────────────────────────────────────╮
    │   NR  NAME  STATE      COMMAND                      │
    │    1  1     detached   zsh                          │
    │ ▸  2  vim    current   vim /tmp/foo                 │
    │    +  new session                                   │
    │                                                     │
    │  Back    Detach    Rename    Kill                   │
    ├─────────────────────────────────────────────────────┤
    │ ↑↓ session   ←→ action   Enter OK   Esc/q back      │
    │ 1-9,0 switch   n new                                │
    │  current: vim  d detach   k kill   a Ctrl+A         │
    ╰─────────────────────────────────────────────────────╯

The session the menu was opened in carries a green `current` label. The keys in the last line, which starts with the same label, always mean that session, whatever is selected in the list.

The overlay and the selection menu use the Monokai colour scheme, so the terminal needs to support 24 bit colours.

| Key in the overlay | Effect |
|---|---|
| `↑` / `↓` | choose a session |
| `←` / `→` | choose an action |
| `Enter` | run the action |
| `Esc` | back |
| `q` | close the overlay (except while entering a name) |
| `1` to `9`, `0` | switch to session 1 to 9 or 10, for example `Ctrl+A`, `3` |
| `d` or `Ctrl+D` | detach the current session |
| `k` or `Ctrl+K` | kill the current session (asks first) |
| `n` or `Ctrl+N` | open a new unnamed session and switch to it; the list entry *new session* asks for a name instead |
| `a` | send `Ctrl+A` to the shell |

So the familiar sequences such as `Ctrl+A`, `d` keep working. When asked about killing, *No* is preselected and `y` confirms directly. Closing the terminal window only detaches. Programs may switch the terminal to the kitty keyboard protocol or to `modifyOtherKeys`; spuk understands the keys in these encodings too, takes the modes back on detach and switches them on again on reattach.

## From inside a session

Sessions are never nested. If you call `spuk`, `spuk command`, `-S`, `-r` or `-R` inside a session, the new session is created next to it and the terminal switches over. When a session you switched to ends, you return to the previous one.

spuk detects this from the environment variables and from the call being a descendant of the session. A terminal window started from a session therefore does not count.

## When logging in via SSH

On Linux, append this to `~/.zshrc` (or `~/.bashrc`) on the remote machine:

```sh
if [[ $- == *i* && -n $SSH_CONNECTION && -z $SPUK ]] && command -v spuk >/dev/null; then
    spuk -d -R default && exit
fi
```

Detaching then ends the SSH connection as well. If spuk fails, you stay in the normal shell. `-d` takes over `default` from another, for example broken, connection; with `spuk -R default` every further login gets a session of its own instead.

On Windows, append this to your PowerShell profile on the remote machine (`notepad $PROFILE`):

```powershell
$cli = [Environment]::GetCommandLineArgs() | Select-Object -Skip 1
if ($env:SSH_CONNECTION -and -not $env:SPUK -and -not [Console]::IsInputRedirected -and
    -not ($cli -match '^[-/](c|com\w*|cwa|e|ec|enc\w*|f|fi\w*|noni\w*)$') -and
    (Get-Command spuk -ErrorAction SilentlyContinue)) {
    spuk -d -R default
    if ($LASTEXITCODE -eq 0) { exit }
}
```

OpenSSH on Windows starts `cmd` unless its [default shell](https://learn.microsoft.com/windows-server/administration/openssh/openssh-server-configuration) is set to PowerShell. If PowerShell refuses to load the profile, allow local scripts with `Set-ExecutionPolicy -Scope CurrentUser RemoteSigned`.

## Names and numbers

Names may occur more than once, the number is unique. If `-r`, `-d` or `-S … -X quit` match several sessions, a selection menu appears (`↑`, `↓`, `Enter`, `Esc`). `-r` and `-d` only offer sessions the command can be applied to.

Names have at most 64 bytes, do not start with `-` and are not plain numbers. Inside a session the environment contains `SPUK` (name at start), `SPUK_NR` (number) and `SPUK_PID` (daemon).

## Restoring

When a session is created, the previous content of the terminal is pushed into the scrollback.

On reattach the screen, cursor, colours, window title and up to 2000 lines of scrollback come back. The previous content of the terminal is pushed into the scrollback; if you reattach in the same window, the history appears there twice. On detach spuk leaves full screen mode and switches off mouse reporting and the like.

Not restored are, among other things, images, hyperlinks, special underline styles, character set switching and extended keyboard protocols.

## Window title

The window title shows number and name of the session, such as `SPUK 2 build`, or just `SPUK 3` for unnamed ones. When the shell or a program changes the title, the label goes in front: `SPUK 2 build: vim foo`.

In Konsole spuk also switches the tab to show the window title. On exit it sets the default format `%d : %n`; a tab format of your own only applies again in a new tab.

## Status line (hidden)

The code is in `src/statusline.rs` and switched off through `STATUS_LINE` in `src/client.rs`, because the line disappears when scrolling back with the mouse.
