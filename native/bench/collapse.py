"""Compare shell pipes, opt-in collapse and one explicit chain on Linux, macOS and Windows."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shlex
import statistics
import subprocess
import tempfile
import time


def fixture(path, width, count):
    block = []
    for i in range(4096):
        row = {"id": i, "value": i % 128, "team": f"team-{i % 32}"}
        row.update({f"field{j:02}": f"value-{j}-{i % 128:03}" for j in range(width)})
        block.append(json.dumps(row, separators=(",", ":"), sort_keys=True) + "\n")
    with path.open("w") as f:
        for _ in range(count // len(block)):
            f.writelines(block)
        f.writelines(block[: count % len(block)])


def cases():
    x = ["xform", '{{team}}="checked"']
    g = ["grep", "{{value}}>0"]
    divide = ["xform", "{{score}}={{value}}/3"]
    multiply = ["xform", "{{twice}}={{score}}*2"]
    yield "sort", [x, g, ["sort", "-k", "value"], g, x], []
    yield "collate", [x, g, ["collate", "-k", "team", "-a", "ct"]], []
    yield "combined", [divide, g, ["sort", "-k", "score=n"], multiply,
                       ["collate", "-k", "team", "-a", "sum,twice"]], []
    yield "math", [divide, multiply, g], []
    for name, end in (("head", ["head", "-n1"]), ("cat", ["cat"]), ("file", [])):
        yield name, [x, g] + [x] * 4, end


def measure(binary, ops, end, mode, src, dst):
    if mode == "chain":
        chain = [binary, "chain", "-j", "6"]
        for cmd, *flags in ops:
            if len(chain) > 4:
                chain.append("|")
            chain.extend(["recs-" + cmd, *flags])
        commands = [chain]
    else:
        commands = [[binary, cmd, "-j", "6", *flags] for cmd, *flags in ops]
    text = " | ".join(shlex.join(c) for c in commands + ([end] if end else []))
    text += '; echo "${PIPESTATUS[@]}" >&2'
    env = {k: v for k, v in os.environ.items() if not k.startswith("RECS_")}
    env.update(HARNESS_ACTIVE="1", RECS_PIPE_HANDOFF=str(int(mode == "auto")),
               RECS_TRACE_HANDOFF="1")
    if os.name == "nt":
        from collapse_windows import run
        sample, trace = run(commands, end, env, src, dst)
        return digest_of(dst), sample, trace
    import resource
    with src.open("rb") as f, dst.open("wb") as g:
        u = resource.getrusage(resource.RUSAGE_CHILDREN)
        t = time.monotonic()
        q = subprocess.run(["/bin/bash", "-o", "pipefail", "-c", text], stdin=f,
                           stdout=g, stderr=subprocess.PIPE, env=env, check=True,
                           timeout=180)
        wall = time.monotonic() - t
        v = resource.getrusage(resource.RUSAGE_CHILDREN)
    cpu = v.ru_stime + v.ru_utime - u.ru_stime - u.ru_utime
    digest = digest_of(dst)
    *trace, codes = q.stderr.splitlines()
    expected = [b"141" if end[:1] == ["head"] else b"0"] * len(commands)
    assert codes.split() == expected + ([b"0"] if end else []), q.stderr
    assert all(line.startswith(b"recs-collapse pid=") for line in trace), trace
    return digest, (wall, cpu), (len(trace), q.stderr.count(b"leader=true"))


def digest_of(dst):
    with dst.open("rb") as f:
        hasher = hashlib.sha256()
        for block in iter(lambda: f.read(1024 * 1024), b""):
            hasher.update(block)
        return hasher.hexdigest()


def stats(times):
    return "%.4f (%.4f-%.4f)" % (statistics.median(times), min(times), max(times))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--trials", type=int, default=5)
    parser.add_argument("--pause", type=float, default=0, help="seconds between measurements for disk writeback")
    args = parser.parse_args()
    binary = str(args.binary.resolve())
    with tempfile.TemporaryDirectory() as tmp:
        src, dst = Path(tmp) / "rows", Path(tmp) / "result"
        for width in (0, 20):
            fixture(src, width, 500000)
            for name, ops, end in cases():
                times = {mode: [] for mode in ("json", "auto", "chain")}
                expected = None
                traces = []
                for trial in range(args.trials):
                    for mode in list(times)[::1 - 2 * (trial % 2)]:
                        if args.pause:
                            time.sleep(args.pause)
                        digest, sample, trace = measure(binary, ops, end, mode, src, dst)
                        expected = expected or digest
                        assert digest == expected, (width, name, mode, digest, expected)
                        times[mode].append(sample)
                        if mode == "auto":
                            traces.append(trace)
                print(width, name, traces, expected, flush=True)
                for mode, samples in times.items():
                    print(width, name, mode, *map(stats, zip(*samples)), flush=True)


if __name__ == "__main__":
    main()
