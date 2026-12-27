#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-only
# Copyright (C) 2026 fxd0h <weimaraner@gmail.com>
# Everything that must hold before a push: words, format, clippy, tests, examples, documentation, the C interface.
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
"$cargo" clippy --all-targets --features c-api,block --quiet -- -D warnings

step "tests"
"$cargo" test --features c-api,block
"$cargo" test --features c-api,block --release

step "documentation"
RUSTDOCFLAGS="-D warnings" "$cargo" doc --no-deps --features c-api,block --quiet

step "examples"
mkdir -p "$out"
"$cargo" run --release --quiet --example equalize_wav -- --make "$out/in.wav"
"$cargo" run --release --quiet --example equalize_wav -- "$out/in.wav" "$out/out.wav"
"$cargo" run --release --quiet --example how_many_voices
"$cargo" run --release --quiet --example around -- "$out/around.wav"

step "C, C++ and Swift"
"$cargo" rustc --release --lib --features c-api --crate-type staticlib --quiet
libs=$(dirname "$out")/release
${CC:-cc} -std=c11 -Wall -Wextra -Werror -Iinclude examples/c_example.c "$libs/libdspr.a" -lm -o "$out/c_example"
"$out/c_example"
${CXX:-c++} -Wall -Wextra -Werror -x c++ -Iinclude examples/c_example.c -x none "$libs/libdspr.a" -lm -o "$out/cpp_example"
"$out/cpp_example"
if command -v swiftc > /dev/null; then
  swiftc -O -module-cache-path "$out/swift" -I include -L "$libs" examples/example.swift -o "$out/swift_example"
  "$out/swift_example"
else
  echo "no Swift here, left out"
fi

if [ "${1:-}" = --faults ]; then
  step "planted faults"
  python3 -I tools/faults.py
fi

printf '\nall good\n'
