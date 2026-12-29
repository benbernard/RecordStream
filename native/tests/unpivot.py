"""Run the same decollate contract against the source and packaged CLIs."""
import json
import os
from pathlib import Path
import subprocess

native = os.getenv("RECS_NATIVE", "native/target/release/recs")
engines = [
    ["perl", "perl/recs"],
    ["perl", "-Iperl/lib", "-Iperl/fatlib", "perl/bin/recs"],
    ["bin/recs"],
    [native],
    [native, "--ts"],
]


def run(engine, args, rows=()):
    data = "".join(json.dumps(row) + "\n" for row in rows)
    env = dict(os.environ, RECS_RUNTIME=str(Path.cwd()), HARNESS_ACTIVE="1")
    if engine[0] == native:
        env["PATH"] = ""
    return subprocess.run([*engine, "decollate", *args], input=data, text=True,
                          capture_output=True, timeout=10, env=env)


def check(engine, args, rows, expected):
    result = run(engine, args, rows)
    assert result.returncode == 0, (engine, args, result.stderr)
    actual = [json.loads(line) for line in result.stdout.splitlines()]
    assert actual == expected, (engine, args, actual, expected)


for engine in engines:
    check(engine, ["-d", "unpivot,feb,jan,mar"],
          [{"id": 7, "jan": None, "feb": 15}],
          [{"id": 7, "key": "feb", "value": 15},
           {"id": 7, "key": "jan", "value": None}])
    check(engine, ["--deaggregator", "unpivot,--skip-missing,a,b"],
          [{}, {"b": None}, {"a": False}, {"a": [1], "b": {"x": "007"}}],
          [{"key": "b", "value": None}, {"key": "a", "value": False},
           {"key": "a", "value": [1]}, {"key": "b", "value": {"x": "007"}}])
    check(engine, ["-d", "unpivot,a/b,@c"], [{"a/b": 9}, {"@c": 2}],
          [{"key": "a/b", "value": 9}, {"key": "@c", "value": 2}])
    for field in ["key", "value"]:
        p = run(engine, ["-d", "unpivot,a"], [{"a": 2, field: None}])
        assert p.returncode and not p.stdout and "unpivot" in p.stderr, (engine, p)
    check(engine, ["-d", "unpivot,b,a:unarray,value,v"], [{"a": [], "b": [1, 2]}],
          [{"key": "b", "value": [1, 2], "v": i} for i in (1, 2)])
    check(engine, ["-d", "unhash,obj,key,value"], [{"obj": {"b": 1, "a": 2}}],
          [{"obj": {"a": 2, "b": 1}, "key": k, "value": v} for k, v in [("a", 2), ("b", 1)]])
    if engine == ["bin/recs"] or "--ts" in engine:
        check(engine, ["--only", "-d", "unpivot,a"], [{"a": 1, "other": [2]}],
              [{"key": "a", "value": 1}])
    for spec in ["unpivot", "unpivot,a,", "unpivot,a,a", "unpivot,--skip-missing"]:
        assert run(engine, ["-d", spec]).returncode != 0, (engine, spec)
    for args in [["--list-deaggregators"], ["--show-deaggregator", "unpivot"]]:
        result = run(engine, args)
        assert "unpivot" in result.stdout, (engine, args, result)
    print("Passed", *engine)

# Existing TypeScript snippets still skip rows on per-record exceptions.
snippet = subprocess.run(["bin/recs", "grep", '{{name}}.startsWith("x")'],
                         input=b'{"name":"xa"}\n{"id":2}\n{"name":"xb"}\n',
                         env=dict(os.environ, RECS_RUNTIME=str(Path.cwd())), capture_output=True, timeout=30)
assert snippet.returncode == 0 and [json.loads(line) for line in snippet.stdout.splitlines()] == [
    {"name": "xa"}, {"name": "xb"}]

# The chain has its own JSON exception handler, including implicit pipelines.
stage = ['decollate', '-d', 'unpivot,a']
for pipeline in [["chain", *stage], [*stage, "|", "grep", "1"], ["chain", "grep", "1", "|", *stage]]:
    result = subprocess.run(["bin/recs", *pipeline], input=b'{"a":1,"key":2}\n',
                            env=dict(os.environ, RECS_RUNTIME=str(Path.cwd())), capture_output=True, timeout=30)
    assert result.returncode, (pipeline, result)
