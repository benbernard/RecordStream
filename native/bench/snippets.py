#!/usr/bin/env python3
"""Include startup and any SDK child process in the wall clock."""

import argparse
import csv
import json
import os
from pathlib import Path
import statistics
import subprocess
import tempfile

from run import BINS, measure

MODES = {
    "fast": ["--lang", "fast", ".value > 49"],
    "automatic": ["{{value}} > 49"],
    "Perl expression": ["do { {{value}} > 49 }"],
    "JS": ["--lang", "js", "{{value}} > 49"],
    "Python SDK": ["--lang", "py", "r['value'] > 49"],
    "Perl SDK": ["--lang", "pl", "$r->{value} > 49"],
}


def comparisons():
    # Same expression, record order, validation and process-level timing.
    # TS also defaults to JavaScript and accepts Perl/Python SDK programs.
    for name, opts in MODES.items():
        yield name, BINS["rust"] + ["grep", *opts]
        if name in {"automatic", "Perl expression"}:
            yield name, BINS["perl"] + ["grep", *opts]
        if name in {"automatic", "JS", "Python SDK", "Perl SDK"}:
            yield name, BINS["ts"] + ["grep", *opts]


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--output", default="snippets.csv")
    p.add_argument("--cpus")
    p.add_argument("--runs", type=int, default=9)
    args = p.parse_args()
    if args.cpus:
        os.sched_setaffinity(0, set(map(int, args.cpus.split(","))))
    with tempfile.TemporaryDirectory(dir=".") as tmp, open(args.output, "w") as out:
        report = csv.writer(out, lineterminator="\n")
        report.writerow(
            "mode engine records matches runs median_ms sd_ms cpu_ms peak_KiB records_s status".split()
        )
        data = Path(tmp) / "data"
        for size in (1, 1000, 100000):
            rows = [{"value": (i + 50) % 100} for i in range(size)]
            expected = [r for r in rows if r["value"] > 49]
            data.write_text(
                "".join(json.dumps(r, separators=(",", ":")) + "\n" for r in rows)
            )
            for name, cmd in comparisons():
                result = subprocess.run(
                    cmd,
                    input=data.read_bytes(),
                    capture_output=True,
                    timeout=90,
                    env=dict(
                        os.environ, RECS_RUNTIME=str(Path.cwd()), RECS_TRACE_BACKEND="1"
                    ),
                )
                # The compiled TS CLI currently buffers the entire Python and
                # Perl SDK response in spawnSync. Record that specific failure
                # without assigning throughput to a failed validation run.
                if (
                    cmd[0] == BINS["ts"][0]
                    and name in {"Python SDK", "Perl SDK"}
                    and size == 100000
                    and result.returncode == 1
                    and not result.stdout
                    and b"spawnSync" in result.stderr
                    and b"ENOBUFS" in result.stderr
                ):
                    report.writerow(
                        [name, "ts", size, "", 0, "", "", "", "", "", "ENOBUFS"]
                    )
                    out.flush()
                    print(name, "ts", size, "ENOBUFS", flush=True)
                    continue
                result.check_returncode()
                if [
                    json.loads(line) for line in result.stdout.splitlines()
                ] != expected:
                    raise RuntimeError(f"wrong records for {name} with {cmd[0]}")
                samples = [measure([cmd], data, False) for _ in range(args.runs)]
                actual = {r[3] for r in samples}
                if len(actual) != 1 or any("handoff" in engine for engine in actual):
                    raise RuntimeError(f"unexpected dispatch for {name}: {actual}")
                if cmd[0] == BINS["rust"][0]:
                    worker = {
                        "Perl expression": "perl",
                        "Perl SDK": "perl",
                        "Python SDK": "python3",
                        "JS": "node",
                    }.get(name)
                    expected_engine = "rust" + ("+snippet-" + worker if worker else "")
                    if actual != {expected_engine}:
                        raise RuntimeError(
                            f"expected {expected_engine} for {name}, got {actual}"
                        )
                times = [r[0] for r in samples]
                wall = statistics.median(times)
                row = [
                    name,
                    actual.pop(),
                    size,
                    len(expected),
                    args.runs,
                    round(wall * 1000, 3),
                    round(statistics.pstdev(times) * 1000, 3),
                    round(statistics.median(r[1] for r in samples) * 1000, 3),
                    max(r[2] for r in samples),
                    round(size / wall),
                    "ok",
                ]
                report.writerow(row)
                out.flush()
                print(*row, flush=True)


if __name__ == "__main__":
    main()
