"""Compare bash's PIPESTATUS, pipefail, each stderr and the unread input."""

import os
from pathlib import Path
import subprocess
import sys
import tempfile

exe = Path(sys.argv[1] if len(sys.argv) > 1 else "native/target/release/recs").resolve()
one = b'{"value":1,"team":"x"}\n'
zero = b'{"value":0,"team":"x"}\n'
edit = """"$RECS" xform -j 6 '{{team}}="checked"' """
keep = """"$RECS" grep -j 6 '{{value}}>0' """
fail = """"$RECS" xform -j 6 '{{x}}=1/{{value}}' """
normal = [edit, keep, edit]


def probe(ops, data, opt, suffix=False, trace=False):
    env = {k: v for k, v in os.environ.items() if not k.startswith("RECS_")}
    env.update(RECS=str(exe), HARNESS_ACTIVE="1", RECS_PIPE_HANDOFF=str(opt))
    if trace:
        env["RECS_TRACE_HANDOFF"] = "1"
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        (root / "input").write_bytes(data)
        stages = [
            f"{op} 2>err{i}" if "2>&1" not in op else op for i, op in enumerate(ops)
        ]
        stages[0] += " <." if data == b"<directory>" else " <input"
        if suffix:
            stages[-1] = (
                "("
                + stages[-1]
                + ' | head -n1; echo "$?" "${PIPESTATUS[@]}" >inner; cat >suffix)'
            )
        command = (
            "set -o pipefail\n"
            + " | ".join(stages)
            + ' >output\necho "$?" "${PIPESTATUS[@]}" >status'
        )
        result = subprocess.run(
            ["/bin/bash", "-c", command],
            cwd=tmp,
            env=env,
            capture_output=True,
            timeout=20,
        )
        result.check_returncode()
        return {p.name: p.read_bytes() for p in root.iterdir() if p.name != "input"} | {
            "stderr": result.stderr
        }


divide = """"$RECS" xform '{{score}}={{value}}/3' """
multiply = """"$RECS" xform '{{out}}={{score}}*3' """
rounded = """"$RECS" grep '{{score}}*3==1' """
sort = '"$RECS" sort -k value'
legacy = """RECS_JSON_BACKEND=XS37 "$RECS" xform '{{z}}={{value}}==2' """
fast = """"$RECS" grep --lang fast '{{value}}>0' """
slow = """"$RECS" xform '{{team}}="x"; {{value}}=2' """
linux_cases = [
    ("language-no-match", [edit, keep, fast.replace(">0", ">2"), keep, edit], one*20, False),
    ("language-boundary", [edit, keep, fast, keep, edit], (one+zero)*5000, False),
    ("interpreter-boundary", [edit, keep, slow, keep, edit], one*200, False),
    ("two-boundaries", [edit, keep, sort, keep, edit, fast, edit, keep], one*1000, False),
    ("short-circuit-boundary", [edit, keep, """"$RECS" grep '{{value}} && {{team}}' """, keep, edit], one*500, False),
    ("pipe-pass", normal + ["cat"], one*100000, False),
    ("pipe-reject", normal + ["cat"], one*100000 + zero*4000, False),
    ("pipe-closed", normal + ["head -c 0"], one*100000, False),
    ("pipe-early", normal + ["head -c 8193"], one*100000, False),
    ("pipe-two", [keep, keep, "head -n1"], one*100000, False),
    ("pipe-long", normal*2 + ["head -n1"], one*200000, False),
    ("legacy-xs", [keep, legacy], one, False),
    ("rounding", [divide, rounded, edit], one, False),
    ("multiple-edits", [divide, multiply, edit], (one+zero)*5000, False),
    ("stateful", [edit, keep, sort, keep, edit], (one+zero)*5000, False),
    ("collate", [edit, keep, '"$RECS" collate -k team -a ct'], one*1000, False),
    ("tocsv", [edit, keep, '"$RECS" tocsv -k value,team'], one*1000, False),
    ("array-warning", [divide, multiply, keep], b'[1]\n', False),
    ("inverted", [edit, """"$RECS" grep -v '{{value}}==0' """, edit], one+zero, False),
    ("read-error", normal, b"<directory>", False),
    ("large-handback", normal, b'{"value":1}\n' + one*400000, False),
] if sys.platform == "linux" else []

