#!/bin/sh
# Installs spuk for the current user, without root:
#
#   curl -fsSL https://dtnprt.github.io/spuk/install.sh | sh
#
# It downloads the binary of the newest release for Linux (x86_64 and ARM64,
# statically linked) or macOS from GitHub, checks it against the published
# SHA-256 sum and puts it into ~/.local/bin.
#
#   SPUK_VERSION=0.1.0-pre.3   install this version instead of the newest
#   SPUK_INSTALL_DIR=~/bin     install into this directory
set -eu

repo=dtnprt/spuk

fail() {
    echo "spuk install: $*" >&2
    exit 1
}

fetch() {
    # $1: address, $2: file to write
    if command -v curl >/dev/null 2>&1; then
        curl -fsSL --proto '=https' --tlsv1.2 -o "$2" "$1"
    elif command -v wget >/dev/null 2>&1; then
        wget -q --https-only -O "$2" "$1"
    else
        fail "curl or wget is needed"
    fi || fail "cannot download $1"
}

main() {
    case $(uname -s) in
        Linux) system=linux ;;
        Darwin) system=macos ;;
        *) fail "this script is for Linux and macOS only" ;;
    esac
    case $(uname -m) in
        x86_64 | amd64) arch=x86_64 ;;
        aarch64 | arm64) arch=aarch64 ;;
        *) fail "there is no binary for $(uname -m); build with: cargo install --git https://github.com/$repo" ;;
    esac
    # macOS has no sha256sum.
    if command -v sha256sum >/dev/null 2>&1; then
        sum=sha256sum
    else
        sum="shasum -a 256"
    fi
    for tool in tar mktemp "${sum%% *}"; do
        command -v "$tool" >/dev/null 2>&1 || fail "$tool is needed"
    done
    [ -n "${SPUK_INSTALL_DIR:-}" ] || [ -n "${HOME:-}" ] || fail "HOME is not set"
    dir=${SPUK_INSTALL_DIR:-$HOME/.local/bin}

    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    trap 'exit 1' HUP INT TERM

    version=${SPUK_VERSION:-}
    if [ -z "$version" ]; then
        # All releases so far are pre-releases, which "latest" leaves out, and
        # the list is not ordered by version. "~" makes "sort -V" put
        # pre-releases before their release.
        fetch "https://api.github.com/repos/$repo/releases?per_page=100" "$work/releases"
        version=$(grep -o '"tag_name": *"[^"]*"' "$work/releases" | cut -d'"' -f4 |
            tr '-' '~' | LC_ALL=C sort -V | tail -n1 | tr '~' '-')
        [ -n "$version" ] || fail "no release found"
    fi
    version=${version#v}
    case $version in
        *[!0-9A-Za-z.-]*) fail "strange version: $version" ;;
    esac

    name=spuk-$version-$arch-$system
    from=https://github.com/$repo/releases/download/v$version
    echo "Downloading spuk $version ..."
    fetch "$from/$name.tar.gz" "$work/$name.tar.gz"
    fetch "$from/$name.tar.gz.sha256" "$work/$name.tar.gz.sha256"
    (cd "$work" && $sum -c "$name.tar.gz.sha256" >/dev/null 2>&1) ||
        fail "the checksum does not match, nothing installed"
    tar -xzf "$work/$name.tar.gz" -C "$work" "$name/spuk"

    mkdir -p "$dir"
    # Replacing by renaming leaves running sessions alone.
    cp "$work/$name/spuk" "$dir/.spuk.new"
    chmod 755 "$dir/.spuk.new"
    mv -f "$dir/.spuk.new" "$dir/spuk"
    echo "Installed $dir/spuk"

    case :${PATH:-}: in
        *:"$dir":*)
            found=$(command -v spuk || true)
            if [ -n "$found" ] && [ "$found" != "$dir/spuk" ]; then
                echo "Note: another spuk comes first in your PATH: $found"
            fi
            ;;
        *)
            echo
            echo "$dir is not in your PATH. Add this line to ~/.zshrc or ~/.bashrc:"
            echo
            echo "    export PATH=\"$dir:\$PATH\""
            ;;
    esac
}

# Everything is inside functions: a download cut short runs nothing.
main "$@"
