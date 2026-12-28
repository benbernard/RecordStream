#!/usr/bin/env bash
# Run only the upstream tests that exercise isolated aggregator objects.
set -eu
cd "$(dirname "$0")/../../perl"
export RECS_AGGREGATES
RECS_AGGREGATES=$(mktemp)
trap 'rm -f "$RECS_AGGREGATES"' EXIT
for file in tests/RecordStream/Aggregator/*.t tests/RecordStream/DomainLanguage.t; do
    perl -Ilib -Ifatlib ../native/tests/aggregate.pl "$file"
done
cp "$RECS_AGGREGATES" ../native/tests/aggregates.jsonl
