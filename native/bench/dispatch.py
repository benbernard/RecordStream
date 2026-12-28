#!/usr/bin/env python3
"""Time no-argument and metadata requests, including error status and output checks."""
import argparse
import csv
import os
from pathlib import Path
from statistics import median, pstdev
import subprocess
import tempfile
import time

from run import BINS, trace


def trial(command, code, diagnostic):
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        env = dict(os.environ, RECS_TRACE_BACKEND="1")
        start = time.perf_counter()
        process = subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=out, stderr=err, env=env)
        _, status, stats = os.wait4(process.pid, 0)
        elapsed = 1000 * (time.perf_counter() - start)
        process.returncode = os.waitstatus_to_exitcode(status)
        err.seek(0)
        backend, message = trace(err.read(), [command])
        if process.returncode != code or bool(message) != diagnostic or bool(out.tell()) == diagnostic:
            err.seek(0)
            raise RuntimeError((command, process.returncode, out.tell(), err.read(200)))
        return elapsed, 1000 * (stats.ru_utime + stats.ru_stime), stats.ru_maxrss, backend


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cpus", required=True)
    parser.add_argument("--output", required=True)
    parser.add_argument("--runs", type=int, default=21)
    args = parser.parse_args()
    os.sched_setaffinity(0, set(map(int, args.cpus.split(","))))
    with tempfile.TemporaryDirectory() as tmp, open(args.output, "w") as f:
        os.environ.update(XDG_CONFIG_HOME=tmp, RECS_RUNTIME=str(Path.cwd()), PAGER="cat",
                          COLUMNS="100", LINES="30", HARNESS_ACTIVE="1", LC_ALL="C")
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow(["flag","requested","engine","exit","runs","median_ms","stdev_ms","cpu_ms","peak_KiB"])
        for flag in ["", "--help", "--version", "-l"]:
            for engine, cmd in BINS.items():
                diagnostic = not flag and engine != "ts"
                expected = 2 if diagnostic else 0
                command = cmd + ([flag] if flag else [])
                trial(command, expected, diagnostic)
                runs = [trial(command, expected, diagnostic) for _ in range(args.runs)]
                wall, cpu, rss, routes = zip(*runs)
                assert set(routes) == {engine}
                writer.writerow([flag or "(bare)",engine,routes[0],expected,args.runs,
                                 round(median(wall),3),round(pstdev(wall),3),
                                 round(median(cpu),3),max(rss)])


if __name__ == "__main__":
    main()
