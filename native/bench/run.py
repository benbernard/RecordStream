#!/usr/bin/env python3
"""Linux end-to-end measurements. Run from the repo root, with compiled binaries."""
import argparse
import csv
import itertools
import json
import os
import random
import re
from pathlib import Path
import statistics
import subprocess as sp
import sys
import tempfile
import time

BINS = {"perl": ["perl", "perl/recs"], "ts": ["bin/recs"],
        "rust": [os.getenv("RECS_NATIVE", "native/target/release/recs")]}
FIELDS = "id,team,value,text"
FILTER = ["grep", "{{value}} > 49"]
CHANGE = ["xform", "{{adjusted}} = {{value}} + 1"]
CASES = {
    "identity": ["grep", "1"],
    "grep": FILTER,
    "xform": CHANGE,
    "eval": ["eval", "{{value}} * 2"],
    "sort": ["sort", "-k", "value=n"],
    "collate": ["collate", "-k", "team", "-a", "count", "-a", "sum,value", "-a", "max,value"],
    "join": ["join", "team", "team", "DB"],
    "totable": ["totable", "-k", "id,team,value"],
    "tocsv": ["tocsv", "-k", FIELDS],
    "multiplex": ["multiplex", "-n", "1000", "recs-collate", "-a", "count"],
    "chain": ["chain", "recs-grep", FILTER[1], "|", "recs-xform", CHANGE[1]],
    "pipe": [*FILTER, "|", *CHANGE],
    "fromcsv": ["fromcsv", "-k", FIELDS],
    "fromsplit": ["fromsplit", "-k", FIELDS],
    "fromjsonarray": ["fromjsonarray"],
}
FORMATS = {"fromcsv": "csv", "fromsplit": "csv", "fromjsonarray": "array"}
SIZES = {"empty": 0, "one": 1, "ten": 10, "short": 100000,
         "array": 64000000, "1GB": 10**9, "10GB": 10**10}
STREAM = {"identity", "grep", "xform", "eval", "collate", "fromcsv", "fromsplit"}


def sample_rows(size, fmt, corpus):
    # The two corpora have distinct names in the CSV. The old wide integer
    # fixture is a control for the scanner, never a proxy for log processing.
    wide = size in ("array", "1GB", "10GB")
    rows = []
    rng = random.Random(7)
    for i in range(4096 if corpus == "mixed" else 1000):
        if corpus == "mixed":
            value = rng.random() * 100
            if i % 8 == 3:
                value = f"{value:.3f}"
            elif i % 8 == 7:
                value = int(value)
            team = f"t{i % 16}"
            name = ("gamma", "délta", "東京", "alpha", "🌙", "é", "عربي")[i % 7]
            text = f"GET /api/v{1+i%3}/orders/{i}/items?origin={name}&page={i%31} HTTP/1.1"
            event = dict(id=i, team=team, value=value, text=text, name=name,
                         host=f"h{i%113}", tags=["api", "orders", str(i%13)],
                         nested={"x": i%101, "y": "z"*(i%27)}, ok=bool(i%5))
            if i % 4 == 1:
                event.pop("tags")
                event["amount"] = f"{i/100:.2f}"
            if i % 5 == 0:
                event.pop("nested")
            if i % 7 == 0:
                event["note"] = None
            if i % 3:
                event["latency"] = rng.random() * 1000
            if fmt == "csv":
                rows.append(",".join(str(event[k]) for k in FIELDS.split(",")))
            else:
                rows.append(json.dumps(event, ensure_ascii=False))
        else:
            row = [i, f"t{i % 16}", i * 37 % 100, "abcdefgh" * (256 if wide else 3)]
            if fmt == "csv":
                rows.append(",".join(map(str, row)))
            else:
                rows.append(json.dumps(dict(zip(FIELDS.split(","), row)), separators=(",", ":")))
    return rows


def generate(path, size, fmt, corpus="mixed"):
    wide = size in ("array", "1GB", "10GB")
    rows = sample_rows(size, fmt, corpus)
    sep = ",\n" if fmt == "array" else "\n"
    block = (sep.join(rows) + sep).encode()
    target = SIZES[size]
    repeats = (target + len(block) - 1) // len(block) if wide else target // len(rows)
    with path.open("wb") as f:
        if fmt == "array" and target:
            f.write(b"[")
        for _ in range(repeats):
            f.write(block)
        if not wide and target % len(rows):
            f.write((sep.join(rows[:target]) + sep).encode())
        if fmt == "array" and target:
            f.seek(-2, 1)
            f.write(b"]\n")
    return repeats * len(rows) if wide else target


