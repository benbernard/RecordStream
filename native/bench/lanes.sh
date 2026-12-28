#!/usr/bin/env bash
# Long-running single-threaded Perl baselines on separate physical cores.
# Requires Linux, eight cores numbered 0 through 7 and ~23 GB scratch.
set -eu
dir=${1:?pass a new directory for result files}
mkdir -p "$dir"
data=$(mktemp -d -p .)
trap 'rm -rf -- "$data"' EXIT
pids=()
lane(){
    local cpu=$1 cases=$2 sizes=$3
    python3 native/bench/run.py --engines perl --corpus mixed --data-cache "$data" \
       --cpus "$cpu" --sizes "$sizes" --cases "$cases" --runs 3 \
       --output "$dir/perl-$cpu.csv" >"$dir/perl-$cpu.log" 2>&1 &
    pids+=("$!")
}
lane 0 grep,identity 1GB,10GB
lane 1 xform 1GB,10GB
lane 2 eval,join,totable,tocsv,chain,multiplex 1GB,10GB
lane 3 collate 1GB,10GB
lane 4 fromcsv 1GB,10GB
lane 5 fromsplit 1GB,10GB
lane 6,7 pipe,sort,fromjsonarray 1GB,array
status=0
for p in "${pids[@]}"; do wait "$p" || status=1; done
exit "$status"
