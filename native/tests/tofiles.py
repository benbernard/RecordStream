"""Exercise routing and unsafe file rejection with the real CLIs."""
import json
import os
from pathlib import Path
import subprocess
import tempfile

native = os.getenv("RECS_NATIVE", "native/target/release/recs")
engines = [["perl", "perl/recs"], ["bin/recs"], [native], [native, "--ts"]]


def invoke(engine, directory, rows, *args, fail=False):
    data = "".join(json.dumps(row) + "\n" for row in rows)
    env = dict(os.environ, HARNESS_ACTIVE="1", RECS_RUNTIME=str(Path.cwd()))
    if engine[0] == native:
        env["PATH"] = ""
    result = subprocess.run([*engine, "tofiles", *args, directory], input=data, text=True,
                            capture_output=True, timeout=30, env=env)
    assert bool(result.returncode) == fail, (engine, args, rows[:3], result)
    if not fail:
        assert not result.stdout


def exercise(engine, root):
    out = root / "data"
    rows = [{"s": {"id": k}, "n": i} for i, k in enumerate(["A", "B", "A", "A", "B"])]
    invoke(engine, out, rows, "--by=s/id", "--max-open=1")
    invoke(engine, out, rows, "-k", "s/id")
    for name in ["A", "B"]:
        path = out / f"{name}.jsonl"
        assert [json.loads(line) for line in path.read_bytes().splitlines()] == [
            r for r in rows if r["s"]["id"] == name] * 2
        if os.name == "posix":
            assert not path.stat().st_mode & 0o077
    invoke(engine, out, rows, "--key", "s/id", "--replace-document")
    assert json.loads((out / "A.json").read_bytes()) == rows[3]
    assert json.loads((out / "B.json").read_bytes()) == rows[4]
    assert len(list(out.iterdir())) == 4
    for key in ["", ".", "..", "../escape", "/abs", "A/B", "A\\B", "a.b", "CON", "com1", "x" * 121,
                "a\n", 1.5, True, None, [], {}]:
        invoke(engine, out, [{"id": key}], "--by", "id", fail=True)
    for key in ["constructor/name", "a/length", "a/1", "a/#1z"]:
        invoke(engine, out, [{"a": ["x", "y"]}], "--by", key, fail=True)
    invoke(engine, out, [{"id": 123456789012345678901234567890}], "--by", "id", fail=True)
    before = (out / "A.json").read_bytes()
    p = subprocess.run([*engine, "tofiles", "--by", "id", "--replace-document", out],
                       input=b'{"id":"A","s":1e400}\n', capture_output=True, timeout=30,
                       env=dict(os.environ, RECS_RUNTIME=str(Path.cwd())))
    assert p.returncode and before == (out / "A.json").read_bytes()
    for keys in [["one", "ONE"], [1, "1"]]:
        invoke(engine, out, [{"id": k} for k in keys], "-k", "id", fail=True)
    for opts in [[], ["-k", "id", "--max-open", "0"], ["--by", "id", "--max-open", "65537"]]:
        invoke(engine, out, [], *opts, fail=True)
    sentinel = root / "sentinel"
    sentinel.write_bytes(b"keep")
    for ext, opts in [("jsonl", []), ("json", ["--replace-document"])]:
        link = out / f"x.{ext}"
        for create in [link.symlink_to, link.hardlink_to]:
            create(sentinel)
            invoke(engine, out, [{"id": "x"}], "-k", "id", *opts, fail=True)
            assert sentinel.read_bytes() == b"keep"
            link.unlink()
    alias = root / "alias"
    alias.symlink_to(out)
    invoke(engine, str(alias) + "/.", [{"id": "x"}], "-k", "id", fail=True)
    assert not (out / "x.jsonl").exists()


for engine in engines:
    with tempfile.TemporaryDirectory() as directory:
        exercise(engine, Path(directory))
    print("Passed", *engine)
