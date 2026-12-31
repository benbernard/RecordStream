"""Compare native Windows pipeline processes, including each exit status.

Use the original kernel handles directly. PowerShell can insert a text
adapter and cmd.exe does not expose Bash's PIPESTATUS array.
"""

import os
from pathlib import Path
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor

exe = Path(
    sys.argv[1] if len(sys.argv) > 1 else "native/target/release/recs.exe"
).resolve()
one = b'{"value":1,"team":"x"}\n'
zero = b'{"value":0,"team":"x"}\n'
edit = [str(exe), "xform", "-j", "6", '{{team}}="checked"']
keep = [str(exe), "grep", "-j", "6", "{{value}}>0"]
fail = [str(exe), "xform", "-j", "6", "{{x}}=1/{{value}}"]
normal = [edit, keep, edit]
head = [
    sys.executable,
    "-c",
    "import sys;sys.stdout.buffer.write(sys.stdin.buffer.readline())",
]
cat = [
    sys.executable,
    "-c",
    "import sys;sys.stdout.buffer.write(sys.stdin.buffer.read())",
]


def env(opt, trace=False):
    e = {k: v for k, v in os.environ.items() if not k.startswith("RECS_")}
    e.update(HARNESS_ACTIVE="1", RECS_PIPE_HANDOFF=str(opt))
    if trace:
        e["RECS_TRACE_HANDOFF"] = "1"
    return e


def probe(ops, data, opt, trace=False, suffix=False, extra=False):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        src = root / "input"
        src.write_bytes(data)
        dst = root / "output"
        pipes = [os.pipe() for _ in ops[1:]]
        procs = []
        fds = set(fd for pair in pipes for fd in pair)

        def close(fd):
            fds.remove(fd)
            os.close(fd)

        try:
            with src.open("rb") as inp, dst.open("wb") as out:
                for i, cmd in enumerate(ops):
                    with (root / f"err{i}").open("wb") as log:
                        proc = subprocess.Popen(
                            cmd,
                            stdin=inp if not i else pipes[i - 1][0],
                            stdout=out if i == len(ops) - 1 else pipes[i][1],
                            stderr=log,
                            env=env(opt, trace),
                        )
                    procs.append(proc)
                    if i and not (i == 1 and suffix):
                        close(pipes[i - 1][0])
                    if i < len(pipes) and not (i == 0 and extra):
                        close(pipes[i][1])
                if extra:
                    procs[0].wait(timeout=15)
                    os.write(pipes[0][1], zero)
                    close(pipes[0][1])
                if suffix:
                    for p in procs[1:]:
                        p.wait(timeout=15)
                    with os.fdopen(os.dup(pipes[0][0]), "rb") as tail:
                        rest = tail.read()
                    assert rest and (
                        b'{"team":"checked","value":1}\n' * 50000
                    ).endswith(rest)
                codes = [p.wait(timeout=20) for p in procs]
        finally:
            for fd in fds:
                os.close(fd)
            for p in procs:
                if p.poll() is None:
                    p.kill()
                    p.wait()
        return (
            codes,
            next((x for x in reversed(codes) if x), 0),
            dst.read_bytes(),
            [(root / f"err{i}").read_bytes() for i in range(len(ops))],
        )


for name, ops, data, expected in [
    ("two", [edit, keep], one * 5000, True),
    ("all", normal, one * 150000, True),
    ("six", normal + normal, (one + zero) * 5000, True),
    ("none", normal, zero * 5000, True),
    ("two-filters", [keep, keep, edit], zero * 5000, True),
    ("last", [edit, keep], zero, True),
    ("empty", normal, b"", False),
    ("first", normal, b"bad\n", False),
    ("late", normal, one * 150000 + b"bad\n", False),
    ("middle", [edit, fail, edit], one + zero, False),
    ("dual", [edit, fail, edit], zero + b"bad\n", False),
    ("sink", [edit, edit, fail], zero, False),
    ("cat", [edit, cat, keep], one * 1000, False),
    ("short-head", normal + [head], one, False),
    ("head", normal + [head], one * 100000, False),
    ("suffix", [edit, keep, head], one * 50000, False),
    ("retained-writer", [edit, keep], one, False),
]:

    def run(opt, trace=False):
        return probe(ops, data, opt, trace, name == "suffix", name == "retained-writer")

    plain = run(0)
    actual = run(1)
    assert actual == plain, (name, actual[:2], plain[:2], actual[-1], plain[-1])
    for _ in range(4):
        traced = run(1, True)
        count = sum(x.count(b"recs-collapse pid=") for x in traced[-1])
        if count or not expected:
            break
    assert count == (len(ops) if expected else 0), (name, count, traced[-1])
    print(name, plain[:2], count, flush=True)


