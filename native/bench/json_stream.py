#!/usr/bin/env python3
"""Pinned Linux JSONL benchmark. Run at the repository root, see docs/native/json-stream.md."""
import argparse
import csv
import datetime
import hashlib
import json
import os
from pathlib import Path
import platform
import statistics
import subprocess as sp
import sys
import tempfile
import time

from run import CASES

SHAPES = ("flat", "wide", "deep", "strings", "numbers", "long", "log", "mixed", "unique")
NATIVE = ("stream", "owned")
REFERENCE = ("serde_json", "simd-json", "sonic-rs", "simdjson")
COMMANDS = ("grep", "xform", "eval", "collate", "sort", "tocsv")
HISTORY = "405f7d6d4e6b55d4b2f20e9f24bfc893a45bda38"


def encode(row):
    return json.dumps(row, separators=(",", ":"), ensure_ascii=False).encode() + b"\n"


def history():
    """Use the actual project log. No local commits, email addresses or checkout dates."""
    raw = sp.check_output(["git", "--no-replace-objects", "log", "--no-show-signature",
                           "--no-notes", "-z", "--format=%H%x00%P%x00%ct%x00%B", HISTORY])
    fields = iter(raw.rstrip(b"\x00").decode().split("\x00"))
    commits = sorted(zip(fields, fields, fields, fields, strict=True))
    if len(commits) != 828:
        raise ValueError("The log case needs history through " + HISTORY + " (unshallow the clone)")
    for sha, parents, timestamp, message in commits:
        when = datetime.datetime.fromtimestamp(int(timestamp), datetime.timezone.utc)
        subject, _, body = message.strip().partition("\n")
        row = dict(id=sha, team=when.strftime("%Y-%m"), value=len(message.encode()), text=subject,
                   time=int(timestamp), parents=parents.split())
        if body:
            row["body"] = body.strip()
        if len(row["parents"]) > 1:
            row["merge"] = True
        yield encode(row), row["value"]


def samples(shape):
    if shape == "log":
        yield from history()
        return
    for i in range({"long": 4, "flat": 16384, "unique": 16384}.get(shape, 1024)):
        v = (i * 37 + 53) % 100
        row = dict(id=i, team=f"t{i % 16}", value=v, text=f"order {i}")
        if shape == "wide":
            row.update({f"column{k:03d}": i + k for k in range(128)})
        elif shape == "deep":
            child = i
            for j in range(24):
                child = {"level": j, "children": [child, None, j % 2 == 0]}
            row["tree"] = child
        elif shape == "strings":
            row["text"] = ('東京 "délta" 🌙\tline\nC:\\temp\rعربي é\x00 ' + str(i)) * 32
        elif shape == "numbers":
            # Force a real mix of decimal, exponent and integer spellings.
            numbers = ",".join(f"{i+k},-{i+1}.{k:03d},{i+k+1}.75e-{k % 9+1}" for k in range(40))
            yield encode(row)[:-2] + b',"data":[' + numbers.encode() + b']}\n', v
            continue
        elif shape == "long":
            row["text"] = ("0123456789abcdef" * 65536) + str(i)
        elif shape == "mixed":
            if i % 4 == 1:
                row["extra"] = None
            elif i % 4 == 2:
                row = dict(reversed(row.items()))
            elif i % 4 == 3:
                del row["text"]
                row["ok"] = False
        elif shape == "unique":
            row["new_XXXXXXXX"] = True
        yield encode(row), v


def generate(path, shape, size):
    lines, values = zip(*samples(shape))
    block = b"".join(lines)
    total = sum(values)
    rows = checksum = 0
    digest = hashlib.sha256()
    with path.open("wb") as out:
        while out.tell() < size:
            if shape == "unique":
                piece = b"".join(line.replace(b"XXXXXXXX", b"%08x" % (rows + i))
                                 for i, line in enumerate(lines))
            else:
                piece = block
            count = len(lines)
            part = total
            if out.tell() + len(piece) > size:
                end = piece.index(b"\n", size - out.tell() - 1) + 1
                piece = piece[:end]
                count = piece.count(b"\n")
                part = sum(values[:count])
            out.write(piece)
            digest.update(piece)
            rows += count
            checksum += part
    return rows, checksum, digest.hexdigest()