for name, ops, data, suffix in linux_cases + [
    ("all", normal, one * 150000, False),
    ("six", normal + normal, (one + zero) * 2000, False),
    ("two-filters", [keep, keep, edit], zero * 5000, False),
    ("last-filter", [edit, keep], zero * 5000, False),
    ("late-malformed", normal, one * 150000 + b"bad\n", False),
    ("changed-shape", normal, one + b'{"team":"x","val":0}\n', False),
    ("pipe-stderr", [edit + " 2>&1", keep], one * 20, False),
    ("redirect", [edit + " >side", keep], one * 20, False),
    ("unaware", [edit, "env RECS_PIPE_HANDOFF=0 " + keep, edit], one * 20, False),
    ("short-head", normal + ["head -n1"], one, False),
    ("empty", normal, b"", False),
    ("none", normal, zero * 5000, False),
    ("middle", [edit, fail, edit], one + zero, False),
    ("dual", [edit, fail, edit], zero + b"bad\n", False),
    ("first", normal, b"bad\n", False),
    ("sink", [edit, edit, fail], zero, False),
    ("mixed", [edit, "cat", keep], one * 5000, False),
    ("tee", [edit, "tee teeout", keep], one * 5000, False),
    ("head", normal + ["head -n1"], one * 100000, False),
    ("suffix", [edit, keep], one * 50000, True),
]:
    a, b = (probe(ops, data, opt, suffix) for opt in (0, 1))
    if suffix:
        # Even two stock pipelines read ahead by different amounts. Check
        # the actual unread bytes against the tail of the upstream output.
        stream = b'{"team":"checked","value":1}\n' * 50000
        for trial in (a, b):
            rest = trial.pop("suffix")
            assert rest and len(rest) < len(stream) and stream.endswith(rest)
    assert a == b, (name, [(k, a[k][:100], b[k][:100]) for k in a if a[k] != b[k]])
    # Check the optimization separately so tracing never masks a real
    # difference in per-stage diagnostics. A late exec may miss discovery.
    expected = (
        len(ops) if name in ("all", "six", "two-filters", "last-filter", "none") else 0
    )
    if sys.platform == "linux":
        if name in ("late-malformed", "changed-shape", "first", "empty", "large-handback",
                    "read-error", "middle", "dual", "sink", "rounding", "multiple-edits",
                    "array-warning", "inverted"):
            expected = len(ops)
        elif name in ("stateful", "collate", "tocsv", "language-boundary",
                      "interpreter-boundary", "short-circuit-boundary", "language-no-match"):
            expected = len(ops) - 1
        elif name == "two-boundaries":
            expected = len(ops) - 2
    for _ in range(4):
        result = probe(ops, data, 1, suffix, True)
        count = sum(
            v.count(b"recs-collapse pid=")
            for k, v in result.items()
            if k.startswith("err")
        )
        if count == expected or not expected:
            break
    assert count == expected, (name, count, expected)
    if name in ("multiple-edits", "rounding", "inverted", "stateful"):
        assert not any(b"resume=true" in v for v in result.values())
    if name == "two-boundaries":
        assert all((b"recs-collapse pid=" in result[f"err{i}"]) == (i not in (2, 5))
                   for i in range(len(ops)))
    print(name, a["status"].decode().strip(), count)


# A launcher that keeps a write end can send a second row after the
# producer has exited. It must never see EPIPE before that second write.
def retained_writer(opt):
    env = dict(os.environ, RECS_PIPE_HANDOFF=str(opt), HARNESS_ACTIVE="1")
    cmd = [str(exe), "grep", "1"]
    with tempfile.TemporaryFile() as src, tempfile.TemporaryFile() as dst:
        src.write(one)
        src.seek(0)
        read, write = os.pipe()
        sink = subprocess.Popen(cmd, stdin=read, stdout=dst, env=env)
        os.close(read)
        try:
            prod = subprocess.run(cmd, stdin=src, stdout=write, env=env, timeout=10)
            os.write(write, zero)
        finally:
            os.close(write)
        code = sink.wait(timeout=10)
        dst.seek(0)
        return prod.returncode, code, dst.read()


