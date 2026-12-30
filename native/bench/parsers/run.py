#!/usr/bin/env python3
"""Generate deterministic in-memory workloads and verify every projection checksum."""
import argparse
import csv
import json
import os
from pathlib import Path
import subprocess
import tempfile

SHAPES = ["flat", "wide", "nested", "long", "escaped", "numbers", "utf8", "csv-simple", "csv-quoted"]


def record(shape, i):
    row = {"id": i, "group": "team" + str(i % 10)}
    if shape == "wide":
        row.update({f"field{n}": f"row{i+n}" for n in range(96)})
    if shape == "nested":
        nested = i
        for _ in range(36):
            nested = {"children": [nested]}
        row["tree"] = nested
    if shape == "long":
        row["text"] = "abcdefgh" * 4096
    if shape == "escaped":
        row["text"] = '\t\n\\"\r\b\f' * 128
    if shape == "numbers":
        row["numbers"] = [(-1.0)**n * (n + i + 1) / 7.3 for n in range(100)]
    if shape == "utf8":
        row["都市"] = "東京🪐é中文हिन्दीمرحبًا" * 32
    row["value"] = i * 37 % 100
    return row


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--cpu", type=int)
    p.add_argument("--output", default="parsers.csv")
    p.add_argument("--bytes", type=int, default=2_000_000)
    args = p.parse_args()
    if args.cpu is not None:
        os.sched_setaffinity(0, {args.cpu})
    with tempfile.TemporaryDirectory(dir=".") as tmp, open(args.output, "w") as report:
        report.write("shape,library,operation,bytes,checksum,median_MB_s,min_MB_s,max_MB_s\n")
        for shape in SHAPES:
            path = Path(tmp) / shape
            total = i = 0
            with path.open("w", encoding="utf8", newline="") as f:
                writer = csv.writer(f, lineterminator="\n")
                while f.tell() < args.bytes:
                    if shape.startswith("csv"):
                        field = 'a,"b"\ncafé' if shape == "csv-quoted" else "plain text"
                        writer.writerow([i, "team", field, i%100])
                        total += 4
                    else:
                        row = record(shape, i)
                        f.write(json.dumps(row, ensure_ascii=False, separators=(",", ":"))+"\n")
                        total += row["value"]
                    i += 1
            for engine in (["rust"] if shape.startswith("csv") else ["rust", "cpp"]):
                results = subprocess.check_output([f".cache/parser/{engine}", shape, str(path)], text=True)
                for values in csv.reader(results.splitlines()):
                    if values[2] != "write":
                        assert int(values[4]) == total, values
                report.write(results)
                report.flush()
            print(shape, i, flush=True)
            path.unlink()


if __name__ == "__main__":
    main()
