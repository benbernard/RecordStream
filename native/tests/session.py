"""Check session boundaries, independent clocks and original record output."""
import json
import os
from pathlib import Path
import subprocess

native = os.getenv("RECS_NATIVE", "native/target/release/recs")
engines = [["perl", "perl/recs"], ["bin/recs"], [native], [native, "--ts"]]


def run(engine, args, rows=(), fail=False):
    data = "".join(json.dumps(r) + "\n" for r in rows)
    env = dict(os.environ, HARNESS_ACTIVE="1", RECS_RUNTIME=str(Path.cwd()))
    if engine[0] == native:
        env["PATH"] = ""
    p = subprocess.run([*engine, "collate", *args], text=True, input=data,
                       capture_output=True, timeout=30, env=env)
    assert bool(p.returncode) == fail, (engine, args, rows, p)
    if not fail:
        return [json.loads(line) for line in p.stdout.splitlines()]


for engine in engines:
    args = ["-k", "user", "-c", "session,t,5", "-a", "events=count"]
    rows = [{"user": "a", "t": t} for t in [1, 6, 12]]
    assert run(engine, args, rows) == [{"user": "a", "session": 1, "events": 2},
                                        {"user": "a", "session": 2, "events": 1}]
    assert run(engine, args) == []
    rows.insert(2, {"user": "b", "t": 1})
    result = run(engine, ["--no-bucket", "-k", "user", "--clumper", "session,t,5,visit"], rows)
    assert result == [{**rows[i], "visit": n} for i, n in [(0, 1), (1, 1), (3, 2), (2, 1)]], (engine, result)
    assert run(engine, ["-c", "session,x/t,0", "-a", "n=count"],
               [{"x": {"t": t}} for t in [0, 0, 0.5]]) == [{"n": 2, "session": 1}, {"n": 1, "session": 2}]
    for bad in [{"t": 0}, {"t": "2"}, {"t": True}, {"t": None}, {}, {"t": 2, "session": 0}]:
        run(engine, args, [rows[0], {"user": "a", **bad}], fail=True)
    assert run(engine, ["-c", "session,t,5,", "-k", "user", "-a", "events=count"], rows[:2]) == [
        {"user": "a", "session": 1, "events": 2}]
    for spec in ["session,t,5,@us", "session,t,5,#0", "session,t,5,!id", "session,t", "session,t,-1", "session,t,NaN", "session,t,0,a/b", "session,t,5,x,y"]:
        run(engine, ["-c", spec], fail=True)
    for limit in [["--adjacent"], ["--size", "1"]]:
        groups = run(engine, [*limit, *args], [rows[0], rows[2], rows[3]])
        assert [r["session"] for r in groups] == [1, 1, 1], (engine, limit, groups)
    if engine == [native] or engine[0] == "perl":
        # The first row binds the snippet's fuzzy t to ts. The clumper
        # must still use t for both retained rows.
        chain = [*engine, "chain", "recs-grep", "{{t}} > 0", "|", "recs-collate",
                 "-c", "session,t,5", "-a", "n=count"]
        result = subprocess.run(chain, input=b'{"ts":0}\n{"ts":1,"t":10}\n{"ts":1,"t":20}\n',
                                capture_output=True, timeout=30, env=dict(os.environ, RECS_RUNTIME=str(Path.cwd())))
        assert result.returncode == 0 and [json.loads(line) for line in result.stdout.splitlines()] == [
            {"session": 1, "n": 1}, {"session": 2, "n": 1}], result
    if engine == [native]:
        env = dict(os.environ, RECS_RUNTIME=str(Path.cwd()))
        for snippet, data, expected in [
                (["{{s}}={{t}}/1000000"], [1700000000123456, 1700000000123457], [1, 1]),
                (["-B", "1", "{{prev}}=$B->[0]{t} if @$B"], [1, 3, 9], [1, 1, 2])]:
            chain = [native, "chain", "recs-xform", *snippet, "|", "recs-collate", "--no-bucket", "-c", "session,t,5"]
            result = subprocess.run(chain, input="".join(json.dumps({"t": t}) + "\n" for t in data),
                                    text=True, capture_output=True, timeout=30, env=env)
            assert result.returncode == 0, result
            output = [json.loads(line) for line in result.stdout.splitlines()]
            assert [(r["t"], r["session"]) for r in output] == list(zip(data, expected)), result
    print("Passed", *engine)

# Existing TypeScript snippets still skip rows on per-record exceptions.
snippet = subprocess.run(["bin/recs", "grep", '{{name}}.startsWith("x")'],
                         input=b'{"name":"xa"}\n{"id":2}\n{"name":"xb"}\n',
                         env=dict(os.environ, RECS_RUNTIME=str(Path.cwd())), capture_output=True, timeout=30)
assert snippet.returncode == 0 and [json.loads(line) for line in snippet.stdout.splitlines()] == [
    {"name": "xa"}, {"name": "xb"}]

# The chain has its own JSON exception handler, including implicit pipelines.
stage = ['collate', '-c', 'session,t,5', '--no-bucket']
for pipeline in [["chain", *stage], [*stage, "|", "grep", "1"], ["chain", "grep", "1", "|", *stage]]:
    result = subprocess.run(["bin/recs", *pipeline], input=b'{"t":5}\n{"t":1}\n{"t":6}\n',
                            env=dict(os.environ, RECS_RUNTIME=str(Path.cwd())), capture_output=True, timeout=30)
    assert result.returncode, (pipeline, result)
