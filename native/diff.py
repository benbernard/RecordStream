#!/usr/bin/env python3
"""Compare real CLI processes. Run from the checkout root after building both binaries."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import dataclasses
from dataclasses import dataclass
from decimal import Decimal, InvalidOperation
import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import sqlite3
import subprocess as sp
import tempfile
import time

PERL = ["perl", "perl/recs"]
TS = ["bin/recs"]
NATIVE = [os.getenv("RECS_NATIVE", "native/target/release/recs")]
NATIVE_ENV = {}
# Native help pages end with the -j note, which Perl and TypeScript lack.
# native/tests/threads.py checks that every page carries it.
JOBS_HELP = b"""
Native recs:
   -j N, --jobs N   Use at most N threads. The default is every CPU this
                    process may use. -j 1 runs on a single thread. The
                    output is the same for every N.
"""
OPTIONAL = {"fromps", "fromdb", "fromapache", "fromatomfeed", "frommongo", "fromtcpdump",
            "fromxferlog", "fromxml", "todb", "togdgraph"}


@dataclass
class Case:
    name: str
    args: list
    data: bytes = b""
    reference: str = "perl"
    expected: tuple | None = None
    backend: str = "rust"
    artifact: Path | None = None
    group: str = "data"
    namespace: bool = False
    timezone: str | None = None


def invoke(cmd, case, *, capture=None, control=None):
    if case.artifact:
        case.artifact.unlink(missing_ok=True)
    env = NATIVE_ENV if cmd == NATIVE else None
    if cmd != NATIVE and case.args and case.args[0] in {"fromarrow","toarrow","fromparquet","toparquet"}:
        env = dict(os.environ, RECS_NATIVE=str(Path(NATIVE[0]).resolve()))
        env.pop("RECS_TRACE_BACKEND", None)
    prefix = ["--ts"] if cmd == NATIVE and case.namespace else []
    if control:
        env = dict(env, PATH=str(control.parent))
    if case.timezone:
        env = dict(os.environ if env is None else env, TZ=case.timezone)
    result = sp.run(([str(control)] if control else cmd) + prefix + case.args,
                    input=case.data, capture_output=True, timeout=25,
                    env=env)
    data = result.stdout
    if not case.args and cmd in [PERL,NATIVE]:
        assert result.stderr.removeprefix(b"recs-backend=rust\n") == Path("native/usage.txt").read_bytes()
    if case.artifact:
        if not case.artifact.exists():
            assert cmd == TS or (cmd == PERL and case.reference == "ts"), case.name
            data += b"missing output"
        elif case.args[0] == "toindex":
            with sqlite3.connect(case.artifact) as db:
                data += repr(db.execute("select kind,key,record from records order by kind,key").fetchall()).encode()
        elif case.args[0] in ("toarrow", "toparquet"):
            data += case.artifact.read_bytes()
        elif case.args[0] == "todb" or (case.args[0] == "chain" and "recs-todb" in case.args):
            with sqlite3.connect(case.artifact) as db:
                if case.name.startswith("SQLite late"):
                    cursor = db.execute("select name from sqlite_master where type='table' order by name")
                else:
                    cursor = db.execute("select * from sample order by id")
                if case.name == "SQLite insert inferred columns":
                    # Perl's inferred column order follows its randomized hash.
                    # Compare named values, preserving row order.
                    names = [d[0] for d in cursor.description]
                    data += repr([sorted(zip(names,row)) for row in cursor]).encode()
                else:
                    data += repr(cursor.fetchall()).encode()
        else:
            data += case.artifact.read_bytes()
            assert cmd == TS or b"PNG" in data or b"<svg" in data, case.name
    if case.name == "Linux process projection":
        # Compare a stable parent process, not the changing set of live children.
        data = b"".join(line for line in data.splitlines(True) if json.loads(line).get("pid") == os.getpid())
        assert data or cmd == TS, case.name
    if capture is not None:
        # Keep the complete diagnostic, including case, line numbers and
        # traces. Only the cross-language checks use categories below.
        capture.append((data, result.stderr, result.returncode))
    message = result.stderr.lower()
    if cmd == NATIVE:
        # The control has this trailer too. Only the cross-language
        # comparison needs it removed.
        data = data.removesuffix(JOBS_HELP)
        marks = re.findall(rb"^recs-backend=(rust|perl|ts|mongo)\n", message, re.M)
        assert marks and set(marks)=={b"rust"}, f"unexpected engine trace for {case.name}: {marks}"
        case.backend = marks[-1].decode()
        snippets = re.findall(rb"^recs-snippet=(perl|python3|node)\n", message, re.M)
        if snippets:
            case.backend += "+snippet-" + snippets[-1].decode()
            message = re.sub(rb"^recs-snippet=(perl|python3|node)\n", b"", message, flags=re.M)
        message = re.sub(rb"^recs-backend=(rust|perl|ts|mongo)\n", b"", message, flags=re.M)
    status = result.returncode
    if cmd == PERL and status == 0:
        from tests import rules
        if rules.unreadable(message):
            # A command that could not read one of its inputs ends with 1.
            status = 1
    return data, category(message), status


def category(message):
    """The kind of diagnostic a lower-cased message is."""
    if not message:
        return "silent"
    for pattern, label in [(b"not a recs command|unknown command", "command"),
                           (b"missing module|can.t locate", "dependency"),
                           (b"unknown option|unrecognized option", "option"),
                           (b"json|malformed|unexpected end", "format"),
                           (b"uninitialized|warning", "warning")]:
        if re.search(pattern, message):
            return label
    return "diagnostic"


def help_cases():
    inventory = sp.check_output(PERL + [str(Path("native/help.pl").resolve()), "inventory"]).decode()
    options = {row.split()[0]: set(row.split()[1:]) for row in inventory.splitlines()}
    for flag in ["--help", "-h", "--version", "-l", "--list-commands"]:
        yield Case("global " + flag, [flag])
    yield Case("help", ["help"])
    for cmd, flags in options.items():
        if not flags:
            yield Case(cmd, [cmd])
        for flag in sorted(flags | {"--help"}):
            yield Case(f"{cmd} {flag}", [cmd, flag])
        yield Case(f"help {cmd}", ["help", cmd])
    for cmd, kind in [("collate", "aggregator"), ("collate", "clumper"),
                      ("multiplex", "clumper"), ("decollate", "deaggregator")]:
        args = [cmd, "--list-" + kind + "s"]
        yield Case(" ".join(args), args)
        listing, _, _ = invoke(PERL, Case("", args))
        assert listing, args
        for row in listing.decode().splitlines():
            for name in row.split(":")[0].split(", "):
                args = [cmd, "--show-" + kind, name]
                yield Case(" ".join(args), args)
    yield Case("collate --list", ["collate", "--list"])
    # TS-only flags are additions. The explicit --ts namespace retains both
    # the JS examples and TypeScript's distinct formatting for common flags.
    for path in sorted(Path("src/operations").glob("*/*.ts")):
        cmd = path.stem
        body = path.read_text()
        if "export const documentation" not in body:
            continue
        topics = re.findall(r'(?:useHelpType|addCustomHelpType)\(\s*"([^"]+)"', body)
        flags = {"--help"} | {"--help-" + t for t in topics}
        if topics:
            flags.add("--help-all")
        for flag in sorted(flags - options.get(cmd, set())):
            yield Case(f"ts {cmd} {flag}", [cmd, flag], reference="ts")
        if cmd not in options:
            yield Case(f"ts help {cmd}", ["help", cmd], reference="ts")
    for args in [["help"], ["story"], ["examples"], ["help","grep"], ["grep","--help-snippet"],
                 ["collate","--help-aggregators"]]:
        yield Case("--ts "+" ".join(args), args, reference="ts", namespace=True)
    # -V is the native version, the same as --version (tests/hunt.py).
    for flag in ["--list", "list"]:
        yield Case("ts " + flag, [flag], reference="ts")
    yield Case("--ts -V", ["-V"], reference="ts", namespace=True)


def data_cases(tmp):
    # The Perl and TS entry points share the native file codec.
    source = tmp / "sample.arrow"
    records = b'{"id":7,"ms":1.5}\n'
    sp.run(NATIVE + ["toarrow", "--replace", str(source)], input=records, check=True)
    yield Case("read arrow projection", ["fromarrow", "-k", "id", str(source)])
    yield Case("write arrow", ["toarrow", "--replace", str(tmp / "out.arrow")],
               records, artifact=tmp / "out.arrow")
    source = tmp / "sample.parquet"
    records = b'{"id":7,"ms":1.5}\n'
    sp.run(NATIVE + ["toparquet", "--replace", str(source)], input=records, check=True)
    yield Case("read parquet projection", ["fromparquet", "-k", "id", str(source)])
    yield Case("write parquet", ["toparquet", "--replace", str(tmp / "out.parquet")],
               records, artifact=tmp / "out.parquet")
    from tests.paths import cases as path_cases
    yield from path_cases(tmp,Case)
    from tests.extensions import cases as extension_cases
    yield from extension_cases(tmp, Case)
    from tests.generated_values import cases
    for args, data in cases():
        yield Case("generated " + " ".join(args), args, data)
    from tests.arithmetic import cases as arithmetic_cases
    yield from arithmetic_cases(Case)
    yield Case("rotated JSONL batch", ["tojsonl", "--rows", "1", "--batch-id", "retry", str(tmp / "shards")], b'{"id":1}\n{"id":2}\n')
    yield Case("dedup forced spill", ["collate", "--no-bucket", "-c", "dedup,id,memory=0"],
               b'{"id":1}\n{"id":2}\n{"id":1}\n')
    yield Case("route by key", ["tofiles", "--by", "id", str(tmp / "output-files")], b'{"id":1}\n{"id":2}\n')
    yield Case("collect schema issues", ["validate", "--schema", "id:int", "--errors-key", "issues"], b'{"id":1}\n{"id":"2"}\n')
    yield Case("session equality", ["collate", "-c", "session,t,5", "-a", "n=count"],
               b'{"t":1}\n{"t":6}\n{"t":12}\n')
    prices = tmp / "prices.jsonl"
    prices.write_bytes(b'{"t":1,"price":4}\n')
    yield Case("asofjoin match", ["asofjoin", "--time", "t", "--field", "price", str(prices)], b'{"t":1}\n')
    import zipfile
    archive = tmp / "events.zip"
    with zipfile.ZipFile(archive, "w") as z:
        z.writestr("events.jsonl", '{"t":1}\n')
    yield Case("archive member", ["fromarchive", "--name-key", "file", str(archive)], b'')
    db = tmp / "lookup.jsonl"
    db.write_text('{"team":"a","label":"A"}\n{"team":"a","label":"B"}\n')
    data = b'{"id":2,"team":"a","value":5}\n{"id":1,"team":"b","value":0}\n{"id":3,"team":"a","value":2}\n'
    for cmd in ("collate", "multiplex"):
        for expr in ("window(2)", "key('team')", "keylru('team',val('team'),2)"):
            args = [cmd, "-C", expr]
            if cmd == "multiplex":
                args.append("recs-collate")
            yield Case(cmd + " typed " + expr, [*args, "-a", "count"], data)
    path = tmp / "input with spaces"
    path.write_bytes(data)
    # Adapted from perl/tests/RecordStream/Operation/grep.t and
    # tests/operations/transform/grep.test.ts.
    for expr in ["array(rec)", "array(record)", "array('rec')", "array(valuation(x))",
                 "array(type_valuation(rec))", "type_agg(sum(x))", "array(type_scalar(x))",
                 "array(sum(x))", "array(firstrec)", "array(valuation(rec))"]:
        yield Case("domain " + expr, ["collate","-A","r="+expr], b'{"x":2,"rec":1}\n')
    perl_rows = b"".join(('{"foo":%d,"zoo":"biz%d"}\n' % (i, i)).encode() for i in range(1, 6))
    for flag in [[], ["-v"], ["-A", "1"], ["-B", "1"], ["-C", "1"]]:
        yield Case("Perl grep " + " ".join(flag), ["grep", *flag, "$r->{foo} > 2"], perl_rows)
    for flag in [[], ["-v"]]:
        yield Case("TS grep " + " ".join(flag), ["grep", *flag, "{{x}} > 2"],
                   b'{"x":1}\n{"x":3}\n{"x":5}\n')
    # Command documentation examples and both suites' operation fixtures.
    for cmd in [
        "tognuplot --dump-to-screen --key value --lines",
        "tognuplot --dump-to-screen --key id,value --bargraph",
        "grep -C1 '{{id}} > 1'", "grep -v -B 1 -A 1 '{{id}} == 1'",
        "eval '$line'", "xform '{{n}} = $line'", "annotate -k team '{{n}} = {{value}} + 1'",
        "assert --diagnostic check '{{value}}'", "grep 1", "grep 0", "grep '{{value}} > 0'", "grep -e '{{id}} == 1'",
        "grep '{{team}} eq \"a\"'", "grep '{{missing}} == 0'", "grep '$line % 2'",
        "eval '{{value}} * 2'", "eval '{{value}} > 1'", "eval '$r->{team}'",
        "xform '{{n}} = {{value}} + 1'", "xform '$r->{id} = $r->{id} - 1'",
        "xform 'push_output($r, $r)'", "xform '{{nest/item}} = $line'",
        "assert '{{id}}'", "assert '{{value}}'", "annotate -k team '{{n}} = $line'",
        "sort -k team=-l -k id=n", "sort -k team,id=-n -r", "totable -s -d , --clear -k team,id",
        "sort --key id=numeric", "sort -k value=n", "sort -k team -r", "sort -k team,id=-n",
        "collate -k team -a count -a sum,value -a max,value", "collate -a count",
        "collate -k team -a average,value", "collate -k team -a min,value -a max,value",
        "multiplex -k team recs-collate -a count", "multiplex -n 1000 recs-collate -a count",
        "chain recs-grep 0", "chain recs-grep 1 '|' recs-grep 0", "chain recs-grep 0 '|' recs-xform 1",
        "chain recs-grep '{{value}} > 0' '|' recs-xform '{{n}} = {{value}} + 1'",
        "delta --key=value", "normalizetime --epoch -k value -n 3", "topn -k team -n 1",
        "substream -b '{{id}} == 1'", "stream2table --field team", "tohtml -k id,team",
        "toprettyprint", "tocsv -k id,team,value", "tocsv --noheader -k id,value -d :",
        "totable -k id,team,value", "totable --spreadsheet -k id,team", "tojsonarray",
        "toptable --x team --y id --value value", "grep --invalid-option 1",
        "toptable -x team -y id -v value", "toptable -x team -y id -v value --noheaders",
        "toptable -x team -y id -v value --records", "toptable -x team -y id -v value --sort id=numeric",
        "tocsv", "tohtml --noheader", "toprettyprint -1", "toprettyprint --aligned",
    ]:
        yield Case(cmd, shlex.split(cmd), data)
    for cmd in [["join","team","team",str(db)], ["join","--outer","team","team",str(db)],
                ["join","--right","team","team",str(db)], ["join","--left","--accumulate-right","team","team",str(db)],
                ["grep","1",str(path)], ["grep","--filename-key","file","1",str(path)],
                ["eval","{{id}}",str(path),str(path)]]:
        yield Case("file " + " ".join(cmd[:-1]).replace(str(path), "FILE"), cmd)
    yield Case("stdin filename annotation", ["grep","--filename-key","file","1"], data)
    yield Case("overwrite filename after snippet", ["xform","--filename-key","team","{{copy}} = {{team}}"], data)
    yield Case("multiple files filter", ["grep","{{id}} > 1",str(path),str(path)])
    for cmd, text in [
        ("fromcsv -k id,team", '1,hello\n2,"quoted, item"\n'),
        ("fromcsv -k id,team", '1,hello\n2,world\n'),
        ("fromcsv -k a,b", ' 1 , "hello, world"\r\n2,"two""quotes"\n'),
        ("fromcsv --strict --header", 'id,name\n1,"two\nlines"\n'),
        ("fromfixed --fields id:3,qty:3:int", "007042\n"),
        ("fromsplit --header -d : --strict", 'a:b\n1:2\n'),
        ("fromcsv --header", 'id,name\n1,"two\nlines"\n'),
        ("fromsplit -k x,y", "x,y\n1,2\n3,\n"),
        ("fromre --key name,age '^Hello, my name is (.*) and I am ([0-9]*) years? old$'",
         "Hello, my name is Ben and I am 30 years old\n"),
        ("frommultire --re 'fname,lname=^Name: (.*) (.*)$' --re 'addr=^Address: (.*)$'",
         "Name: Ada Lovelace\nAddress: London\n"),
        ("fromjsonarray", '[{"id":1},{"id":2}]\n'),
        ("fromjsonarray -k x", '[{"x":"}","a":2},{}] [] [{"x":{"v":[1]}}]\n'), ("fromkv", "name=sample\n"),
        ("flatten --deep x", '{"x":{"a":1}}\n'),
        ("decollate -d unarray,x,a", '{"x":[1,2,3]}\n'),
        ("generate 'echo {}'", "{}\n"),
        ("tocsv -k x,y", '{"x":"hello world","y":"a,b"}\n{}\n'),
    ]:
        yield Case(cmd + " " + str(len(text)), shlex.split(cmd), text.encode())
    for label, pattern, value in [
        ("escaped delimiters", r"^\<(\d+)\>(.*)", "<34>su: failed"),
        ("possessive", "^(a++)a", "aaa"),
        ("range", "([+--]+)", "a+,-b"),
        ("class intersection", "([a-c&&b])", "acb"),
        ("alternation under repeat", "(?:(a)|b)*", "ab"),
        ("empty capture under repeat", "(x*)*y", "xxy"),
    ]:
        text = (value + "\n").encode()
        yield Case("regex " + label, ["fromre", pattern], text)
        yield Case("multi regex " + label, ["frommultire","--re","key=" + pattern], text)
    for cmd in [
        "chain recs-collate -k team -a count | recs-sort -k team",
        "chain recs-sort -k id=n | recs-totable -k team,id",
        "chain -n recs-grep 1 | grep b | recs-xform 1",
        "multiplex -k team recs-collate -a count -a sum,id",
        "multiplex -n 2 recs-xform '{{serial}} = ++$n'",
        "multiplex -k team recs-sort -k id=n",
    ]:
        yield Case(cmd, shlex.split(cmd), b'{"team":"b","id":3}\n{"team":"a","id":2}\n{"team":"b","id":1}\n')
    yield Case("split escaped angle", ["fromsplit","-d",r"\<"], b"a<b\n")
    yield Case("numeric pivot strings", ["toptable","-x","x","-y","y","-v","v","--sort","y=numeric"],
               b"".join((json.dumps(dict(x="a",y=y,v=i))+"\n").encode()
                        for i,y in enumerate(["2.5","1.5","1e2"," 7"], 1)))
    for cmd in ["tocsv","tohtml","toprettyprint"]:
        for label, row in [("spec",b'{"@id":1,"id":2}\n'), ("nested",b'{"a/b":1}\n')]:
            yield Case(cmd + " inferred " + label, [cmd], row)
    yield Case("pretty empty array", ["toprettyprint"], b'{"items":[]}\n')
    for label, row in [("decimal",b'{"x":1.5,"y":2}\n'), ("duplicate",b'{"x":1,"x":2,"y":3}\n'),
                       ("large", b'{"x":18446744073709551616,"y":3}\n')]:
        yield Case("plot " + label, ["tognuplot","--dump-to-screen","-k","x,y","--lines"], row)
        yield Case("generator parent " + label, ["generate",'"echo {}"'], row)
    for label, cmd in [("decimal", """echo '{"x":1.5}'"""),
                       ("small exponent", """echo '{}'; echo '{"x":1e-7}'"""),
                       ("invalid", "echo bad")]:
        yield Case("generator child " + label, ["generate","{{cmd}}"],
                   (json.dumps({"cmd":cmd})+"\n").encode())
    yield Case("generate passthrough", ["generate","--passthrough","--keychain","parent",'"echo {}"'], b'{"a":1}\n')
    for label, blob in [
        ("empty", b""), ("missing", b"{}\n"), ("eof", b'{"x":4}'),
        ("raw utf8", '{"x":"🐈é字"}\n'.encode()), ("escaped", b'{"x":"\\u00e9\\n"}\n'),
        ("duplicate key", b'{"x":1,"x":2}\n'),
        ("duplicate nested", b'{"x":1,"nested":{"a":2,"a":3}}\n'),
        ("past JS integer", b'{"x":9007199254740993}\n'),
        ("max i64", b'{"x":9223372036854775807}\n'),
        ("min i64", b'{"x":-9223372036854775808}\n'),
        ("past u64", b'{"x":18446744073709551616}\n'),
        ("decimal integer", b'{"x":1.0}\n'),
        ("scientific", b'{"x":10e10}\n'),
        ("huge", b'{"x":123456789012345678901234567890}\n'),
        ("float", b'{"x":1.000000000001e-25}\n'), ("malformed", b'{"x":1}\n{bad}\n'),
        ("deep", b'{"x":' + b"["*180 + b"1" + b"]"*180 + b"}\n"),
        ("long", b'{"x":"' + b"a"*5_000_000 + b'"}\n'),
        ("numeric string", b'{"x":"42"}\n'), ("null", b'{"x":null}\n'),
        ("boolean", b'{"x":false}\n'), ("array", b'{"x":[1,2]}\n'),
    ]:
        for cmd in [["grep","1"], ["grep","{{x}} > 0"], ["xform","{{n}} = {{x}} + 1"]]:
            yield Case(label + " " + " ".join(cmd), cmd, blob)
    for label, args, data in [
        ("invalid suffix after predicate", ["grep","{{x}} == 1"], b'{"x":1,"unselected":]}\n'),
        ("trailing comma", ["grep","1"], b'{"x":1,}\n'),
        ("nested duplicate escape", ["grep","1"], b'{"v":{"x":1,"\\u0078":2}}\n'),
        ("escaped controls", ["grep","1"], b'{"x":"\\r\\n\\t\\u0000"}\n'),
        ("nested numeric key", ["grep","{{a/b}} > 1"], b'{"a":{"b":2}}\n{"a":{"b":1}}\n'),
        ("nested array key", ["eval","{{a/#0/b}}"], b'{"a":[{"b":"ok"}]}\n'),
        ("nested array assignment", ["xform","{{a/#0/b}} = 2"], b'{}\n'),
        ("signed numeric text", ["eval","{{x}}"], b'{"x":"-0001"}\n'),
        ("prefix sort", ["sort","-k","x=-l,n=n"], b'{"x":"a","n":2}\n{"x":"a\\u0000","n":1}\n{"x":"ab","n":3}\n'),
        ("ALL placement", ["sort","-k","x=n*"], b'{"x":1}\n{"x":"ALL"}\n{"x":-1}\n'),
        ("CSV NUL", ["tocsv","-k","x,b"], b'{"x":"hi\\u0000foo"}\n'),
        ("CSV NUL inferred", ["tocsv"], b'{"x":"hi\\u0000foo"}\n'),
        ("CSV NUL input", ["fromcsv","-k","x,b"], b'"hi"0foo",test\n'),
        ("quoted CSV control", ["fromcsv","--header"], b'key,value\r\nx,"a,b"\r\n'),
        ("annotation first group", ["annotate","-k","x","{{n}} = $line"], b'{"x":1}\n{"x":1}\n{"x":2}\n'),
        ("replay after output", ["eval","$line"], b'{"x":1}\n{"x":2.5}\n'),
        ("sort empty", ["sort","-k","x=n"], b""),
        ("table empty", ["totable","-k","x"], b""),
        ("spreadsheet empty", ["totable","--spreadsheet","-k","x"], b""),
        ("count empty", ["collate","-a","count"], b""),
    ]:
        yield Case(label, args, data)
    # A seekable input exercises the parallel range reader, including a
    # boundary within a large record and a late handoff to the Perl parser.
    wide = tmp / "bounded.jsonl"
    wide.write_bytes((b'{"x":0,"padding":"' + b"a"*2048 + b'"}\n')*2300 +
                     b'{"x":1,"padding":"' + b"b"*9000 + b'"}\n{"x":2.5}\n')
    yield Case("regular file fallback after range boundary", ["grep","{{x}} > 0",str(wide)])
    for lang, expr in [("js","{{id}} > 1"),("javascript","{{id}} > 1"),
                       ("ts","{{id}} > 1"),("typescript","{{id}} > 1"),
                       ("py","r['id'] > 1"),("python","r['id'] > 1"),
                       ("pl","$r->{id} > 1"),("perl","$r->{id} > 1")]:
        yield Case("lang "+lang, ["grep","--lang",lang,expr], data, "ts")


def driver_cases(tmp):
    index = tmp / "records.idx"
    yield Case("index typed records", ["toindex", "-k", "id", str(index)],
               b'{"id":7}\n{"id":"7"}\n', artifact=index)
    # Local files, a loopback test fixture and synthetic text only.
    yield Case("Linux stable process fields", ["fromps","-k","pid,ppid,fname,state"])
    yield Case("offline packet payload", ["fromtcpdump","--data","perl/tests/files/test-capture1.pcap"])
    yield Case("GD no fields", ["togdgraph","--png-file",str(tmp / "none.png")], b'{"a":1}\n')
    for i, options in enumerate([
        ["--option","boxclr=pink"],
        ["--option","boxclr=yellow","--type","line"],
        ["--option","labelclr=red","--label-x","X","--label-y","Y"],
        ["--option","bgclr=lblue","--option","transparent=0"],
        ["--graph-title","T","--height","150"],
        ["-o","axislabelclr=green","-o","fgclr=dpurple","-o","accentclr=orange"],
    ]):
        graph = tmp / f"colors-{i}.png"
        yield Case(f"GD palette {i}", ["togdgraph","-k","u,ct","--png-file",str(graph),*options],
                   b'{"u":"a","ct":3}\n{"u":"b","ct":9}\n{"u":"c","ct":4}\n', artifact=graph)
    for i, options in enumerate([
        ["--type","bar","--width","500","--height","200","-o","show_values=1"],
        ["--type","line","-o","long_ticks=1","-o","y_max_value=20","-o","y_tick_number=4"],
    ]):
        graph = tmp / f"values-{i}.png"
        yield Case(f"GD labels {i}", ["togdgraph","-k","u,ct","--png-file",str(graph),*options],
                   b'{"u":"al","ct":3}\n{"u":"bo","ct":7}\n{"u":"cy","ct":4}\n', artifact=graph)
    graph = tmp / "bars.png"
    yield Case("GD integral bar width", ["togdgraph","-k","a,b","--type","bar","--width","200",
               "-o","boxclr=pink","--png-file",str(graph)], b'{"a":1,"b":10}\n{"a":2,"b":20}\n'
               b'{"a":9,"b":1}\n{"a":3,"b":5}\n{"a":1,"b":7}\n', artifact=graph)
    graph = tmp / "decimal.png"
    yield Case("GD decimal graph", ["togdgraph","-k","x,y","--png-file",str(graph)],
               b'{"x":1.5,"y":2}\n{"x":2.5,"y":3}\n', artifact=graph)
    for label, rows in [("decimal",b'{"a":1}\n{"a":2.5}\n'), ("inferred spec",b'{"a/b":1}\n'),
                        ("inferred columns", b'{"a":1,"b":2}\n')]:
        path = tmp / (label + ".sqlite")
        yield Case("SQLite insert " + label, ["todb","--table","sample","--dbfile",str(path)],
                   rows, artifact=path)
    # Options after --dbfile are options: see rules.database. The fields
    # are named so that the statements --debug prints have one order.
    for label, flags in [("drop", ["--drop", "--debug", "--fields", "a,g"]),
                         ("fields", ["--fields", "g=TEXT,a=INT"])]:
        path = tmp / ("late-" + label + ".sqlite")
        yield Case("SQLite late " + label, ["todb", "--type", "sqlite", "--dbfile", str(path),
                   "--table", "sample", *flags], b'{"a":1,"g":"x"}\n', artifact=path)
    for opt in ("--sql", "--table"):
        yield Case("SQLite late " + opt,
                   ["fromdb", "--type", "sqlite", "--dbfile", ":memory:", opt,
                    "select 1" if opt == "--sql" else "absent"])
    yield Case("SQLite real", ["fromdb","--sql","select 0.1+0.2 as val, 1e-7 as tiny, cast(3 as real) as three",
                                "--dbfile",":memory:"])
    yield Case("SQLite binary", ["fromdb","--sql","select x'FF01' as data","--dbfile",":memory:"],
               b"", "utf8", ('{"data":"ÿ\\u0001"}\n'.encode(), "silent", 0))
    yield Case("SQLite missing table", ["fromdb","--table","missing","--dbfile",":memory:"])
    yield Case("SQLite duplicate id", ["todb","--table","sample","-k","id","--dbfile",":memory:"], b'{"id":1}\n')
    apache = b'1.2.3.4 - bob [07/Feb/2011:10:59:59 +0900] "GET /i HTTP/1.1" 200 128'
    for flags in [[],["--fast"],["--strict"]]:
        mode = flags[0] if flags else "default"
        samples = [apache.replace(b"GET /i HTTP/1.1", v)
                   for v in [b"-",b"",rb"\x16\x03\x01",b"GET /a b HTTP/1.1"]]
        yield Case("Apache odd requests " + mode, ["fromapache",*flags], b"\n".join(samples)+b"\n")
        if not flags or flags == ["--fast"]:
            yield Case("Apache shifted fields " + mode, ["fromapache",*flags],
                       b"vhost "+apache+b"\n"+apache.replace(b"bob",b"bob smith")+b"\n")
    log = '127.0.0.1 - - [01/Jan/2024:10:20:30 +0000] "GET / HTTP/1.1" 200 42 "a\\"b" "UA"\n'
    for flag, formats in (("--fast", "[qw(combined)]"), ("--strict", "['combined','common']")):
        yield Case("Apache format list " + flag, ["fromapache", flag, formats], log.encode())
    for flag, formats in (("--strict", "['common']"), ("--fast", "['common','combined']")):
        yield Case("Apache common first " + flag, ["fromapache", flag, formats], apache + b' "-" "unknown agent"\n')
    yield Case("Apache unknown Woothee", ["fromapache", "--woothee"], apache + b' "-" "Moz (X; 3)"\n')
    for browser in ["DoCoMo/2.0 P03B(c500;TB;W24H16)", "Mozilla/5.0 (Windows NT 6.1; WOW64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/47.0.2526.111 Safari/537.36"]:
        yield Case("Woothee " + browser[:6], ["fromapache","--woothee"], apache+b' "-" "'+browser.encode()+b'"\n')
    for mode in ("default", "fast", "strict"):
        yield Case("Apache quoted agent " + mode,
                   ["fromapache"] + ([] if mode == "default" else ["--" + mode]),
                   apache + br' "-" "sample \"version\" 2"' + b"\n")
    yield Case("Apache combined trailer", ["fromapache"], apache+b' "-" "sample" trailing\n')
    yield Case("Apache verbose malformed", ["fromapache","--verbose"], b"invalid\n")
    yield Case("invalid xferlog", ["fromxferlog"], b"invalid\n")
    xml = ["fromxml","--element","i"]
    yield Case("XML mixed and empty children", xml, b'<r><i>a<b>c</b>d</i><i><b/></i><i x="1"><x>2</x></i></r>')
    yield Case("XML internal entity", xml, b'<!DOCTYPE r [<!ENTITY test "word">]><r><i>&test;</i></r>')
    yield Case("XML Latin-1 input", xml, b'<?xml version="1.0" encoding="ISO-8859-1"?><r><i>caf\xe9</i></r>',
               "utf8", ('{"value":"café"}\n'.encode(),"silent",0))
    yield Case("XML malformed", xml, b'<r><i>bad</r>')
    yield Case("Atom zero limit", ["fromatomfeed","--max","0","file:perl/tests/files/testFeed1"])
    yield Case("Linux process projection", ["fromps", "-k", "pid,ppid"])
    yield Case("offline packet capture", ["fromtcpdump", "perl/tests/files/test-capture1.pcap"])
    data = b'{"a":1,"value":5}\n{"a":2,"value":4}\n'
    png = tmp / "graph.png"
    yield Case("GD line graph", ["togdgraph","--type","line","--key","a,value","--png-file",str(png),
                                 "--dump-use-spec"], data, artifact=png)
    for i, spec in enumerate(("n/a,n/b", "c d,e.f")):
        png = tmp / f"graph-selector-{i}.png"
        yield Case("GD keyspec " + spec, ["togdgraph","-k",spec,"--png-file",str(png),
                   "--dump-use-spec"], b'{"n":{"a":1,"b":2},"c d":1,"e.f":2}\n'
                   b'{"n":{"a":2,"b":1},"c d":2,"e.f":1}\n', artifact=png)
    db = tmp / "write.sqlite"
    yield Case("SQLite write", ["todb","--table","sample","-k","a=INTEGER,value=INTEGER",
                                "--dbfile",str(db)], data, artifact=db)
    log = b'127.0.0.1 - - [07/Feb/2011:10:59:59 +0900] "GET /index HTTP/1.1" 200 128'
    yield Case("Apache common", ["fromapache"], log+b"\n")
    yield Case("Apache combined", ["fromapache", "--fast"], log+b' "-" "sample"\n')
    yield Case("Apache virtual host", ["fromapache","--strict",'["vhost_common"]'], b"example.com "+log+b"\n")
    ftp = b"Mon Oct  1 17:09:23 2001 0 127.0.0.1 2611 file with spaces a _ o r user ftp 0 * c\n"
    yield Case("FTP xferlog", ["fromxferlog"], ftp)
    for flags in [["--element","server"], ["--element","address,logdir","--nested"],
                  ["--element","server,inner","--nested"]]:
        yield Case("XML "+" ".join(flags), ["fromxml", *flags, "file:perl/tests/files/xml1"])
    yield Case("XML text", ["fromxml","--element","item"],
               b'<doc><item id="5">Hi &amp; bye</item><item>ok</item><item/></doc>')
    for flags in [["--nofollow"],["--max","1"]]:
        yield Case("Atom "+" ".join(flags), ["fromatomfeed",*flags,"file:perl/tests/files/testFeed1"])
    for flags in [["--table","recs"],["--sql","select * from recs where foo > 5"]]:
        yield Case("SQLite "+" ".join(flags), ["fromdb", *flags, "--dbfile","perl/tests/files/sqliteDB"])


def mongo_case(control=None):
    from bson.int64 import Int64
    from mockupdb import MockupDB

    # Match the original Perl suite's cursor while exercising real CLI option
    # parsing, the wire protocol and cursor serialization on both drivers.
    server = MockupDB()
    server.run()
    queries = []
    def respond(request):
        name = request.command_name.lower()
        if name in ("ismaster", "hello"):
            return request.ok(ismaster=True, maxBsonObjectSize=16777216, maxMessageSizeBytes=48000000,
                              minWireVersion=0, maxWireVersion=17)
        if name == "find":
            queries.append((request.doc["find"], dict(request.doc["filter"])))
            return request.ok(cursor={"id":Int64(0), "ns":"test.zip",
                                      "firstBatch":[{"zip":2,"foo":"bar"},{"car":8,"zap":"blah"}]})
        return request.ok()
    server.autoresponds(respond)
    try:
        case = Case("MongoDB cursor", ["frommongo","--host",server.uri+"/?serverSelectionTimeoutMS=5000",
                                       "--name","test","--collection","zip","--query","{x:'abc',n:2,}"])
        case.group = "drivers"
        result = check(case, control)
        count = 3 if control else 2
        assert queries == [("zip", {"x":"abc","n":2})] * count and case.backend == "rust", (queries, case.backend)
        return result
    finally:
        server.stop()


def unicode_cases(tmp):
    # The UTF-8 contract deliberately supersedes legacy byte handling.
    def fixture(label, args, data, result, code=0):
        if isinstance(data, str):
            data = data.encode()
        return Case("Unicode " + label, args, data, "utf8",
                    (result.encode(), "silent" if not code else "diagnostic", code))

    text = 'é🌙é東京'
    raw = '{"x":"' + text + '"}\n'
    escaped = '{"x":"\\u00e9\\ud83c\\udf19e\\u0301東京"}\n'
    yield fixture("regex decimal digits", ["fromre",r"(\d+)"], "٣٤\n", '{"0":"٣٤"}\n')
    yield fixture("generator BOM", ["generate",'"echo {}"'], '\ufeff{"x":1.5}\n', '{"_chain":{"x":1.5}}\n')
    yield fixture("plot BOM", ["tognuplot","--dump-to-screen","-k","x,y","--lines"],
                  '\ufeff{"x":1.5,"y":2}\n', "1.5 2\nset terminal png\nset output 'tognuplot.png'\n"
                  "set title 'x, y'\nset style data linespoints\nplot 'screen' using 1 title \"x\", '' using 2 title \"y\" \n"
                  "Wrote graph file: tognuplot.png\n")
    yield fixture("literal", ["grep","1"], raw, raw)
    yield fixture("surrogate pair", ["grep","1"], escaped, raw)
    yield fixture("combining length", ["eval","length({{x}})"], raw, "6\n")
    yield fixture("Perl case", ["eval","uc({{x}})"], raw, 'É🌙É東京\n')
    yield fixture("key", ["eval","{{名}}"], '{"名":"李"}\n', '李\n')
    yield fixture("nested key spec", ["eval","{{住所/市}}"], '{"住所":{"市":"東京"}}\n', '東京\n')
    yield fixture("literal argument", ["grep",'{{x}} eq "'+text+'"'], raw, raw)
    yield fixture("fast key", ["eval","--lang","fast","length(.名)"], '{"名":"é🌙"}\n', '3\n')
    yield fixture("fast switch after invert", ["grep","-v","--lang","fast",'.名 eq "x"'], '{"名":"李"}\n', '{"名":"李"}\n')
    yield fixture("fast switch after context", ["grep","-A","1","--lang=fast",'.名 eq "李"'], '{"名":"李"}\n{}\n{}\n', '{"名":"李"}\n{}\n')
    yield fixture("fast chain", ["chain","recs-grep","--lang","fast",'.名 eq "李"', "|","recs-eval","--lang=fast","upper(.名)"], '{"名":"李"}\n', '李\n')
    yield fixture("fast assignment", ["xform","--lang","fast",'.都市 = "東京"'], '{}\n', '{"都市":"東京"}\n')
    yield fixture("comparison", ["sort","-k","x"], '{"x":"東京"}\n{"x":"é"}\n', '{"x":"é"}\n{"x":"東京"}\n')
    yield fixture("regex", ["fromre","-k","語","^名=(.+)$"], "名=Åsa🌙\n", '{"語":"Åsa🌙"}\n')
    yield fixture("CSV header", ["fromcsv","--header"], "姓名,都市\nAda,東京\n", '{"姓名":"Ada","都市":"東京"}\n')
    yield fixture("CSV quoted", ["fromcsv","-k","名,x"], '"é,🌙",中\n', '{"x":"中","名":"é,🌙"}\n')
    yield fixture("CSV output", ["tocsv","-k","名,x"], '{"名":"東京","x":"é"}\n', '"名",x\n"東京","é"\n')
    yield fixture("split", ["fromsplit","-k","名,x"], '東京,🌙\n', '{"x":"🌙","名":"東京"}\n')
    yield fixture("table cells", ["totable","-k","x,y"], '{"x":"自🌙","y":1}\n{"x":"é","y":4}\n',
                  "x      y\n----   -\n自🌙   1\né      4\n")
    yield fixture("BOM", ["grep","1"], b"\xef\xbb\xbf"+raw.encode(), raw)
    yield fixture("invalid UTF-8", ["grep","1"], b'{"x":"\xff"}\n', "", 2)
    path = tmp / "文書 🌙.jsonl"
    path.write_text(raw, encoding="utf8")
    yield fixture("normalization preserved", ["grep","1"], '{"é":"é","é":"é"}\n', '{"é":"é","é":"é"}\n')
    yield fixture("RTL", ["eval","{{س}}"], '{"س":"مرحبا"}\n', 'مرحبا\n')
    yield fixture("zero width joiner", ["eval","length({{x}})"], '{"x":"👩‍💻"}\n', "3\n")
    yield fixture("transformed key", ["xform",'{{名}} = "李"'], '{}\n','{"名":"李"}\n')
    yield fixture("array", ["fromjsonarray"], '[{"名":"李"},{"🌙":"😀"}]', '{"名":"李"}\n{"🌙":"😀"}\n')
    yield fixture("sort escapes", ["sort","-k","x"], '{"x":"🌙"}\n{"x":"\\u00e9"}\n', '{"x":"é"}\n{"x":"🌙"}\n')
    yield fixture("group key", ["collate","-k","名","-a","count"], '{"名":"李"}\n{"名":"李"}\n', '{"count":2,"名":"李"}\n')
    yield fixture("BOM CSV", ["fromcsv","--header"], '\ufeffメモ\n🌙\n', '{"メモ":"🌙"}\n')
    yield fixture("invalid CSV bytes", ["fromcsv","-k","name"], b'bad\xff\n', "", 2)
    yield fixture("filename", ["grep","1",str(path)], "", raw)
    for lang, op in [("js","==="),("ts","==="),("py","=="),("pl","eq")]:
        yield fixture(lang + " snippet", ["grep","--lang",lang,'{{x}} '+op+' "'+text+'"'], raw, raw)


# The reference for performance runs is Perl with Cpanel::JSON::XS and
# Text::CSV_XS. Pure-Perl installations have different scalar flags, an
# incremental array parser and a different interpretation of loose quotes.
def xs_result(case, perl):
    if case.name == "quoted CSV control":
        # CSV_PP retains the carriage return and splits a quoted comma.
        return b'{"key":"x","value":"a,b"}\n', "silent", 0
    if case.args == ["fromcsv", "-k", "a,b"] and case.data.startswith(b' 1 , "hello, world"'):
        return b'{"a":"1","b":"hello, world"}\n{"a":"2","b":"two\\"quotes"}\n', "silent", 0
    if case.args == ["fromjsonarray","-k","x"] and case.data.startswith(b'[{"x":"}"'):
        # The XS incremental parser accepts all three consecutive arrays.
        return b'{"x":"}"}\n{"x":null}\n{"x":{"v":[1]}}\n', "silent", 0
    return None


def ordered_tied_alias(case, data):
    # JSON::XS iterates a tied hash in Perl hash order even with canonical
    # encoding. In these fixtures only hh is tied and has multiple keys.
    # Compare the original bytes of all members, including number spelling.
    if (os.environ.get("RECS_JSON_BACKEND") == "JSONXS" and
            case.name.startswith("review replay review forty four shared field ")):
        return re.sub(rb'"hh":\{("[qwx]":[0-9]+(?:,"[qwx]":[0-9]+){1,2})\}',
                      lambda m: b'"hh":{' + b','.join(sorted(m[1].split(b','))) + b'}', data)
    return data


def members_sorted(data):
    # Each line of records with its members in one order and every number
    # as its token, or None where a line is not JSON.
    token = lambda text: {"\0number": text}
    # A key that is there twice stays twice.
    pairs = lambda members: ["\0object", *sorted(members, key=lambda pair: pair[0])]
    try:
        return [json.dumps(json.loads(line, parse_float=token, parse_int=token, parse_constant=token,
                                      object_pairs_hook=pairs))
                for line in data.decode().splitlines()]
    except ValueError:
        return None


def same_numeric_records(left, right):
    # Tag numbers so Python cannot equate JSON true with 1 or false with 0.
    # Decimal also distinguishes adjacent integers outside binary64 precision.
    def number(token):
        return ("number", Decimal(token))

    def invalid_constant(token):
        raise ValueError(token)

    def records(data):
        return [json.loads(line, parse_int=number, parse_float=number, parse_constant=invalid_constant,
                           object_pairs_hook=tuple) for line in data.splitlines()]

    try:
        return (left.endswith(b"\n") == right.endswith(b"\n")
                and records(left) == records(right))
    except (ValueError, InvalidOperation):
        return False


def reference(case, native):
    """Perl's result for a case, restated by the rules in tests/rules.py."""
    from tests import rules
    data, repeated = rules.last_values(case.data)
    source = dataclasses.replace(case, data=data) if repeated else case
    if ordered := rules.database(case.args):
        # todb and fromdb read an option wherever it stands.
        source = dataclasses.replace(source, args=ordered)
    result = invoke(PERL, source)
    table = case.artifact and case.args[0] == "chain" and "recs-todb" in case.args
    if rules.stages(case.args) and (table or not case.artifact):
        # A chain prints what the same commands print through pipes, and
        # writes the same table.
        if table:
            case.artifact.unlink(missing_ok=True)
        if (joined := rules.piped(PERL, source)) is not None:
            output, message, status = joined
            if output is None:
                # The chain stopped at a failed stage: see rules.piped.
                output = native[0]
            elif table:
                with sqlite3.connect(case.artifact) as db:
                    output += repr(db.execute("select * from sample order by id").fetchall()).encode()
            message = message.lower()
            result = (output, category(message), status or int(rules.unreadable(message)))
    output, kind, status = result
    if repeated and kind == "silent":
        # The last value of a repeated key is kept, and that is reported.
        kind = "diagnostic"
    return output, kind, status


