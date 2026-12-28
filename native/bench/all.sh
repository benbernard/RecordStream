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
if [[ "$cpus" != 0,1,2,3,4,5,6,7 ]]; then
  echo "lanes.sh assumes physical cores 0..7. Adjust its CPU assignments for other topologies." >&2
fi
bash native/bench/lanes.sh "$dest"
bash native/bench/matrix.sh "$cpus" "$dest"
