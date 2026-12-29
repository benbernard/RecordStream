"""Check the same ordered, typed and windowed groups with all CLI engines."""
import json
import os
from pathlib import Path
import subprocess
import tempfile

native = os.environ.get("RECS_NATIVE", "native/target/release/recs")
engines = [["perl", "perl/recs"], ["perl", "-Iperl/lib", "-Iperl/fatlib", "perl/bin/recs"],
           ["bin/recs"], [native], [native, "--ts"]]


def run(engine, args, rows=(), fail=False):
    data = "".join(json.dumps(r, ensure_ascii=False) + "\n" for r in rows)
    env = dict(os.environ, RECS_RUNTIME=str(Path.cwd()), HARNESS_ACTIVE="1")
    if engine[0] == native:
        env["PATH"] = ""
    p = subprocess.run([*engine, "collate", *args], text=True, input=data, capture_output=True,
                       timeout=30, env=env)
    assert bool(p.returncode) == fail, (engine, args, p)
    if not fail:
        return [json.loads(line) for line in p.stdout.splitlines()]


def check(engine, spec, rows, indexes, *flags):
    result = run(engine, ["--no-bucket", *flags, "-c", "dedup," + spec], rows)
    expected = [rows[i] for i in indexes]
    assert result == expected, (engine, spec, result, expected)