def parse(args, case, path, rows, checksum):
    binary = (args.parser if case in NATIVE else ".cache/parser/simdjson" if case == "simdjson"
              else "native/bench/parsers/target/release/reference")
    lines = sp.check_output([binary, case, path, str(args.runs), str(args.copies)]).splitlines()
    if len(lines) != args.runs:
        raise ValueError((case, lines))
    for line in lines:
        ns, wall, count, total = map(int, line.split())
        if (count, total) != (rows, checksum):
            raise ValueError((case, count, total, rows, checksum))
        yield ns / 1e9, wall / 1e9


def command(args, case, path):
    env = dict(os.environ, RECS_TRACE_BACKEND="1")
    for _ in range(args.runs):
        with path.open("rb") as data, tempfile.TemporaryFile() as err:
            start = time.monotonic()
            # The ten-copy case feeds one continuous stream without keeping
            # 10 GB on disk. wait4 below counts only the command under test.
            feeder = None
            if args.copies > 1:
                feeder = sp.Popen(["cat", *([str(path)] * args.copies)], stdout=sp.PIPE)
            proc = sp.Popen([args.recs, *CASES[case]], stdin=feeder.stdout if feeder else data,
                            stdout=sp.DEVNULL, stderr=err, env=env)
            if feeder:
                feeder.stdout.close()
            _, status, stats = os.wait4(proc.pid, 0)
            proc.returncode = os.waitstatus_to_exitcode(status)
            wall = time.monotonic() - start
            err.seek(0)
            trace = err.read(4096)
            if (feeder and feeder.wait()) or proc.returncode or trace != b"recs-backend=rust\n":
                raise RuntimeError((case, proc.returncode, trace))
            yield stats.ru_utime + stats.ru_stime, wall


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--cpu", type=int, default=min(os.sched_getaffinity(0)))
    cli.add_argument("--runs", type=int, default=3)
    cli.add_argument("--bytes", type=int, default=10**9)
    cli.add_argument("--copies", type=int, default=1)
    cli.add_argument("--shapes", default=",".join(SHAPES))
    cli.add_argument("--cases", default=",".join(NATIVE + REFERENCE + COMMANDS))
    cli.add_argument("--recs", default="native/target/release/recs")
    cli.add_argument("--parser", default="native/target/release/examples/parse")
    cli.add_argument("--output", type=Path, default=Path("json-stream.csv"))
    cli.add_argument("--generate", type=Path, help="write one shape and exit")
    args = cli.parse_args()
    shapes = args.shapes.split(",")
    cases = args.cases.split(",")
    if (min(args.runs, args.bytes, args.copies) < 1 or set(shapes) - set(SHAPES)
            or set(cases) - set(NATIVE + REFERENCE + COMMANDS)):
        cli.error("invalid size, case or shape")
    if args.generate:
        if len(shapes) != 1:
            cli.error("--generate needs a single --shapes name")
        print(generate(args.generate, *shapes, args.bytes))
        return
    os.sched_setaffinity(0, {args.cpu})
    os.environ.update(RAYON_NUM_THREADS="1", HARNESS_ACTIVE="1", RECS_JSON_BACKEND="XS")
    for key in ("RECS_PIPE_HANDOFF", "RECS_CHAIN_HANDOFF"):
        os.environ.pop(key, None)
    print(platform.platform(), "cpu", args.cpu, file=sys.stderr)
    with tempfile.TemporaryDirectory() as tmp, args.output.open("w") as out:
        writer = csv.writer(out, lineterminator="\n")
        writer.writerow(["shape", "case", "bytes", "rows", "sum", "block_sha256", "copies",
                         "cpu", "load1", "cpu_s", "gb_per_cpu_s", "rows_per_cpu_s",
                         "cpu_samples_s", "wall_samples_s"])
        path = Path(tmp) / "input.jsonl"
        for shape in shapes:
            rows, total, digest = generate(path, shape, args.bytes)
            rows *= args.copies
            total *= args.copies
            size = path.stat().st_size * args.copies
            for case in cases:
                load = os.getloadavg()[0]
                trials = (command(args, case, path) if case in COMMANDS else
                          parse(args, case, path, rows, total))
                cpus, walls = zip(*trials)
                sec = statistics.median(cpus)
                numbers = [" ".join(f"{t:.7f}" for t in times) for times in (cpus, walls)]
                writer.writerow([shape, case, size, rows, total, digest, args.copies,
                                 args.cpu, f"{load:.2f}", f"{sec:.7f}", f"{size/sec/1e9:.6f}",
                                 round(rows/sec), *numbers])
                out.flush()
                print(shape, case, f"{sec:.4f} CPU s, {size/sec/1e9:.4f} GB/s",
                      file=sys.stderr, flush=True)


if __name__ == "__main__":
    main()
