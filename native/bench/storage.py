#!/usr/bin/env python3
"""Separate read, projection, parallelism, page cache and durable output costs on Linux."""
import argparse
import csv
import ctypes
import mmap
import os
from pathlib import Path
import subprocess as sp
import tempfile
import time

from run import BINS, FILTER, generate


def resident(f):
    # mincore does not fault pages in. Only inspect our generated input.
    with mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_COPY) as view:
        pages = (len(view) + mmap.PAGESIZE - 1) // mmap.PAGESIZE
        flags = (ctypes.c_ubyte * pages)()
        addr = ctypes.addressof(ctypes.c_char.from_buffer(view))
        libc = ctypes.CDLL(None, use_errno=True)
        if libc.mincore(ctypes.c_void_p(addr), ctypes.c_size_t(len(view)), flags):
            raise OSError(ctypes.get_errno(), "mincore")
        return round(bytes(flags).count(b"\1") / pages, 4)


def sample(source, target, cmd, env, warm):
    with source.open("rb") as f, target.open("wb") as out:
        if warm:
            with open(os.devnull, "wb") as null:
                sp.run(["cat"], stdin=f, stdout=null, check=True)
            f.seek(0)
        else:
            # Never drop the machine's caches. Discard only this clean file.
            os.posix_fadvise(f.fileno(), 0, 0, os.POSIX_FADV_DONTNEED)
        cache = resident(f)
        start = time.monotonic()
        proc = sp.Popen(cmd, stdin=f, stdout=out, env=env)
        _, status, ru = os.wait4(proc.pid, 0)
        proc.returncode = os.waitstatus_to_exitcode(status)
        end = time.monotonic()
        if proc.returncode:
            raise RuntimeError((cmd, proc.returncode))
        if target != Path(os.devnull):
            os.fsync(out.fileno())
        return [cache, round(end - start, 4), round(time.monotonic() - start, 4),
                round(ru.ru_utime + ru.ru_stime, 4), ru.ru_maxrss, out.tell()]


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--size", choices=["short", "1GB", "10GB"], default="10GB")
    p.add_argument("--runs", type=int, default=3)
    p.add_argument("--output", default="storage.csv")
    p.add_argument("--cpus")
    p.add_argument("--engines", default="read,single,rust,ts,perl")
    args = p.parse_args()
    if args.cpus:
        os.sched_setaffinity(0, set(map(int, args.cpus.split(","))))
    with tempfile.TemporaryDirectory(dir=".") as temp, open(args.output, "w") as report:
        root = Path(temp).absolute()
        source = root / "input"
        generate(source, args.size, "json")
        with source.open("rb") as f:
            os.fsync(f.fileno())
        (root / "recs").mkdir()
        (root / "recs/last-update-check").write_text(str(int(time.time()*1000)))
        os.environ.update(HARNESS_ACTIVE="1", LC_ALL="C", XDG_CONFIG_HOME=str(root))
        writer = csv.writer(report, lineterminator="\n")
        writer.writerow("engine cache sink trial resident_fraction wall_s durable_s cpu_s peak_KiB output_bytes".split())
        for engine in args.engines.split(","):
            env = os.environ.copy()
            if engine == "single":
                env["RAYON_NUM_THREADS"] = "1"
            cmd = ["cat"] if engine == "read" else BINS["rust" if engine == "single" else engine] + FILTER
            for cache in ["warm", "cold"]:
                for sink in (["null"] if engine in ("read", "single") else ["null", "file"]):
                    target = Path(os.devnull) if sink == "null" else root / "output"
                    for trial in range(args.runs):
                        row = [engine, cache, sink, trial, *sample(source, target, cmd, env, cache == "warm")]
                        writer.writerow(row)
                        report.flush()
                        print(*row, flush=True)
                        if sink == "file":
                            target.unlink()


if __name__ == "__main__":
    main()
