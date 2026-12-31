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


def probe(ops, data, opt, trace=False, suffix=False, extra=False, hold_reader=False):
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
                    if i and not (i == 1 and (suffix or hold_reader)):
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


divide = [str(exe), "xform", "{{score}}={{value}}/3"]
multiply = [str(exe), "xform", "{{twice}}={{score}}*2"]
sort = [str(exe), "sort", "-k", "value"]
collate = [str(exe), "collate", "-k", "team", "-a", "ct"]
errors = {"first", "late", "middle", "dual", "sink", "comparator"}

for name, ops, data, expected in [
    ("two", [edit, keep], one * 5000, 2),
    ("all", normal, one * 150000, 3),
    ("six", normal + normal, (one + zero) * 5000, 6),
    ("none", normal, zero * 5000, 3),
    ("two-filters", [keep, keep, edit], zero * 5000, 3),
    ("last", [edit, keep], zero, 2),
    ("empty", normal, b"", 3),
    ("first", normal, b"bad\n", 3),
    ("late", normal, one * 150000 + b"bad\n", 3),
    ("middle", [edit, fail, edit], one + zero, 3),
    ("dual", [edit, fail, edit], zero + b"bad\n", 3),
    ("sink", [edit, edit, fail], zero, 3),
    ("comparator", [edit, sort[:-1] + ["value=bogus"]], one * 2, 2),
    ("math", [divide, multiply, keep], (one + zero) * 5000, 3),
    ("sort", [edit, keep, sort, keep, edit], (one + zero) * 5000, 5),
    ("combined", [divide, keep, sort, multiply,
                  collate[:-1] + ["sum,twice"]], (one + zero) * 5000, 5),
    ("two-sorts", [sort, sort[:-1] + ["team"]], (one + zero) * 5000, 2),
    ("collate", [edit, keep, collate], (one + zero) * 5000, 3),
    ("cat", [edit, cat, keep], one * 1000, 0),
    ("full-read", normal + [cat], one * 100000, 3),
    ("short-head", normal + [head], one, 3),
    ("head", normal + [head], one * 100000, 3),
    ("suffix", [edit, keep, head], one * 50000, 0),
    ("retained-writer", [edit, keep], one, 0),
]:
    def run(opt, trace=False):
        return probe(ops, data, opt, trace, name == "suffix", name == "retained-writer")

    plain = run(0)
    actual = run(1)
    if not expected:
        assert actual == plain, (name, actual[:2], plain[:2], actual[-1], plain[-1])
    elif name not in errors:
        assert actual[2] == plain[2], (name, actual[:2], plain[:2])
    else:
        assert actual[1] != 0, (name, actual[:2])
    for _ in range(5):
        traced = run(1, True)
        logs = b"".join(traced[-1])
        count = logs.count(b"recs-collapse pid=")
        if count == expected and logs.count(b"leader=true") == int(bool(expected)):
            break
    else:
        raise AssertionError((name, expected, count, traced[-1]))
    if name in errors:
        messages = [line for line in logs.splitlines()
                    if not line.startswith(b"recs-collapse pid=")]
        assert all(traced[0]) and len(messages) == 1, (name, traced[:2], messages)
        assert messages[0] in b"".join(plain[-1]), (name, messages, plain[-1])
    else:
        assert traced[2] == plain[2], name
        if expected and name != "head":
            assert set(traced[0]) == {int(name == "last")}, (name, traced[:2])
    print(name, plain[:2], count, flush=True)


def shell(n, stages=2, extra=False):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        (root / "input").write_bytes(('{"team":"x","value":%d}\n' % n).encode() * 1000)
        command = f'"{exe}" grep 1 <input' + f' | "{exe}" grep 1' * (stages - 1) + " >output"

        if extra:
            command += " 3<&0"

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
        traced = trial(1, True)
        assert traced[:2] == plain[:2], traced[-1]
        count = traced[-1].count(b"recs-collapse pid=")
        if count == stages:
            assert traced[-1].count(b"leader=true") == 1, traced[-1]
        return count


with ThreadPoolExecutor(4) as pool:
    counts = list(pool.map(shell, range(1, 13)))
    assert 2 in counts and set(counts) <= {0, 2}, counts
    print("cmd", counts)


for length in (3, 6):
    assert any(shell(2, length) == length for _ in range(6)), length
    print("cmd full join", length)

# cmd.exe duplicates the final input onto descriptor 3. The duplicate
# belongs to the reader itself and cannot be vouched for by a later peer.
assert shell(2, extra=True) == 0

# A retained reader outside the authenticated chain must prevent handoff.
assert probe([edit, keep], one, 1, True, hold_reader=True) == probe(
    [edit, keep], one, 0, hold_reader=True
)

# A prior owner of this live kernel connection left a discovery hint.
# Both processes must ignore it. No plan bytes may leak into stdout.
def stale():
    import ctypes as c
    import msvcrt

    read, write = os.pipe()
    try:
        key = b"recs-collapse-v2\x00" + b"a" * 16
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


def live():
    # Supply the second row only after the first has reached the output.
    import time

    with tempfile.TemporaryDirectory() as tmp:
        dst = Path(tmp) / "output"
        procs = []
        try:
            with dst.open("wb") as out:
                for i, cmd in enumerate(normal):
                    p = subprocess.Popen(
                        cmd, stdin=procs[-1].stdout if i else subprocess.PIPE,
                        stdout=out if i == 2 else subprocess.PIPE,
                        stderr=subprocess.PIPE, env=env(1, True),
                    )
                    if i:
                        procs[-1].stdout.close()
                    procs.append(p)
                source = procs[0].stdin
                source.write(one)
                source.flush()
                for _ in range(500):
                    if dst.stat().st_size:
                        break
                    time.sleep(.01)
                assert dst.read_bytes() == b'{"team":"checked","value":1}\n'
                source.write(b"bad\n")
                source.close()
                codes = [p.wait(timeout=10) for p in procs]
                errors = b"".join(p.stderr.read() for p in procs)
                assert errors.count(b"malformed JSON") == 1, errors
                if errors.count(b"recs-collapse pid=") == 3:
                    assert all(codes), codes
                    return True
        finally:
            for p in procs:
                if p.poll() is None:
                    p.kill()
                    p.wait()
    return False


assert any(live() for _ in range(5))
print("streaming response before EOF and late error passed")