def command(name, impl, db):
    args = [str(db) if a == "DB" else a for a in CASES[name]]
    if impl == "ts" and name in ("chain", "multiplex"):
        args = [a.removeprefix("recs-") for a in args]
        if name == "multiplex":
            args.insert(3, "--")
    if name == "pipe":
        return [[*BINS[impl], *FILTER], [*BINS[impl], *CHANGE]]
    if impl == "perl" and name == "fromcsv":
        return [["perl", "-COE", "perl/recs", *args]]
    return [[*BINS[impl], *args]]


def trace(stderr, commands):
    marks = re.findall(rb"^recs-backend=(rust|perl|ts|mongo)\n", stderr, re.M)
    stderr = re.sub(rb"^recs-backend=(rust|perl|ts|mongo)\n", b"", stderr, flags=re.M)
    snippets = sorted(set(s.decode() for s in re.findall(rb"^recs-snippet=(perl|python3|node)\n", stderr, re.M)))
    stderr = re.sub(rb"^recs-snippet=(perl|python3|node)\n", b"", stderr, flags=re.M)
    if commands[0][0] == BINS["rust"][0]:
        if marks.count(b"rust") != len(commands):
            raise RuntimeError(f"missing Rust dispatch trace for {commands}")
        bridges = sorted({m.decode() for m in marks if m not in (b"rust", b"mongo")})
        engine = "handoff-" + "+".join(bridges) if bridges else "rust"
    else:
        engine = "perl" if commands[0][0] == BINS["perl"][0] else "ts"
    if snippets:
        engine += "+snippet-" + "+".join(snippets)
    return engine, stderr


