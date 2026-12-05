//! Completion scripts for shells. Session names come from `spuk --names`.

use anyhow::{Result, bail};

const BASH: &str = r#"# spuk completion for bash. Add to ~/.bashrc:  eval "$(spuk --completion bash)"
_spuk() {
    local cur=${COMP_WORDS[COMP_CWORD]} prev=${COMP_WORDS[COMP_CWORD-1]} words IFS=$' \t\n'
    case $prev in
        -r | -R | -d | -S | --watch)
            words=$(spuk --names 2>/dev/null)
            # Names may contain blanks.
            IFS=$'\n' ;;
        -X) words="stuff hardcopy wait sessionname log detach quit" ;;
        --completion) words="bash zsh fish powershell" ;;
        *) words="-S -r -R -d -ls -X --watch --update --completion --help --version" ;;
    esac
    COMPREPLY=($(compgen -W "$words" -- "$cur"))
}
complete -o default -F _spuk spuk
"#;

const ZSH: &str = r#"# spuk completion for zsh. Add to ~/.zshrc after compinit:  eval "$(spuk --completion zsh)"
_spuk() {
    case ${words[CURRENT-1]} in
        -r | -R | -d | -S | --watch)
            local -a names
            names=("${(@f)$(spuk --names 2>/dev/null)}")
            compadd -a names ;;
        -X) compadd stuff hardcopy wait sessionname log detach quit ;;
        --completion) compadd bash zsh fish powershell ;;
        *)
            if [[ ${words[CURRENT]} == -* ]]; then
                compadd -- -S -r -R -d -ls -X --watch --update --completion --help --version
            else
                _normal
            fi ;;
    esac
}
compdef _spuk spuk
"#;

const FISH: &str = r#"# spuk completion for fish:  spuk --completion fish > ~/.config/fish/completions/spuk.fish
complete -c spuk -o ls -d 'list sessions'
complete -c spuk -s r -x -a '(spuk --names)' -d 'reattach'
complete -c spuk -s R -x -a '(spuk --names)' -d 'attach or create'
complete -c spuk -s d -x -a '(spuk --names)' -d 'detach'
complete -c spuk -s S -x -a '(spuk --names)' -d 'name'
complete -c spuk -s X -x -a 'stuff hardcopy wait sessionname log detach quit' -d 'order'
complete -c spuk -l watch -x -a '(spuk --names)' -d 'look on'
complete -c spuk -l update -d 'install the newest release'
complete -c spuk -l completion -x -a 'bash zsh fish powershell'
complete -c spuk -l help -d 'show the help'
complete -c spuk -l version -d 'show the version'
"#;

const POWERSHELL: &str = r#"# spuk completion for PowerShell. Add to $PROFILE:  spuk --completion powershell | Out-String | Invoke-Expression
Register-ArgumentCompleter -Native -CommandName spuk -ScriptBlock {
    param($wordToComplete, $commandAst, $cursorPosition)
    $before = @($commandAst.CommandElements | ForEach-Object { $_.ToString() })
    if ($wordToComplete) { $previous = $before[-2] } else { $previous = $before[-1] }
    $words = switch -CaseSensitive ($previous) {
        { $_ -cin '-r', '-R', '-d', '-S', '--watch' } { spuk --names; break }
        '-X' { 'stuff', 'hardcopy', 'wait', 'sessionname', 'log', 'detach', 'quit'; break }
        '--completion' { 'bash', 'zsh', 'fish', 'powershell'; break }
        default { '-S', '-r', '-R', '-d', '-ls', '-X', '--watch', '--update', '--completion', '--help', '--version' }
    }
    $words | Where-Object { $_ -like "$wordToComplete*" } | ForEach-Object {
        if ($_ -match '\s') { "'" + ($_ -replace "'", "''") + "'" } else { $_ }
    }
}
"#;

pub fn script(shell: &str) -> Result<&'static str> {
    Ok(match shell {
        "bash" => BASH,
        "zsh" => ZSH,
        "fish" => FISH,
        "powershell" | "pwsh" => POWERSHELL,
        _ => bail!("completion for bash, zsh, fish or powershell"),
    })
}
