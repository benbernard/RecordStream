"""Reproduce the independent review findings through all three CLIs."""

import json
import shlex


def records(*values):
    return b"".join(
        json.dumps(v, separators=(",", ":")).encode() + b"\n" for v in values
    )


def cases(tmp, Case):
    data = records({"v": 0}, {"v": 2, "name": "x"}, {"v": 5})
    yield Case(
        "chain after filter",
        ["chain", "recs-grep", "{{v}} > 1", "|", "recs-xform", '{{nam}} = "Z"'],
        data,
    )
    yield Case(
        "chain after assignment",
        ["chain", "recs-xform", "{{alpha}} = {{v}}", "|", "recs-grep", "{{alp}} == 2"],
        data,
    )
    # Make the first survivor fall on either side of the first MiB. This
    # checks binding across multiple read buffers on the stdin path.
    wide = records({"v": 0, "data": "a" * 2048})
    accepted = records({"v": 2, "name": "x"}, {"v": 3, "name": "y"})
    for count in (500, 520):
        yield Case(
            f"first surviving row after {count} rejected rows",
            ["chain", "recs-grep", "{{v}} > 1", "|", "recs-xform", '{{nam}} = "Z"'],
            wide * count + accepted + wide * 530,
        )
    paths = [tmp / "first fuzzy input", tmp / "second fuzzy input"]
    paths[0].write_bytes(records({"other": 1}, {"name": "p"}))
    paths[1].write_bytes(records({"name": "x", "v": 1}, {"name": "y", "v": 2}))
    yield Case("multi-file fuzzy eval", ["eval", "{{nam}}", *map(str, paths)])
    for code in [
        "{{v}} > 1 && {{v}} < 3",
        "{{v}} == 2 || {{v}} == 0",
        "defined({{v}})",
        "{{v}} > 1 && 7",
        "1 < {{v}} < 2",
        "{{v}} == 5 == 1",
        "int(9007199254740993)",
        "9223372036854775807 % 10.5",
        "{{v}} > 2 and 1",
        'substr("abc",7)',
        "{{first-name}}",
    ]:
        yield Case("assign " + code, ["xform", "{{ok}} = " + code], data)
    for code in [
        "-1",
        "-7 % 3",
        "1/0",
        "exit 3",
        "my $ =",
        "{{v}} > 2 and 1",
        "not {{v}}",
        'lc "A" eq "a"',
        '$r->{"v"} > 1',
    ]:
        yield Case("eval " + code, ["eval", code], data)
    yield Case("negative grep", ["grep", "-1"], data)
    yield Case("trailing slash", ["xform", "{{value/}} = 7"], data)
    yield Case(
        "two line counters",
        ["substream", "-b", "$line == 2", "-e", "$line == 4"],
        data + data,
    )
    for cmd in [["/bin/grep", "nomatch"], ["/bin/sh", "-c", "/bin/cat; exit 1"]]:
        yield Case(
            "external status " + cmd[0],
            ["chain", "recs-grep", "1", "|", *cmd, "|", "recs-collate", "-a", "count"],
            data,
        )
    yield Case(
        "chain invalid JSON",
        ["chain", "recs-grep", "1", "|", "recs-sort", "-k", "v"],
        b'{"v":1}\n{\n',
    )
    yield Case(
        "chain assert",
        ["chain", "recs-assert", "{{v}}", "|", "recs-sort", "-k", "v"],
        data,
    )
    strings = records(
        *({"s": x} for x in ["a", "ab", "b", "foo\n", "\v", "\n", "x\n\ny", "a]", "~"])
    )
    for pattern in [
        r"/^\w+$/",
        "/^$/m",
        r"/^\s*$/m",
        r"/\v/",
        "/[[a]b]/",
        "/[a~~b]/",
        "m/ a /x",
    ]:
        yield Case("Perl regex " + pattern, ["grep", "{{s}} =~ " + pattern], strings)
    obj = records(
        {
            "n": {"a": 1, "b": 2, "l": [2, 3]},
            "k": 5,
            "a-b": 1,
            "c d": "g",
            "e.f": 2,
            "x": 0,
        }
    )
    for command in [
        "toprettyprint -k n/a",
        "toprettyprint -k @k",
        "toprettyprint -k !^k!",
        "toprettyprint -k a-b",
        "flatten --deep n/l",
        "flatten -1 @n",
        "flatten -1 !^[nx]$!",
        "flatten -1 e.f",
        "flatten --separator / -k n",
        "stream2table -f n/a",
        "stream2table -f 'c d'",
        "tocsv -k k,x,k",
        "tognuplot --dump -k n/a,n/b",
        "tognuplot --dump -k 'c d,e.f'",
    ]:
        yield Case("keyspec " + command, shlex.split(command), obj)
    for command in [
        'fromre -k n/a,b "(.*) (.*)"',
        'fromre -k first-name "(.*)"',
        'frommultire --re "n/a,b=(.*) (.*)"',
        "frommultire --re first-name=(.*)",
        "fromsplit -d ' ' -k n/a,@b",
    ]:
        yield Case("capture " + command, shlex.split(command), b"q 2\n")
    for command in [
        "sort -k a/b",
        "tocsv -k a/b",
        "topn -k a/b -n 1",
        "collate -k a/b -a count",
        "tocsv -k a/b,v",
    ]:
        for n, sample in enumerate(
            [
                [{"a": 5}],
                [{"a": 5}, {"a": 7}],
                [{"v": 1}, {"a": {"b": 2}, "v": 2}],
                [{"a": {}}, {"a": {"b": 2}}],
                [{}, {}],
            ]
        ):
            yield Case(f"path {n} {command}", shlex.split(command), records(*sample))
    for command in [
        "decollate -d unarray,v,z",
        "sort -k missing",
        "topn -k missing",
        "collate -a count,v",
        "collate -a sum,missing",
        "tocsv -k missing",
    ]:
        yield Case("singleton " + command, shlex.split(command), records({"v": 5}))
    yield Case(
        "TS count extra argument",
        ["collate", "-a", "result=count,x"],
        data,
        "ts",
        namespace=True,
    )
    db = tmp / "join missing"
    db.write_bytes(records({"name": "x", "d": 1}))
    for left, right in [
        ("missing", "missing"),
        ("left", "right"),
        ("a/b", "nested/key"),
    ]:
        yield Case("join inner " + left, ["join", left, right, str(db)], data)
    for key in ["missing", "a/b", "a/#1", "@nam"]:
        yield Case(
            "join " + key,
            ["join", "--outer", key, key, str(db)],
            records({"name": "z", "i": 3}),
        )
    for command in [
        "collate -a records -a sum,missing",
        "collate -a records -k missing -a count",
        "collate -a records -a sum,x/a",
        "collate --nobucket -a sum,missing",
    ]:
        yield Case("retained " + command, shlex.split(command), data)
    yield Case("unfinished last array", ["fromjsonarray"], b'[{"a":1},')
    yield Case("CSV DEL", ["tocsv", "-k", "s"], records({"s": "A\x7fB"}))
    original = b'{"v":1.0,"a":[-0.0,1e18],"nested":{"v":1.50}}\n'
    yield Case(
        "JS integer remains numeric",
        ["xform", "--lang", "js", "r.q=1"],
        b'{"v":18446744073709551615}\n',
        "ts",
    )
    for code in ['r["z"]=1', 'r["z"]=1;emit(r)']:
        yield Case(
            "Python output " + code, ["xform", "--lang", "py", code], b"{}\n" * 65, "ts"
        )
    yield Case("worker numbers", ["xform", "my $n=1; $r->{q}=$n; 1"], original * 100)
    yield Case("worker order", ["xform", "$r->{index}=++$i; 1"], data * 89)
    yield Case("worker early exit", ["eval", "exit 3 if $line == 12; $line"], data * 20)
    yield Case("worker predicate", ["grep", "do { {{v}} > 1 }"], data * 67)
    yield Case("nested overflow", ["toprettyprint"], b'{"a":{"b":1e400}}\n')
    yield Case("worker overflow", ["xform", "my $n=1; $r->{q}=$n; 1"], b'{"v":1e400}\n')
