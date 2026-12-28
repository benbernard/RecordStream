"""Seeded CLI and malformed-input generator for native/diff.py.

Each case uses the same argument vector, bytes and file fixtures for all three
engines. Change --seed when exploring. Keep the default stable in CI.
"""

import json
import random


def records(rows):
    return b"".join(
        (json.dumps(r, separators=(",", ":")) + "\n").encode() for r in rows
    )


def cases(tmp, Case, seed):
    rng = random.Random(seed)
    rows = []
    for i in range(67):
        v = rng.randrange(-90, 100) / 4
        row = dict(
            id=i,
            g=rng.choice("abc"),
            v=v,
            tags=[i % 3, i % 4],
            info={"w": str(i % 4), "x": v},
            ready=bool(i % 3),
        )
        if i % 3:
            row["maybe"] = rng.choice([None, False, 0, "0", "00", "1e2", "a", v])
        rows.append(row)
    data = records(rows)
    other = tmp / "other.json"
    other.write_bytes(records([dict(g=g, other=i) for i, g in enumerate("aabc")]))
    for field in ("v", "maybe", "info/x", "tags/#0", "ready", "missing"):
        for op, threshold in [(">", rng.randrange(-4, 4)), ("eq", "'0'")]:
            expr = "{{" + field + "}} " + op + " " + str(threshold)
            flags = rng.choice([[], ["-v"], ["-A", "1"], ["-B", "2"], ["-C", "2"]])
            yield Case(f"predicate {field} {op}", ["grep", *flags, expr], data)
        yield Case(f"project {field}", ["eval", "{{" + field + "}}"], data)
        yield Case(
            f"numeric {field}", ["xform", "{{out}} = {{" + field + "}} + 1"], data
        )
    for args in [
        ["sort", "-k", "g,v=n,id=n"],
        ["sort", "-k", "info/x=n,id=n"],
        ["topn", "-k", "g", "-n", "2"],
        ["delta", "-k", "v"],
        ["flatten", "-k", "info"],
        ["decollate", "-d", "unarray,tags,tag"],
        ["collate", "-k", "g", "-a", "count", "-a", "sum,v", "-a", "avg,v"],
        ["collate", "-c", "keylru,g,2", "-a", "min,v", "-a", "max,v"],
        ["collate", "-C", "window(3)", "-a", "sum,v"],
        ["collate", "-K", "bucket=val('g')", "-A", "total=sum(v)"],
        ["collate", "-k", "g", "-a", "array,v", "-a", "firstrec", "-a", "lastrec"],
        ["join", "g", "g", str(other)],
        ["multiplex", "-k", "g", "recs-collate", "-a", "count"],
        ["chain", "recs-grep", "{{v}}>0", "|", "recs-sort", "-k", "id=n"],
        [
            "chain",
            "recs-collate",
            "-k",
            "g",
            "-a",
            "count",
            "|",
            "recs-totable",
            "-k",
            "g,count",
        ],
        ["tocsv", "-k", "id,g,maybe,info/x,tags/#1"],
        ["totable", "-k", "id,g,maybe,v"],
        ["toptable", "-x", "g", "-y", "id", "-v", "v"],
    ]:
        yield Case(
            "records " + " ".join(args).replace(str(other), "lookup"), args, data
        )
    for cmd, code in [
        ("grep", "{{v}} > 0"),
        ("xform", "{{n}} = {{v}} + 2"),
        ("eval", "{{info/x}}"),
        ("annotate", "{{n}} = {{v}} + 1"),
    ]:
        source = tmp / (cmd + " expr.pl")
        source.write_text(code + "\n")
        flags = ["-k", "g"] if cmd == "annotate" else []
        yield Case("code file " + cmd, [cmd, *flags, "-E", str(source)], data)
    # The Perl annotation recorder returns a copy of the source scalar.
    # Reading an operand must leave the original field untouched, even when
    # the key is new. A key lookup, in contrast, can create a missing field.
    for group in ["g", "nested/id", "!^g!", "@nest"]:
        nested = group != "@nest"
        objects = [
            {"g": "a", "nested": {"id": 1} if nested else "x", "v": 12.0},
            {"g": "b", "nested": {"id": 2} if nested else "y", "v": "13"},
            {"g": "a", "nested": {"id": 1} if nested else "x", "v": 14.0},
            {"v": 0.5},
            {"g": "c"},
        ]
        yield Case(
            f"annotate read-only operand {group}",
            ["annotate", "-k", group, "{{answer}} = {{v}} + 1"],
            records(objects),
        )
    for n, bad in enumerate(
        [
            b"",
            b" ",
            b"[]",
            b"null",
            b"true",
            b"false",
            b'""',
            b"42",
            b"hi",
            b'{"x":1,"\\u0078":2}',
            b'{"x":1,"x":null}',
            b'{"x":"abc',
            b'{"x":',
            b'{"x":[1,',
            b"{",
            b'{"',
            b'{"x" ',
            b'{"x":1',
            b'{"x":t',
            b'{"x":00}',
            b'{"x":1.}',
            b'{"x":.1}',
            b'{"x":NaN}',
            b'{"x":Infinity}',
            b'{"x":1e900}',
            b'{"x":1,}',
            b'{"x":[1,]}',
            b'{"x":]}',
            b'{"x": }',
            b'{"x":[]}!',
            b'{"x":[]}{}',
            b'{"x":"\\q"}',
            b'{"x":"\\uD800"}',
            b'{"x":"\\uDC00"}',
            b'{"x":"a\tb"}',
            b'{"x":1}\r',
        ]
    ):
        yield Case(
            "grammar " + ("top-level array" if bad == b"[]" else str(n)),
            ["grep", "1"],
            b'{"a":1}\r\n' + bad + b'\n{"z":0}\n',
        )
    for args in [
        ["sort", "-k", "id=n"],
        ["collate", "-i", "-a", "count"],
        ["grep", "1"],
        ["xform", "{{n}} = {{id}}"],
        ["totable", "-k", "id"],
    ]:
        for bad in [b'{"id":', b'{"id":1,"id":2}']:
            yield Case(
                f"prefix {args[0]} {bad!r}", args, records(rows[:7]) + bad + b"\n"
            )


