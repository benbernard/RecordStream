"""Require one real group, and compare every output byte with ordinary pipes."""

from pathlib import Path
import os
import shlex
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "bench"))
from collapse import measure

binary = str(
    Path(
        sys.argv[1]
        if len(sys.argv) > 1
        else "native/target/release/recs" + (".exe" if os.name == "nt" else "")
    ).resolve()
)
sample = b'{"id":1,"team":"x","value":3}\n{"id":2,"team":"x","value":5}\n'


def cases(ref):
    fast = ["grep", "--lang", "fast", "{{id}} > 0"]
    yield b'{"id":1,"z":-0,"a":1.000e3,"n":18446744073709551617}\n', [fast, fast, fast]
    yield sample, [["chain", "recs-sort", "-k", "id", "|", "recs-delta", "-k", "value"], ["grep", "1"]]

    csv1, csv2 = ref.parent / "a.csv", ref.parent / "b.csv"
    csv1.write_bytes(b'\xef\xbb\xbfid;name\n1;"A\nB"\n2;C\n')
    csv2.write_bytes(b'name;id\nD;3\n')
    yield b"", [["fromcsv", "--header", "--fk", "src", "-d", ";", str(csv1), str(csv2)], ["grep", "1"]]
    yield b"", [["fromsplit", "--header", "-d", ";", str(csv2), str(csv2)], ["grep", "1"]]
    log = ref.parent / "server.log"
    log.write_bytes(b"u=one\nu=two\n")
    yield b"", [["fromre", "--key", "user", "^u=(.*)$", str(log)], ["grep", "1"]]
    yield b"", [["frommultire", "--re", "user=^u=(.*)$", str(log)], ["grep", "1"]]
    yield b"", [["fromkv", "--fk", "file", str(log)], ["grep", "1"]]
    yield b"", [["grep", "1", str(ref)], ["xform", "{{ok}}=1"]]
    yield b"", [["xform", "{{ok}}=1", str(ref)], ["grep", "{{ok}}"]]
    for child in [["recs-sort", "-k", "value=-n"],
                  ["recs-grep", "{{value}}>0"], ["recs-xform", "{{new}}={{id}}/3"]]:
        yield sample, [["multiplex", "-k", "team", *child], ["grep", "1"]]
        yield sample, [["grep", "1"], ["multiplex", "-k", "team", *child]]

    unsorted = b'{"z":1,"a":2,"obj":{"z":1,"a":2},"d":1e-7}\n\n{"b":3,"a":4}\n'
    yield unsorted, [["expandjson"], ["tojsonarray"]]
    yield unsorted, [["expandjson"], ["expandjson"]]
    yield unsorted, [["expandjson"], ["expandjson"], ["tojsonarray"]]
    date = b'{"z":1,"a":9007199254740993,"d":20241231.0}\n'
    dates = [["expandjson"], ["parsedate", "-k", "d", "-f", "%Y%m%d"]]
    yield date, dates
    yield date, dates + [["tojsonarray"]]
    for op in [
        "parsedate -k value --epoch",
        "expandjson -k team",
        "chain recs-grep 1 | recs-xform {{q}}={{id}}+1",
        "delta --key=value",
        "normalizetime --epoch -k value -n 3",
        "topn -k team -n 1",
        "substream -b '{{id}} == 1'",
        "stream2table --field team",
        "assert '{{id}}'",
        "annotate -k team '{{n}} = {{value}} + 1'",
        "validate --schema id:int --errors-key issues",
        "toptable -x team -y id -v value --recs",
        "collate -k team -a ct",
        "sort -k value=n",
    ]:
        yield (
            sample,
            [
                ["grep", "1"],
                shlex.split(op),
                ["sort", "-k", "team"] if op.startswith("collate") else ["grep", "1"],
            ],
        )
    for op in [
        "tochart -k id --dump-spec",
        "tognuplot -k id --dump-to-screen",
        "tojsonarray",
        "tocsv -k id,value",
        "totable -k id,value",
        "toprettyprint",
        "tohtml -k id,team",
        "toptable -x team -y id -v value",
        "eval '$line'",
    ]:
        yield sample, [["delta", "-k", "value"], shlex.split(op)]
    for op, data in [
        ("fromcsv --header", b'id,name\n1,"two\nlines"\n'),
        ("fromsplit --header -d : --strict", b"a:b\n1:2\n"),
        ("fromfixed --fields id:3,qty:3:int", b"007042\n"),
        ("fromkv", b"name=sample\n"),
        ("fromre --key name,age '^(.*):([0-9]+)$'", b"hello:12\n"),
        ("flatten --deep x", b'{"x":{"a":1}}\n'),
        ("decollate -d unarray,x,a", b'{"x":[1,2,3]}\n'),
    ]:
        yield data, [shlex.split(op), ["grep", "1"]]
    yield (
        sample,
        [["asofjoin", "--time", "id", "--field", "price", str(ref)], ["grep", "1"]],
    )
    yield sample, [["join", "id", "id", str(ref)], ["grep", "1"]]


