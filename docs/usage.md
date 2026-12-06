# Usage

## Command line

| Command | Effect |
|---|---|
| `spuk` | new unnamed session (numbered automatically) |
| `spuk -S name` | new named session |
| `spuk command [arguments]` | new session running this command, named after the program (`vim`) |
| `spuk -S name command [arguments]` | the same with a name of your own |
| `spuk -ls` | list sessions |
| `spuk -r [name]` | reattach; if several detached sessions match, you get a menu |
| `spuk -d -r name` | detach elsewhere and attach here |
| `spuk -R name` | attach to a detached session of this name, or create one |
| `spuk -d -R name` | like `-R`, but takes over a session attached elsewhere |
| `spuk -d name` | detach a session from outside |
| `spuk -S name -X quit` | kill a session |
| `spuk -h`, `spuk --help` | show the logo and the help, in colour on a terminal |
| `spuk -v`, `spuk --version` | show the logo and the version; redirected, just the text |
| `spuk -ls --json` | the list for programs |
| `spuk --watch [name]` | look on without taking over; `q` or `Ctrl+C` stops |
| `spuk --update` | install the newest release in the place of this one, and name the sessions still running an older version |
| `spuk --completion shell` | completion for `bash`, `zsh`, `fish` or `powershell` |

With `-r`, `-d` and `--watch` the beginning of a name is enough if it fits only one name: `spuk -r cla` means `claude`. A whole name counts first. `-R`, which may create a session, and the orders of `-X` need the whole name.

## List

     NR  NAME      PID  STATE      AGE  NEWS    DIRECTORY  COMMAND
      1  1       41200  detached    2h  bell    ~/notes    zsh
      2  vim     41388  attached    5m  -       ~          vim /tmp/foo

- **NR:** every session gets the smallest free number, starting at 1, and keeps it. It can be used instead of the name with `-r`, `-d` and `-S … -X quit`.
- **AGE, NEWS, DIRECTORY:** how long the session exists; `bell` or `output` if something happened while nobody was attached, `old` for a session still running an older version; the working directory (not on Windows).
- **PID and COMMAND:** the foreground process of the session, the command cut to 50 characters. On Windows it is the program the session was started with, shown without its path.

On a terminal the list appears in a box with the Monokai colours on the background of your terminal, and the session you call it from is marked `current`. Redirected output, or with `NO_COLOR` set, it is the plain table shown above.

## Commands

The session ends with the command. The command is started directly, not through a shell: aliases, pipes and the like need something like `spuk sh -c '…'`.

## Keys inside a session

`Ctrl+Space` opens the overlay. It shows the sessions and everything you can do, and works entirely with the arrow keys. The session stays visible behind it, but stands still until the menu is closed.

    ╭ SPUK ──────────────────────────────────────────────────────────╮
    │     NR  NAME   STATE      COMMAND                              │
    │      1  1      detached   zsh                                  │
    │ ▸    2  vim     current   vim /tmp/foo                         │
    │      +  new session                                            │
    │   ~/notes · started 5m ago                                     │
    │  Back    Detach    Rename    Save    Kill                      │
    ├────────────────────────────────────────────────────────────────┤
    │ ↑↓ session   ←→ action   Enter OK   Esc/q back                 │
    │ d detach   k kill   s save   n new   / filter   1-9,0 switch   │
    ╰────────────────────────────────────────────────────────────────╯

`Ctrl+Space` again in the menu, or `Ctrl+↓`, goes on to the next session, `Ctrl+↑` to the previous one. The menu stays open over the session, so its screen shows through; `Esc` closes the menu there. Sessions that another terminal shows are skipped. (Pressed twice at once, `Ctrl+Space` still jumps to the previous session.)

The menu opens with the session it was opened in selected, which carries a green `current` label. The keys `d`, `k` and `s` always mean that session, whatever is selected in the list.

Detached sessions in which something happened since the last visit are marked: a `!` in front of those that rang, `output *` for new output; `old` marks sessions still running an older version of spuk. Below the list stand directory and age of the selected session.

The overlay and the selection menu use the Monokai colour scheme, so the terminal needs to support 24 bit colours.

| Key in the overlay | Effect |
|---|---|
| `↑` / `↓` | choose a session |
| `←` / `→` | choose an action |
| `Enter` | run the action |
| `Esc` | back |
| `q` | close the overlay (except while entering a name) |
| `s` | save scrollback and screen of the current session as a text file; the button `Save` does it for the selected one |
| `/` | filter the list by number, name, command or directory; `Enter` switches |
| `Ctrl+Space` again | switch to the session shown before |
| `1` to `9`, `0` | switch to session 1 to 9 or 10, for example `Ctrl+Space`, `3` |
| `d` or `Ctrl+D` | detach the current session |
| `k` or `Ctrl+K` | kill the current session (asks first) |
| `n` or `Ctrl+N` | open a new unnamed session and switch to it; the list entry *new session* asks for a name instead |
| `a` | send `Ctrl+Space` to the shell |