def keys(Case):
    """Cross path selectors with incompatible containers and sparse inputs."""
    nested = records(
        [
            dict(
                a={"b": 1, "b2": 3}, c=[{"k": 7}, 4], host="b", month=2, tag=True, v=1.5
            ),
            dict(
                a={"b": 2, "b2": 4},
                c=[{"k": 8}, 5],
                host="a",
                month=2,
                tag=False,
                v=1.7,
            ),
        ]
    )
    for spec in [
        "!.*!s",
        "!.*!s!d=2",
        "!.*!s!d=3",
        "!.*!s!rr",
        "!.*!f!s",
        "!^a/!f!s",
        "!^c/!f!s",
        "@hos,@mon",
        "a/b,c/#0/k",
        "!^a!f!s!d=2",
        "!^h!s",
        "!^(?=h)!s",
    ]:
        for cmd in ("tocsv", "totable", "collate"):
            args = [cmd, "-k", spec]
            if cmd == "collate":
                args.extend(["-a", "count"])
            yield Case(f"key group {cmd} {spec}", args, nested)
    for spec in (
        "a/b",
        "a/#0",
        "a/#0/b",
        "a/0",
        "a/#1",
        "a/#-1",
        "a/#42",
        "a/c/d",
        "a/b/c",
    ):
        for value in (None, True, 1, 1.5, "x", {}, [], [{"b": 1}], {"b": 1}):
            yield Case(
                f"key {spec} in {value!r}",
                ["xform", "{{dest}} = {{" + spec + "}}"],
                records([dict(a=value)]),
            )
