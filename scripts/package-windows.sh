#!/usr/bin/env bash
set -euo pipefail

exe=$1
arch=$2
archive=$3

# The offset at 0x3c points to the four-byte PE signature, followed by the machine type.
offset=$(od -An -tu4 -j60 -N4 "$exe")
machine=$(od -An -tx2 -j"$((offset + 4))" -N2 "$exe")
case "$arch:${machine// /}" in
  x64:8664|arm64:aa64) ;;
  *) echo "Unexpected PE machine type $machine for $arch" >&2; exit 1 ;;
esac

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
cp "$exe" "$stage/Rustatio.exe"
touch "$stage/portable.flag"
(cd "$stage" && 7z a portable.zip Rustatio.exe portable.flag)
mv "$stage/portable.zip" "$archive"