assert (
    retained_writer(0)
    == retained_writer(1)
    == (0, 0, b'{"team":"x","value":1}\n{"team":"x","value":0}\n')
)


# A limited sink can die with SIGXFSZ and cause SIGPIPE upstream.
# Keep both statuses and the position of the shared input description.
def limited(opt):
    env = dict(
        os.environ, RECS=str(exe), RECS_PIPE_HANDOFF=str(opt), HARNESS_ACTIVE="1"
    )
    with tempfile.TemporaryFile() as src, tempfile.TemporaryFile() as dst:
        src.write(one * 300000)
        src.seek(0)
        command = '''set -o pipefail
"$RECS" grep 1 | (ulimit -f 4; exec "$RECS" grep 1) >&3
echo "$?" "${PIPESTATUS[@]}"'''
        command = command.replace(">&3", f">&{dst.fileno()}")
        r = subprocess.run(
            ["/bin/bash", "-c", command],
            env=env,
            stdin=src,
            pass_fds=(dst.fileno(),),
            capture_output=True,
            timeout=20,
            check=True,
        )
        pos = src.tell()
        dst.seek(0)
        return r.stdout, pos, dst.read()


if sys.platform == "linux":
    baseline = limited(0)
    assert baseline[0].split()[1:] == [b"141", b"153"], baseline[:2]
    assert limited(1) == baseline

# Concurrent shells must never share an operation list or output file.
from concurrent.futures import ThreadPoolExecutor


def concurrent(n):
    row = ('{"team":"x","value":%d}\n' % n).encode()
    actual = probe(normal, row * 1000, 1)
    assert actual == probe(normal, row * 1000, 0), n


with ThreadPoolExecutor(4) as pool:
    list(pool.map(concurrent, range(1, 17)))

# A subshell retaining a writer and a background writer must both stay
# in the byte stream. Delay the second row until the first writer exits.
for group in ["(" + edit + "; cat extra)", "(" + edit + " <input & wait; cat extra)"]:
    group = group.replace(
        "cat extra", """printf '%s\\n' '{"value":2,"team":"later"}' """
    )
    plain = probe([group, keep], one, 0)
    enabled = probe([group, keep], one, 1, trace=True)
    assert enabled == plain and b"later" in enabled["output"]

if sys.platform == "linux":
    # Occupy the live pipe's rendezvous name before exec, just as if a
    # listener from an earlier pipe with that inode survived. A listener
    # with no valid peer must receive neither the plan nor the output.
    squat = """
import os,socket,sys
fd=os.fstat(1)
sockets=[]
for pure in [0,1]:
    for xs in [0,1,2]:
        sock=socket.socket(socket.AF_UNIX)
        sock.bind(chr(0)+f"recs-collapse-{os.getuid()}-{fd.st_dev}-{fd.st_ino}-{pure}-{xs}")
        sock.listen()
        sock.set_inheritable(True)
        sockets.append(sock)
os.execv(sys.argv[1],sys.argv[1:])
"""
    import shlex

    wrapped = shlex.quote(sys.executable) + " -c " + shlex.quote(squat) + " " + edit
    late = "bash -c " + shlex.quote("sleep 0.08; exec " + keep)
    actual = probe([wrapped, late], one, 1, trace=True)
    assert actual == probe([edit, keep], one, 0)

if sys.platform == "linux":
    # This writer outlives its parent. Walking only the foreground
    # shell's process tree cannot see its copy of the write descriptor.
    escaped = (
        """( ( (sleep 0.25; printf '%s\\n' '{"value":2,"team":"later"}') & ); exec """
        + edit
        + ")"
    )
    plain = probe([escaped, keep], one, 0)
    assert b"later" in plain["output"]
    assert probe([escaped, keep], one, 1, trace=True) == plain

    reopened = escaped.replace(
        ") & ); exec", ") >/proc/self/fd/1 & ); sleep 0.02; exec"
    )
    assert probe([reopened, keep], one, 1, trace=True) == plain