def shell(n):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        (root / "input").write_bytes(('{"team":"x","value":%d}\n' % n).encode() * 1000)
        command = f'"{exe}" grep 1 <input | "{exe}" grep 1 >output'

        def trial(opt, trace=False):
            result = subprocess.run(
                command,
                shell=True,
                cwd=root,
                capture_output=True,
                env=env(opt, trace),
                timeout=15,
            )
            return result.returncode, (root / "output").read_bytes(), result.stderr

        plain = trial(0)
        assert plain[0] == 0 and plain[1] and trial(1) == plain, plain[-1]
        return trial(1, True)[-1].count(b"recs-collapse pid=")


with ThreadPoolExecutor(4) as pool:
    counts = list(pool.map(shell, range(1, 13)))
    assert 2 in counts and set(counts) <= {0, 2}, counts
    print("cmd", counts)


# A prior owner of this live kernel connection left a discovery hint.
# Both processes must ignore it. No plan bytes may leak into stdout.
def stale():
    import ctypes as c
    import msvcrt

    read, write = os.pipe()
    try:
        key = b"recs-collapse-v1\x00" + b"a" * 16
        status = (c.c_void_p * 2)()
        set_attr = c.WinDLL("ntdll").NtFsControlFile
        result = set_attr(
            c.c_void_p(msvcrt.get_osfhandle(read)),
            None,
            None,
            None,
            status,
            1114164,
            key,
            len(key),
            None,
            0,
        )
        assert result == 0, result
        with tempfile.TemporaryFile() as src, tempfile.TemporaryFile() as out:
            src.write(one)
            src.seek(0)
            prod = subprocess.Popen(
                edit, stdin=src, stdout=write, stderr=subprocess.PIPE, env=env(1, True)
            )
            os.close(write)
            write = None
            sink = subprocess.Popen(
                keep, stdin=read, stdout=out, stderr=subprocess.PIPE, env=env(1, True)
            )
            os.close(read)
            read = None
            assert (
                prod.communicate(timeout=10)[1]
                == sink.communicate(timeout=10)[1]
                == b""
            )
            assert prod.returncode == sink.returncode == 0
            out.seek(0)
            assert out.read() == b'{"team":"checked","value":1}\n'
    finally:
        for fd in (read, write):
            if fd is not None:
                os.close(fd)


stale()


# STARTUPINFO can reference one handle twice. This does not increment
# the kernel handle count. Popen(stderr=STDOUT) can duplicate it, so
# pass the exact same value through CreateProcess for this regression.
def aliased(shared):
    import _winapi
    import msvcrt

    with (
        tempfile.TemporaryFile() as src,
        tempfile.TemporaryFile() as dst,
        tempfile.TemporaryFile() as err,
    ):
        src.write(one)
        src.seek(0)
        read, write = os.pipe()
        hi = msvcrt.get_osfhandle(src.fileno())
        ho = msvcrt.get_osfhandle(write)
        si = subprocess.STARTUPINFO()
        si.dwFlags = subprocess.STARTF_USESTDHANDLES
        si.hStdInput = hi
        si.hStdOutput = ho
        si.hStdError = ho if shared else msvcrt.get_osfhandle(err.fileno())
        si.lpAttributeList = {"handle_list": sorted({hi, ho, si.hStdError})}
        for h in si.lpAttributeList["handle_list"]:
            os.set_handle_inheritable(h, True)
        try:
            proc, thread, _, _ = _winapi.CreateProcess(
                str(exe),
                subprocess.list2cmdline(edit),
                None,
                None,
                True,
                0,
                env(1, True),
                None,
                si,
            )
            _winapi.CloseHandle(thread)
        finally:
            for h in si.lpAttributeList["handle_list"]:
                os.set_handle_inheritable(h, False)
            os.close(write)
        try:
            q = subprocess.Popen(
                keep,
                stdin=read,
                stdout=dst,
                stderr=subprocess.PIPE,
                env=env(1, True),
            )
            os.close(read)
            read = None
            diagnostics = q.communicate(timeout=15)[1]
            assert _winapi.WaitForSingleObject(proc, 15000) == 0
            assert _winapi.GetExitCodeProcess(proc) == q.returncode == 0, diagnostics
            dst.seek(0)
            err.seek(0)
            assert diagnostics.count(b"recs-collapse pid=") == int(not shared)
            assert err.read().count(b"recs-collapse pid=") == int(not shared)
            assert dst.read() == b'{"team":"checked","value":1}\n'
        finally:
            _winapi.CloseHandle(proc)
            if read is not None:
                os.close(read)


aliased(False)
aliased(True)
print("shared handle and separate-handle control passed")
