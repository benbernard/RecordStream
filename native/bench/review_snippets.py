#!/usr/bin/env python3
"""Repeat the independent reviewer's mixed-scalar snippet timings on Linux."""
import argparse
import csv
import json
import os
from pathlib import Path
import random
import statistics
import subprocess
import tempfile

from run import BINS, measure

CASES = [
    ("compare", ["grep", "{{x}} > 2"]),
    ("and", ["grep", "{{x}} > 2 and 1"]),
    ("statements", ["grep", "1; {{x}} > 2"]),
    ("assign", ["xform", "{{q}} = 1; 1"]),
    ("js", ["xform", "--lang", "js", "r.q = 1"]),
]


def generate():
    rng = random.Random(3)
    return [
        '{"i":%d,"x":%s,"s":"%s"}\n'
        % (i, rng.choice(["1", "2.5", '"3"', "1e3", "-7", "null"]), "z" * rng.randint(0, 60))
        for i in range(60000)
    ]


def once(path, args, engine):
    cmd = BINS[engine] + args + [str(path)]
    result = subprocess.run(cmd, capture_output=True, check=True, timeout=90)
    return [json.loads(line) for line in result.stdout.splitlines()]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", default="review-snippets.csv")
    parser.add_argument("--cpus", default="0,1,2,3,4,5,6,7")
    parser.add_argument("--runs", type=int, default=7)
    options = parser.parse_args()
    os.sched_setaffinity(0, set(map(int, options.cpus.split(","))))
    os.environ["RECS_RUNTIME"] = str(Path.cwd())
    rows = generate()
    with tempfile.TemporaryDirectory(dir=".") as tmp, open(options.output, "w") as out:
        path = Path(tmp) / "in.jsonl"
        writer = csv.writer(out, lineterminator="\n")
        writer.writerow("case profile records matches engine runs median_ms sd_ms cpu_ms peak_KiB".split())
        for size, profile in [(20000, "XS"), (100000, "XS"), (20000, "PP")]:
            if profile == "PP":
                os.environ.pop("PERL5LIB", None)
                os.environ.pop("LD_LIBRARY_PATH", None)
                os.environ["RECS_JSON_BACKEND"] = "PP"
            path.write_text("".join((rows + rows)[:size]))
            for name, args in CASES:
                if profile == "PP" and name != "and":
                    continue
                reference = "ts" if name == "js" else "perl"
                expected = once(path, args, reference)
                if once(path, args, "rust") != expected:
                    raise RuntimeError(f"record mismatch for {profile} {name} at {size}")
                for engine in (reference, "rust"):
                    cmd = BINS[engine] + args + [str(path)]
                    samples = [measure([cmd], path, False) for _ in range(options.runs)]
                    traces = {s[3] for s in samples}
                    if len(traces) != 1 or not next(iter(traces)).startswith(engine):
                        raise RuntimeError(f"unexpected dispatch {traces}")
                    times = [s[0] * 1000 for s in samples]
                    row = [name, profile, size, len(expected), traces.pop(), options.runs,
                           round(statistics.median(times), 3), round(statistics.pstdev(times), 3),
                           round(statistics.median(s[1] for s in samples) * 1000, 3),
                           max(s[2] for s in samples)]
                    writer.writerow(row)
                    out.flush()
                    print(*row, flush=True)


if __name__ == "__main__":
    main()
