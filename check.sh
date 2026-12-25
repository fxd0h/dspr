#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-only
# Copyright (C) 2026 fxd0h <weimaraner@gmail.com>
# Everything that must hold before a push: words, format, clippy, tests, examples, documentation.
#   ./check.sh            all but the planted faults
#   ./check.sh --faults   those too
# CARGO names another cargo command. Files that are made go to the target folder and are overwritten each time.
set -eu
cd "$(dirname "$0")"
cargo=${CARGO:-cargo}
out=${CARGO_TARGET_DIR:-$PWD/target}/check
step() { printf '\n== %s\n' "$1"; }

step "words"
python3 -I tools/words.py

step "format"
cargo fmt --check

step "clippy"
"$cargo" clippy --all-targets --quiet -- -D warnings

step "tests"
"$cargo" test
"$cargo" test --release

step "documentation"
RUSTDOCFLAGS="-D warnings" "$cargo" doc --no-deps --quiet

step "examples"
mkdir -p "$out"
"$cargo" run --release --quiet --example equalize_wav -- --make "$out/in.wav"
"$cargo" run --release --quiet --example equalize_wav -- "$out/in.wav" "$out/out.wav"

if [ "${1:-}" = --faults ]; then
  step "planted faults"
  python3 -I tools/faults.py
fi

printf '\nall good\n'