def check(case, control=None):
    ts = invoke(TS, case)
    raw = []
    if control:
        invoke(NATIVE, case, capture=raw, control=control)
    native = invoke(NATIVE, case, capture=raw if control else None)
    perl = reference(case, native)
    if case.name == "Linux stable process fields":
        # Compare stable identities across snapshots, without exposing names
        # in a failure log. Running/sleeping can change between any two reads.
        def snapshot(result):
            return {v["pid"]: (v.get("ppid"),v.get("fname"),v.get("state") == "idle")
                    for v in map(json.loads, result[0].splitlines()) if "pid" in v}
        before, after = snapshot(perl), snapshot(invoke(PERL, case))
        first, last = snapshot(native), snapshot(invoke(NATIVE, case))
        stable = sorted(k for k,v in before.items()
                        if after.get(k) == v and first.get(k) == last.get(k))
        # A still-running process can change its name and change back
        # between two samples. Recheck unstable snapshots with each CLI.
        # A persistent cross-CLI difference must still fail the comparison.
        if any(before[k] != first.get(k) for k in stable):
            third_perl = snapshot(invoke(PERL, case))
            third_native = snapshot(invoke(NATIVE, case))
            stable = [k for k in stable if before[k] == third_perl.get(k)
                      and first.get(k) == third_native.get(k)]
        assert os.getpid() in stable
        if control:
            older = snapshot(raw[0])
            repeated = snapshot(invoke(NATIVE, case, control=control))
            stable_control = [k for k in stable if k in older and older[k] == repeated.get(k)]
            assert os.getpid() in stable_control
            for i, result in enumerate(raw):
                current = snapshot(result)
                raw[i] = ([current.get(k) for k in stable_control], *result[1:])
        def projection(result):
            current = snapshot(result)
            fields = [current.get(k) for k in stable]
            return hashlib.sha256(json.dumps(fields).encode()).hexdigest().encode(), *result[1:]
        perl, ts, native = map(projection, (perl, ts, native))
    expected = perl if case.reference == "perl" else ts
    reason = ""
    from tests.arithmetic import generated, arithmetic_sources, compared_strings, REASON
    from tests.moments import generated_statistic
    from tests.corrections import CORRECTIONS
    correction = CORRECTIONS.get(case.name)
    backend = os.environ.get("RECS_JSON_BACKEND")
    # JSON::XS prints an object without TO_JSON as null and a float 0 as 0,
    # as JSON::PP does and Cpanel::JSON::XS does not.
    pure = backend == "PP" or (backend == "JSONXS" and bool(correction) and correction.get("jsonxs_as_pp", False))
    if correction and pure and correction.get("only_xs"):
        # With JSON::PP Perl has the right result itself.
        correction = None
    if correction:
        # Native is right and Perl is not. Compare with the stated result,
        # or with Perl's result for an equivalent command line or input.
        expected = correction.get("expected")
        if not pure:
            expected = correction.get("expected_xs", expected)
        if expected is None:
            expected = invoke(PERL, dataclasses.replace(
                case, args=correction.get("perl_args", case.args),
                data=correction.get("perl_data", case.data)))
            if "lines" in correction:
                lines = expected[0].splitlines(keepends=True)
                assert sorted(correction["lines"]) == list(range(len(lines))), case.name
                expected = (b"".join(lines[i] for i in correction["lines"]), *expected[1:])
        reason = correction["reason"]
    elif case.reference == "numeric-records":
        expected = perl
    elif case.reference == "integer":
        expected = case.expected
        reason = REASON
    elif case.reference == "timestamp-variance":
        expected = case.expected
        reason = "Population variance and standard deviation from exact timestamp offsets"
    elif (adjusted := generated(case, perl)) is not None and adjusted != perl:
        expected = adjusted
        reason = REASON
    elif case.reference == "utf8":
        expected = case.expected
        reason = "UTF-8 contract, code point length and terminal cell width"
    elif case.reference == "reference-columns":
        # stream2table removes a top-level key before retaining each row.
        # PP gave six distinct addresses. XS reused a single hash address
        # six times. Both must retain all six values. Require six distinct
        # columns on the native side, independently of allocator reuse.
        assert perl[1:] == ("silent", 0) and sum(map(int, perl[0].splitlines())) == 6, perl
        expected = (b"6\n", "silent", 0)
        if perl != expected:
            reason = "Perl reuses a freed reference address. Rust retains six distinct columns."
    elif case.reference == "date-error":
        # Date::Manip leaves the OS error code in $! on failure. A Perl
        # die hook observed ENOENT and ENOTTY on two Linux installations.
        # Require a diagnostic, no output and the chosen stable native
        # status. Preserve any original mismatch in the per-case report.
        assert perl in ((b"", "diagnostic", 2), (b"", "diagnostic", 25)), perl
        expected = (b"", "diagnostic", 25)
        if perl != expected:
            reason = "Date::Manip failure inherits errno 2 or 25. Native consistently exits 25."
    elif case.name == "global --version":
        # Perl names its packaging after the version number. The native
        # executable names its own build. Require the same leading number.
        number = re.fullmatch(rb"(recs/[0-9.]+) \(fatpacked\)\n", perl[0])
        assert number and perl[1:] == ("silent", 0), perl
        build = rb" \(native, (commit [0-9a-f]{7,12}|local build)\)\n"
        if re.fullmatch(re.escape(number[1]) + build, native[0]):
            expected = (native[0], *perl[1:])
            reason = "Names the native build where Perl prints (fatpacked)"
    elif case.name in ("offline packet payload", "offline packet capture"):
        # Perl joins seconds and microseconds without padding, which turns
        # .088858 into .88858. Native prints six digits, as tcpdump does.
        padded = re.sub(rb'"timestamp":"(\d+)\.(\d{1,5})"',
                        lambda m: b'"timestamp":"%s.%06d"' % (m[1], int(m[2])), perl[0])
        reason = "Pad packet microseconds to six digits"
        if case.name == "offline packet payload":
            padded = padded.decode("latin1").encode()
            reason += ". Encode packet payload octets as Unicode U+0000 to U+00FF"
        expected = (padded, *perl[1:])
    elif (xs := xs_result(case, perl)) is not None:
        if HAVE_XS:
            assert perl == xs, case.name
        elif xs != perl:
            reason = "Perl XS output differs from the installed pure Perl backend"
        expected = xs
    elif case.name.startswith("escaped "):
        expected = (perl[0].replace(b"\xe9", "é".encode()), *perl[1:])
        reason = "Encode escaped Latin-1 as valid UTF-8"
    elif case.reference == "ts":
        reason = "TS extension"
    elif case.args and (case.args[0] in OPTIONAL or (case.args[0] == "help" and case.args[-1] in OPTIONAL)):
        if (perl[1] in ("dependency", "command") or "fromps" in case.args) and native[0] and ("--help" in case.args or case.args[0] == "help" or case.args[-1].startswith("--help-")):
            # Check the exact formatted Perl usage with data drivers disabled.
            cmd = case.args[0] if case.args[0] != "help" else case.args[1]
            flag = case.args[1] if case.args[0] != "help" else "--help"
            expected = invoke(PERL, Case("", [str(Path("native/help.pl").resolve()), cmd, flag]))
            reason = ("Perl static Linux and OS X process fields instead of host-specific fields"
                      if cmd == "fromps" else "Perl help without optional drivers")
    restored = compared_strings(case, arithmetic_sources(case, expected[0]))
    if restored != expected[0]:
        expected = (restored, *expected[1:])
        reason = (reason + ". " if reason else "") + "Preserve quoted arithmetic operands"
    # Check every field in the two generated fits against exact fractions.
    # Continue to compare status and diagnostics with Perl in those cases.
    checked_moments = generated_statistic(case, native[0])
    if checked_moments and native[0] != perl[0]:
        reason = "Centered statistics checked against exact fractions"
    # Numeric conversion of a Perl reference returns its process-local
    # address. Only mask n in these two cases, after proving it varies.
    if case.name in ("deep xform {{n}} = {{x}} + 1", "array xform {{n}} = {{x}} + 1"):
        again = invoke(PERL, case)
        if again != perl:
            def mask(result):
                assert re.match(rb'^\{"n":[0-9]{7,},', result[0])
                return (re.sub(rb'^\{"n":[0-9]+,', b'{"n":ADDRESS,', result[0]), *result[1:])
            expected, native = mask(perl), mask(native)
            raw = list(map(mask, raw))
            reason = "Perl reference address in n varies between processes"
    if case.name == "grammar top-level array":
        def hide_address(result):
            data, count = re.subn(rb'ARRAY\(0x[0-9a-f]+\)',b"ARRAY(address)",result[0])
            assert count == 1
            return data, *result[1:]
        expected, native = hide_address(perl), hide_address(native)
        raw = list(map(hide_address, raw))
        reason = "Top-level array becomes a hash key with a process-specific address"
    if (case.group == "fuzz" and case.args[0] == "annotate"
            and os.environ.get("RECS_JSON_BACKEND") == "JSONXS"
            and perl[0] != native[0]):
        # JSON::XS walks tied hashes in iterator order. These fixtures
        # have one such two-key object. Only accept the swapped order,
        # leaving every other byte, the diagnostic and the status intact.
        ordered = re.sub(rb'"h":\{"w":(\d+),"q":(\d+)\}', rb'"h":{"q":\2,"w":\1}', perl[0])
        if ordered != perl[0]:
            expected = (ordered, *perl[1:])
            reason = "JSON::XS tied hash enumeration order in annotate"
    if case.group == "fuzz" and expected == perl and perl[0] != native[0]:
        ordered = ordered_tied_alias(case, perl[0])
        if ordered != perl[0]:
            expected = (ordered, *perl[1:])
            reason = "JSON::XS tied hash enumeration order in a chain"
    if (case.group == "fuzz" and expected == perl and perl[0] != native[0]
            and os.environ.get("RECS_JSON_BACKEND") == "JSONXS"
            and case.args[0] == "chain" and "recs-annotate" in case.args
            and members_sorted(perl[0]) == members_sorted(native[0]) is not None):
        # annotate ties each record it is given, and JSON::XS prints a
        # tied hash that is a member of a later record in the order Perl
        # keeps it. Only the order of members may differ: every scalar is
        # compared as it is written.
        expected = (native[0], *perl[1:])
        reason = "JSON::XS tied hash enumeration order in a chain"
    passed = expected[1:] == native[1:] and (expected[0] == native[0] or checked_moments)
    # For generated predicates and transforms, compare against the corrected
    # arithmetic oracle above, including each exact input and result value.
    numeric = case.reference == "numeric-records" or (
        case.name.startswith("generated ") and case.args[0] in ("grep", "xform"))
    if not passed and numeric and expected[1:] == native[1:]:
        passed = same_numeric_records(expected[0], native[0])
        if passed:
            reason = "Equal JSON numeric values with different representations"
    if not passed and expected[1:] == native[1:]:
        from tests import rules
        if rules.respelled(case):
            # An untouched number keeps the spelling of the input. Every
            # value, type and byte besides must still be Perl's.
            # This cannot tell a number a Perl snippet left alone from one
            # it rounded to the same 15 digits: tests/hunt.py checks those.
            passed = (rules.numbers_as_values(expected[0]) == rules.numbers_as_values(native[0])
                      and rules.spelled_as_input(case, expected[0], native[0]))
            if passed:
                reason = "Numbers no command changed are printed as the input wrote them"
    if not passed:
        first = next((i for i, (a, b) in enumerate(zip(expected[0], native[0])) if a != b),
                     min(len(expected[0]), len(native[0])))
        # RECS_DIFF_FULL=1 prints both outputs whole.
        sample = slice(None) if os.getenv("RECS_DIFF_FULL") else slice(max(first - 35, 0), first + 95)
        print("FAIL", case.name, "byte", first, "expected", str(expected[0][sample]), expected[1:],
              "got", str(native[0][sample]), native[1:], flush=True)
    differences = [k for k, a, b in zip(["stdout", "stderr", "exit"], perl, ts) if a != b]
    if control and raw[0] != raw[1]:
        failed = [k for k, a, b in zip(["stdout", "stderr", "exit"], *raw) if a != b]
        print("FAIL", case.name, "native control differs on", ", ".join(failed), flush=True)
        passed = False
    native_diffs = [k for k, a, b in zip(["stdout","stderr","exit"], perl, native) if a != b]
    if "address in n" in reason:
        native_diffs = ["address"]
    result = (case.name, passed, differences, reason, case.backend, case.args[0] if case.args else "(bare)",
              case.group, native[2], native_diffs)
    if case.reference in ("utf8","integer","timestamp-variance","date-error","reference-columns"):
        result += ({k: [v[0].decode("utf-8", "backslashreplace"), *v[1:]]
                    for k, v in zip(["perl", "ts", "native"], (perl, ts, native))},)
    return result


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--group", choices=["help","data","unicode","drivers","properties","keys","review","fuzz","all"], default="all")
    parser.add_argument("--jobs", type=int, default=4)
    parser.add_argument("--seed", type=int, default=786129)
    parser.add_argument("--report")
    parser.add_argument("--only", action="append", default=[],
                        help="run only the cases whose name contains this text")
    parser.add_argument("--native-before", type=Path,
                        help="also compare output, complete diagnostics and status with a saved native binary")
    opts = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        tmp = Path(directory)
        (tmp/"recs").mkdir()
        (tmp/"recs/last-update-check").write_text(str(int(time.time()*1000)))
        # The checkout includes Module::Pluggable and all mandatory Perl
        # dependencies. Optional XS modules, if present, remain available.
        local_lib = str(Path("perl/fatlib").resolve())
        os.environ["PERL5LIB"] = os.pathsep.join(filter(None, [local_lib, os.getenv("PERL5LIB")]))
        os.environ.update(RECS_TRACE_BACKEND="1", HARNESS_ACTIVE="1", PERL_HASH_SEED="0", PERL_PERTURB_KEYS="0",
                          COLUMNS="100", LINES="30", LC_ALL="C", TZ="UTC", PAGER="cat",
                          XDG_CONFIG_HOME=directory, RECS_RUNTIME=str(Path.cwd()))
        global HAVE_XS
        HAVE_XS = sp.run(["perl","-MCpanel::JSON::XS","-MText::CSV_XS","-e","1"],
                         stderr=sp.DEVNULL).returncode == 0
        # GitHub's Ubuntu runner includes JSON::XS. Its integer bounds,
        # numeric string flags and floating output differ from both PP
        # and Cpanel::JSON::XS. Pin the same encoder for the native tests.
        decoder = sp.check_output(["perl","-MJSON::MaybeXS","-e","print JSON::MaybeXS::JSON()"]).decode()
        # The reference runs with the corrections native makes on purpose.
        from tests import rules
        os.environ["PERL5OPT"] = rules.PERL5OPT
        os.environ["RECS_JSON_BACKEND"] = {"JSON::PP":"PP", "JSON::XS":"JSONXS",
                                           "Cpanel::JSON::XS":"XS"}[decoder]
        # Cpanel::JSON::XS 4.37 encodes unblessed Perl comparisons as
        # 1 and "". 4.40 writes booleans. Probe the codec once, separately
        # from the tested commands. Never modify their expected bytes.
        if decoder == "Cpanel::JSON::XS":
            flags = sp.check_output(["perl","-MCpanel::JSON::XS","-e",
                'my $x=1; print Cpanel::JSON::XS->new->encode([$x>0, $x<0])'])
            if flags == b'[1,""]':
                os.environ["RECS_JSON_BACKEND"] = "XS37"
            elif flags != b'[true,false]':
                raise RuntimeError(f"Unexpected XS comparison encoding {flags!r}")
            print("XS comparison encoding", flags.decode(), flush=True)
        # Only the references see the checkout's scripts on PATH. The native
        # installation contains one executable. Explicit interpreter paths let
        # snippet tests run while keeping all recs launchers out of reach.
        isolated = tmp / "bin"
        isolated.mkdir()
        binary = isolated / "recs"
        shutil.copy2(NATIVE[0], binary)
        NATIVE[:] = [str(binary)]
        control = None
        if opts.native_before:
            control = tmp / "before" / "recs"
            control.parent.mkdir()
            shutil.copy2(opts.native_before, control)
        NATIVE_ENV.update({k:os.environ[k] for k in (
            "RECS_TRACE_BACKEND","RECS_JSON_BACKEND","COLUMNS","LINES","LC_ALL",
            "TZ","PERL_HASH_SEED","PERL_PERTURB_KEYS","HARNESS_ACTIVE","XDG_CONFIG_HOME")})
        NATIVE_ENV.update(PATH=str(isolated), HOME=directory)
        # RECS_THREADS and the split-size test hook repeat the whole suite
        # on the worker pool: the output may not depend on them.
        NATIVE_ENV.update({k:os.environ[k] for k in ("RECS_THREADS","RECS_JOBS_GRAIN") if k in os.environ})
        for lang in ("perl", "node", "python3"):
            if exe := shutil.which(lang):
                NATIVE_ENV["RECS_SNIPPET_"+lang.upper()] = exe
        print("Perl reference decoder",decoder,flush=True)
        cases = []
        if opts.group in ("all","help"):
            cases.extend([Case("bare invocation", [], group="help"),
                          Case("global help with argument", ["--help","grep"], group="help")])
        for group, generate in [("drivers", lambda: driver_cases(tmp)), ("help", help_cases),
                                ("data", lambda: data_cases(tmp)), ("unicode", lambda: unicode_cases(tmp))]:
            if opts.group == group or (opts.group == "all" and group != "drivers"):
                for case in generate():
                    case.group = group
                    cases.append(case)
        if opts.group in ("all", "properties", "data"):
            from tests.properties import cases as properties
            for case in properties(tmp, Case, opts.seed):
                case.group = "properties"
                cases.append(case)
        if opts.group in ("all", "keys", "data"):
            from tests.properties import keys as key_cases
            for case in key_cases(Case):
                case.group = "keys"
                cases.append(case)
        if opts.group in ("all", "review", "data"):
            from tests.review import cases as review_cases
            for case in review_cases(tmp, Case):
                case.group = "review"
                cases.append(case)
        if opts.group == "fuzz":
            from tests.fuzz_regressions import cases as reduced_cases
            for case in reduced_cases(Case, tmp):
                case.group = "fuzz"
                cases.append(case)
        # Each invocation clears its own output before running. Two cases
        # sharing that path can delete or append to each other's results.
        owners = {}
        for case in cases:
            if case.artifact is not None:
                if case.artifact in owners:
                    raise ValueError(f"Shared artifact for {owners[case.artifact]} and {case.name}")
                owners[case.artifact] = case.name
        if opts.only:
            cases = [case for case in cases if any(text in case.name for text in opts.only)]
        with ThreadPoolExecutor(opts.jobs) as pool:
            results = list(pool.map(lambda case: check(case, control), cases))
        if not opts.only:
            # A correction whose case was renamed or removed corrects nothing.
            from tests.corrections import CORRECTIONS, REPLAY
            ran = {case.name for case in cases}
            mine = [name for name in CORRECTIONS if name not in ran and (
                name.startswith(REPLAY) if opts.group == "fuzz"
                else opts.group in ("all", "data") and not name.startswith(REPLAY))]
            assert not mine, f"corrections without a case: {mine}"
        if opts.group == "drivers" and not opts.only:
            results.append(mongo_case(control))
        if opts.report:
            Path(opts.report).write_text(json.dumps(results, indent=2)+"\n")
        passed = sum(r[1] for r in results)
        print(f"{passed}/{len(results)} passed, {sum(bool(r[2]) for r in results)} Perl/TS differences")
        print(sum(bool(r[8]) and r[3].startswith("Exact integer") for r in results),
              "intentional arithmetic differences",flush=True)
        return int(passed != len(results))


if __name__ == "__main__":
    raise SystemExit(main())
