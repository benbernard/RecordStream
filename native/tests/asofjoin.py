"""Ordered lookup, typed groups, inclusive ages and full input validation."""
import json
import os
from pathlib import Path
import subprocess
import tempfile

native = os.getenv("RECS_NATIVE", "native/target/release/recs")
engines = [["perl", "perl/recs"], ["bin/recs"], [native], [native, "--ts"]]


def stream(rows):
    return "".join(json.dumps(r, ensure_ascii=False) + "\n" for r in rows)


def exercise(engine, file):
    def run(obs, events, *args, fail=False):
        file.write_text(obs if isinstance(obs, str) else stream(obs))
        env = dict(os.environ, HARNESS_ACTIVE="1", RECS_RUNTIME=str(Path.cwd()))
        if engine[0] == native:
            env["PATH"] = ""
        p = subprocess.run([*engine, "asofjoin", *args, file], input=stream(events),
                           text=True, capture_output=True, env=env, timeout=30)
        assert bool(p.returncode) == fail, (engine, args, p.returncode, p.stderr[:500])
        if not fail:
            return [json.loads(line) for line in p.stdout.splitlines()]

    base = ["--time", "t", "--field", "price"]
    obs = [{"t": t, "id": key, "price": price} for t, key, price in
           [(1, 1, 2), (2, "1", 3), (2, 1, 4), (2, 1, 5), (3, False, 6)]]
    events = [{"t": t, "id": key} for t, key in
              [(0, 1), (1, 1), (2, "1"), (2, 1), (3, False), (4, 1), (5, 1)]]
    assert run(obs, events, *base, "--by", "id", "--max-age", "2", "-f", "extra") == [
        {**event, "price": price, "extra": None}
        for event, price in zip(events, [None, 2, 3, 5, 6, 5, None])]
    assert run([], [{"t": 1}], *base) == [{"t": 1, "price": None}]
    assert run(obs, [{"t": 2}], "--time=t", "-f", "price,id", "--max-age=0") == [
        {"t": 2, "price": 5, "id": 1}]
    nested = {"meta": {"t": 1, "group": "é"}}
    assert run([{**nested, "é": [1, None]}], [nested], "--time", "meta/t", "-k", "meta/group",
               "-f", "é") == [{**nested, "é": [1, None]}]
    assert run('{"t":1,"price":"東京"}', [{"t": 1}], *base) == [{"t": 1, "price": "東京"}]
    for bad in [{}, {"t": None}, {"t": True}, {"t": "1"}, {"t": []}, []]:
        run([bad], [], *base, fail=True)
        run([], [bad], *base, fail=True)
    run(obs, [{"t": 2}, {"t": 1}], *base, fail=True)
    run([{"t": 3}, {"t": 2}], [{"t": 1}], *base, fail=True)
    run('{"t":3}\n{', [{"t": 1}], *base, fail=True)
    run([], [{"t": 1, "price": None}], *base, fail=True)
    run(obs, [{"t": 1}], *base, "--key", "id", fail=True)
    for key in ["toString", "constructor/length", "s/length", "s/0"]:
        r = {"t": 1, "s": [1]}
        run([r], [r], *base, "-k", key, fail=True)
    if engine[0] != "bin/recs":
        exact = 1234567890123456789
        assert run([{"t": 1, "price": exact}], [{"t": 1, "id": exact}], *base) == [
            {"t": 1, "price": exact, "id": exact}]
    huge = 10**20
    mixed = [{"t": 1, "id": k, "price": i} for i, k in enumerate([str(huge), huge])]
    joined = run(mixed, [{"t": 2, "id": k} for k in [str(huge), huge]], *base, "-k", "id")
    assert [r["price"] for r in joined] == [0, 1]
    file.write_text(stream([{"t": 1, "p": {"x": 1}}]))
    prefix = "" if engine[0] == "bin/recs" or "--ts" in engine else "recs-"
    chain = [*engine, "chain", prefix + "asofjoin", "--time", "t", "-f", "p", file,
             "|", prefix + "xform", "{{p/x}}++"]
    result = subprocess.run(chain, input=stream([{"t": 1}, {"t": 2}]), text=True, capture_output=True,
                            env=dict(os.environ, RECS_RUNTIME=str(Path.cwd())), timeout=30)
    assert result.returncode == 0 and [json.loads(line)["p"]["x"] for line in result.stdout.splitlines()] == [2, 2], result
    # A second existing observation file is an error, including when the
    # join follows another stage. Never discard it as an unused input.
    duplicate = [*engine, "chain", prefix + "grep", "1", "|", prefix + "asofjoin",
                 "--time", "t", "-f", "p", file, file]
    result = subprocess.run(duplicate, input=b'{"t":1}\n', capture_output=True,
                            env=dict(os.environ, RECS_RUNTIME=str(Path.cwd())), timeout=30)
    assert result.returncode, result
    file.write_text('{"t":1,"k":true\t,"p":"yes"}\n{"t":1,"k":false,"p":"no"}\n')
    chain = [*engine, "chain", prefix + "xform", "{{k}} = {{t}} > 1",
             "|", prefix + "asofjoin", "--time", "t", "-k", "k", "-f", "p", file]
    result = subprocess.run(chain, input=stream([{"t": 1}, {"t": 2}]), text=True, capture_output=True,
                            env=dict(os.environ, RECS_RUNTIME=str(Path.cwd())), timeout=30)
    assert result.returncode == 0 and [json.loads(line)["p"] for line in result.stdout.splitlines()] == ["no", "yes"], result
    result = subprocess.run([*engine, "chain", prefix + "grep", "1", "|", prefix + "asofjoin",
                             "--time", "t", "-k", "k", "-f", "p", file],
                            input=stream([{"t": 1, "k": ""}, {"t": 1, "k": "1"}, {"t": 1, "k": True}]),
                            text=True, capture_output=True, env=dict(os.environ, RECS_RUNTIME=str(Path.cwd())), timeout=30)
    assert result.returncode == 0 and [json.loads(line)["p"] for line in result.stdout.splitlines()] == [None, None, "yes"], result
    env = dict(os.environ, RECS_RUNTIME=str(Path.cwd()))
    if engine == [native]:
        # Numeric operations in a prior stage keep the original integer
        # valid as either the time or a group key.
        for key in ["t", "k"]:
            row = {"t": 1, "k": 1}
            row[key] = 1700000000123456
            file.write_text(stream([{**row, "p": 42}]))
            cmd = [native, "chain", "recs-xform", "{{s}}={{" + key + "}}/1000000", "|",
                   "recs-asofjoin", "--time", "t", "--by", "k", "-f", "p", file]
            result = subprocess.run(cmd, input=stream([row]), text=True, capture_output=True, timeout=30, env=env)
            assert result.returncode == 0, result
            event = json.loads(result.stdout)
            assert event["p"] == 42 and event[key] == row[key], result
        # A pre-snippet must not redirect the rest of the pipeline.
        pre = [native, "chain", "recs-xform", "--pre-snippet", "push_output({t=>0})", "1", "|"]
        for data, count in [(b"", 1), (b'{"t":1}\n', 2)]:
            csv = subprocess.run([*pre, "recs-tocsv", "-k", "t"], input=data,
                                 capture_output=True, env=env, timeout=30, check=True)
            assert csv.stdout.splitlines() == [b"t", b"0", b"1"][:count + 1], csv
            grouped = subprocess.run([*pre, "recs-collate", "-a", "n=count"], input=data,
                                     capture_output=True, env=env, timeout=30, check=True)
            assert json.loads(grouped.stdout) == {"n": count}, grouped
        file.write_text('{"t":1,"p":9}\n{"t":2,"p":10}\n')
        for shell in ([[], ["/bin/cat", "|"]] if os.name == "posix" else [[]]):
            cmd = [*engine, "chain", "recs-xform", "--pre-snippet", "push_output({t=>0})", "1",
                   "|", "recs-xform", "{{t}}+=1", "|", *shell, "recs-asofjoin",
                   "--time", "t", "-f", "p", file]
            for data, expected in [(b"", [{"t": 1, "p": 9}]),
                                   (b'{"t":1}\n', [{"t": 1, "p": 9}, {"t": 2, "p": 10}])]:
                result = subprocess.run(cmd, input=data, capture_output=True, env=env, timeout=30)
                assert result.returncode == 0 and [json.loads(line) for line in result.stdout.splitlines()] == expected, result
    if engine == [native] or engine[0] == "perl":
        # Fuzzy snippet bindings never rename concrete keys on either
        # side of an asofjoin, including its independently read file.
        file.write_text('{"t":1,"host":"b","p":9}\n')
        result = subprocess.run([*engine, "chain", "recs-grep", '{{host}} ne "a"', "|",
                                 "recs-asofjoin", "--time", "t", "--by", "host", "-f", "p", file],
                                input=b'{"t":1,"hostname":"a"}\n{"t":2,"hostname":"z","host":"b"}\n',
                                capture_output=True, env=env, timeout=30)
        assert result.returncode == 0 and json.loads(result.stdout)["p"] == 9, result
        file.write_text('{"ts":1,"p":9}\n')
        result = subprocess.run([*engine, "chain", "recs-xform", "{{x}}={{t}}", "|",
                                 "recs-asofjoin", "--time", "t", "-f", "p", file],
                                input=b'{"ts":1}\n', capture_output=True, env=env, timeout=30)
        assert result.returncode and not result.stdout, result
    result = subprocess.run([*engine, "asofjoin", file, *base], input=b"", env=env,
                            capture_output=True, timeout=30)
    assert result.returncode, result
    file.write_text(stream([{"t": 1, "price": 1}, {"t": 9}, {"t": 8}]))
    join = [prefix + "asofjoin", *base, file]
    events = stream([{"t": 1}, {"t": 2}])
    for steps in [[*join, "|", prefix + "collate", "-a", "count"],
                  [prefix + "xform", "{{a}}=1", "|", *join]]:
        result = subprocess.run([*engine, "chain", *steps], input=events, text=True,
                                capture_output=True, env=env, timeout=30)
        assert result.returncode and result.stderr, result
        if steps[0] == join[0]:
            assert not result.stdout, result
    file.write_text("")
    result = subprocess.run([*engine, "chain", prefix + "grep", "1", "|", *join],
                            input=b'{"t":2}\n{"t":1}\n', capture_output=True, env=env, timeout=30)
    assert result.returncode and result.stderr and json.loads(result.stdout)["t"] == 2, result
    if engine[0] == "bin/recs" and os.name == "posix":
        shell = """printf '%s\\n' '{"t":2}' '{"t":1}' '{"t":3}'"""
        result = subprocess.run([*engine, "chain", "generate", "--shell", shell, "|", *join],
                                input=b'{"q":1}\n', capture_output=True, env=env, timeout=30)
        assert result.returncode and b"Unsorted input" in result.stderr and json.loads(result.stdout)["t"] == 2, result
    for extra in [["--max-age", "-1"], ["--max-age", "NaN"], ["-f", "price"], ["-f", "__proto__"]]:
        run(obs, [], *base, *extra, fail=True)


for engine in engines:
    with tempfile.TemporaryDirectory() as directory:
        exercise(engine, Path(directory) / "observations")
    print("Passed", *engine)
