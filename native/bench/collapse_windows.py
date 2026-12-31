"""Time the collapse matrix with native Windows pipes owned by one child per end."""

import ctypes
import subprocess
import sys
import tempfile
import time


def cpu(proc):
    times = [ctypes.c_uint64() for _ in range(4)]
    if not ctypes.windll.kernel32.GetProcessTimes(
        ctypes.c_void_p(int(proc._handle)), *(ctypes.byref(t) for t in times)
    ):
        raise ctypes.WinError()
    return (times[2].value + times[3].value) / 10_000_000


def run(commands, end, env, src, dst):
    if end:
        code = ("import sys;sys.stdout.buffer.write(sys.stdin.buffer.readline())"
                if end[0] == "head" else
                "import sys,shutil;shutil.copyfileobj(sys.stdin.buffer,sys.stdout.buffer)")
        commands = commands + [[sys.executable, "-c", code]]
    procs = []
    with src.open("rb") as f, dst.open("wb") as g, tempfile.TemporaryFile() as log:
        start = time.perf_counter()
        try:
            prev = f
            for i, cmd in enumerate(commands):
                p = subprocess.Popen(cmd, env=env, stdin=prev, stderr=log,
                                     stdout=g if i+1 == len(commands) else subprocess.PIPE)
                procs.append(p)
                if prev is not f:
                    prev.close()
                prev = p.stdout
            codes = [p.wait(timeout=180) for p in procs]
            wall = time.perf_counter() - start
        finally:
            for p in procs:
                if p.poll() is None:
                    p.kill()
                    p.wait()
        log.seek(0)
        trace = log.read()
        assert not codes[-1] and (end[:1] == ["head"] or not any(codes)), (codes, trace)
        assert all(l.startswith(b"recs-collapse pid=") for l in trace.splitlines()), trace
        return (wall, sum(map(cpu, procs))), (trace.count(b"recs-collapse pid="),
                                               trace.count(b"leader=true"))
