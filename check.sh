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
# As docs.rs does it, with the names of the features. That is not yet in stable Rust, hence the variable.
RUSTC_BOOTSTRAP=1 RUSTDOCFLAGS="--cfg docsrs -D warnings" "$cargo" doc --no-deps --all-features --quiet --target-dir "$out/docs-rs"

step "examples"
mkdir -p "$out"
"$cargo" run --release --quiet --example equalize_wav -- --make "$out/in.wav"
"$cargo" run --release --quiet --example equalize_wav -- "$out/in.wav" "$out/out.wav"
"$cargo" run --release --quiet --example how_many_voices
"$cargo" run --release --quiet --example how_much_memory
"$cargo" run --release --quiet --example around -- "$out/around.wav"
"$cargo" run --release --quiet --example engine -- "$out/engine.wav"
"$cargo" run --release --quiet --example in_step
"$cargo" run --release --quiet --example room -- "$out/room.wav"
"$cargo" run --release --quiet --example outputs
"$cargo" run --release --quiet --example passing_car -- "$out/passing_car.wav"
"$cargo" run --release --quiet --features block --example block

step "C, C++ and Swift"
"$cargo" rustc --release --lib --features c-api --crate-type staticlib --quiet
libs=$(dirname "$out")/release
for name in c_example c_player; do
  ${CC:-cc} -std=c11 -Wall -Wextra -Werror -Iinclude "examples/$name.c" "$libs/libdspr.a" -lm -o "$out/$name"
  "$out/$name"
  ${CXX:-c++} -Wall -Wextra -Werror -x c++ -Iinclude "examples/$name.c" -x none "$libs/libdspr.a" -lm -o "$out/$name.cpp"
  "$out/$name.cpp"
done
if command -v swiftc > /dev/null; then
  for name in example player; do
    swiftc -O -module-cache-path "$out/swift" -I include -L "$libs" "examples/$name.swift" -o "$out/swift_$name"
    "$out/swift_$name"
  done
else
  echo "no Swift here, left out"
fi

step "package"
python3 -I tools/package.py

if [ "${1:-}" = --faults ]; then
  step "planted faults"
  python3 -I tools/faults.py
fi

printf '\nall good\n'
