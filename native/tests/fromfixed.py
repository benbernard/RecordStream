"""Exercise the same fixtures with Perl, TS and standalone native recs."""
import json
import os
from pathlib import Path
import subprocess
import select
import tempfile

native = os.getenv("RECS_NATIVE", "native/target/release/recs")
engines = [["perl", "perl/recs"], ["bin/recs"], [native], [native, "--ts"]]


def run(engine, args, data=b"", *, error=False):
    env = dict(os.environ, HARNESS_ACTIVE="1", RECS_RUNTIME=str(Path.cwd()))
    if engine[0] == native:
        env["PATH"] = ""
    result = subprocess.run([*engine, "fromfixed", *args], input=data, env=env,
                            capture_output=True, timeout=15)
    assert bool(result.returncode) == error, (engine, args, data[:50], result)
    if error and result.stdout.startswith(b"Usage:"):
        return []
    return [json.loads(line) for line in result.stdout.splitlines()]


for engine in engines:
    if os.name == "posix":
        env = dict(os.environ, HARNESS_ACTIVE="1", RECS_RUNTIME=str(Path.cwd()))
        with subprocess.Popen([*engine, "fromfixed", "-k", "a:2"], env=env,
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE) as live:
            live.stdin.write(b"ab\n")
            live.stdin.flush()
            ready, _, _ = select.select([live.stdout], [], [], 15)
            assert ready, (engine, "blocked waiting for EOF")
            assert json.loads(live.stdout.readline()) == {"a": "ab"}
            live.stdin.close()
            assert live.wait(timeout=15) == 0
    assert run(engine, ["--fields", "id:3,city:4"], b"007Lima\r\n008Rome") == [
        {"id": "007", "city": "Lima"}, {"id": "008", "city": "Rome"}]
    assert run(engine, ["--chars", "-k", "city:2", "--key", "qty:3:int"],
               "\ufeff東京007\né🌙-02\n".encode()) == [
        {"city": "東京", "qty": 7}, {"city": "é🌙", "qty": -2}]
    assert run(engine, ["--fields", "city:6,qty:3:int"], "東京007".encode()) == [
        {"city": "東京", "qty": 7}]
    assert run(engine, ["-k", "a/b:3,x/#0:2,x/#1:2:int"], b" A    7\n") == [
        {"a": {"b": "A"}, "x": ["", 7]}]
    assert run(engine, ["--no-trim", "-k", "s:3,n:3:int"], b" A   7\n") == [
        {"s": " A ", "n": 7}]
    for schema, bad in [
        ("a:2", b"1"), ("a:2", b"123"), ("a:1", b"\n"), ("a:1", b"\xff"),
        ("a:1,b:1", "é".encode()), ("a:1:int", b" "), ("a:2:int", b"1x"),
        ("id:16:int", b"9007199254740992"),
    ]:
        run(engine, ["-k", schema], bad, error=True)
    for spec in ["a:0", "a:-1", "a:1:bad", "a:1,a:2", "x:1,x/y:2", "x/a:1,x/#0:1",
                 "x/#100001:1", "__proto__/x:1", ":2", "a:1,"]:
        run(engine, ["-k", spec], error=True)
    assert run(engine, ["-k", "a:2"], b"ab\nc\n", error=True) == [{"a": "ab"}]
    with tempfile.TemporaryDirectory() as temp:
        names = [Path(temp) / n for n in ("a", "b")]
        for path in names:
            path.write_bytes(b"\xef\xbb\xbf 0 ")
        assert run(engine, ["-k", "x:3", *names]) == [{"x": "0"}] * 2
    assert run(engine, ["--chars", "-k", "text:1"], "\uffff".encode()) == [{"text": "\uffff"}]
    if engine[0] != "perl":
        for raw, fail in [(b"a  \n", False), (b"ab \n\n", True), (b"xx\xff\n", True)]:
            p = subprocess.run([*engine, "chain", "recs-fromfixed" if engine == [native] else "fromfixed", "-k", "x:3"],
                               input=raw, capture_output=True, timeout=15)
            assert bool(p.returncode) == fail, (engine, raw, p)
            if not fail:
                assert json.loads(p.stdout) == {"x": "a"}
    if engine == ["bin/recs"]:
        p = subprocess.run([*engine, "chain", "fromfixed", "-k", "a:2", "|", "cat"],
                           input=b"ab\n", capture_output=True, timeout=15)
        assert p.returncode == 0 and json.loads(p.stdout) == {"a": "ab"}, p
    print("Passed", *engine)
