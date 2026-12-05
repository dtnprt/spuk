#!/bin/sh
# Packs a built binary with the documents into the archive of a release and
# writes its checksum:  archive.sh <binary> <system, e.g. x86_64-linux>
# The archive lands in target/dist; Windows systems get a zip.
set -eu
cd "$(dirname "$0")/../.."
binary=$1
system=$2
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n1)
name=spuk-$version-$system

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/$name/docs" "$work/$name/assets" target/dist
cp LICENSE README.md "$work/$name/"
cp docs/*.md "$work/$name/docs/"
cp assets/*.svg "$work/$name/assets/"
dist=$PWD/target/dist

case $system in
    *windows)
        cp "$binary" "$work/$name/spuk.exe"
        archive=$name.zip
        (cd "$work" && 7z a -tzip "$dist/$archive" "$name" >/dev/null)
        ;;
    *)
        cp "$binary" "$work/$name/spuk"
        cp install.sh "$work/$name/"
        archive=$name.tar.gz
        tar -C "$work" -czf "$dist/$archive" "$name"
        ;;
esac

cd "$dist"
if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$archive" > "$archive.sha256"
else
    shasum -a 256 "$archive" > "$archive.sha256"
fi
echo "$dist/$archive"
