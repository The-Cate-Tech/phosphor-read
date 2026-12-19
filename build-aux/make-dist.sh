#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Dennis Walter Godowsky
#
# Release tarballs in dist/:
#   phosphor-read-<v>.tar.gz           source (git archive of HEAD)
#   phosphor-read-<v>-vendored.tar.xz  source + every Rust crate, builds offline
#                                      (the RPM, .deb and PKGBUILD use this one;
#                                      `rpmbuild -ta` works on it directly)
#   SHA256SUMS
set -euo pipefail
cd "$(dirname "$0")/.."
NAME=phosphor-read
V="$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)"
OUT="$PWD/dist"
mkdir -p "$OUT"

git diff --quiet HEAD -- || { echo "Commit your changes first (the tarball is made from HEAD)." >&2; exit 1; }
git archive --format=tar.gz --prefix="$NAME-$V/" -o "$OUT/$NAME-$V.tar.gz" HEAD

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
git archive --format=tar --prefix="$NAME-$V/" HEAD | tar -x -C "$TMP"
(
    cd "$TMP/$NAME-$V"
    mkdir -p .cargo
    cargo vendor --locked --versioned-dirs vendor > .cargo/config.toml
    # rpmbuild -ta wants exactly one spec, at the top of the tarball.
    mv packaging/rpm/$NAME.spec .
)
tar -C "$TMP" -cJf "$OUT/$NAME-$V-vendored.tar.xz" "$NAME-$V"

(cd "$OUT" && sha256sum "$NAME-$V.tar.gz" "$NAME-$V-vendored.tar.xz" > SHA256SUMS)
echo "Wrote:"
ls -l "$OUT"
