"""Open each writer's index in the other CLIs and an ordinary SQLite client."""
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import tempfile

native = os.getenv("RECS_NATIVE", "native/target/release/recs")
engines = [["perl", "perl/recs"], ["bin/recs"], [native], [native, "--ts"]]


def run(engine, path, rows, *args, fail=False):
    env = dict(os.environ, HARNESS_ACTIVE="1", RECS_RUNTIME=str(Path.cwd()))
    if engine[0] == native:
        env["PATH"] = ""
    data = rows if isinstance(rows, bytes) else b"".join(
        (json.dumps(row, ensure_ascii=False) + "\n").encode() for row in rows)
    result = subprocess.run([*engine, "toindex", *args, path], input=data, env=env,
                            capture_output=True, timeout=60)
    assert bool(result.returncode) == fail, (engine, args, result.stderr[:500])
    if not fail:
        assert not result.stdout


def read(path):
    with sqlite3.connect(path) as db:
        assert db.execute("PRAGMA integrity_check").fetchone() == ("ok",)
        return {(kind, key): json.loads(row) for kind, key, row in
                db.execute("SELECT kind, key, record FROM records")}


def exercise(engine, root):
    path = root / "catalog.idx"
    args = ["-k", "meta/id"]
    rows = [{"meta": {"id": k}, "n": i} for i, k in enumerate([7, "7", "Zoë ☃", "a'b"])]
    run(engine, path, rows, *args)
    if os.name == "posix":
        assert not path.stat().st_mode & 0o077
    expected = {("integer" if i == 0 else "string", str(r["meta"]["id"])): r for i, r in enumerate(rows)}
    assert read(path) == expected
    run(engine, path, rows, *args, fail=True)
    run(engine, path, [], "--key", "other", "--upsert", fail=True)
    for flag in ["--no-upsert", "--upsert=false"]:
        run(engine, path, [{"meta": {"id": 7}, "changed": True}], *args, flag, fail=True)
        assert read(path) == expected
    assert read(path) == expected
    for i, writer in enumerate(engines):
        new = {"meta": {"id": 7}, "updated": i, "large": 1234567890123456789}
        run(writer, path, [rows[0], new], "--upsert", "--key=meta/id")
        expected["integer", "7"] = new
        assert read(path) == expected
    for bad in [b'{"meta":{"id":7}}\n{', [rows[0], {}], [rows[0], {"meta": {"id": []}}]]:
        run(engine, path, bad, *args, "--upsert", fail=True)
        assert read(path) == expected
    alias = root / "alias"
    for link in [alias.symlink_to, alias.hardlink_to]:
        link(path)
        run(engine, alias, rows, *args, "--upsert", fail=True)
        alias.unlink()
        assert read(path) == expected
    path.unlink()
    run(engine, path, rows, *args, "--upsert", fail=True)
    run(engine, path, [rows[0], rows[0]], *args, fail=True)
    assert not path.exists()
    for key in [None, True, "", "a\0b", [], {}, 1.5, 9007199254740992, 10**25]:
        run(engine, path, [{"id": key}], "-k", "id", fail=True)
        assert not path.exists()
    run(engine, path, [], *args)
    assert read(path) == {}
    path.unlink()
    for bad in [br'{"id":1,"x":"\ud800","x":2}', b'{"id":1,"x":1e400}',
                b'{"id":1,"x":' + b'['*130 + b'0' + b']'*130 + b',"x":2}']:
        run(engine, path, bad, "-k", "id", fail=True)
        assert not path.exists()
    run(engine, path, [{"a":[7]}], "-k", "a/#+0", fail=True)
    run(engine, path, [{"--x=y":7}], "-k", "--x=y")
    assert read(path) == {("integer","7"): {"--x=y":7}}
    path.unlink()
    directory_path = str(path) + os.sep
    run(engine, directory_path, [{"id": 7}], "-k", "id", fail=True)
    assert not path.exists()
    run(engine, path, [{"id": 7}], "-k", "id")
    run(engine, directory_path, [{"id": 8}], "-k", "id", "--upsert", fail=True)
    assert read(path) == {("integer", "7"): {"id": 7}}
    path.unlink()
    semi = root / "a;b"
    semi.mkdir()
    run(engine, semi / "target", [], "-k", "id", fail=True)
    alias.symlink_to(semi, target_is_directory=True)
    run(engine, alias / "target", [], "-k", "id", fail=True)
    alias.unlink()
    semi.rmdir()
    deep = root / "other" / "inside"
    deep.mkdir(parents=True)
    alias.symlink_to(deep, target_is_directory=True)
    target = alias / ".." / "chosen.idx"
    run(engine, target, [{"id": 1}], "-k", "id")
    run(engine, target, [{"id": 2}], "-k", "id", "--upsert")
    assert not (root / "chosen.idx").exists()
    assert len(read(deep.parent / "chosen.idx")) == 2
    (deep.parent / "chosen.idx").unlink()
    deep.rmdir()
    deep.parent.rmdir()
    alias.unlink()
    env = dict(os.environ, RECS_RUNTIME=str(Path.cwd()), HARNESS_ACTIVE="1")
    cli = [str(Path(arg).resolve()) if Path(arg).is_file() else arg for arg in engine]
    for args in [["p", "-k", "p"], ["-k", "id", "--", "p"]]:
        res = subprocess.run([*cli, "toindex", *args], input=b"", cwd=root, env=env, capture_output=True, timeout=30)
        assert res.returncode and not (root / "p").exists(), (engine, args, res)
    raw = root / "raw.idx"
    run(engine, raw, b'{"id":1,"id":2}\r\n{"id":1e3}\n{"id":1.0}\n', "-k", "id")
    with sqlite3.connect(raw) as db:
        assert db.execute("SELECT record FROM records WHERE key='2'").fetchone() == ('{"id":1,"id":2}',)
    initial = read(raw)
    assert set(initial) == {("integer", "2"), ("integer", "1000"), ("integer", "1")}
    for token in [b'9007199254740990.6', b'0.99999999999999999999', b'1e-400',
                  b'"\\ud800"', b'"\\ud801"', b'"\\udc00"']:
        run(engine, raw, b'{"id":2,"updated":true}\n{"id":' + token + b'}\n',
            "-k", "id", "--upsert", fail=True)
        assert read(raw) == initial
    run(engine, raw, b'{"id":3,"x":' + b'[' * 130 + b'0' + b']' * 130 + b'}',
        "-k", "id", "--upsert", fail=True)
    with sqlite3.connect(raw) as db:
        db.execute("UPDATE recs_index SET version='1x'")
    run(engine, raw, [], "-k", "id", "--upsert", fail=True)
    raw.unlink()
    folder = root / "linked"
    folder.symlink_to(root, target_is_directory=True)
    for name in ["file:x", ":memory:"]:
        target = folder / name
        run(engine, target, [{"id": 7}], "-k", "id")
        run(engine, target, [{"id": 8}], "-k", "id", "--upsert")
        assert len(read(target)) == 2
        target.unlink()
    folder.unlink()
    run(engine, root / "a;b", [], "-k", "id", fail=True)
    if engine[0] == "perl":
        p = subprocess.run([*engine, "multiplex", "-k", "g", "recs-toindex", "-k", "id", raw],
                           input=b'{"g":"a","id":1}\n{"g":"b","id":2}\n', capture_output=True, timeout=30)
        assert p.returncode and not raw.exists(), p
    assert not list(root.iterdir()), list(root.iterdir())


for engine in engines:
    with tempfile.TemporaryDirectory() as tmp:
        exercise(engine, Path(tmp))
    print("Passed", *engine)
