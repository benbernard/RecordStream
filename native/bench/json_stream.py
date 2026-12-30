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
import random
import statistics
import subprocess as sp
import sys
import tempfile
import time

from run import CASES

SHAPES = ("flat", "wide", "deep", "strings", "numbers", "long", "log", "mixed", "unique")
CHURN = ("nullable", "optional", "events", "arrays", "pairs", "wide-events",
         "decimals", "spaced", "escaped-events", "rare", "cycle33")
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
    # Repeated but irregular layouts exercise a different worst case
    # from a single changing key that never occurs twice.
    rng = random.Random(298)
    default = 16384 if shape in CHURN and shape != "wide-events" else 1024
    for i in range({"long": 4, "flat": 16384, "unique": 16384}.get(shape, default)):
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
        elif shape == "nullable":
            row.update({f"f{j}": i + j if rng.randrange(2) else None for j in range(7)})
        elif shape in ("optional", "decimals", "spaced"):
            if shape == "decimals":
                row["amount"] = i / 8 + .125
            row.update({f"f{j}": i + j for j in range(6) if rng.randrange(2)})
            if shape == "spaced":
                yield json.dumps(row).encode() + b"\n", v
                continue
        elif shape == "escaped-events":
            row["text"] = f"line\n{i}"
            row[f"c{rng.randrange(64)}"] = 1
        elif shape == "rare":
            row["amount"] = i / 8 + .125
            if rng.random() < .2:
                row[f"u{rng.randrange(5000)}"] = 1
        elif shape == "cycle33":
            row["amount"] = i / 8 + .125
            row[f"c{i % 33}"] = 1
        elif shape == "events":
            kind = rng.randrange(64)
            row.update({f"c{kind}_{j}": f"v{j}" for j in range(6)})
        elif shape == "arrays":
            row["tags"] = [f"t{j}" for j in range(rng.randrange(11))]
            row["refs"] = [i + j for j in range(rng.randrange(11))]
        elif shape == "pairs":
            row[f"field{i // 2 % 128:06}"] = True
        elif shape == "wide-events":
            row.update({f"x{j}": i + j for j in range(80)})
            row[f"field{rng.randrange(64):06}"] = True
        yield encode(row), v


class Corpus:
    """Generate one repeatable stream in small blocks. No fixture files."""

    def __init__(self, shape, size):
        lines, values = zip(*samples(shape))
        self.block = b"".join(lines)
        self.rows = len(lines)
        self.total = sum(values)
        self.full, extra = divmod(size, len(self.block))
        end = self.block.index(b"\n", extra - 1) + 1 if extra else 0
        self.tail = self.block[:end]
        remainder = self.tail.count(b"\n")
        self.count = self.full * self.rows + remainder
        self.checksum = self.full * self.total + sum(values[:remainder])
        self.size = self.full * len(self.block) + end
        self.unique = shape == "unique"
        if self.unique:
            self.block = self.block.replace(b"XXXXXXXX", b"%08x")
            self.tail = self.tail.replace(b"XXXXXXXX", b"%08x")
            self.remaining = remainder

    def blocks(self, copies):
        for _ in range(copies):
            for i in range(self.full):
                if self.unique:
                    yield self.block % tuple(range(i * self.rows, (i + 1) * self.rows))
                else:
                    yield self.block
            if self.tail:
                start = self.full * self.rows
                yield (self.tail % tuple(range(start, start + self.remaining))
                       if self.unique else self.tail)

    def digest(self):
        h = hashlib.sha256()
        for block in self.blocks(1):
            h.update(block)
        return h.hexdigest()


def parse(args, case, corpus, parser):
    binary = (parser if case in NATIVE else ".cache/parser/simdjson" if case == "simdjson"
              else "native/bench/parsers/target/release/reference")
    with sp.Popen([binary, case], stdin=sp.PIPE, stdout=sp.PIPE,
                  preexec_fn=lambda: os.sched_setaffinity(0, args.affinity)) as proc:
        for piece in corpus.blocks(args.copies):
            proc.stdin.write(piece)
        proc.stdin.close()
        ns, wall, count, total = map(int, proc.stdout.read().split())
        if (proc.wait() or count != corpus.count * args.copies
                or total != corpus.checksum * args.copies):
            raise ValueError((case, count, total, proc.returncode))
    return ns / 1e9, wall / 1e9, 1


