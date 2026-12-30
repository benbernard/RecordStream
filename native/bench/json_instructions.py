#!/usr/bin/env python3
"""Count guest instructions in driver::measure with Callgrind on Linux."""
import argparse
import csv
import os
from pathlib import Path
import re
import statistics
import subprocess as sp
import sys
import tempfile

from json_stream import CHURN, Corpus, SHAPES


def count(binary, corpus, cpu, path):
    cmd = ["valgrind", "--tool=callgrind", "--quiet", "--collect-atstart=no",
           "--toggle-collect=parse::driver::measure*", "--callgrind-out-file=" + str(path),
           str(binary), "stream"]
    with sp.Popen(cmd, stdin=sp.PIPE, stdout=sp.PIPE,
                  preexec_fn=lambda: os.sched_setaffinity(0, {cpu})) as p:
        for block in corpus.blocks(1):
            p.stdin.write(block)
        p.stdin.close()
        fields = p.stdout.read().split()
        if p.wait() or len(fields) != 4 or list(map(int, fields[2:])) != [corpus.count, corpus.checksum]:
            raise RuntimeError((cmd, fields, p.returncode))
    m = re.search(rb"^totals: (\d+)$", path.read_bytes(), re.M)
    if not m or not int(m[1]):
        raise ValueError("missing driver::measure symbol in " + str(binary))
    return int(m[1])


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--before", type=Path, required=True, help="original parse executable")
    cli.add_argument("--current", type=Path, default=Path("native/target/release/examples/parse"))
    cli.add_argument("--cpu", type=int, default=min(os.sched_getaffinity(0)))
    cli.add_argument("--runs", type=int, default=3)
    cli.add_argument("--shapes", default=",".join(SHAPES))
    cli.add_argument("--bytes", type=int, default=2000000)
    cli.add_argument("--keep", type=Path, help="keep last profile for callgrind_annotate")
    args = cli.parse_args()
    shapes = args.shapes.split(",")
    if min(args.bytes, args.runs) <= 0 or set(shapes) - set(SHAPES + CHURN):
        cli.error("invalid size or shape")
    os.environ.update(RECS_JSON_BACKEND="XS")
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["shape", "variant", "bytes", "rows", "sum", "cpu", "instructions",
                     "instructions_per_row", "samples"])
    with tempfile.TemporaryDirectory() as tmp:
        root = args.keep or Path(tmp)
        root.mkdir(exist_ok=True)
        for shape in shapes:
            corpus = Corpus(shape, args.bytes)
            for name, binary in [("before", args.before), ("current", args.current)]:
                profile = root / f"{shape}-{name}"
                samples = [count(binary, corpus, args.cpu, profile) for _ in range(args.runs)]
                total = statistics.median(samples)
                writer.writerow([shape, name, corpus.size, corpus.count, corpus.checksum,
                                 args.cpu, total, round(total / corpus.count, 2),
                                 " ".join(map(str, samples))])
                sys.stdout.flush()


if __name__ == "__main__":
    main()
