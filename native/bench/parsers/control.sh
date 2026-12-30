#!/usr/bin/env bash
# Build the old CLI and the same timed reader around its original parser.
# Run at the checkout root on Linux. Both builds reuse one release directory.
set -euo pipefail
dest=${1:-.cache/json-before}
base=${2:-010e83abbba7c608435f0a09c1bf4bc4b1d141a2}
mkdir -p "$dest"
tmp=$(mktemp -d)
trap 'rm -r -- "$tmp"' EXIT
git archive "$base" native src/snippets package.json docs/native | tar -xf - -C "$tmp"
# Use the benchmark's manifest, lock and timer, leaving the
# control's entire native/src tree intact.
mkdir -p "$tmp/native/examples" "$tmp/native/bench/parsers"
cp native/Cargo.{toml,lock} "$tmp/native/"
cp native/bench/parsers/driver.rs "$tmp/native/bench/parsers/"
cp native/bench/parsers/control.rs "$tmp/native/examples/parse.rs"
target=$(realpath -m "${CARGO_TARGET_DIR:-native/target}")
args=(--locked --release --manifest-path "$tmp/native/Cargo.toml" --target-dir "$target")
# A distinct rustc flag prevents the two equal package names from
# sharing the final crate's fingerprint. Dependencies can be shared.
cargo rustc "${args[@]}" --bin recs -- --cfg json_control
cp "$target/release/recs" "$dest/"
cargo rustc "${args[@]}" --example parse --features rustix/time -- --cfg json_control
cp "$target/release/examples/parse" "$dest/"
if [[ ${CALLGRIND:-0} == 1 ]]; then
    cargo rustc "${args[@]}" --example parse --features rustix/time,rustix/use-libc -- --cfg json_control
    cp "$target/release/examples/parse" "$dest/parse-ir"
fi
git rev-parse "$base" > "$dest/base"
# Build separately, as for the control. A combined build would also
# enable the example's rustix/time feature on the CLI.
current=(--locked --release --manifest-path native/Cargo.toml --target-dir "$target")
cargo build "${current[@]}" --example parse --features rustix/time
cargo build "${current[@]}" --bin recs
