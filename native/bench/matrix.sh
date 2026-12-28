#!/usr/bin/env bash
# Run after lanes.sh has completed and cleaned up the shared Perl corpus.
# One process at a time, except the two commands of an explicit OS pipe.
set -euo pipefail
cpus=${1:?Usage: bash native/bench/matrix.sh cpus results-dir}
dir=${2:?pass the lanes.sh result directory}
mkdir -p "$dir"
bench(){
    local output=$1
    shift
    python3 native/bench/run.py --require-native --cpus "$cpus" --output "$dir/$output.csv" "$@" > "$dir/$output.log" 2>&1
}
bench native --sizes 1GB,10GB,array --engines rust
bench startup --sizes empty,one,ten
python3 native/bench/dispatch.py --cpus "$cpus" --output "$dir/dispatch.csv"
if [[ -n "${RECS_PREVIOUS:-}" && -n "${RECS_CURRENT:-}" ]]; then
    python3 native/bench/arithmetic.py "$RECS_PREVIOUS" "$RECS_CURRENT" --cpus "$cpus" > "$dir/arithmetic.csv"
fi
if [[ -n "${RECS_WITHOUT_DB:-}" && -n "${RECS_WITH_DB:-}" ]]; then
    python3 native/bench/database.py "$RECS_WITHOUT_DB" "$RECS_WITH_DB" --cpu "${cpus%%,*}" > "$dir/database.csv"
fi
bench typescript --sizes 1GB,10GB,array --engines ts --record-ts-failures
python3 native/bench/csv_limit.py --cpus "$cpus" --max-gib "${CSV_GIB:-16}" > "$dir/ts-csv.txt"
bench control --sizes 1GB,10GB --cases identity,grep,xform,eval --corpus integer
python3 native/bench/snippets.py --cpus "$cpus" --output "$dir/snippets.csv" > "$dir/snippets.log"
python3 native/bench/merge.py "$dir" > "$dir/measurements.csv"
python3 native/bench/report.py "$dir" > "$dir/tables.md"
