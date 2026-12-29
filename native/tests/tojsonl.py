"""Exercise manifest visibility, retries and cleanup with the real CLIs."""
import gzip
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile

native = os.getenv("RECS_NATIVE", "native/target/release/recs")
engines = [["perl", "perl/recs"], ["bin/recs"], [native], [native, "--ts"]]
data = b'{"i":1}\r\n{"i":2}\n{"i":3}'
normalized = b'{"i":1}\n{"i":2}\n{"i":3}\n'


def write(engine, directory, *args, raw=data, fail=False):
    env = dict(os.environ, RECS_RUNTIME=str(Path.cwd()))
    if engine[0] == native:
        env["PATH"] = ""
    p = subprocess.run([*engine, "tojsonl", *args, directory], input=raw, env=env,
                       capture_output=True, timeout=15)
    assert bool(p.returncode) == fail, (engine, args, p)
    if not fail:
        assert not p.stdout, (engine, args, p)


def snapshot(directory):
    return {p.name: p.read_bytes() for p in directory.iterdir()}


def exercise(engine, d):
    write(engine, d, "--rows=2", "--batch-id=day7")
    before = snapshot(d)
    assert set(before) == {"0001.jsonl", "0002.jsonl", "manifest.json"}
    assert before["0001.jsonl"] == normalized[:16] and before["0002.jsonl"] == normalized[16:]
    assert json.loads(before["manifest.json"]) == {
        "version": 1, "batches": [{"id": "day7", "sha256": hashlib.sha256(normalized).hexdigest(),
        "shards": [{"name": "0001.jsonl", "rows": 2}, {"name": "0002.jsonl", "rows": 1}]}]}
    for other in engines:
        write(other, d, "--batch-id", "day7", "--gzip", raw=normalized)
        assert snapshot(d) == before
    write(engine, d, "--batch-id", "day7", raw=b"{}\n", fail=True)
    if os.name == "posix":
        assert all(f.stat().st_mode & 0o077 == 0 for f in d.iterdir())
    for other in engines:
        write(other, d, "--batch-id", "day7", raw=normalized[:-1] + b"\r")
    for bad in [br'{"a":"\ud800","a":1}', b'{"a":1e999}', b"\f{}", br'{"a":"\ud800"}', b'{"a":' + b'[' * 127 + b']' * 127 + b'}', b"bad", b"[]", b"\n", b'{"x":"\xff"}']:
        write(engine, d, "--rows", "1", raw=normalized + bad, fail=True)
        assert snapshot(d) == before, (engine, list(d.iterdir()))
    for name in [".recs-lock", "0003.jsonl"]:
        conflict = d / name
        conflict.write_bytes(b"keep")
        write(engine, d, fail=True)
        assert conflict.read_bytes() == b"keep"
        conflict.unlink()
        assert snapshot(d) == before
    write(engine, d, "--gzip")
    assert gzip.decompress((d / "0003.jsonl.gz").read_bytes()) == normalized
    write(engine, d, "--batch-id", "empty", raw=b"")
    write(engine, d, "--batch-id", "empty", fail=True)
    assert len(json.loads((d / "manifest.json").read_text())["batches"]) == 3
    for args in [("--rows", "0"), ("--rows", "-1"), ("--batch-id", "../a")]:
        write(engine, d, *args, fail=True)
    (d / "manifest.json").write_bytes(b"{}")
    before = snapshot(d)
    write(engine, d, fail=True)
    assert snapshot(d) == before


for engine in engines:
    with tempfile.TemporaryDirectory() as temp:
        write(engine, "--gzip=" + str(Path(temp) / "invalid"), fail=True)
        assert not (Path(temp) / "invalid").exists()
        real = Path(temp) / "real"
        real.mkdir()
        link = Path(temp) / "link"
        link.symlink_to(real)
        write(engine, str(link) + "/", fail=True)
        write(engine, str(link) + "/.", fail=True)
        assert not list(real.iterdir())
        if engine[0] != "perl":
            name = "recs-tojsonl" if engine == [native] else "tojsonl"
            for command in [["chain", name], ["multiplex", "-k", "i", "--", name]]:
                result = subprocess.run([*engine, *command, real], input=data, capture_output=True, timeout=15)
                assert result.returncode and not list(real.iterdir()), (engine, command, result)
        exercise(engine, Path(temp) / "out")
        print("Passed", *engine)
