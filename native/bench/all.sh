#!/usr/bin/env bash
# Linux, run from the checkout root. Use physical CPU IDs appropriate for the host.
set -euo pipefail
cpus=${1:?Usage: bash native/bench/all.sh cpu-list [results-directory]}
dest=${2:-.cache/measurements}
mkdir -p "$dest"
perl -MCpanel::JSON::XS -MText::CSV_XS -e 'print "Perl $^V, JSON XS $Cpanel::JSON::XS::VERSION, CSV XS $Text::CSV_XS::VERSION\n"'
bun install --frozen-lockfile --ignore-scripts
bun run build
cargo build --release --locked --manifest-path native/Cargo.toml --bins --examples
taskset -c "${cpus%%,*}" native/target/release/examples/probe > "$dest/probe.txt"
python3 native/bench/dispatch.py --cpus "$cpus" --output "$dest/dispatch.csv"
python3 native/bench/run.py --cpus "$cpus" --output "$dest/measurements.csv"
python3 native/bench/snippets.py --cpus "$cpus" --output "$dest/snippets.csv"
python3 native/bench/storage.py --cpus "$cpus" --output "$dest/storage.csv"
python3 native/bench/csv_limit.py --cpus "$cpus" --max-gib "${CSV_GIB:-26}" > "$dest/ts-csv.txt"
python3 native/bench/report.py "$dest" > "$dest/tables.md"
