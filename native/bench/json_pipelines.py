#!/usr/bin/env python3
"""Replay the two shell pipelines in pipe-handoff.md using a bounded producer."""
import argparse
import csv
import hashlib
import os
from pathlib import Path
import statistics
import subprocess as sp
import sys
import tempfile
import time

from json_stream import CHURN, samples
from run import FIELDS, sample_rows


FILTER = ["grep", "{{value}} > 9"]
CHANGE = ["xform", "{{adjusted}} = {{value}} + 1"]
GROUP = ["collate", "-k", "team", "-a", "count", "-a", "sum,adjusted"]
CASES = {
    "mixed": [FILTER, CHANGE, GROUP],
    "csv": [["fromcsv", "-k", FIELDS], CHANGE, FILTER, GROUP,
            ["sort", "-k", "team"], ["totable", "-k", "team,count,sum_adjusted"]],
}


def blocks(name, count):
    if name in CHURN:
        rows = [line for line, _ in samples(name)]
    else:
        rows = [(row + "\n").encode() for row in sample_rows("sample", name, "mixed")]
    whole, extra = divmod(count, len(rows))
    block = b"".join(rows)
    for _ in range(whole):
        yield block
    if extra:
        yield b"".join(rows[:extra])


def trial(binary, stages, pieces, socket, cpus):
    env = dict(os.environ, HARNESS_ACTIVE="1", RECS_THREADS="1", RAYON_NUM_THREADS="1", RECS_JSON_BACKEND="XS",
               RECS_TRACE_BACKEND="1")
    for key in ("RECS_NO_HANDOFF", "RECS_PIPE_HANDOFF", "RECS_CHAIN_HANDOFF", "RECS_TRACE_HANDOFF",
                "RECS_JOBS_GRAIN", "RECS_JOBS_FORCE", "RECS_TRACE_JOBS"):
        env.pop(key, None)
    if socket:
        env.update(RECS_PIPE_HANDOFF="1", RECS_TRACE_HANDOFF="1")
    procs = []
    with tempfile.TemporaryFile() as err, tempfile.TemporaryFile() as out:
        source = sp.PIPE
        start = time.monotonic()
        try:
            for i, stage in enumerate(stages):
                p = sp.Popen([binary, *stage], stdin=source, env=env, stderr=err,
                             stdout=out if i == len(stages) - 1 else sp.PIPE,
                             preexec_fn=lambda: os.sched_setaffinity(0, cpus))
                if procs:
                    source.close()
                procs.append(p)
                source = p.stdout
            with procs[0].stdin as stream:
                for block in pieces:
                    stream.write(block)
            cpu = []
            for p in procs:
                _, status, stats = os.wait4(p.pid, 0)
                p.returncode = os.waitstatus_to_exitcode(status)
                cpu.append(stats.ru_utime + stats.ru_stime)
        finally:
            for p in procs:
                if p.returncode is None:
                    p.kill()
                    p.wait()
        elapsed = time.monotonic() - start
        err.seek(0)
        trace = err.read()
        codes = [p.returncode for p in procs]
        lines = trace.splitlines()
        rust = b"recs-backend=rust"
        if (any(codes) or lines.count(rust) != len(stages)
                or any(line != rust and not line.startswith(b"recs-handoff ") for line in lines)):
            raise RuntimeError((stages, codes, trace[:2000]))
        edges = trace.count(b"stdin=socket")
        if edges != trace.count(b"stdout=socket"):
            raise RuntimeError(("unpaired socket traces", stages, trace[:2000]))
        # A pair of successful handshakes can still switch back to JSON
        # after an unencodable record or an unacknowledged batch.
        fallbacks = trace.count(b"stdout=json reason=")
        out.seek(0)
        return sum(cpu), elapsed, cpu, hashlib.sha256(out.read()).hexdigest(), edges, fallbacks


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--before", type=Path, required=True, help="original recs executable")
    cli.add_argument("--current", type=Path, default=Path("native/target/release/recs"))
    cli.add_argument("--handoff", type=Path, help="also measure a build integrated with PR 125")
    cli.add_argument("--runs", type=int, default=5)
    # The archived '500000' fixture repeats a full 4096-row block for the
    # final partial batch. Reproduce the actual bytes and report actual rows.
    cli.add_argument("--rows", type=int, default=123 * 4096)
    cli.add_argument("--cpus", default=",".join(map(str, sorted(os.sched_getaffinity(0))[:2])))
    cli.add_argument("--cases", default=",".join(CASES),
                     help="comma-separated pipeline names or JSON stress inputs from json_stream.py")
    args = cli.parse_args()
    cpus = set(map(int, args.cpus.split(",")))
    if min(args.rows, args.runs) < 1 or not cpus <= os.sched_getaffinity(0):
        cli.error("invalid size or affinity")
    if set(args.cases.split(",")) - CASES.keys() - set(CHURN):
        cli.error("unknown pipeline name")
    modes = [("before", args.before), ("current", args.current)]
    if args.handoff:
        modes.append(("socket", args.handoff))
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["case", "mode", "run", "rows", "bytes", "cpus", "load1", "cpu_s",
                     "wall_s", "stage_cpu_s", "sha256", "socket_edges", "socket_fallbacks"])
    for name in args.cases.split(","):
        commands = CASES["mixed"] if name in CHURN else CASES[name]
        pieces = list(blocks(name, args.rows))  # references to a single block and optional tail
        size = sum(map(len, pieces))
        digest = None
        measurements = {k: [] for k, _ in modes}
        for rep in range(args.runs):
            for mode, binary in modes[::1 if rep % 2 == 0 else -1]:
                load = os.getloadavg()[0]
                result = trial(binary, commands, pieces, mode == "socket", cpus)
                cpu, wall, stages, sha, edges, fallbacks = result
                if digest is None:
                    digest = sha
                if digest != sha:
                    raise ValueError((name, mode, digest, sha))
                writer.writerow([name, mode, rep, args.rows, size, args.cpus, f"{load:.2f}",
                                 f"{cpu:.6f}", f"{wall:.6f}", " ".join(f"{x:.6f}" for x in stages),
                                 sha, edges, fallbacks])
                sys.stdout.flush()
                measurements[mode].append(cpu)
                if mode == "socket" and (edges != (3 if name == "csv" else 2) or fallbacks):
                    print(f"{name} run {rep} negotiated {edges} socket edges, "
                          f"{fallbacks} switched back to JSON", file=sys.stderr)
        base = statistics.median(measurements["before"])
        for mode, values in measurements.items():
            current = statistics.median(values)
            print(name, mode, f"{current:.4f} CPU s, {1-current/base:.1%} saved", file=sys.stderr)


if __name__ == "__main__":
    main()
