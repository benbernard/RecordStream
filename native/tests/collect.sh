#!/usr/bin/env bash
# Regenerate the checked-in fixtures from the Perl test helper invocations.
# Use the same local optional dependencies as the driver job.
set -eu
cd "$(dirname "$0")/../.."
export BASE_TEST_DIR=tests
export RECS_FIXTURES
RECS_FIXTURES=$(mktemp)
trap 'rm -f "$RECS_FIXTURES"' EXIT
cd perl
for f in $(git grep -lE 'OperationHelper->(do_match|test_output)|Test::Tester' -- 'tests/*.t' 'tests/**/*.t' |sort -u); do
    perl -Ilib -Ifatlib ../native/tests/collect.pl "$f"
done
cp "$RECS_FIXTURES" ../native/tests/perl.jsonl
