#!/usr/bin/env python3
"""Which implementation prints the right group averages.

    python3 native/bench/compare_mean.py

Runs `collate -k host,team -a avg,value` of the three implementations that
compare.py installed on the 100 MB mixed input, and counts the groups whose
average is not the exact mean of the values. The exact mean is computed with
rational arithmetic from the doubles each value reads as, rounded once to a
double and printed with 15 significant digits, which is how many digits the
native and Perl commands print.
"""
import argparse
from fractions import Fraction
import json
from pathlib import Path
import subprocess as sp
import tempfile

import compare

ARGS = ["collate", "-k", "host,team", "-a", "avg,value"]


def main():
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    cli.add_argument("--dir", type=Path, default=Path(".cache/compare"))
    cli.add_argument("--bytes", type=int, default=10**8)
    cli.add_argument("--scratch", default=".")
    opts = cli.parse_args()
    root = opts.dir.absolute()
    env = compare.environment(root)
    with tempfile.TemporaryDirectory(dir=opts.scratch) as tmp:
        data = Path(tmp) / "mixed"
        compare.fixture(data, "mixed-run", opts.bytes)
        exact = {}
        with data.open() as f:
            for line in f:
                record = json.loads(line)
                key = record["host"], record["team"]
                total, count = exact.get(key, (Fraction(0), 0))
                exact[key] = total + Fraction(float(record["value"])), count + 1
        for impl in ("native", "perl", "ts"):
            out = sp.run([*compare.stages(root, impl, 1, "grep", "")[0][:1], *ARGS], stdin=data.open("rb"),
                         env=env[impl], capture_output=True, check=True).stdout
            wrong, first = 0, ""
            for record in map(json.loads, out.splitlines()):
                total, count = exact[record["host"], record["team"]]
                want = "%.15g" % float(total / count)
                got = "%.15g" % float(record["avg_value"])
                if got != want:
                    wrong += 1
                    first = first or f"exact {float(total / count)!r}, printed {record['avg_value']!r}"
            print(f"{impl}: {wrong} of {len(exact)} groups differ from the exact mean at 15 digits. {first}")


if __name__ == "__main__":
    main()