With `prefix = ctrl+a` in the [settings](#settings) the familiar sequences of screen such as `Ctrl+A`, `d` work. When asked about killing, *No* is preselected and `y` confirms directly. Closing the terminal window only detaches. Programs may switch the terminal to the kitty keyboard protocol or to `modifyOtherKeys`; spuk understands the keys in these encodings too, takes the modes back on detach and switches them on again on reattach.

## From inside a session

Sessions are never nested. If you call `spuk`, `spuk command`, `-S`, `-r` or `-R` inside a session, the new session is created next to it and the terminal switches over. When a session you switched to ends, you return to the previous one.

spuk detects this from the environment variables and from the call being a descendant of the session. A terminal window started from a session therefore does not count.

## Settings

spuk reads `~/.spuk.conf`, on Windows `%USERPROFILE%\.spuk.conf`. The file is optional; it holds lines of `name = value`, and lines starting with `#` are comments.

| Setting | Values | Default |
|---|---|---|
| `prefix` | `ctrl+space`, `ctrl+a` to `ctrl+z` except `h`, `i`, `j` and `m`, `ctrl+\`, `ctrl+]` | `ctrl+space` |
| `scrollback` | lines, up to 100000 | `10000` |
| `notify` | a command line, see [Notifications](#notifications) | none |
| `notify_after` | seconds | `10` |

```
# the key of GNU screen
prefix = ctrl+a
```

It counts for the machine spuk runs on. The prefix key is read when attaching, the other settings when a session starts. With a mistake in the file spuk says so and does not start or attach a session.

## Operating a session from outside

`spuk -S name -X order` works without attaching, also from scripts; with a number or name shared by several sessions, a script has to use the number.

| Order | Effect |
|---|---|
| `stuff text` | type the text. `\n` or `\r` is `Enter`, `\t` tab, `\e` escape, `\xHH` a byte, `^C` `Ctrl+C`; `\\` and `\^` mean the characters themselves |
| `hardcopy [-h] [file]` | print the screen or write it into a file, `-h` with the scrollback |
| `wait [-t seconds] [end]` | wait until the session ends; one that does not exist (any more) counts as ended, with a note |
| `wait [-t seconds] text string` | wait until the text is on the screen or in the scrollback |
| `wait [-t seconds] quiet seconds` | wait until there has been no output for that long |
| `sessionname new` | rename |
| `log file` / `log off` | append all further output to the file, as the program writes it |
| `detach`, `quit` | detach, end |

When the time of `-t` runs out, `wait` ends with status 1. `wait text` also finds text that was there before, including the echo of what has just been typed, so wait for something only the result contains:

```sh
spuk -S build -X stuff 'make && echo build-$((1+1))-done\n'
spuk -S build -X wait -t 600 text build-2-done
spuk -S build -X hardcopy -h build.txt
```

Some programs treat text arriving at once as pasted, where `\n` only starts a new line; send `Enter` on its own then, with a second `stuff '\n'`.

## Notifications

`notify` names a command spuk runs in the shell (on Windows in `cmd`) when a session nobody is attached to needs attention:

| `SPUK_EVENT` | When |
|---|---|
| `bell` | the program rang the bell, once until somebody looks |
| `finished` | something that ran in the shell for at least `notify_after` seconds has ended |
| `ended` | the session ended by itself |

`SPUK_SESSION` and `SPUK_NUMBER` name the session. For example on a Linux desktop:

```
notify = notify-send "spuk: $SPUK_SESSION" "$SPUK_EVENT"
```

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

On reattach the screen, cursor, colours, window title and up to 10000 lines of scrollback (setting `scrollback`) come back. The previous content of the terminal is pushed into the scrollback; if you reattach in the same window, the history appears there twice. On detach spuk leaves full screen mode and switches off mouse reporting and the like.

Not restored are, among other things, images, hyperlinks, special underline styles, character set switching and extended keyboard protocols.

## Window title

The window title shows number and name of the session, such as `SPUK 2 build`, or just `SPUK 3` for unnamed ones. When the shell or a program changes the title, the label goes in front: `SPUK 2 build: vim foo`.

In Konsole spuk also switches the tab to show the window title. On exit it sets the default format `%d : %n`; a tab format of your own only applies again in a new tab.