if sys.platform == "darwin":
    # A socket left by a dead listener must not be adopted or removed.
    import shlex

    stale = """
import os,socket,sys,ctypes
data=(ctypes.c_uint64*23)()
assert ctypes.CDLL(None).proc_pidfdinfo(os.getpid(),1,6,ctypes.byref(data),184)==184
base=f'/tmp/recs-pipe-{os.getuid()}'
os.makedirs(base,mode=0o700,exist_ok=True)
for suffix in ['00','01','10','11']:
    path=f'{base}/{data[20]:x}-{data[21]:x}-{suffix}'
    sock=socket.socket(socket.AF_UNIX)
    sock.bind(path)
    sock.close()
    print(path, file=sys.stderr)
os.execv(sys.argv[1],sys.argv[1:])
"""
    wrapped = shlex.quote(sys.executable) + " -c " + shlex.quote(stale) + " " + edit
    late = "/bin/bash -c " + shlex.quote("sleep 0.15; exec " + keep)
    actual = probe([wrapped, late], one, 1, trace=True)
    paths = actual["err0"].decode().splitlines()
    assert len(paths) == 4, paths
    for path in paths:
        marker = Path(path)
        assert (
            marker.parent == Path(f"/tmp/recs-pipe-{os.getuid()}")
            and marker.is_socket()
        )
        marker.unlink()
    actual["err0"] = b""
    assert actual == probe([edit, keep], one, 0)

if sys.platform == "linux":
    # The producer waits for a response before supplying its second
    # record. A whole-input implementation would deadlock here.
    import time

    def live(opt, tail, trace=False):
        env = dict(os.environ, RECS_PIPE_HANDOFF=str(opt), HARNESS_ACTIVE="1")
        if trace:
            env["RECS_TRACE_HANDOFF"] = "1"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cmd = "set -o pipefail\n" + " | ".join(
                f"{op} 2>err{i}" for i,op in enumerate(normal)
            ) + ' >output\necho "$?" "${PIPESTATUS[@]}" >status'
            with subprocess.Popen(
                ["/bin/bash", "-c", cmd], env=dict(env, RECS=str(exe)),
                stdin=subprocess.PIPE, cwd=tmp,
            ) as proc:
                proc.stdin.write(one)
                proc.stdin.flush()
                output = root / "output"
                for _ in range(500):
                    if output.exists() and output.read_bytes():
                        break
                    time.sleep(.01)
                assert output.read_bytes() == b'{"team":"checked","value":1}\n'
                proc.communicate(tail, timeout=10)
            return {p.name: p.read_bytes() for p in root.iterdir()}

    for tail in [zero, b"bad\n", b'{"team":"x","val":1}\n', one*12000 + b"bad\n"]:
        assert live(0,tail)==live(1,tail)
    for _ in range(4):
        trial = live(1, b"bad\n", True)
        if all(b"resume=true" in trial[f"err{i}"] for i in range(3)):
            break
    else:
        raise AssertionError(trial)
    print("streaming response before EOF and handback passed")

    import fcntl

    def failed_output(opt, sealed):
        fd = os.memfd_create("sink", os.MFD_ALLOW_SEALING)
        try:
            if sealed:
                fcntl.fcntl(fd, fcntl.F_ADD_SEALS, fcntl.F_SEAL_WRITE)
            else:
                os.lseek(fd, 2**63 - 1, 0)
            commands = ' | '.join(['"$RECS" grep -j 2 1'] * 3)
            r = subprocess.run(
                ["/bin/bash", "-c",
                 'set -o pipefail\n' + commands + '\necho "$?" "${PIPESTATUS[@]}" >&2'],
                input=one if sealed else one*300000, stdout=fd, stderr=subprocess.PIPE, timeout=10, check=True,
                env=dict(os.environ, HARNESS_ACTIVE="1", RECS=str(exe),
                         RECS_PIPE_HANDOFF=str(opt)),
            )
            return r.stderr
        finally:
            os.close(fd)

    for sealed, status in [(True, b"1 0 0 1\n"), (False, b"1 141 141 1\n")]:
        baseline = failed_output(0, sealed)
        assert baseline.endswith(status) and baseline == failed_output(1, sealed), baseline
    print("sealed output preserves per-stage failures")