with tempfile.TemporaryDirectory() as tmp:
    src, dst, ref = (Path(tmp) / s for s in ("in", "out", "ref"))
    ref.write_bytes(b'{"id":1,"price":2}\n{"id":2,"price":4}\n')
    for data, ops in cases(ref):
        src.write_bytes(data)
        measure(binary, ops, [], "plain", src, dst)
        expected = dst.read_bytes()
        for _ in range(6):
            _, _, trace = measure(binary, ops, [], "auto", src, dst)
            assert dst.read_bytes() == expected, (ops, expected, dst.read_bytes())
            if trace == (len(ops), 1):
                break
        else:
            raise AssertionError((ops, trace))
        print("joined", ops)

    import sqlite3
    from zipfile import ZipFile

    archive = Path(tmp) / "rows.zip"
    with ZipFile(archive, "w") as z:
        z.writestr("rows.jsonl", sample)
    db = Path(tmp) / "source.sqlite"
    with sqlite3.connect(db) as conn:
        conn.execute("create table recs (id integer)")
        conn.execute("insert into recs values (12)")
    conn.close()
    for op, data in [
        (["fromarchive", str(archive)], b""),
        (["fromdb", str(db)], b""),
        (["fromjsonarray"], b'[{"x":1},{"x":2}] [{"x":3},'),
        (["fromxml", "--element", "i"], b"<rows><i><q>hello</q></i></rows>"),
    ]:
        src.write_bytes(data)
        ops = [op, ["grep", "1"]]
        measure(binary, ops, [], "plain", src, dst)
        expected = dst.read_bytes()
        for _ in range(6):
            _, _, trace = measure(binary, ops, [], "auto", src, dst)
            assert expected and dst.read_bytes() == expected, (
                ops,
                expected,
                dst.read_bytes(),
            )
            if trace == (2, 1):
                break
        else:
            raise AssertionError((ops, trace))
        print("joined", ops)

    src.write_bytes(sample)
    for op in [
        ["tofiles", "--by", "id"],
        ["tojsonl"],
        ["toindex", "-k", "id"],
        ["todb"],
    ]:
        for n in range(7):
            root = Path(tmp) / (op[0] + str(n) + ".sqlite")
            ops = [["grep", "1"], [*op, str(root)]]
            _, _, trace = measure(binary, ops, [], "auto" if n else "plain", src, dst)
            if root.is_dir():
                content = {p.name: p.read_bytes() for p in root.iterdir()}
            else:
                with sqlite3.connect(root) as conn:
                    content = list(conn.iterdump())
                conn.close()
            if not n:
                expected = content
            assert expected and content == expected, (op, content, expected)
            if trace == (2, 1):
                break
        else:
            raise AssertionError((ops, trace))
        print("joined", ops)

    src.write_bytes(b'{"n":1.25,"id":2,"ok":true,"s":"x"}\n{"n":null,"ok":false}\n')
    for command in ("toarrow", "toparquet"):
        for n in range(7):
            target = Path(tmp) / (command + str(n))
            ops = [["grep", "1"], [command, "--batch-rows", "1", str(target)]]
            _, _, trace = measure(binary, ops, [], "auto" if n else "plain", src, dst)
            if not n:
                expected = target.read_bytes()
            assert expected and target.read_bytes() == expected, (command, n)
            if trace == (2, 1):
                break
        else:
            raise AssertionError((ops, trace))
        print("joined", ops)

        ops = [["from" + command[2:], str(target)], ["grep", "1"]]
        measure(binary, ops, [], "plain", src, dst)
        expected = dst.read_bytes()
        for _ in range(6):
            _, _, trace = measure(binary, ops, [], "auto", src, dst)
            assert expected and dst.read_bytes() == expected
            if trace == (2, 1):
                break
        else:
            raise AssertionError((ops, trace))
        print("joined", ops)

    src.write_bytes(sample)
    parts = Path(tmp) / "parts"
    import subprocess
    with src.open("rb") as f:
        subprocess.run([binary, "toparquet", "--partition", "id", "--replace-partitions", str(parts)],
                       stdin=f, check=True)
    for ops in [
        [["fromparquet", str(parts)], ["grep", "1"]],
        [["fromparquet", "-k", "team", "--where", "id > 1", str(parts)], ["grep", "1"]],
        [["fromarrow", "--stream"], ["grep", "1"]],
    ]:
        if ops[0][0] == "fromarrow":
            src.write_bytes(subprocess.check_output([binary, "toarrow", "--stream"], input=sample))
        measure(binary, ops, [], "plain", src, dst)
        expected = dst.read_bytes()
        for _ in range(6):
            _, _, trace = measure(binary, ops, [], "auto", src, dst)
            assert expected and dst.read_bytes() == expected, ops
            if trace == (2, 1):
                break
        else:
            raise AssertionError((ops, trace))
        print("joined", ops)

    # Order-sensitive consumers must retain the exact public input.
    src.write_bytes(subprocess.check_output(
        [binary, "toarrow", "--stream"], input=b'{"z":1,"a":2}\n'
    ))
    for consumer in [["tojsonl"], ["toindex", "-k", "z"], ["toarrow"], ["toparquet"]]:
        for mode in ("plain", "auto"):
            target = Path(tmp) / ("order-" + consumer[0] + mode)
            ops = [["fromarrow", "--stream"], [*consumer, str(target)]]
            _, _, trace = measure(binary, ops, [], mode, src, dst)
            assert trace == (0, 0), ops
            if target.is_dir():
                result = {p.name: p.read_bytes() for p in target.iterdir()}
            elif consumer[0] == "toindex":
                with sqlite3.connect(target) as conn:
                    result = list(conn.iterdump())
                conn.close()
            else:
                result = target.read_bytes()
            if mode == "plain":
                expected = result
            assert expected and result == expected, ops

    for consumer in [["expandjson"], ["tojsonarray"]]:
        ops = [["fromarrow", "--stream"], consumer]
        measure(binary, ops, [], "plain", src, dst)
        expected = dst.read_bytes()
        _, _, trace = measure(binary, ops, [], "auto", src, dst)
        assert expected and expected == dst.read_bytes() and trace == (0, 0), ops
    src.write_bytes(sample)
    ops = [["multiplex", "-k", "team", "recs-collate", "-a", "ct"], ["grep", "1"]]
    measure(binary, ops, [], "plain", src, dst)
    expected = dst.read_bytes()
    _, _, trace = measure(binary, ops, [], "auto", src, dst)
    assert expected and expected == dst.read_bytes() and trace == (0, 0), ops
