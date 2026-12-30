#!/usr/bin/env python3
"""Wall time and CPU seconds of native recs on one core versus many.

Linux only. Run at the repository root after a release build, see
docs/native/multicore.md. Every cell runs the same command twice over the
same bytes at each thread limit in --jobs, pinned to that many CPUs. All
outputs of a cell must have the same SHA-256.
"""
import argparse
import csv
import hashlib
import os
from pathlib import Path
import shutil
import statistics
import subprocess as sp
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
import run  # noqa: E402  (the checked-in generator and command lines)

CASES = dict(run.CASES)
CASES.update({
    "sort-lex": ["sort", "-k", "team,text"],
    "collate-many": ["collate", "-k", "host,team", "-a", "count", "-a", "avg,value",
                     "-a", "max,value"],
    "tojsonarray": ["tojsonarray"],
    "totable": ["totable", "-k", "id,team,value"],
    "toptable": ["toptable", "-x", "team", "-y", "ok", "-v", "id"],
    "tohtml": ["tohtml", "-k", "id,team,value"],
    "toprettyprint": ["toprettyprint", "--one"],
    "topn": ["topn", "-k", "team", "-n", "3"],
    "flatten": ["flatten", "-k", "nested"],
    "annotate": ["annotate", "-k", "team", "{{big}} = {{value}} > 49"],
    "delta": ["delta", "-k", "id"],
    "decollate": ["decollate", "-d", "split,text,/,part"],
    "fromre": ["fromre", "-k", "id,team", "^(\\d+),(\\w+)"],
    "fromkv": ["fromkv", "--kv-delim", "=", "--entry-delim", "&"],
    "normalizetime": ["normalizetime", "-k", "id", "-n", "60", "-e"],
    "stream2table": ["stream2table", "-f", "team"],
    "multi-file": ["grep", "{{value}} > 49"],
})
# Commands in run.CASES whose input is not JSON lines.
TEXT = {"fromcsv": "csv", "fromsplit": "csv", "fromre": "csv", "fromkv": "csv"}
DEFAULT = ("identity,grep,xform,eval,tocsv,fromcsv,fromsplit,join,chain,pipe,"
           "sort,sort-lex,collate,collate-many,multiplex,totable,tojsonarray,multi-file")


