#!/bin/sh
# Builds a .deb for Debian and Ubuntu with a statically linked binary, by
# default for amd64; "build.sh arm64" builds for ARM64.
# Needs cargo with the matching musl target, ar, tar and xz.
# The maintainer is taken from $MAINTAINER, otherwise from the last commit.
set -eu
umask 022
cd "$(dirname "$0")/../.."
root=$PWD

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n1)
# "~" makes pre-releases sort before the release.
debversion=$(printf '%s' "$version" | tr '-' '~')-1
maintainer=${MAINTAINER:-$(git log -1 --format='%an <%ae>')}
case ${1:-amd64} in
    amd64) target=x86_64-unknown-linux-musl ;;
    arm64) target=aarch64-unknown-linux-musl ;;
    *)
        echo "build.sh: amd64 or arm64" >&2
        exit 1
        ;;
esac
architecture=${1:-amd64}
out=$root/target/deb

RUSTFLAGS="--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$root=/spuk -C strip=symbols" \
    cargo build --release --locked --target "$target" --target-dir "$out/build"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
data=$work/data
control=$work/control
mkdir -p "$data" "$control"
install -Dm755 "$out/build/$target/release/spuk" "$data/usr/bin/spuk"
install -Dm644 LICENSE "$data/usr/share/doc/spuk/copyright"
install -Dm644 -t "$data/usr/share/doc/spuk" README.md
install -Dm644 -t "$data/usr/share/doc/spuk/docs" docs/*.md

cat > "$control/control" <<CONTROL
Package: spuk
Version: $debversion
Architecture: $architecture
Maintainer: $maintainer
Installed-Size: $(du -sk "$data" | cut -f1)
Section: utils
Priority: optional
Homepage: https://github.com/dtnprt/spuk
Description: persistent terminal sessions
 Attach, detach, list and kill with the handling of GNU screen, plus a small
 overlay.
CONTROL
(cd "$data" && find usr -type f | LC_ALL=C sort | xargs md5sum) > "$control/md5sums"

pack() {
    tar -C "$1" --sort=name --owner=0 --group=0 --numeric-owner -cJf "$2" .
}
printf '2.0\n' > "$work/debian-binary"
pack "$control" "$work/control.tar.xz"
pack "$data" "$work/data.tar.xz"

package=$out/spuk_${debversion}_$architecture.deb
rm -f "$package"
# The order of the members matters.
(cd "$work" && ar rcD "$package" debian-binary control.tar.xz data.tar.xz)
echo "$package"