def command(args, case, corpus, recs):
    env = dict(os.environ, RECS_TRACE_BACKEND="1")
    argv = list(CASES[case])
    if len(args.affinity) > 1:
        argv[1:1] = ["-j", str(len(args.affinity))]
    limit = args.sort_batch if case == "sort" else 0
    batches = 0
    cpu = 0
    start = time.monotonic()
    blocks = iter(corpus.blocks(args.copies))
    # Bound external sort scratch on machines with limited space. Each
    # shard ends on a record boundary. Charge startup for every invocation.
    first = next(blocks, None)
    while first is not None:
        with tempfile.TemporaryFile() as err, sp.Popen(
            [recs, *argv], stdin=sp.PIPE, stdout=sp.DEVNULL, stderr=err, env=env,
            preexec_fn=lambda: os.sched_setaffinity(0, args.affinity)
        ) as proc:
            batches += 1
            sent = 0
            try:
                while first is not None:
                    proc.stdin.write(first)
                    sent += len(first)
                    first = next(blocks, None)
                    if limit and sent >= limit:
                        break
                proc.stdin.close()
            except BrokenPipeError as error:
                status = proc.wait()
                err.seek(0)
                raise RuntimeError((case, recs, status, err.read(4096))) from error
            _, status, stats = os.wait4(proc.pid, 0)
            proc.returncode = os.waitstatus_to_exitcode(status)
            cpu += stats.ru_utime + stats.ru_stime
            err.seek(0)
            trace = err.read(4096)
            if proc.returncode or trace != b"recs-backend=rust\n":
                raise RuntimeError((case, proc.returncode, trace))
    return cpu, time.monotonic() - start, batches


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--cpu", default=str(min(os.sched_getaffinity(0))),
                     help="one CPU, or for commands only a list such as 2,3 to run both builds with -j 2")
    cli.add_argument("--runs", type=int, default=3)
    cli.add_argument("--bytes", type=int, default=10**9)
    cli.add_argument("--copies", type=int, default=1)
    cli.add_argument("--shapes", default=",".join(SHAPES))
    cli.add_argument("--cases", default=",".join(NATIVE + REFERENCE + COMMANDS))
    cli.add_argument("--recs", default="native/target/release/recs")
    cli.add_argument("--parser", default="native/target/release/examples/parse")
    cli.add_argument("--before", type=Path, help="also measure DIR/{recs,parse} in alternating order")
    cli.add_argument("--output", type=Path, default=Path("json-stream.csv"))
    cli.add_argument("--generate", action="store_true", help="write a single shape to stdout and exit")
    cli.add_argument("--sort-batch", type=int, default=16_000_000,
                     help="approximate bytes per sort process, 0 for one full external sort")
    args = cli.parse_args()
    shapes = args.shapes.split(",")
    cases = args.cases.split(",")
    if (min(args.runs, args.bytes, args.copies) < 1 or set(shapes) - set(SHAPES + CHURN)
            or set(cases) - set(NATIVE + REFERENCE + COMMANDS) or args.sort_batch < 0):
        cli.error("invalid size, case or shape")
    if args.generate:
        if len(shapes) != 1:
            cli.error("--generate needs a single --shapes name")
        for block in Corpus(shapes[0], args.bytes).blocks(args.copies):
            sys.stdout.buffer.write(block)
        return
    try:
        args.affinity = set(map(int, args.cpu.split(",")))
    except ValueError:
        cli.error("expected CPU numbers separated by commas")
    if not args.affinity <= os.sched_getaffinity(0):
        cli.error("CPU outside this process's affinity mask")
    if len(args.affinity) > 1 and set(cases) - set(COMMANDS):
        cli.error("the parser and reference cases require one CPU")
    args.cpu = ",".join(map(str, sorted(args.affinity)))
    threads = str(len(args.affinity))
    os.environ.update(RECS_THREADS=threads, RAYON_NUM_THREADS=threads,
                      HARNESS_ACTIVE="1", RECS_JSON_BACKEND="XS")
    for name in ("RECS_JOBS_GRAIN", "RECS_JOBS_FORCE", "RECS_TRACE_JOBS"):
        os.environ.pop(name, None)
    for key in ("RECS_PIPE_HANDOFF", "RECS_CHAIN_HANDOFF"):
        os.environ.pop(key, None)
    print(platform.platform(), "cpu", args.cpu, file=sys.stderr)
    with args.output.open("w") as out:
        writer = csv.writer(out, lineterminator="\n")
        writer.writerow(["shape", "case", "variant", "bytes", "rows", "sum", "block_sha256",
                         "copies", "batches", "cpu", "load1", "cpu_s", "gb_per_cpu_s",
                         "rows_per_cpu_s", "cpu_samples_s", "wall_samples_s"])
        for shape in shapes:
            corpus = Corpus(shape, args.bytes)
            rows = corpus.count * args.copies
            total = corpus.checksum * args.copies
            size = corpus.size * args.copies
            digest = corpus.digest()
            for case in cases:
                load = os.getloadavg()[0]
                builds = [("current", args.recs, args.parser)]
                if args.before and case not in REFERENCE:
                    builds.insert(0, ("before", args.before / "recs", args.before / "parse"))
                results = {label: [] for label, _, _ in builds}
                for run in range(args.runs):
                    for label, recs, parser in builds[::1 if run % 2 == 0 else -1]:
                        result = (command(args, case, corpus, recs) if case in COMMANDS
                                  else parse(args, case, corpus, parser))
                        results[label].append(result)
                for label, trials in results.items():
                    cpus, walls, batches = zip(*trials)
                    assert len(set(batches)) == 1
                    sec = statistics.median(cpus)
                    numbers = [" ".join(f"{t:.7f}" for t in times) for times in (cpus, walls)]
                    writer.writerow([shape, case, label, size, rows, total, digest, args.copies,
                                     batches[0], args.cpu, f"{load:.2f}", f"{sec:.7f}",
                                     f"{size/sec/1e9:.6f}", round(rows/sec), *numbers])
                    out.flush()
                    print(shape, case, label, f"{sec:.4f} CPU s, {size/sec/1e9:.4f} GB/s",
                          file=sys.stderr, flush=True)
                if "before" in results:
                    original, current = (statistics.median(t[0] for t in results[key])
                                         for key in ("before", "current"))
                    print(shape, case, f"{original/current:.3f}x throughput, "
                          f"{1-current/original:.1%} CPU saved", file=sys.stderr, flush=True)


if __name__ == "__main__":
    main()
