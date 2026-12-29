"""Run schema, opt-in coercion and private reject-file cases across CLIs."""
import json
import os
from pathlib import Path
import subprocess
import tempfile

native = os.getenv("RECS_NATIVE", "native/target/release/recs")
engines = [["perl", "perl/recs"], ["bin/recs"], [native], [native, "--ts"]]


def run(engine, args, rows=(), fail=False):
    data = "".join(json.dumps(row) + "\n" for row in rows)
    env = dict(os.environ, HARNESS_ACTIVE="1", RECS_RUNTIME=str(Path.cwd()))
    if engine[0] == native:
        env["PATH"] = ""
    p = subprocess.run([*engine, "validate", *args], input=data, text=True, env=env,
                       capture_output=True, timeout=30)
    assert bool(p.returncode) == fail, (engine, args, rows, p)
    if fail and p.stdout.startswith("Usage:"):
        return []
    return [json.loads(line) for line in p.stdout.splitlines()]


for engine in engines:
    base = ["--schema", "id:string,qty:int"]
    errors = ["--errors-key", "issues"]
    good = {"id": "007", "qty": 3}
    bad = {"id": "007", "qty": "3"}
    assert run(engine, base + errors, [bad, good, {"qty": None}]) == [
        {**bad, "issues": ["qty must be int"]}, {**good, "issues": []},
        {"qty": None, "issues": ["id is missing", "qty must be int"]}]
    assert run(engine, base + ["--coerce", "qty"], [bad]) == [good]
    assert run(engine, base, [good, bad, good], fail=True) == [good]
    prefix = "" if engine[0] == "bin/recs" or "--ts" in engine else "recs-"
    env = dict(os.environ, HARNESS_ACTIVE="1", RECS_RUNTIME=str(Path.cwd()))
    result = subprocess.run([*engine, "chain", prefix + "grep", "1", "|", prefix + "validate", *base],
                            input="".join(json.dumps(row) + "\n" for row in [good, bad, good]),
                            text=True, capture_output=True, env=env, timeout=30)
    assert result.returncode and result.stderr and json.loads(result.stdout) == good, result
    if engine[0] == "bin/recs":
        result = subprocess.run([*engine, "multiplex", "-k", "g", "--", "validate", "-k", "q:nonsense"],
                                input=b'{"g":1}\n', capture_output=True, env=env, timeout=30)
        assert result.returncode and b"Invalid field" in result.stderr, result
        if os.name == "posix":
            shell = """printf '%s\\n' '{"n":1}' '{"n":"x"}' '{"n":2}'"""
            result = subprocess.run([*engine, "chain", "generate", "--shell", shell, "|", "validate", "-k", "n:int"],
                                    input=b'{"q":1}\n', capture_output=True, env=env, timeout=30)
            assert result.returncode and b"n must be int" in result.stderr and json.loads(result.stdout)["n"] == 1, result
        with tempfile.TemporaryDirectory() as temp:
            reject = Path(temp) / "bad.jsonl"
            result = subprocess.run([*engine, "multiplex", "-k", "g", "--", "validate", "-k", "q:int",
                                     "--rejects", reject], input=b'{"g":"a","q":"x"}\n{"g":"b","q":1}\n',
                                    capture_output=True, env=env, timeout=30)
            assert result.returncode and result.stderr and json.loads(reject.read_bytes())["g"] == "a", result
    assert run(engine, ["-k", "a/#0/n:number,flag:bool", "--key", "a:array,b:object,c:null",
                        "--coerce", "a/#0/n,flag"], [{"a": [{"n": "2e2"}], "flag": "false", "b": {}, "c": None}]) == [
        {"a": [{"n": 200}], "flag": False, "b": {}, "c": None}]
    for invalid in [True, 1.1, "003", "+3", " 3", "1e999", "9007199254740992"]:
        run(engine, ["-k", "qty:int", "--coerce", "qty"], [{"qty": invalid}], fail=True)
    for args in [[], ["-k", "x:nonsense"], ["-k", "x:int,x:bool"], ["-k", "x:string", "--coerce", "x"],
                 ["-k", "__proto__/x:int"], ["-k", "a:int", "--errors-key", "a/b"]]:
        run(engine, args, fail=True)
    run(engine, base + errors, [{**good, "issues": None}], fail=True)
    assert run(engine, ["--schema=é:int", "--coerce", "é", "--errors-key", "ü"],
               [{"é": "1"}, {}]) == [{"é": 1, "ü": []}, {"ü": ["é is missing"]}]
    assert run(engine, ["-k", "a/#0:int,b/#00:int"], [{"a": {"#0": 1}, "b": [2]}]) == [
        {"a": {"#0": 1}, "b": [2]}]
    assert run(engine, ["-k", "q:int", "--filename-key", "f"], [{"q": 3}]) == [{"q": 3, "f": "NONE"}]
    for value in ["0.30000000000000004", "9007199254740991", "1234567890123456"]:
        assert run(engine, ["-k", "q:number", "--coerce", "q"], [{"q": value}]) == [{"q": float(value)}]
    for zero in [0, 0.0, -0.0]:
        row = {"q": zero, "z": [zero, {"x": zero}], "wide": 0.30000000000000004}
        assert run(engine, ["-k", "q:number"], [row]) == [row]
        assert run(engine, ["-k", "q:int"], [{"q": zero}]) == [{"q": 0}]
    for token in ["00", "-00", "0.0.0"]:
        malformed = subprocess.run([*engine, "validate", "-k", "q:number"],
                                   input=('{"q":' + token + '}\n').encode(),
                                   env=dict(os.environ, RECS_RUNTIME=str(Path.cwd())),
                                   capture_output=True, timeout=30)
        assert malformed.returncode and not malformed.stdout
    huge = 123456789012345678901234567890
    assert isinstance(run(engine, ["-k", "q:number"], [{"q": huge}])[0]["q"], (int, float))
    run(engine, ["-k", "q:string"], [{"q": huge}], fail=True)
    run(engine, ["-k", "q:number", "--coerce", ""], fail=True)
    p = subprocess.run([*engine, "validate", "-k", "q:number", *errors], input=b'{"q":1e400}\n',
                       env=dict(os.environ, RECS_RUNTIME=str(Path.cwd())), capture_output=True, timeout=30)
    assert p.returncode and not p.stdout
    with tempfile.TemporaryDirectory() as temp:
        source = Path(temp) / "é.jsonl"
        source.write_text('{"q":1}\n')
        assert run(engine, ["-k", "q:int", "--filename-key", "f", source]) == [{"q": 1, "f": str(source)}]
        if prefix:
            stage = ["recs-validate", "-k", "q:int", "--fk", "f"]
            pipelines = [stage, ["recs-grep", "1", "|", *stage]]
            if os.name == "posix":
                pipelines.append(["recs-grep", "1", "|", "/bin/cat", "|", *stage])
            for pipeline in pipelines:
                result = subprocess.run([*engine, "chain", *pipeline], input=b'{"q":3}\n',
                                        capture_output=True, env=env, timeout=30)
                assert result.returncode == 0 and json.loads(result.stdout) == {
                    "q": 3, "f": "NONE"}, result
            result = subprocess.run([*engine, "chain", *stage, source, "-"], input=b'{"q":3}\n',
                                    capture_output=True, env=env, timeout=30)
            assert result.returncode == 0 and [json.loads(line) for line in result.stdout.splitlines()] == [
                {"q": 1, "f": str(source)}, {"q": 3, "f": "NONE"}], result
        file = Path(temp) / "bad.jsonl"
        opts = base + ["--rejects", file, "--filename-key", "f"]
        assert run(engine, opts, [bad, good]) == [{**good, "f": "NONE"}]
        saved = file.read_bytes()
        assert json.loads(saved) == {**bad, "errors": ["qty must be int"]}
        if os.name == "posix":
            assert not file.stat().st_mode & 0o077
        run(engine, opts, [good], fail=True)
        assert file.read_bytes() == saved
    print("Passed", *engine)

# Internal comparisons have a distinct representation between native stages.
with tempfile.TemporaryDirectory() as temp:
    rejects = Path(temp) / "comparisons.jsonl"
    cmd = [native, "chain", "recs-xform", "$r->{b}=($r->{a}==1); $r->{c}=($r->{a}==2)",
           "|", "recs-validate", "-k", "b:bool,c:bool,a:int", "--errors-key", "e",
           "--rejects", str(rejects), "|", "recs-grep", "1"]
    result = subprocess.run(cmd, input=b'{"a":1}\n{"a":"x"}\n', capture_output=True, timeout=30)
    assert result.returncode == 0 and json.loads(result.stdout)["a"] == 1 and "e" not in json.loads(result.stdout), result
    assert json.loads(rejects.read_bytes())["e"] == ["a must be int"]
    assert b"\t" not in rejects.read_bytes()