def shape_file(path, shape, size, generator):
    """Write a fixture. A shape other than run.py's comes from the JSONL
    benchmark's own generator, through its documented --generate switch."""
    if shape in ("mixed-run", "csv"):
        label = {10**9: "1GB", 10**10: "10GB"}.get(size)
        if label is None:
            # run.generate sizes its small inputs in rows. For another byte
            # count repeat the first rows of its short corpus.
            tmp = path.with_suffix(".block")
            run.generate(tmp, "short", "csv" if shape == "csv" else "json")
            block = b"".join(tmp.open("rb").readlines()[:4096])
            tmp.unlink()
            with path.open("wb") as f:
                for _ in range((size + len(block) - 1) // len(block)):
                    f.write(block)
            return
        run.generate(path, label, "csv" if shape == "csv" else "json")
        return
    if not generator:
        raise SystemExit(f"shape {shape} needs --generator native/bench/json_stream.py")
    with path.open("wb") as out:
        sp.run([sys.executable, generator, "--generate", "--shapes", shape,
                "--bytes", str(size)], stdout=out, check=True, cwd=Path(generator).parents[2])


def trial(recs, case, path, cpus, jobs, mode, db, digest, parts=(), legacy=False):
    """One process tree. Returns wall seconds, CPU seconds, peak RSS KiB and,
    when asked, the output hash. A hashing run is never a timed run."""
    args = [str(db) if a == "DB" else a for a in CASES[case]]
    flag = ["-j", str(jobs)] if jobs and not legacy else []
    env = dict(os.environ, RECS_TRACE_BACKEND="1", HARNESS_ACTIVE="1", LC_ALL="C",
               COLUMNS="100", LINES="30")
    for key in ("RECS_THREADS", "RAYON_NUM_THREADS", "RECS_PIPE_HANDOFF", "RECS_CHAIN_HANDOFF"):
        env.pop(key, None)
    if legacy and jobs:
        # A build without -j: the same count through the Rayon variable.
        env["RAYON_NUM_THREADS"] = str(jobs)
    pin = lambda: os.sched_setaffinity(0, cpus)  # noqa: E731
    if case == "pipe":
        stages = [[recs, *run.FILTER[:1], *flag, *run.FILTER[1:]],
                  [recs, *run.CHANGE[:1], *flag, *run.CHANGE[1:]]]
    else:
        stages = [[recs, args[0], *flag, *args[1:]]]
    feeder = None
    with tempfile.TemporaryFile() as err:
        start = time.perf_counter()
        if case == "multi-file":
            stages[0] += [str(p) for p in parts]
            source = sp.DEVNULL
        elif mode == "file" and case == "multiplex":
            # multiplex has no file operand: the regular file is its
            # standard input.
            source = path.open("rb")
        elif mode == "file":
            stages[0].append(str(path))
            source = sp.DEVNULL
        elif mode == "stdin":
            source = path.open("rb")
        else:
            # A real pipe. cat is not pinned and not charged.
            feeder = sp.Popen(["cat", str(path)], stdout=sp.PIPE)
            source = feeder.stdout
        procs = []
        for i, cmd in enumerate(stages):
            last = i == len(stages) - 1
            proc = sp.Popen(cmd, stdin=source, stdout=sp.PIPE if (digest or not last) else sp.DEVNULL,
                            stderr=err, env=env, preexec_fn=pin)
            if source not in (sp.DEVNULL, None):
                source.close()
            source = proc.stdout
            procs.append(proc)
        h = hashlib.sha256()
        if digest:
            while chunk := source.read(1 << 20):
                h.update(chunk)
            source.close()
        cpu = rss = 0
        codes = []
        for proc in procs:
            _, status, ru = os.wait4(proc.pid, 0)
            proc.returncode = os.waitstatus_to_exitcode(status)
            codes.append(proc.returncode)
            cpu += ru.ru_utime + ru.ru_stime
            rss = max(rss, ru.ru_maxrss)
        wall = time.perf_counter() - start
        if feeder:
            feeder.wait()
        err.seek(0)
        trace = err.read(65536)
        if any(codes) or trace.replace(b"recs-backend=rust\n", b""):
            raise RuntimeError(f"{case} {mode} -j {jobs}: {codes} {trace[:300]!r}")
    return wall, cpu, rss, h.hexdigest() if digest else ""


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--recs", default="native/target/release/recs")
    cli.add_argument("--cpus", default=",".join(map(str, sorted(os.sched_getaffinity(0)))),
                     help="comma-separated logical CPUs for the many-core run")
    cli.add_argument("--bytes", type=int, default=10**9)
    cli.add_argument("--shapes", default="mixed-run",
                     help="mixed-run (run.py) or shapes of the --generator script")
    cli.add_argument("--generator", help="path to json_stream.py for its named shapes")
    cli.add_argument("--cases", default=DEFAULT)
    cli.add_argument("--modes", default="file,pipe", help="file, stdin (redirect) and pipe")
    cli.add_argument("--runs", type=int, default=3)
    cli.add_argument("--jobs", default="1,p1,2,4,0",
                     help="thread limits to compare. Level N runs with -j N pinned to the "
                          "last N of --cpus. 0 passes no -j and uses every CPU in --cpus. "
                          "pN also sets RECS_JOBS_FORCE=1, so p1 is the pool with one worker")
    cli.add_argument("--float", action="store_true",
                     help="do not pin level N to N CPUs: every level may use all of --cpus. "
                          "Use this when other jobs hold some of the CPUs")
    cli.add_argument("--legacy", action="store_true",
                     help="for a build without -j: set RAYON_NUM_THREADS instead")
    cli.add_argument("--no-digest", action="store_true",
                     help="skip the extra run per cell that hashes the output")
    cli.add_argument("--scratch", default=".", help="directory for the fixture, removed on exit")
    cli.add_argument("--output", type=Path, default=Path("cores.csv"))
    opts = cli.parse_args()
    order = list(map(int, opts.cpus.split(",")))
    unknown = set(opts.cases.split(",")) - set(CASES)
    if unknown:
        cli.error(f"unknown cases {sorted(unknown)}")
    levels = opts.jobs.split(",")
    with tempfile.TemporaryDirectory(dir=opts.scratch) as tmp, opts.output.open("w") as out:
        work = Path(tmp).absolute()
        os.environ.update(XDG_CONFIG_HOME=str(work))
        db = work / "db"
        db.write_text("".join('{"team":"t%d","label":%d}\n' % (i, i) for i in range(16)))
        w = csv.writer(out, lineterminator="\n")
        w.writerow("shape case mode bytes jobs cpus runs wall_s wall_min_s cpu_s peak_KiB "
                   "load1 sha256 wall_samples_s".split())
        for shape in opts.shapes.split(","):
            made = {}
            for case in opts.cases.split(","):
                kind = TEXT.get(case, "json")
                name = "csv" if kind == "csv" else shape
                if name not in made:
                    made[name] = work / f"{name}.data"
                    shape_file(made[name], name, opts.bytes, opts.generator)
                path = made[name]
                size = path.stat().st_size
                parts = []
                if case == "multi-file":
                    # Six files that together hold the same lines in order.
                    data = path.open("rb")
                    target = size // 6
                    for i in range(6):
                        part = work / f"part{i}"
                        with part.open("wb") as f:
                            remaining = target if i < 5 else size
                            while remaining > 0 and (chunk := data.read(min(remaining, 1 << 22))):
                                f.write(chunk)
                                remaining -= len(chunk)
                            if i < 5:
                                f.write(data.readline())
                        parts.append(part)
                modes = ["file"] if case == "multi-file" else opts.modes.split(",")
                for mode in modes:
                    hashes = set()
                    for level in levels:
                        # "p1" is one worker behind the pool: its cost
                        # over "1" is the splitting and the ordered merge.
                        pool = level.startswith("p")
                        jobs = int(level.lstrip("p"))
                        os.environ.pop("RECS_JOBS_FORCE", None)
                        if pool:
                            os.environ["RECS_JOBS_FORCE"] = "1"
                        cpus = set(order) if opts.float or not jobs else set(order[-jobs:])
                        samples = []
                        load = os.getloadavg()[0]
                        # Timed runs write to the null device. One more run,
                        # not timed, hashes the output of this thread count.
                        for _ in range(opts.runs):
                            samples.append(trial(opts.recs, case, path, cpus, jobs, mode, db,
                                                 False, parts, opts.legacy))
                        walls, cpu, rss, _ = zip(*samples)
                        digests = [""]
                        if not opts.no_digest:
                            digests = [trial(opts.recs, case, path, cpus, jobs, mode, db,
                                             True, parts, opts.legacy)[3]]
                        hashes.update(digests)
                        row = [shape, case, mode, size, level, len(cpus), opts.runs,
                               f"{statistics.median(walls):.3f}", f"{min(walls):.3f}",
                               f"{statistics.median(cpu):.3f}", max(rss), f"{load:.2f}",
                               digests[0][:16], " ".join(f"{t:.3f}" for t in walls)]
                        w.writerow(row)
                        out.flush()
                        print(*row[:12], flush=True)
                    if len(hashes) != 1:
                        raise RuntimeError(f"{shape} {case} {mode}: outputs differ {hashes}")
                for part in parts:
                    part.unlink()
            for path in made.values():
                path.unlink()
    shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    main()
