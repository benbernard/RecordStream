"""Probe shell-visible behavior. A mismatch is evidence against shipping."""
from pathlib import Path
import hashlib
import os
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tests"))
from handoff import listening

exe = str(Path(sys.argv[1]).resolve())
edit = ["xform", '{{team}} = "checked"']
keep = ["grep", "{{value}} > 0"]
fail = ["xform", "{{x}} = 1 / {{value}}"]
one = b'{"id":1,"team":"old","value":1}\n'
zero = one.replace(b':1}', b':0}')
cases = [
    ("passing", [edit, keep, edit], one * 5000, False),
    ("no-match", [edit, keep, edit], zero * 5000, False),
    ("failure", [edit, fail, edit], one + zero, False),
    ("two-errors", [edit, fail, edit], zero + b'{"bad":\n', False),
    ("head-short", [edit, keep, edit], one, True),
    ("head-long", [edit, keep, edit], one * 500000, True),
]


def probe(ops, data, mode, head):
    env = {k:v for k,v in os.environ.items() if not k.startswith("RECS_")}
    env.update(HARNESS_ACTIVE="1", RECS_TRACE_HANDOFF="1")
    if mode != "pipe":
        env.update(RECS_PIPE_HANDOFF="1", RECS_BENCH_RING=mode)
    cmds = [[exe, op, "-j", "6", code] for op,code in ops]
    if head:
        cmds.append(["head", "-n", "1"])
    with tempfile.TemporaryFile() as src, tempfile.TemporaryFile() as dst, tempfile.TemporaryFile() as err:
        src.write(data)
        src.seek(0)
        edges = [os.pipe() for _ in cmds[1:]]
        procs = []
        try:
            for i in reversed(range(len(cmds))):
                inp = edges[i-1][0] if i else src
                out = edges[i][1] if i+1 < len(cmds) else dst
                p = subprocess.Popen(cmds[i], stdin=inp, stdout=out, stderr=err, env=env)
                procs.insert(0,p)
                if i:
                    if mode != "pipe" and i < len(ops):
                        listening(inp, env)
                    os.close(inp)
                if i+1 < len(cmds):
                    os.close(out)
            codes = [p.wait(timeout=20) for p in procs]
        finally:
            for p in procs:
                if p.poll() is None:
                    p.kill()
                    p.wait()
        err.seek(0)
        logs = err.read().decode().splitlines()
        if mode != "pipe":
            tag = "chain=waiting" if mode == "auto" else "stdin=shared"
            assert sum(tag in s for s in logs) == len(ops)-1, logs
        dst.seek(0)
        text = [s for s in logs if not s.startswith("recs-handoff")]
        codes = [c if c >= 0 else 128-c for c in codes]
        return codes, next((c for c in reversed(codes) if c),0), hashlib.file_digest(dst,"sha256").hexdigest(), text


for name,ops,data,head in cases:
    for mode in ("pipe","auto","shared"):
        if mode == "shared" and fail in ops:
            continue
        print(name,mode,*probe(ops,data,mode,head))
