#!/usr/bin/env bash
# Put the spreadsheet engine into engine/build/ironcalc: IronCalc, at the commits named
# in ironcalc.rev, with the changes in patches/ (see README.md). The first one is for the
# engine, and the second for its view on web pages: an older one, that is smaller and has
# all we need.
#
# Needs git. What is there already stays, until the commits or the patch change.
set -euo pipefail
cd "$(dirname "$0")"
src=$PWD/build/ironcalc
version=$(cat ironcalc.rev patches/*.patch | git hash-object --stdin)
if [ "$(cat build/ironcalc.version 2>/dev/null || true)" = "$version" ]; then exit; fi

mkdir -p "$src"
{ read -r engine; read -r view; } < ironcalc.rev
git -C "$src" init -q
# (Windows would change the ends of lines, and the patch would not fit)
git -C "$src" config core.autocrlf false
git -C "$src" fetch -q --depth 1 https://github.com/ironcalc/IronCalc "$engine" "$view"
git -C "$src" checkout -q -f "$engine"
git -C "$src" clean -fdq -e target
git -C "$src" rm -rq webapp
git -C "$src" checkout -q "$view" -- webapp
for patch in "$PWD"/patches/*.patch; do git -C "$src" apply --whitespace=nowarn "$patch"; done
echo "$version" > build/ironcalc.version
