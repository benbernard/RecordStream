#!/usr/bin/env bash
# Compare the full Getopt::Long specifications, including aliases and types.
set -euo pipefail
perl perl/recs "$PWD/native/help.pl" option-inventory | diff -u native/options.tsv -