for engine in engines:
    values = [1, 1, True, False, 0, "1", None, "", "é", "🚢", 1.0, "é"]
    rows = [{"id": value, "n": i} for i, value in enumerate(values)] + [{"n": 12}, {"n": 13}]
    for suffix in ["", ",memory=0", ",memory=2"]:
        check(engine, "id" + suffix, rows, [0, 2, 3, 4, 5, 6, 7, 8, 9, 12])
        check(engine, "id" + suffix, [], [])
    assert run(engine, ["-c", "dedup,id", "-a", "n=count"]) == []
    arrays = [{"a": [1, 2]}, {"a": [3, 4]}, {"a": [5]}]
    for spec in ["a/0", "a/length"]:
        check(engine, spec, arrays, [0])
    check(engine, "a/#1", arrays, [0, 1, 2])
    # Compare values, independently of how a backend prints its numbers.
    for suffix in ["", ",memory=0", ",8"]:
        values = [1700000000.123451, 1700000000.123452, 1e15, 1000000000000000]
        records = [{"t": value, "i": i} for i, value in enumerate(values)]
        result = run(engine, ["--no-bucket", "-c", "dedup,t" + suffix], records)
        assert [row["i"] for row in result] == [0, 1, 2], (engine, result)
        if engine[0] != "perl":
            adjacent = [{"t": t, "i": i} for i, t in enumerate([0.3, 0.30000000000000004, 0.3])]
            result = run(engine, ["--no-bucket", "-c", "dedup,t" + suffix], adjacent)
            assert [row["i"] for row in result] == [0, 1], (engine, result)
    # A boolean comparison must not shadow a string or number in a later row.
    prefix = "recs-" if engine[0] == "perl" or engine == [native] else ""
    for suffix in ["", ",memory=0", ",8"]:
        chain = [*engine, "chain", prefix + "xform", "{{x}} = {{n}} <= 2 ? {{n}} > 1 : {{x}}",
                 "|", prefix + "collate", "--no-bucket", "-c", "dedup,x" + suffix]
        data = b'{"n":1}\n{"n":2}\n{"n":3,"x":""}\n{"n":4,"x":"1"}\n' \
               b'{"n":5,"x":false}\n{"n":6,"x":true}\n{"n":7,"x":0}\n{"n":8,"x":1}\n'
        result = subprocess.run(chain, input=data, capture_output=True, timeout=30,
                                env=dict(os.environ, RECS_RUNTIME=str(Path.cwd())))
        assert result.returncode == 0, (engine, result)
        assert [json.loads(row)["n"] for row in result.stdout.splitlines()] == [1, 2, 3, 4, 7, 8], (engine, result)
    rows = [{"id": n, "v": i} for i, n in enumerate([1, 1, 2, 1, 3, 4, 1])]
    check(engine, "id,0", rows, range(len(rows)))
    check(engine, "id,1", rows, [0, 2, 3, 4, 5, 6])
    check(engine, "id,2", rows, [0, 2, 4, 5, 6])
    check(engine, "id,3", rows, [0, 2, 4, 5])
    check(engine, "a/#0/b", [{"a": [{"b": 2}]}, {"a": [{"b": 2}]}, {}, {}], [0, 2])
    check(engine, "id", [{"x": 1, "id": 2}, {"x": 2, "id": 2}, {"x": 1, "id": 2}],
          [0, 1], "-k", "x")
    assert run(engine, ["--clumper", "dedup,id", "-a", "n=count"], rows) == [{"n": 1}] * 4
    with tempfile.TemporaryDirectory() as tmp:
        paths = [Path(tmp) / name for name in ["a", "b"]]
        for path in paths:
            path.write_text('{"id":1}\n')
        assert run(engine, ["--no-bucket", "-c", "dedup,id", *paths]) == [{"id": 1}]
    for bad in ["dedup", "dedup,id,-1", "dedup,id,1.5", "dedup,id,memory=", "dedup,id,2147483648"]:
        run(engine, ["-c", bad], fail=True)
    for bad in [[], {}]:
        run(engine, ["-c", "dedup,id"], [{"id": bad}], fail=True)
    assert run(engine, ["-c", "dedup,id", "-k", "b", "-a", "n=count"],
               [{"id": 1, "b": "a"}, {"id": 1, "b": "b"}]) == [{"b": "a", "n": 1}]
    if engine == [native]:
        env = dict(os.environ, RECS_RUNTIME=str(Path.cwd()))
        # Only one of two equal keys was used in arithmetic.
        result = subprocess.run([native, "chain", "recs-xform", "{{s}}={{t}}/1000000 if {{n}}==1",
                                 "|", "recs-collate", "--no-bucket", "-c", "dedup,t"],
                                input=b'{"n":1,"t":1700000000123456}\n{"n":2,"t":1700000000123456}\n',
                                capture_output=True, env=env, timeout=30)
        assert result.returncode == 0, result
        assert json.loads(result.stdout)["n"] == 1 and json.loads(result.stdout)["t"] == 1700000000123456, result
        for value in [[], [1, 2], {"id": 2}]:
            result = subprocess.run([native, "chain", "recs-collate", "--no-bucket", "-c", "dedup,a",
                                     "|", "recs-xform", "{{ok}}=1"], input=json.dumps({"a": value}).encode() + b"\n",
                                    capture_output=True, env=env, timeout=30)
            assert result.returncode and not result.stdout, result
    if engine[0] == "perl" or engine == [native]:
        # A snippet can bind host to hostname on the first row. The
        # clumper still uses the specified host key on the later rows.
        result = subprocess.run([*engine, "chain", "recs-grep", '{{host}} ne "a"', "|",
                                 "recs-collate", "-c", "dedup,host", "-a", "n=count"],
                                input=b'{"hostname":"a"}\n{"hostname":"z","host":"b"}\n'
                                      b'{"hostname":"z","host":"c"}\n', capture_output=True,
                                env=dict(os.environ, RECS_RUNTIME=str(Path.cwd())), timeout=30)
        assert result.returncode == 0 and [json.loads(line) for line in result.stdout.splitlines()] == [
            {"n": 1}, {"n": 1}], result
    if engine[0] == "perl" and os.name == "posix":
        with tempfile.TemporaryDirectory() as tmp:
            data = (json.dumps({"id": 1, "pad": "x" * 32768}) + "\n").encode()
            p = subprocess.Popen([*engine, "collate", "--no-bucket", "-c", "dedup,id,memory=0"],
                                 stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                 env=dict(os.environ, HARNESS_ACTIVE="1", TMPDIR=tmp))
            p.stdout.close()
            p.communicate(data, timeout=30)
            assert not list(Path(tmp).iterdir()), (engine, "leftover spill files")
    print("Passed", *engine)

# Existing TypeScript snippets still skip rows on per-record exceptions.
snippet = subprocess.run(["bin/recs", "grep", '{{name}}.startsWith("x")'],
                         input=b'{"name":"xa"}\n{"id":2}\n{"name":"xb"}\n',
                         env=dict(os.environ, RECS_RUNTIME=str(Path.cwd())), capture_output=True, timeout=30)
assert snippet.returncode == 0 and [json.loads(line) for line in snippet.stdout.splitlines()] == [
    {"name": "xa"}, {"name": "xb"}]

# The chain has its own JSON exception handler, including implicit pipelines.
stage = ['collate', '-c', 'dedup,id', '--no-bucket']
for pipeline in [["chain", *stage], [*stage, "|", "grep", "1"], ["chain", "grep", "1", "|", *stage]]:
    result = subprocess.run(["bin/recs", *pipeline], input=b'{"id":1}\n{"id":{}}\n',
                            env=dict(os.environ, RECS_RUNTIME=str(Path.cwd())), capture_output=True, timeout=30)
    assert result.returncode, (pipeline, result)