def measure(commands, path, no_match, guard=False):
    with path.open("rb") as data, tempfile.TemporaryFile() as err:
        env = dict(os.environ, RECS_TRACE_BACKEND="1", RECS_RUNTIME=str(Path.cwd()))
        start = time.perf_counter()
        procs = []
        source = data
        for i, cmd in enumerate(commands):
            proc = sp.Popen(cmd, stdin=source, stdout=sp.DEVNULL if i == len(commands)-1
                            else sp.PIPE, stderr=err, env=env)
            procs.append(proc)
            if source != data:
                source.close()
            source = proc.stdout
        cpu, rss, codes = 0, 0, []
        if guard:
            # Check the TS whole-input operations without changing wait4 timing.
            import threading
            import signal
            pids=[os.pidfd_open(p.pid) for p in procs]
            done=threading.Event()
            exceeded=threading.Event()
            def check_memory():
                while not done.wait(0.1):
                    pages=0
                    for proc in procs:
                        try:
                            pages+=int(Path(f"/proc/{proc.pid}/statm").read_text().split()[1])
                        except (FileNotFoundError, ProcessLookupError, IndexError):
                            continue
                    if pages*os.sysconf("SC_PAGE_SIZE")>16*1024**3:
                        exceeded.set()
                        for fd in pids:
                            try:
                                signal.pidfd_send_signal(fd,signal.SIGKILL)
                            except ProcessLookupError:
                                pass
                        return
            monitor=threading.Thread(target=check_memory,daemon=True)
            monitor.start()
        for proc in procs:
            _, status, ru = os.wait4(proc.pid, 0)
            proc.returncode = os.waitstatus_to_exitcode(status)
            codes.append(proc.returncode)
            cpu += ru.ru_utime + ru.ru_stime
            rss = max(rss, ru.ru_maxrss)
        wall = time.perf_counter() - start
        if guard:
            done.set()
            monitor.join()
            for fd in pids:os.close(fd)
            if exceeded.is_set():
                raise RuntimeError("stopped at the 16 GiB combined RSS guard")
        err.seek(0)
        actual, message = trace(err.read(65536), commands)
        if codes != [int(no_match)] + [0] * (len(codes)-1) or message:
            raise RuntimeError(f"{codes} {message[:300]!r}")
        return wall, cpu, rss, actual


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--sizes", default="empty,one,ten,short,array,1GB,10GB")
    p.add_argument("--corpus", choices=["mixed","integer"], default="mixed")
    p.add_argument("--require-native", action="store_true")
    p.add_argument("--record-ts-failures",action="store_true",
                   help="Record a TS resource failure with no time or rate and continue the large matrix")
    p.add_argument("--data-cache", type=Path, help="Shared generated inputs for pinned lanes. Remove after use.")
    p.add_argument("--engines", default="perl,ts,rust")
    p.add_argument("--cases", default=",".join(CASES))
    p.add_argument("--runs", type=int)
    p.add_argument("--output", default="measurements.csv")
    p.add_argument("--cpus", help="comma-separated logical CPUs")
    opts = p.parse_args()
    if opts.cpus:
        os.sched_setaffinity(0, set(map(int, opts.cpus.split(","))))
    print("CPUs", sorted(os.sched_getaffinity(0)), file=sys.stderr)
    with tempfile.TemporaryDirectory(dir=".") as tmp, open(opts.output, "w") as out:
        work = Path(tmp).absolute()
        os.environ.update(HARNESS_ACTIVE="1", COLUMNS="100", LINES="30",
                          XDG_CONFIG_HOME=str(work), LC_ALL="C")
        (work / "recs").mkdir()
        (work / "recs/last-update-check").write_text(str(int(time.time()*1000)))
        db = work / "db"
        db.write_text("".join(json.dumps({"team": f"t{i}", "label": i})+"\n" for i in range(16)))
        w = csv.writer(out, lineterminator="\n")
        w.writerow("corpus size case requested engine bytes records runs wall_ms stdev_ms cpu_ms peak_KiB records_s".split())
        for size in opts.sizes.split(","):
            for fmt, cases in itertools.groupby(opts.cases.split(","), lambda k: FORMATS.get(k, "json")):
                cases = [c for c in cases if (size != "10GB" or c in STREAM)
                         and (size != "1GB" or fmt != "array")
                         and (size != "array" or fmt == "array")]
                if not cases:
                    continue
                path = work / "data"
                if opts.data_cache:
                    import fcntl
                    path = opts.data_cache / f"{opts.corpus}-{size}-{fmt}"
                    with path.with_suffix(".lock").open("w") as lock:
                        fcntl.flock(lock,fcntl.LOCK_EX)
                        meta = path.with_suffix(".count")
                        if not path.exists() or not meta.exists():
                            count = generate(path, size, fmt, opts.corpus)
                            meta.write_text(str(count))
                        count = int(meta.read_text())
                else:
                    count = generate(path, size, fmt, opts.corpus)
                runs = opts.runs or (11 if count <= 10 else 3)
                for name in cases:
                    for engine in opts.engines.split(","):
                        if engine == "ts" and size == "10GB" and name == "fromcsv":
                            print("Skipping 10 GB TS CSV, which reads the entire file into a JS string",
                                  file=sys.stderr)
                            continue
                        cmd = command(name, engine, db)
                        no_match = (name == "identity" and not count) or (
                            name in ("grep", "pipe") and count <= 1)
                        try:
                            if count <= 10:
                                measure(cmd, path, no_match)
                            samples = []
                            for trial in range(runs):
                                samples.append(measure(cmd, path, no_match, guard=(
                                    opts.record_ts_failures and engine=="ts" and count>100000)))
                                if count>100000:
                                    print(size,name,engine,trial+1,*samples[-1],file=sys.stderr,flush=True)
                        except RuntimeError as e:
                            if size == "empty" and name == "fromjsonarray" and engine == "ts":
                                print("TS rejects empty array input", e, file=sys.stderr)
                                continue
                            if opts.record_ts_failures and engine=="ts" and count>100000:
                                print(f"Failed TS trial {size} {name}: {e}", file=sys.stderr,flush=True)
                                w.writerow([opts.corpus,size,name,engine,engine,path.stat().st_size,count,
                                            len(samples),"","","","",""])
                                out.flush()
                                continue
                            raise RuntimeError(f"{size} {engine} {name}: {e}") from e
                        wall, cpu, rss, routes = zip(*samples)
                        if len(set(routes)) != 1:
                            raise RuntimeError(f"inconsistent engine trace: {routes}")
                        median = statistics.median(wall)
                        row = [opts.corpus, size, name, engine, routes[0], path.stat().st_size, count, runs,
                               round(median*1000, 3), round(statistics.pstdev(wall)*1000, 3),
                               round(statistics.median(cpu)*1000, 3), max(rss), round(count/median)]
                        w.writerow(row)
                        out.flush()
                        print(*row, flush=True)
                        if engine == "rust" and opts.require_native and routes[0] != "rust":
                            raise RuntimeError(f"{name} handed off to {routes[0]}")
                if not opts.data_cache:
                    path.unlink()


if __name__ == "__main__":
    main()
