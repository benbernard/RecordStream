#!/usr/bin/env python3
"""Probe the whole-document TS CSV path separately, with a resident memory guard."""
import argparse
import os
from pathlib import Path
import subprocess
import tempfile
import time

from run import BINS, CASES, generate

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("--cpus")
p.add_argument("--max-gib", type=int, default=12)
args = p.parse_args()
if args.cpus:
    os.sched_setaffinity(0, set(map(int, args.cpus.split(","))))
with tempfile.TemporaryDirectory(dir=".") as tmp:
    root = Path(tmp).resolve()
    file = root/"data"
    count = generate(file, "10GB", "csv")
    print("engine ts records", count, "bytes", file.stat().st_size, flush=True)
    os.environ.update(RECS_TRACE_BACKEND="1", RECS_RUNTIME=str(Path.cwd()), XDG_CONFIG_HOME=str(root), LC_ALL="C")
    with file.open("rb") as source, tempfile.TemporaryFile() as err:
        start = time.monotonic()
        proc = subprocess.Popen(BINS["ts"] + CASES["fromcsv"], stdin=source,
                                stdout=subprocess.DEVNULL, stderr=err)
        try:
            while True:
                pid, status, ru = os.wait4(proc.pid, os.WNOHANG)
                if pid:
                    proc.returncode = os.waitstatus_to_exitcode(status)
                    print("status", proc.returncode, "seconds", round(time.monotonic()-start,3),
                          "CPU", round(ru.ru_utime+ru.ru_stime,3), "peak KiB", ru.ru_maxrss)
                    break
                try:
                    rss = int(Path(f"/proc/{proc.pid}/statm").read_text().split()[1])
                    if rss*os.sysconf("SC_PAGE_SIZE") > args.max_gib*1024**3:
                        print("stopped at resident memory guard", args.max_gib, "GiB")
                        proc.kill()
                except FileNotFoundError:
                    pass
                time.sleep(0.05)
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait()
        err.seek(0)
        print(err.readline(160).decode("utf-8","replace").replace(str(Path.cwd()),".").strip())
