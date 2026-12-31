"""Check actual cmd and PowerShell pipelines for complete native groups."""

import os
from pathlib import Path
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

from collapse import fixture, digest_of

binary = str(Path(sys.argv[1]).resolve())
env = dict(os.environ, HARNESS_ACTIVE="1", RECS_TRACE_HANDOFF="1", RECS=binary)
with tempfile.TemporaryDirectory() as tmp:
    src, dst = (Path(tmp) / name for name in ("in", "out"))
    fixture(src, 0, int(os.getenv("RECS_BENCH_ROWS", "50000")))
    for shell in os.getenv("RECS_BENCH_SHELLS", "cmd.exe powershell.exe pwsh.exe").split():
        if not shutil.which(shell):
            print(shell, "unavailable")
            continue
        for n in (2, 3, 6):
            if shell == "cmd.exe":
                cmd = " | ".join(['"%RECS%" grep 1'] * n)
            else:
                cmd = [
                    shell,
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    " | ".join(["& $env:RECS grep 1"] * n),
                ]
            digests = set()
            for opt in ("0", "1"):
                times, groups = [], []
                for _ in range(3):
                    with src.open("rb") as f, dst.open("wb") as g:
                        start = time.perf_counter()
                        q = subprocess.run(
                            cmd,
                            shell=shell == "cmd.exe",
                            stdin=f,
                            stdout=g,
                            stderr=subprocess.PIPE,
                            env=dict(env, RECS_PIPE_HANDOFF=opt),
                            timeout=90,
                        )
                        times.append(time.perf_counter() - start)
                    assert q.returncode == 0 and dst.stat().st_size, q.stderr[:250]
                    groups.append(q.stderr.count(b"recs-collapse pid="))
                    digests.add(digest_of(dst))
                print(
                    shell,
                    n,
                    opt,
                    round(statistics.median(times), 4),
                    groups,
                    flush=True,
                )
            assert len(digests) == 1, digests
