#!/usr/bin/env python3
"""Compare two release builds on the same pinned, mixed-offset collate workload."""
import argparse
import csv
import os
from pathlib import Path
import statistics
import sys
import tempfile

from run import BINS, measure


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("--cpu", type=int, default=min(os.sched_getaffinity(0)))
    parser.add_argument("--runs", type=int, default=9)
    parser.add_argument("--rows", type=int, default=300000)
    args = parser.parse_args()
    os.sched_setaffinity(0, {args.cpu})
    out = csv.writer(sys.stdout, lineterminator="\n")
    out.writerow("case build engine rows runs cpu_s cpu_sd rows_per_cpu_s wall_s peak_KiB".split())
    with tempfile.TemporaryDirectory() as directory:
        path = Path(directory) / "input"
        bases = (0, 100000, 60000000, -60000000, 1700000000, -1700000000)
        with path.open("w") as file:
            for i in range(args.rows):
                group = i % len(bases)
                x = bases[group] + (i % 401) / 8
                y = -bases[group] + (i % 197) / 4
                file.write(f'{{"g":{group},"x":{x},"y":{y}}}\n')
        fields = ["var,x", "stddev,x", "cov,x,y", "corr,x,y", "linreg,x,y"]
        for case in fields + ["all"]:
            command = ["collate", "-k", "g"]
            for field in fields if case == "all" else [case]:
                command.extend(["-a", field])
            trials = {"before": [], "after": []}
            # Swap the execution order of each pair. Discard the warm-up pair.
            for i in range(args.runs + 1):
                for name in reversed(trials) if i % 2 else trials:
                    BINS["rust"] = [str(getattr(args, name).resolve())]
                    sample = measure([[*BINS["rust"], *command]], path, False)
                    assert sample[-1] == "rust", sample
                    if i:
                        trials[name].append(sample)
            for name, samples in trials.items():
                wall, cpu, rss, engine = zip(*samples)
                time = statistics.median(cpu)
                out.writerow([case, name, engine[0], args.rows, args.runs, round(time, 6),
                              round(statistics.pstdev(cpu), 6), round(args.rows / time),
                              round(statistics.median(wall), 6), max(rss)])
            sys.stdout.flush()


if __name__ == "__main__":
    main()
