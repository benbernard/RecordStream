"""Regressions from the bug hunt on the first native release.

Each check states the correct result directly. Several differ from Perl
on purpose: the reference kept a stray quote, changed a field's type in a
filter, or printed a wrong packet time. Run from the checkout root after
building: python3 native/tests/hunt.py
"""

import http.server
import json
import os
from pathlib import Path
import shutil
import sqlite3
import stat
import struct
import subprocess as sp
import sys
import tarfile
import tempfile
import threading

ROOT = Path(__file__).resolve().parents[2]
RECS = os.environ.get("RECS_NATIVE", str(ROOT / "native/target/release/recs"))
FAILED = []
COUNT = 0


def run(args, data=b"", cwd=None, env=None):
    if isinstance(data, str):
        data = data.encode()
    p = sp.run([RECS, *args], input=data, capture_output=True, timeout=30, cwd=cwd,
               env=env)
    return p.stdout.decode(), p.stderr.decode(), p.returncode


def check(name, ok, detail=""):
    global COUNT
    COUNT += 1
    if not ok:
        FAILED.append(name)
        print(f"FAIL {name}\n     {detail}", file=sys.stderr)


def expect(name, args, data, stdout=None, status=0, stderr=None, cwd=None):
    out, err, code = run(args, data, cwd)
    ok = code == status
    if stdout is not None:
        ok &= out == stdout
    if stderr is not None:
        # "" requires silence. Any other text must appear in the message.
        ok &= err == "" if stderr == "" else stderr in err
    check(name, ok, f"{args}\n     status {code}\n     stdout {out!r}\n     stderr {err!r}")
    return out, err, code


def rows(text):
    return [json.loads(line) for line in text.splitlines()]


def csv():
    # A blank after the closing quote is padding, as a blank before the
    # opening quote already was. CSV_XS kept the quote in the value.
    expect("fromcsv blanks after a quoted field", ["fromcsv", "--header"],
           'a,b\n1,"2" \n"x" ,"y"\n"p,q"\t,"z"\n',
           '{"a":"1","b":"2"}\n{"a":"x","b":"y"}\n{"a":"p,q","b":"z"}\n')
    expect("fromcsv blanks after a quoted field, tab delimiter",
           ["fromcsv", "-d", "\t"], '"a" \t"b"\n', '{"0":"a","1":"b"}\n')
    expect("fromcsv doubled quote before padding", ["fromcsv"],
           '1,"a ""q"" b" ,2\n', '{"0":"1","1":"a \\"q\\" b","2":"2"}\n')
    # --quote '' turns quoting off, so a double quote is an ordinary
    # character and cannot swallow the delimiter after it.
    expect("fromcsv without quoting", ["fromcsv", "--quote", ""],
           '"a,b",c\n5" pipe,x\n',
           '{"0":"\\"a","1":"b\\"","2":"c"}\n{"0":"5\\" pipe","1":"x"}\n')
    expect("fromcsv without quoting keeps an explicit escape",
           ["fromcsv", "--quote", "", "--escape", "\\"],
           'a\\,b,c\n', '{"0":"a,b","1":"c"}\n')


def skipped(what):
    """A check that cannot run here must still run in CI."""
    check(f"CI can run the checks that need {what}", not os.environ.get("CI"))


def unreadable(tmp):
    if os.geteuid() == 0:
        return skipped("an ordinary user")
    for name, value in (("r1", 1), ("no", 9), ("r2", 2)):
        (tmp / name).write_text(json.dumps({"a": value}) + "\n")
    (tmp / "no").chmod(0)
    try:
        files = ["r1", "no", "r2"]
        for args, want in (
            (["xform", "{{b}}=1"], '{"a":1,"b":1}\n{"a":2,"b":1}\n'),
            (["grep", "1"], '{"a":1}\n{"a":2}\n'),
            (["eval", "{{a}}"], "1\n2\n"),
            (["sort", "-k", "a"], '{"a":1}\n{"a":2}\n'),
        ):
            # The other files are still read, and the command ends with 1.
            expect(f"unreadable file among several, {args[0]}", args + files, b"",
                   want, status=1, stderr="Can't open no: Permission denied", cwd=tmp)
        for args in (["xform", "{{b}}=1"], ["grep", "1"], ["sort", "-k", "a"],
                     ["fromsplit"]):
            out, err, code = run(args + ["no"], cwd=tmp)
            check(f"unreadable only file, {args[0]}",
                  out == "" and "Can't open no: Permission denied" in err
                  and code == 1, (out, err, code))
    finally:
        (tmp / "no").chmod(0o600)


def chain():
    data = '{"n":1,"g":"a"}\n{"n":5,"g":"b"}\n'
    want = '{"count":1,"g":"a"}\n{"count":1,"g":"b"}\n'
    # Explorer adds --lang to each exported collate. A later chain stage
    # dropped the option and everything after it, leaving one empty row.
    for first in (["recs-sort", "-k", "n"], ["recs-grep", "1"], ["recs-xform", "{{z}}=1"]):
        out, err, code = run(["chain", *first, "|", "recs-collate", "--lang", "js",
                              "-k", "g", "-a", "count"], data)
        check(f"chain keeps collate --lang js after {first[0]}",
              out == want and code == 0, (out, err, code))
    expect("chain keeps a third stage after collate --lang js",
           ["chain", "recs-grep", "1", "|", "recs-collate", "--lang", "js", "-k", "g",
            "-a", "count", "|", "recs-sort", "-k", "g=-lex"], data,
           '{"count":1,"g":"b"}\n{"count":1,"g":"a"}\n')
    # The option is not misread as an input file of the stage either.
    out, err, code = run(["chain", "recs-grep", "1", "|", "recs-collate", "-k", "g",
                          "--lang", "js", "-a", "count"], data)
    check("chain never reduces a collate with --lang to no aggregators",
          out == want or code != 0, (out, err, code))


def multiplex():
    data = '{"g":"a","v":1}\n{"g":"b","v":2}\n{"g":"a","v":3}\n'
    want = '{"g":"a","sum_v":4}\n{"g":"b","sum_v":2}\n'
    # The usage line and both examples in the help use this separator.
    expect("multiplex -- before the child", ["multiplex", "-k", "g", "--",
                                              "recs-collate", "-a", "sum,v"], data, want)
    expect("multiplex without the separator", ["multiplex", "-k", "g",
                                                "recs-collate", "-a", "sum,v"], data, want)
    expect("multiplex help example", ["multiplex", "-k", "thread", "--", "recs-eval",
                                      "{{nbr}} = ++$nbr"],
           '{"thread":1}\n{"thread":2}\n{"thread":1}\n', "1\n1\n2\n")
    expect("multiplex -- inside a chain",
           ["chain", "recs-grep", "1", "|", "recs-multiplex", "-k", "g", "--",
            "recs-collate", "-a", "sum,v"], data, want)


def normalizetime():
    data = '{"t":10}\n{"t":11.2}\n{"t":13}\n{"t":14.9}\n'
    for threshold, want in (("1.5", [9, 9, 12, 12]), ("0.5", [10, 11, 13, 14.5]),
                            (".5", [10, 11, 13, 14.5]), ("2.", [10, 10, 10, 14]),
                            ("90.0", [0, 0, 0, 0]), ("2", [10, 10, 10, 14])):
        out, err, code = run(["normalizetime", "-k", "t", "-e", "-n", threshold], data)
        got = [r["n_t"] for r in rows(out)] if code == 0 else err
        check(f"normalizetime -n {threshold}", got == want, got)
    out, _, _ = run(["normalizetime", "-k", "t", "-e", "-n", "1.5"], data)
    check("normalizetime whole periods print without a fraction",
          out.splitlines()[0] == '{"n_t":9,"t":10}', out)
    out, _, _ = run(["normalizetime", "-k", "t", "-e", "-s", "-n", "1.5"], data)
    check("normalizetime strict fractional",
          [r["n_t"] for r in rows(out)] == [9, 10.5, 12, 13.5], out)
    expect("normalizetime rejects a zero threshold",
           ["normalizetime", "-k", "t", "-e", "-n", "0.0"], data, status=1)


def quoted_numbers():
    # A filter returns its input. A comparison used to rewrite a quoted
    # number in the record as a JSON number.
    for code in ("{{v}} > 5", "{{v}} == 12", "{{v}} != 7", "{{v}} <= 12",
                 "1 < {{v}} < 20", "!({{v}} < 5)", "{{t}} eq 'b' || {{v}} > 5"):
        expect(f"grep {code} keeps the quoted number", ["grep", code],
               '{"t":"a","v":"12"}\n', '{"t":"a","v":"12"}\n')
    expect("grep on a CSV column keeps every field a string",
           ["chain", "recs-fromcsv", "--header", "|", "recs-grep", "{{n}} > 5"],
           "id,n\n7,12\n8,3\n", '{"id":"7","n":"12"}\n')
    expect("grep keeps quoted operands on both sides", ["grep", "{{v}} > {{w}}"],
           '{"v":"12","w":"3"}\n', '{"v":"12","w":"3"}\n')
    expect("grep keeps a nested quoted number", ["grep", "{{a/b}} >= 7"],
           '{"a":{"b":"7"}}\n', '{"a":{"b":"7"}}\n')
    expect("grep -v keeps the quoted number", ["grep", "-v", "{{v}} > 50"],
           '{"v":"12"}\n', '{"v":"12"}\n')
    expect("assert keeps the quoted number", ["assert", "{{v}} > -100"],
           '{"v":"12"}\n', '{"v":"12"}\n')
    out, _, _ = run(["xform", "{{x}} = {{v}} > 5"], '{"v":"12"}\n')
    check("xform comparison leaves its operand quoted", out.startswith('{"v":"12",'), out)
    expect("an assignment may still change the type", ["xform", "{{v}} = {{v}} + 0"],
           '{"v":"12"}\n', '{"v":12}\n')


def toptable():
    out, _, _ = run(["toptable", "-x", "x", "-v", "v", "--sort", "x=nat"],
                    '{"x":-1,"v":1}\n{"x":-2,"v":2}\n{"x":0.5,"v":3}\n{"x":0.25,"v":4}\n')
    check("toptable --sort x=nat is numeric", out.splitlines()[1] == "|x|-2|-1|0.25|0.5|", out)
    out, _, _ = run(["toptable", "-x", "x", "-v", "v", "--sort", "x=-natural"],
                    '{"x":9,"v":1}\n{"x":10,"v":2}\n')
    check("toptable --sort x=-natural", out.splitlines()[1] == "|x|10|9|", out)
    out, _, _ = run(["toptable", "-x", "a", "-v", "v"],
                    '{"a":"x","v":1}\n{"a":true,"v":2}\n{"a":"y","v":3}\n')
    check("toptable labels a true column", out.splitlines()[1] == "|a|x|1|y|", out)
    out, _, _ = run(["toptable", "-y", "a", "-v", "v"],
                    '{"a":false,"v":1}\n{"a":true,"v":2}\n')
    check("toptable labels a false row", "|0||1|" in out and "|1||2|" in out, out)
    expect("toptable rejects an unknown sort type",
           ["toptable", "-x", "a", "-v", "v", "--sort", "a=numric"],
           '{"a":9,"v":1}\n{"a":10,"v":2}\n', status=1,
           stderr="Not a valid comparator: numric")
    plain, _, _ = run(["toptable", "-x", "x", "-v", "v"], '{"x":"a","v":1}\n')
    out, _, code = run(["toptable", "-x", "x", "-v", "v", "--pin", "x"], '{"x":"a","v":1}\n')
    check("toptable ignores a pin without a value", out == plain and "|1|" in out and code == 0, out)


def partial_input():
    # A chart or a conversion of part of the input looks complete.
    expect("tochart stops at a malformed line", ["tochart", "-k", "v", "--no-color"],
           '{"v":5}\n{"v":', status=1, stderr="malformed JSON record on line 2")
    expect("expandjson stops at a malformed line", ["expandjson", "-k", "a"],
           '{"a":"[1]"}\n{"a":"[2]"\n{"a":"[3]"}\n', '{"a":[1]}\n', status=1,
           stderr="line 2")
    expect("parsedate stops at a malformed line", ["parsedate", "-k", "a"],
           'junk\n', "", status=1, stderr="line 1")
    expect("expandjson skips blank lines", ["expandjson", "-k", "a"],
           '{"a":"[1]"}\n\n{"a":"[3]"}\n', '{"a":[1]}\n{"a":[3]}\n')


def xml(tmp):
    plist = ('<?xml version="1.0"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" '
             '"http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0">'
             '<dict><key>a</key></dict></plist>')
    # A non-validating reader ignores an external DTD. It is never fetched.
    expect("fromxml with a PUBLIC doctype", ["fromxml", "--element", "dict"], plist,
           '{"key":["a"]}\n')
    expect("fromxml with a SYSTEM doctype", ["fromxml", "--element", "a"],
           '<!DOCTYPE r SYSTEM "r.dtd"><r><a>1</a></r>', '{"value":"1"}\n')
    expect("fromxml still refuses an external entity", ["fromxml", "--element", "a"],
           '<!DOCTYPE r [<!ENTITY x SYSTEM "file:///etc/hostname">]><r><a>&x;</a></r>',
           "", status=255, stderr="unknown entity")
    expect("fromxml internal entity in an attribute", ["fromxml", "--element", "a"],
           '<!DOCTYPE r [<!ENTITY e "v">]><r><a x="&e;">&e;</a></r>',
           '{"content":"v","x":"v"}\n')
    expect("fromxml every requested attribute of one element",
           ["fromxml", "--element", "a,b", "--nested"],
           '<r><i a="1" b="2"/><i b="3"/></r>',
           '{"element":"a","value":"1"}\n{"element":"b","value":"2"}\n'
           '{"element":"b","value":"3"}\n')
    (tmp / "x y.xml").write_text("<r><a>1</a></r>")
    for name, source in (("plain path", str(tmp / "x y.xml")),
                         ("relative path", "x y.xml"),
                         ("encoded file URI", f"file://{tmp}/x%20y.xml"),
                         ("localhost file URI", f"file://localhost{tmp}/x%20y.xml"),
                         ("literal file URI", f"file:{tmp}/x y.xml")):
        expect(f"fromxml reads a {name}", ["fromxml", "--element", "a", source], b"",
               '{"value":"1"}\n', cwd=tmp)
    (tmp / "a1.xml").write_text(
        '<feed><link rel="next" href="a2.xml"/><entry><id>a1</id></entry></feed>')
    (tmp / "x y1.xml").write_text(
        '<feed><link rel="next" href="a2.xml"/><entry><id>s1</id></entry></feed>')
    (tmp / "a2.xml").write_text("<feed><entry><id>a2</id></entry></feed>")
    (tmp / "b.xml").write_text("<feed><entry><id>b1</id></entry></feed>")
    # A feed is finished before the next argument, and a relative link
    # names a page beside the one that contains it.
    expect("fromatomfeed follows a page before the next feed",
           ["fromatomfeed", f"file:{tmp}/a1.xml", f"file:{tmp}/b.xml"], b"",
           '{"id":"a1"}\n{"id":"a2"}\n{"id":"b1"}\n')
    expect("fromatomfeed follows a page from an encoded localhost file URI",
           ["fromatomfeed", f"file://localhost{tmp}/x%20y1.xml"], b"",
           '{"id":"s1"}\n{"id":"a2"}\n')
    expect("fromatomfeed --max counts within the first feed",
           ["fromatomfeed", "--max", "2", "a1.xml", "b.xml"], b"",
           '{"id":"a1"}\n{"id":"a2"}\n', cwd=tmp)
    site = tmp / "site"
    (site / "feeds").mkdir(parents=True)
    (site / "feeds/p1.xml").write_text(
        '<feed><link rel="next" href="more/../p2.xml?x=1"/><entry><id>1</id></entry></feed>')
    (site / "feeds/p2.xml").write_text(
        '<feed><link rel="next" href="/p3.xml"/><entry><id>2</id></entry></feed>')
    (site / "p3.xml").write_text(
        '<feed><link rel="next" href="file:///etc/hostname"/><entry><id>3</id></entry></feed>')

    (site / "new").mkdir()
    (site / "new/q1.xml").write_text(
        '<feed><link rel="next" href="q2.xml"/><entry><id>q1</id></entry></feed>')
    (site / "new/q2.xml").write_text("<feed><entry><id>q2</id></entry></feed>")

    class Quiet(http.server.SimpleHTTPRequestHandler):
        def __init__(self, *args):
            super().__init__(*args, directory=str(site))

        def do_GET(self):
            if self.path != "/moved":
                return super().do_GET()
            self.send_response(302)
            self.send_header("Location", "/new/q1.xml")
            self.send_header("Content-Length", "0")
            self.end_headers()

        def log_message(self, *args):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Quiet)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        url = f"http://127.0.0.1:{server.server_address[1]}/feeds/p1.xml"
        # The last page names a local file. A remote feed cannot do that:
        # the link is refused and the status says pages are missing.
        expect("fromatomfeed resolves relative next links", ["fromatomfeed", url], b"",
               '{"id":"1"}\n{"id":"2"}\n{"id":"3"}\n', status=1,
               stderr="Cannot follow the next link")
        # A link is relative to the page that answered, not the one asked for.
        expect("fromatomfeed resolves a link against the redirected address",
               ["fromatomfeed", f"http://127.0.0.1:{server.server_address[1]}/moved"], b"",
               '{"id":"q1"}\n{"id":"q2"}\n')
    finally:
        server.shutdown()
    # A page that arrives on a pipe may have come from anywhere. Only a
    # page that is a file names files beside it.
    (tmp / "secret.xml").write_text("<feed><entry><id>SECRET</id></entry></feed>")
    piped = f'<feed><link rel="next" href="{tmp}/secret.xml"/><entry><id>1</id></entry></feed>'
    for link in (f"{tmp}/secret.xml", "secret.xml", f"file:{tmp}/secret.xml"):
        page = piped.replace(f"{tmp}/secret.xml", link)
        p = sp.run([RECS, "fromatomfeed", "/dev/stdin"], input=page.encode(),
                   capture_output=True, timeout=30, cwd=tmp)
        check(f"a piped feed cannot name the local file {link}",
              p.stdout == b'{"id":"1"}\n' and p.returncode == 1, (p.stdout, p.stderr))


def pcap(tmp):
    out, _, _ = run(["fromtcpdump", "perl/tests/files/test-capture1.pcap"], cwd=ROOT)
    stamps = [r["timestamp"] for r in rows(out)]
    # 1294004869 s and 88858 us is .088858. Perl printed .88858, which
    # sorts after the following packet.
    check("fromtcpdump pads microseconds",
          stamps[:2] == ["1294004869.088858", "1294004869.160748"]
          and stamps == sorted(stamps, key=float), stamps[:3])

    def ip(payload, fragment=0, total=None):
        return (struct.pack("!BBHHHBBH", 0x45, 0, len(payload) + 20 if total is None else total,
                            1, fragment, 64, 17, 0) + b"\x0a\0\0\1\x0a\0\0\2" + payload)

    def eth(payload, kind=b"\x08\0"):
        return b"\1" * 6 + b"\2" * 6 + kind + payload

    udp = struct.pack("!HHHH", 1000, 2000, 10, 0) + b"hi"
    good = eth(ip(udp))
    packets = [
        ("udp", good),
        ("ip", eth(ip(b"tail", 0x10))),             # a later fragment
        ("udp", eth(ip(udp, total=0))),             # segmentation offload
        ("ethernet", b"\1" * 10),                   # shorter than a header
        ("ip", good[:40]),                          # snap length inside UDP
        ("arp", eth(struct.pack("!HHBBH", 1, 0x800, 6, 4, 9) + b"\0" * 20, b"\x08\x06")),
        ("udp", good),
    ]
    capture = struct.pack("<IHHiIII", 0xA1B2C3D4, 2, 4, 0, 0, 65535, 1)
    for second, (_, frame) in enumerate(packets, 1):
        capture += struct.pack("<IIII", second, 5, len(frame), len(frame)) + frame
    (tmp / "odd.pcap").write_bytes(capture)
    for mode in ([], ["--ts"]):
        out, err, code = run([*mode, "fromtcpdump", str(tmp / "odd.pcap")])
        got = rows(out)
        # One odd packet must not end the capture. Each is reported at the
        # deepest layer that could be decoded.
        check(f"fromtcpdump keeps every packet {mode}",
              code == 0 and [r["type"] for r in got] == [kind for kind, _ in packets],
              (code, err, [r.get("type") for r in got]))
        check(f"fromtcpdump unknown ARP opcode {mode}", got and got[5]["arp"]["opcode"] == 9, out)
        check(f"fromtcpdump timestamps {mode}",
              got and got[0]["timestamp"] == "1.000005", out)


def options():
    # The snippet commands bundle a short option with its value.
    expect("assert -dTEXT", ["assert", "-dtoo-big", "{{a}}<3"], '{"a":5}\n', "", status=255,
           stderr="Assertion failed! too-big")
    expect("assert -dTEXT passes", ["assert", "-dtoo-big", "{{a}}<9"], '{"a":5}\n', '{"a":5}\n')
    expect("annotate -kKEY", ["annotate", "-kb", "{{z}}=1"], '{"b":1}\n', '{"b":1,"z":1}\n')
    expect("a leading minus in an expression is not an option", ["eval", "-{{a}}"],
           '{"a":5}\n', "-5\n")
    # Getopt takes a help option wherever it stands among the options.
    for args, first in (
        (["xform", "-B", "1", "--help"], "Usage: recs-xform"),
        (["fromcsv", "--header", "--help"], "Usage: recs-fromcsv"),
        (["toptable", "-x", "a", "-y", "b", "--help"], "Usage: recs-toptable"),
        (["multiplex", "-k", "a", "--help"], "Usage: recs-multiplex"),
        (["sort", "-k", "a", "--help"], "Usage: recs-sort"),
        (["collate", "-k", "a", "--show-aggregator", "sum"], "Usage: sum,<field>"),
        (["collate", "-k", "a", "--list-aggregators"], "array: "),
    ):
        out, err, code = run(args)
        check(f"help after other options: {' '.join(args)}",
              out.startswith(first) and err == "" and code == 1, (out[:80], err, code))
    expect("--help as an option value is not a request for help",
           ["grep", "-e", '{{a}} eq "--help"'], '{"a":"--help"}\n', '{"a":"--help"}\n')
    expect("--help after the expression is not hoisted", ["eval", '"--help"'], '{"a":1}\n',
           "--help\n")
    # perl -M takes the rest of a use statement.
    expect("eval -M 'Module qw(names)'", ["eval", "-M", "List::Util qw(sum)", "sum(1,2)"],
           '{"a":1}\n', "3\n")
    expect("eval -MModule=name", ["eval", "-MList::Util=max", "max(1,7)"], '{"a":1}\n', "7\n")
    version, _, _ = run(["--version"])
    check("--version names the native build", version.startswith("recs/4.0.25 (native, "), version)
    for flag in ("-V", "-v"):
        expect(f"recs {flag} is --version", [flag], b"", version)


def assertions(tmp):
    (tmp / "ok").write_text('{"a":1}\n')
    (tmp / "bad").write_text('{"a":5}\n')
    # Naming the failing file is the point of the line.
    expect("assert names the file that failed", ["assert", "{{a}}<3", "ok", "bad"], b"",
           '{"a":1}\n', status=255, stderr="Filename: bad\nLine: 2", cwd=tmp)
    expect("assert -d names the file that failed", ["assert", "-d", "why", "{{a}}<3", "bad"],
           b"", "", status=255, stderr="Filename: bad", cwd=tmp)


def chain_stages(tmp):
    data = '{"b":2}\n{"b":1}\n'
    (tmp / "b").write_text("")
    (tmp / "data.json").write_text('{"b":7}\n')
    # The value of a stage's last option is not a file operand, whatever
    # the current directory holds.
    for stage, want in (
        (["recs-sort", "-k", "b"], '{"b":1}\n{"b":2}\n'),
        (["recs-tocsv", "-k", "b"], "b\n2\n1\n"),
        (["recs-collate", "-a", "sum,b", "-k", "b"], '{"b":2,"sum_b":2}\n{"b":1,"sum_b":1}\n'),
        (["recs-topn", "-n", "1", "-k", "b"], data),
        (["recs-delta", "-k", "b"], '{"b":-1}\n'),
    ):
        expect(f"chain {stage[0]} beside a file named like its key", ["chain", *stage],
               data, want, cwd=tmp)
    expect("chain after a shell stage beside a file named like its key",
           ["chain", "recs-grep", "1", "|", "cat", "|", "recs-sort", "-k", "b"], data,
           '{"b":1}\n{"b":2}\n', cwd=tmp)
    expect("--ts chain beside a file named like its key", ["--ts", "chain", "sort", "-k", "b"],
           data, '{"b":1}\n{"b":2}\n', cwd=tmp)
    expect("chain still reads a real file operand", ["chain", "recs-sort", "-k", "b", "data.json"],
           data, '{"b":7}\n', cwd=tmp)
    # A stage that cannot run must not turn into a no-op with status 0.
    for stage, message in ((["recs-srot", "-k", "b"], "recs-srot is not a recs command"),
                           (["nosuchfilter-7c1", "x"], "nosuchfilter-7c1: command not found"),
                           (["recs-toparquet", "y.pq"], "recs-toparquet is not a recs command")):
        expect(f"chain refuses the missing stage {stage[0]}",
               ["chain", "recs-grep", "1", "|", *stage, "|", "recs-totable"], data, "",
               status=1, stderr=message, cwd=tmp)
    check("chain wrote nothing for a refused stage", not (tmp / "y.pq").exists())
    expect("chain runs a shell stage given as one word",
           ["chain", "recs-grep", "1", "|", "grep 2", "|", "recs-eval", "{{b}}"], data, "2\n")
    grouped = '{"g":"a","v":1}\n{"g":"a","v":5}\n'
    for mode in ([], ["--ts"]):
        prefix = "" if mode else "recs-"
        # A record made by collate is a hash for flatten, as in a pipe.
        expect(f"chain flatten opens a collated record {mode}",
               [*mode, "chain", prefix + "collate", "-k", "g", "-a", "firstrec", "|",
                prefix + "flatten", "--deep", "firstrec", "|", prefix + "tocsv"], grouped,
               "firstrec-g,firstrec-v,g\na,1,a\n")
    rising = "".join('{"v":%d}\n' % n for n in (1, 2, 3, 4))
    # The substream ends once, in a chain as in a pipe.
    expect("chain substream --end stops the stream",
           ["chain", "recs-grep", "1", "|", "recs-substream", "-e", "{{v}} == 2"], rising,
           '{"v":1}\n{"v":2}\n')
    expect("chain substream does not begin a second range",
           ["chain", "recs-grep", "1", "|", "recs-substream", "-b", "{{v}} == 2", "-e",
            "{{v}} == 3"], rising * 2, '{"v":2}\n{"v":3}\n')
    expect("multiplex substream ends each group once",
           ["multiplex", "-k", "g", "--", "recs-substream", "-e", "{{v}} == 2"],
           '{"g":1,"v":1}\n{"g":2,"v":1}\n{"g":1,"v":2}\n{"g":2,"v":2}\n{"g":1,"v":3}\n',
           '{"g":1,"v":1}\n{"g":2,"v":1}\n{"g":1,"v":2}\n{"g":2,"v":2}\n')


def numbers(tmp):
    counter = "".join('{"c":%s}\n' % n for n in ("0", "5", "5", "0", "7"))
    # 5 - 0 is 5. Perl tested truth, so a counter at zero lost its delta.
    for mode in ([], ["--ts"]):
        expect(f"delta of zero values {mode}", [*mode, "delta", "-k", "c"], counter,
               '{"c":5}\n{"c":0}\n{"c":-5}\n{"c":7}\n')
    expect("delta of a missing value is null", ["delta", "-k", "c"],
           '{"c":1}\n{}\n{"c":4}\n{"c":""}\n{"c":"0"}\n{"c":"2"}\n',
           '{"c":null}\n{"c":null}\n{"c":null}\n{"c":null}\n{"c":2}\n')
    sparse = '{"v":10}\n{"v":20}\n{}\n{"v":null}\n'
    # A record without the field is not a sample of 0.
    out, _, code = run(["collate", "-a", "avg,v", "-a", "var,v", "-a", "stddev,v", "-a", "ct",
                        "-a", "sum,v"], sparse)
    got = rows(out)[0] if code == 0 else {}
    check("avg, var and stddev skip a missing value",
          [float(got.get(k, -1)) for k in ("avg_v", "var_v", "stddev_v")] == [15, 25, 5]
          and got.get("ct") == 4 and got.get("sum_v") == 30, out)
    out, err, code = run(["collate", "-a", "corr,x,y", "-a", "cov,x,y"],
                         '{"x":1,"y":2}\n{"x":2,"y":4}\n{"x":3}\n{"y":9}\n')
    got = rows(out)[0] if code == 0 else {}
    check("corr and cov use complete pairs only",
          float(got.get("corr_x_y", 0)) == 1 and float(got.get("cov_x_y", 0)) == 0.5
          and "uninitialized" not in err, (out, err))
    expect("avg of no values is null", ["collate", "-k", "g", "-a", "avg,v"],
           '{"g":1}\n{"g":2,"v":4}\n', '{"avg_v":null,"g":1}\n{"avg_v":4.0,"g":2}\n')
    out, _, _ = run(["collate", "-i", "-a", "avg,v"], '{"v":10}\n{}\n{"v":20}\n')
    check("incremental avg skips a missing value",
          [float(r["avg_v"]) for r in rows(out)][:3] == [10, 10, 15], out)
    # The record holding the minimum is the one min reports beside it.
    expect("recformin skips a record without the field",
           ["collate", "-a", "recformin,v", "-a", "min,v"],
           '{"i":1,"v":5}\n{"i":2}\n{"i":3,"v":3}\n',
           '{"min_v":3,"recformin_v":{"i":3,"v":3}}\n', stderr="")
    expect("recformax skips a record without the field",
           ["collate", "-a", "recformax,v", "-a", "max,v"],
           '{"i":2}\n{"i":1,"v":-5}\n{"i":3,"v":-3}\n',
           '{"max_v":-3,"recformax_v":{"i":3,"v":-3}}\n')
    expect("recformax keeps the later record of a tie", ["collate", "-a", "recformax,v"],
           '{"i":1,"v":2}\n{"i":2,"v":2}\n', '{"recformax_v":{"i":2,"v":2}}\n')
    nested = '{"w":5}\n{"n":{"x":1},"w":1}\n{"n":{"x":2},"w":2}\n{"n":{"x":1},"w":3}\n'
    # The groups do not depend on which record comes first.
    expect("collate keeps a nested key the first record lacks",
           ["collate", "-k", "n/x", "-a", "ct", "-a", "sum,w"], nested,
           '{"ct":1,"n":{"x":""},"sum_w":5}\n{"ct":2,"n":{"x":1},"sum_w":4}\n'
           '{"ct":1,"n":{"x":2},"sum_w":2}\n')
    expect("collate keeps a nested key beside a plain one", ["collate", "-k", "g,n/x", "-a", "ct"],
           '{"g":"a"}\n{"g":"a","n":{"x":1}}\n',
           '{"ct":1,"g":"a","n":{"x":""}}\n{"ct":1,"g":"a","n":{"x":1}}\n')
    expect("multiplex keeps a nested key the first record lacks",
           ["multiplex", "-k", "n/x", "recs-collate", "-a", "sum,w"], nested,
           '{"n/x":"","sum_w":5}\n{"n/x":1,"sum_w":4}\n{"n/x":2,"sum_w":2}\n')
    out, _, _ = run(["topn", "-n", "1", "-k", "n/x"], nested)
    check("topn keeps a nested key the first record lacks", [r["w"] for r in rows(out)] == [5, 1, 2], out)
    (tmp / "db.json").write_text('{"id":1,"n":"one"}\n{"id":2,"n":"two"}\n')
    right = '{"id":1,"v":"a"}\n{"id":1,"w":"b"}\n{"id":3,"v":"c"}\n'
    # An inner join with accumulation printed nothing at all.
    expect("join --accumulate-right prints the matched records",
           ["join", "--accumulate-right", "id", "id", "db.json"], right,
           '{"id":1,"n":"one","v":"a","w":"b"}\n', cwd=tmp)
    expect("join --accumulate-right --left adds the unmatched db records",
           ["join", "--accumulate-right", "--left", "id", "id", "db.json"], right,
           '{"id":1,"n":"one","v":"a","w":"b"}\n{"id":2,"n":"two"}\n', cwd=tmp)
    expect("join --left is unchanged", ["join", "--left", "id", "id", "db.json"], right,
           '{"id":1,"n":"one","v":"a"}\n{"id":1,"n":"one","w":"b"}\n{"id":2,"n":"two"}\n',
           cwd=tmp)
    expect("join --operation can call record methods on $i",
           ["join", "--operation", '$d->{x} = $i->get("v") . "/" . ref($i)', "id", "id",
            "db.json"], '{"id":2,"v":"b"}\n',
           '{"id":2,"n":"two","x":"b/App::RecordStream::Record"}\n', cwd=tmp)


def dates():
    env = dict(os.environ, TZ="America/New_York")
    # Each is a form JavaScript's Date accepts, with the instant it gives.
    for text, want in (
        ("Dec 25, 2024 10:00:00", "2024-12-25T15:00:00.000Z"),
        ("25 Dec 2024", "2024-12-25T05:00:00.000Z"),
        ("Dec 25 2024", "2024-12-25T05:00:00.000Z"),
        ("Wed Dec 25 10:00:00 2024", "2024-12-25T15:00:00.000Z"),
        ("2024-12-25 10:00:00 UTC", "2024-12-25T10:00:00.000Z"),
        ("2024-12-25T10:00Z", "2024-12-25T10:00:00.000Z"),
        ("2024-12-25T10:00:00+0530", "2024-12-25T04:30:00.000Z"),
        ("12/25/2024 10:00", "2024-12-25T15:00:00.000Z"),
        ("12/25/2024 10:00 PM", "2024-12-26T03:00:00.000Z"),
        ("2024/12/25 10:00:00", "2024-12-25T15:00:00.000Z"),
        ("2024-12", "2024-12-01T00:00:00.000Z"),
        ("2024", "2024-01-01T00:00:00.000Z"),
        ("2024-12-25", "2024-12-25T00:00:00.000Z"),
        ("2024-12-25T10:00:00.5Z", "2024-12-25T10:00:00.500Z"),
    ):
        out, err, code = run(["parsedate", "-k", "d"], json.dumps({"d": text}) + "\n", env=env)
        got = rows(out)[0].get("parsed_d") if out else None
        check(f"parsedate {text}", got == want and code == 0, (out, err, code))
    # A record is never dropped without a word.
    expect("parsedate keeps and reports a value it cannot parse", ["parsedate", "-k", "d"],
           '{"d":"garbage","id":1}\n{"d":"2024-12-25","id":2}\n{"id":3}\n',
           '{"d":"garbage","id":1}\n{"d":"2024-12-25","id":2,"parsed_d":"2024-12-25T00:00:00.000Z"}\n'
           '{"id":3}\n', status=1, stderr="Cannot parse date from key 'd', value: garbage")


def javascript():
    import shutil
    if not (shutil.which("node") or shutil.which("bun")):
        return skipped("node or bun")
    one = '{"a":1}\n'
    # d, i, A, B, filename, $a and $b are ordinary names in a snippet.
    expect("JS xform declares d", ["--ts", "xform", 'const d = new Date(0); r.set("t", d.toISOString())'],
           one, '{"a":1,"t":"1970-01-01T00:00:00.000Z"}\n')
    expect("JS grep declares i", ["grep", "--lang", "js", "let i = 5; {{a}} < i"], one, one)
    expect("JS annotate declares d", ["--ts", "annotate", "-k", "a", "const d = 1; {{z}} = d"],
           one, '{"a":1,"z":1}\n')
    expect("JS grep declares A, filename and $a",
           ["--ts", "grep", 'const A = 2; var filename = "x"; let $a = 1; r.get("a") < A'], one, one)
    expect("JS xform still sees its neighbours in B", ["--ts", "xform", "-B", "1", 'r.set("p", B.length)'],
           '{"a":1}\n{"a":2}\n', '{"a":1,"p":0}\n{"a":2,"p":1}\n')
    expect("JS eval with a trailing comment", ["--ts", "eval", 'r.get("a") + 1 // next'], one, "2\n")
    expect("JS grep with a leading comment", ["--ts", "grep", '// first\nr.get("a") == 1'], one, one)
    pair = '{"k":"a","v":1}\n{"k":"b","v":5}\n'
    # The command multiplex runs under --ts is a JavaScript command too.
    expect("--ts multiplex runs a JS xform", ["--ts", "multiplex", "-k", "k", "--", "xform", 'r.set("n", 1)'],
           pair, '{"k":"a","n":1,"v":1}\n{"k":"b","n":1,"v":5}\n')
    expect("--ts multiplex runs a JS grep", ["--ts", "multiplex", "-k", "k", "--", "grep", 'r.get("v") > 1'],
           pair, '{"k":"b","v":5}\n')
    expect("--ts multiplex eval has JavaScript meaning", ["--ts", "multiplex", "-k", "k", "--", "eval", '"5" + 1'],
           '{"k":1}\n', "51\n")


def later(tmp):
    """Reading inputs and naming what is wrong with them."""
    # A tar member may be named PKG/...: only a full ZIP signature is a ZIP.
    (tmp / "PKG").mkdir()
    (tmp / "PKG/data.jsonl").write_text('{"a":1}\n')
    with tarfile.open(tmp / "pk.tar", "w", format=tarfile.USTAR_FORMAT) as archive:
        archive.add(tmp / "PKG/data.jsonl", "PKG/data.jsonl")
    expect("fromarchive reads a tar whose first member starts with PK",
           ["fromarchive", "--name-key", "f", "pk.tar"], "", '{"a":1,"f":"PKG/data.jsonl"}\n',
           cwd=tmp)
    expect("fromre takes a pattern with a leading dash", ["fromre", r"-(\d)"], "a -5\n",
           '{"0":"5"}\n')
    expect("fromre still takes its options", ["fromre", "-k", "n", r"-(\d)"], "a -5\n",
           '{"n":"5"}\n')
    if sys.platform.startswith("linux"):
        out, err, code = run(["fromps", "--keys", "pid"])
        check("fromps takes the documented --keys", code == 0 and out
              and all(list(row) == ["pid"] for row in rows(out)), (out[:200], err, code))
    (tmp / "x.pcapng").write_bytes(bytes.fromhex("0a0d0d0a1c0000004d3c2b1a01000000") + b"\xff" * 8
                                   + bytes.fromhex("1c000000"))
    (tmp / "raw.pcap").write_bytes(struct.pack("<IHHiIII", 0xa1b2c3d4, 2, 4, 0, 0, 262144, 113))
    (tmp / "short.pcap").write_bytes(b"\xd4\xc3")
    (tmp / "text.pcap").write_bytes(b"this is not a capture file at all\n")
    for name, message in (("absent.pcap", "cannot open absent.pcap"),
                          ("x.pcapng", "x.pcapng is a pcapng capture"),
                          ("raw.pcap", "raw.pcap has link type 113"),
                          ("short.pcap", "short.pcap is not a pcap capture"),
                          ("text.pcap", "text.pcap is not a pcap capture")):
        expect(f"fromtcpdump says what is wrong with {name}", ["fromtcpdump", name], "", "",
               status=1, stderr=message, cwd=tmp)
    for command in ("xform", "grep", "annotate", "generate"):
        expect(f"{command} names a snippet file it cannot read", [command, "-E", "nope.pl"],
               '{"a":1}\n', status=1, stderr="Cannot read the snippet file nope.pl", cwd=tmp)
    env = dict(os.environ, TZ="America/New_York")
    for text, want in (("12/25/24", "2024-12-25T05:00:00.000Z"),
                       ("1/2/99 10:00", "1999-01-02T15:00:00.000Z"),
                       ("12/25/49", "2049-12-25T05:00:00.000Z"),
                       ("12/25/50", "1950-12-25T05:00:00.000Z")):
        out, err, code = run(["parsedate", "-k", "d"], json.dumps({"d": text}) + "\n", env=env)
        got = rows(out)[0].get("parsed_d") if out else None
        check(f"parsedate two-digit year {text}", got == want and code == 0, (out, err, code))
    # A nested group key belongs to every record, whatever the first holds.
    nested = '{"id":1}\n{"a":{"b":"x"},"id":2}\n{"a":{"b":"y"},"id":3}\n{"a":{"b":"x"},"id":4}\n'
    out, err, code = run(["collate", "-k", "a/b", "-a", "count"], nested)
    counts = sorted((row.get("a", {}).get("b"), row["count"]) for row in rows(out))
    check("collate groups by a nested key the first record lacks",
          code == 0 and counts == [("", 1), ("x", 2), ("y", 1)], (out, err, code))


def update_notice(tmp):
    # A notice left by an older installation names a version this one has.
    (tmp / "recs").mkdir()
    env = {k: v for k, v in os.environ.items() if k != "RECS_RUNTIME"}
    env["XDG_CONFIG_HOME"] = str(tmp)
    for version, said in (("0.0.1", False), ("999.0.0", True)):
        (tmp / "recs/update-available").write_text(json.dumps({"version": version}))
        out, err, code = run(["--ts", "grep", "true"], '{"a":1}\n', env=env)
        check(f"update notice for v{version}", out == '{"a":1}\n' and code == 0
              and (f"v{version} available" in err) == said, (out, err, code))


def review(tmp):
    """Defects the review of this change found."""
    # Too few complete pairs is no result for that group, not a fatal error.
    sparse = ('{"g":"a","x":1,"y":2}\n{"g":"a","x":2}\n'
              '{"g":"b","x":1,"y":1}\n{"g":"b","x":2,"y":3}\n{"g":"b","x":3,"y":3}\n')
    out, err, code = run(["collate", "-k", "g", "-a", "corr,x,y", "-a", "linreg,x,y"], sparse)
    got = {row["g"]: row for row in rows(out)}
    check("a group with one complete pair has no correlation",
          code == 0 and got["a"]["corr_x_y"] is None and got["a"]["linreg_x_y"] is None
          and abs(float(got["b"]["corr_x_y"]) - 0.8660254037844386) < 1e-12, (out, err, code))
    one = '{"a":1}\n'
    # A stage that exists but cannot be executed ends the chain as well.
    (tmp / "noexec").write_text("#!/bin/sh\ncat\n")
    if os.name == "posix" and os.geteuid() != 0:
        expect("chain refuses a stage it may not execute",
               ["chain", "recs-grep", "1", "|", str(tmp / "noexec"), "|", "recs-xform", "{{z}}=1"],
               one, "", status=1, stderr="cannot run")
    # Perl hands these to the shell, and exec finds cat without PATH.
    expect("chain runs a stage that starts with exec",
           ["chain", "recs-grep", "1", "|", "exec cat"], one, one)
    expect("chain runs a stage that starts with an assignment",
           ["chain", "recs-grep", "1", "|", "HUNT_VALUE=bar printenv HUNT_VALUE"], one, "bar\n")
    env = {k: v for k, v in os.environ.items() if k != "PATH"}
    out, err, code = run(["chain", "recs-grep", "1", "|", "cat"], one, env=env)
    check("chain runs a shell stage without PATH", (out, code) == (one, 0), (out, err, code))
    env = dict(os.environ, TZ="UTC")
    for text, want in (("Dec 2024", "2024-12-01T00:00:00.000Z"),
                       ("December 2024", "2024-12-01T00:00:00.000Z"),
                       ("2024-12", "2024-12-01T00:00:00.000Z"),
                       ("99-12", None), ("1/2/3", None), ("Dec 25, 24", None),
                       ("24-12-25", None), ("1-2-3", None),
                       ("2024-12-25", "2024-12-25T00:00:00.000Z")):
        out, err, code = run(["parsedate", "-k", "d"], json.dumps({"d": text}) + "\n", env=env)
        got = rows(out)[0].get("parsed_d")
        check(f"parsedate never invents a year for {text}",
              got == want and code == (0 if want else 1), (out, err, code))


def javascript_records():
    import shutil
    if not (shutil.which("node") or shutil.which("bun")):
        return skipped("node or bun")
    # Results stated here are those of the TypeScript recs.
    expect("JS grep passes on the record its snippet changed", ["--ts", "grep", "{{zz}} = 5; true"],
           '{"a":1}\n', '{"a":1,"zz":5}\n')
    pair = '{"a":1}\n{"a":2}\n'
    for value in ("true", '"s"', "0"):
        expect(f"JS xform keeps the record after return {value}",
               ["--ts", "xform", "if ({{a}} == 1) return " + value + "; {{b}} = 2"], pair,
               '{"a":1}\n{"a":2,"b":2}\n')
    expect("JS xform still drops the record after return null",
           ["--ts", "xform", "if ({{a}} == 1) return null; {{b}} = 2"], pair, '{"a":2,"b":2}\n')
    expect("JS key finds a field whose value is null", ["--ts", "xform", "{{n}}=1"],
           '{"n":null,"name":"John"}\n', '{"n":1,"name":"John"}\n')
    # A filter returns its input: JavaScript numbers must not round what
    # the snippet did not change.
    wide = '{"big":12345678901234567890,"f":1.0,"id":9007199254740993,"n":{"a":[9007199254740993]}}\n'
    for args in (["grep", "--lang", "js", "{{id}} > 5"], ["--ts", "grep", "true"],
                 ["--ts", "grep", "-v", "false"], ["--ts", "chain", "grep", "true"]):
        expect(f"JS filter keeps wide numbers: {' '.join(args)}", args, wide, wide)
    expect("JS filter keeps wide numbers beside a field it changed",
           ["--ts", "grep", "{{z}} = 1; true"], '{"id":9007199254740993}\n',
           '{"id":9007199254740993,"z":1}\n')
    group = '{"k":1,"v":1}\n{"k":1,"v":2}\n'
    expect("--ts multiplex runs a JS substream",
           ["--ts", "multiplex", "-k", "k", "--", "substream", "-b", 'r.get("v")===2'], group,
           '{"k":1,"v":2}\n')
    out, _, _ = run(["--ts", "toptable", "-x", "x", "-y", "y", "-v", "v"],
                    '{"x":true,"y":"a","v":1}\n{"x":false,"y":"b","v":2}\n')
    check("--ts toptable labels booleans true and false", "|x|true|false|" in out, out)


def installer(tmp):
    """A stub curl serves a local archive to the real install.sh."""
    if sys.platform == "win32":
        return
    served = tmp / "served"
    served.mkdir()
    stub = tmp / "stub-recs"
    stub.write_text("#!/bin/sh\necho recs/stub\n")
    stub.chmod(0o755)
    machine = os.uname().machine
    platform = ("darwin" if sys.platform == "darwin" else "linux") + "-" + (
        "arm64" if machine in ("aarch64", "arm64") else "x64")
    asset = f"recs-native-{platform}.tar.gz"
    with tarfile.open(served / asset, "w:gz") as archive:
        archive.add(stub, "recs")
    digest = sp.run(["sha256sum" if sys.platform != "darwin" else "shasum", *(
        [] if sys.platform != "darwin" else ["-a", "256"]), asset],
        cwd=served, capture_output=True, text=True).stdout.split()[0]
    (served / "recs-native-SHA256SUMS").write_text(f"{digest}  {asset}\n")
    tools = tmp / "tools"
    tools.mkdir()
    (tools / "curl").write_text(
        '#!/bin/sh\n'
        'out=""\n'
        'while [ $# -gt 1 ]; do [ "$1" = "-o" ] && { out="$2"; shift; }; shift; done\n'
        f'file="{served}/${{1##*/}}"\n'
        '[ -f "$file" ] || exit 22\n'
        'if [ -n "$out" ]; then cp "$file" "$out"; else cat "$file"; fi\n')
    (tools / "curl").chmod(0o755)
    for umask, mode in ((0o022, 0o755), (0o077, 0o700)):
        prefix = tmp / f"prefix-{umask:o}"
        prefix.mkdir()
        env = dict(os.environ, PATH=f"{tools}:{os.environ['PATH']}", NATIVE="1",
                   VERSION="v9.9.9", INSTALL_DIR=str(prefix), HOME=str(tmp))
        result = sp.run(["bash", str(ROOT / "install.sh")], env=env, capture_output=True,
                        text=True, timeout=60, preexec_fn=lambda: os.umask(umask))
        target = prefix / f".recs-native-v9.9.9-{platform}"
        got = stat.S_IMODE(target.stat().st_mode) if target.is_dir() else None
        # mktemp creates the staging directory 0700. In a shared prefix
        # that left recs usable by the installing user only.
        check(f"install.sh directory mode under umask {umask:03o}",
              result.returncode == 0 and got == mode and (prefix / "recs").exists(),
              (result.returncode, got and oct(got), result.stderr[-300:]))


def correctness(tmp):
    """Where native is right and Perl 4.0.25 was not. See
    docs/native/intentional-differences.md."""
    # A chain prints what the same commands print through pipes. One stage
    # used to see the records another stage had changed.
    expect("annotate in a chain keeps each row's own later edits",
           ["chain", "recs-annotate", "-k", "g", "{{k}} = 1", "|",
            "recs-xform", "{{v}} = {{v}} + 10"],
           '{"g":"a","v":1}\n{"g":"a","v":11}\n{"g":"b","v":21}\n{"g":"a","v":31}\n',
           '{"g":"a","k":1,"v":11}\n{"g":"a","k":1,"v":21}\n'
           '{"g":"b","k":1,"v":31}\n{"g":"a","k":1,"v":41}\n')
    expect("a short name bound in one stage does not redirect the next",
           ["chain", "recs-grep", '{{n}} eq "x"', "|", "recs-xform",
            "{{n2}} = 1; $r->{n} = 7", "|", "recs-xform", "{{n}} = 9"],
           '{"name":"x"}\n', '{"n":9,"n2":1,"name":"x"}\n')
    stages = [["recs-xform", "{{p}} = {{q}} || 0"], ["recs-sort", "-k", "p=n"],
              ["recs-xform", "{{q}} = {{p}} + 1; my $seen = $r"],
              ["recs-collate", "-k", "q", "-a", "count"]]
    data = b'{"q":3}\n{"q":1}\n{"z":2}\n'
    piped = data
    for stage in stages:
        piped = sp.run([RECS, stage[0][5:], *stage[1:]], input=piped,
                       capture_output=True, timeout=30).stdout
    chained = [word for stage in stages for word in ["|", *stage]][1:]
    expect("a chain prints what its pipe prints", ["chain", *chained], data, piped.decode())

    (tmp / "named").write_text('{"a":1}\n')
    expect("a later stage reads the stage before it, not the first stage's file",
           ["chain", "recs-xform", "{{f}} = $filename", "named", "|", "recs-xform",
            "{{g}} = $filename", "|", "recs-sort", "--fk", "h", "-k", "a"], b"",
           '{"a":1,"f":"named","g":"-","h":"-"}\n', cwd=tmp)
    expect("a wrong aggregator ends a chain as it ends collate alone",
           ["chain", "recs-grep", "1", "|", "recs-collate", "-a", "nosuch,x"], '{"a":1}\n',
           "", status=255, stderr="Bad aggregator")
    expect("a later stage that fails gives the status it has in a pipe",
           ["chain", "recs-grep", "1", "named", "|", "recs-collate", "-k", "a/b", "-a", "count"],
           b"", "", status=255, stderr="Cannot look for b in scalar", cwd=tmp)

    # --ts: JavaScript in the aggregator language and in chain stages.
    times = '{"time":3,"v":1,"w":4}\n{"time":10,"v":2,"w":3}\n{"time":13,"v":3,"w":2}\n'
    for factory in ("f => sum(f)", "(f) => sum(f)", "function (f) { return sum(f); }",
                    "f => { return sum(f); }"):
        expect(f"--ts for_field takes {factory}",
               ["--ts", "collate", "--dlaggregator", f"x=for_field(/^v$/, {factory})"],
               times, '{"x":{"v":6}}\n')
    expect("--ts xform reads the aggregate with {{...}}",
           ["--ts", "collate", "--dlaggregator",
            'd=xform(recs(), "{{1/time}} - {{0/time}}")'], times, '{"d":7}\n')
    expect("--ts xform still takes $a",
           ["--ts", "collate", "--dlaggregator", 'd=xform(sum("time"), "$a * 2")'],
           times, '{"d":52}\n')
    out, _, _ = expect("--ts chain runs a JavaScript generate",
                       ["--ts", "chain", "grep", "true", "|", "generate",
                        "[1,2].map(x => ({x}))"], '{"a":1}\n', stderr="")
    check("--ts chain generate makes its records", [r["x"] for r in rows(out)] == [1, 2], out)
    expect("--ts chain runs JavaScript under multiplex",
           ["--ts", "chain", "multiplex", "-k", "k", "--", "eval", '"5" + r.get("v")'],
           '{"k":1,"v":2}\n', "52\n")

    # A key written twice keeps its last value, and says so once.
    out, err, _ = expect("a repeated key keeps its last value", ["grep", "1"],
                         '{"a":1,"a":3}\n{"b":1,"b":2}\n', '{"a":3}\n{"b":2}\n',
                         stderr="more than once")
    check("the repeated key is reported once", err.count("more than once") == 1, err)
    expect("a repeated nested key keeps its last value", ["sort", "-k", "x/a=n"],
           '{"x":{"a":1,"a":2}}\n', '{"x":{"a":2}}\n', stderr="more than once")

    # An input that cannot be read is an error, whatever the others gave.
    (tmp / "ok").write_text('{"a":1}\n')
    for args in (["sort", "-k", "a"], ["xform", "{{b}} = 1"], ["collate", "-a", "count"],
                 ["tocsv", "-k", "a"], ["fromsplit"], ["fromkv"]):
        out, err, code = run([*args, "ok", "absent"], cwd=tmp)
        check(f"{args[0]} ends with 1 for a missing file",
              code == 1 and "Can't open absent" in err and out != "", (out, err, code))
    out, err, code = run(["chain", "recs-grep", "1", "ok", "absent", "|", "recs-sort", "-k", "a"],
                         cwd=tmp)
    check("a chain ends with 1 for a missing file",
          code == 1 and "Can't open absent" in err and out == '{"a":1}\n', (out, err, code))
    out, err, code = run(["sort", "--kye", "a", "ok"], cwd=tmp)
    check("a mistyped option after the first is an error",
          code == 1 and "--kye" in err and "option" in err, (out, err, code))
    out, err, code = run(["sort", "-k", "a", "."], cwd=tmp)
    check("a directory is not an input", code == 1 and "directory" in err, (out, err, code))

    # Reading a field the record lacks leaves the record as it is.
    one = '{"a":1}\n'
    for args in (["grep", "{{zz}} > 1 || 1"], ["grep", "my $x = {{zz}}; 1"],
                 ["grep", "!{{q/r/#2}}"], ["xform", "my $x = {{q/r}} . {{l/#3}}; 1"],
                 ["xform", "{{zz}}"], ["sort", "-k", "zz"], ["sort", "-k", "q/r=n"],
                 ["topn", "-n", "1", "-k", "zz"], ["annotate", "-k", "zz", "1"],
                 ["flatten", "-k", "zz"], ["flatten", "--deep", "q/r"],
                 ["chain", "recs-grep", "{{zz}} || 1", "|", "recs-sort", "-k", "yy"]):
        out, _, _ = run(args, one)
        check(f"{' '.join(args)} adds no field", out == one, out)
    (tmp / "db").write_text('{"name":"x","d":1}\n')
    expect("join adds no key to either record", ["join", "zz", "zz", "db"],
           '{"v":0}\n', '{"d":1,"name":"x","v":0}\n', cwd=tmp)
    expect("assigning to a missing field still creates it",
           ["xform", "{{q/r}} = 2; {{l/#1}} = 3; push @{ {{arr}} }, 4; {{c}}++"], one,
           '{"a":1,"arr":[4],"c":1,"l":[null,3],"q":{"r":2}}\n')
    expect("a path through a number is still an error", ["xform", "{{a/b}}"], one,
           status=255, stderr="field path")

    # A field with the exact name is the field, null or not.
    for code in ("{{n}} = 1", "my $x; {{n}} = 1"):
        expect(f"{code} writes the field n that is null", ["xform", code],
               '{"n":null,"name":"John"}\n', '{"n":1,"name":"John"}\n')

    # todb reads its options wherever they stand.
    (tmp / "rows").write_text('{"a":1,"b":"x"}\n')
    expect("todb honours --table after --dbfile",
           ["todb", "--dbfile", "t.db", "--table", "mine", "--key", "a", "rows"], b"", cwd=tmp)
    expect("fromdb reads the named table", ["fromdb", "--dbfile", "t.db", "--table", "mine"],
           b"", '{"a":"1","id":1}\n', cwd=tmp)
    expect("todb refuses an option it does not have",
           ["todb", "--dbfile", "t.db", "--bogus", "rows"], b"", status=1, stderr="Unknown option: bogus",
           cwd=tmp)

    # Tables: a field named a/b, and nested values.
    odd = '{"a/b":1,"n":{"x":[1,2]},"s":"q"}\n'
    out, _, _ = run(["totable"], odd)
    check("totable shows a field named a/b", out.splitlines()[2].split() == ["1", '{"x":[1,2]}', "q"], out)
    expect("tocsv shows a field named a/b and a nested value as JSON",
           ["tocsv", "-k", "a/b,n,s"], odd, 'a/b,n,s\n1,"{""x"":[1,2]}",q\n')
    out, _, _ = run(["tohtml"], odd)
    check("tohtml shows both", "<td >1</td>" in out and '<td >{"x":[1,2]}</td>' in out, out)
    out, _, _ = run(["toptable", "-x", "s", "-y", "a/b", "-v", "n"], odd)
    check("toptable shows both", '|1  | |{"x":[1,2]}|' in out, out)
    out, _, _ = run(["toprettyprint"], odd)
    check("toprettyprint shows a field named a/b", "a/b = 1" in out, out)
    expect("a/b is still a path where no field has that name", ["tocsv", "-k", "a/b"],
           '{"a":{"b":5}}\n', "a/b\n5\n")
    # A column taken from the records is the field of that name. A key
    # the user wrote is a key spec, and the field of that name only where
    # the record has nothing at that path.
    both = ('{"@crew":"shift-b","a":1,"a/b":2,"crew":"chief","profile":{"team":"ops"},'
            '"profile/team":"catering"}\n{"a/b":5}\n')
    expect("tocsv without -k reads every field by its name", ["tocsv"], both,
           '@crew,a,a/b,crew,profile,profile/team\n'
           'shift-b,1,2,chief,"{""team"":""ops""}",catering\n,,5,,,\n')
    expect("a written key is a path first", ["tocsv", "-k", "profile/team,@cr"], both,
           "profile/team,crew\nops,chief\n,\n")
    out, _, _ = run(["totable"], both)
    check("totable without -k reads every field by its name",
          out.splitlines()[2].split() == ["shift-b", "1", "2", "chief", '{"team":"ops"}', "catering"]
          and out.splitlines()[3].split() == ["5"], out)
    out, _, _ = run(["tohtml", "--noheader"], both)
    check("tohtml without -k reads every field by its name",
          [line.strip()[5:-5] for line in out.splitlines() if "<td" in line][:6]
          == ["shift-b", "1", "2", "chief", '{"team":"ops"}', "catering"], out)
    out, _, _ = run(["toprettyprint", "--one"], both)
    check("toprettyprint without -k reads every field by its name",
          '@crew = "shift-b"' in out and "a/b = 2" in out and 'profile/team = "catering"' in out,
          out)
    out, _, _ = run(["toptable", "-x", "a"], '{"a":1,"a/b":2}\n')
    check("toptable takes a field named a/b for a value", "|2|" in out, out)
    nested = '{"n":{"k":"z"},"v":1}\n{"n":{"k":"c"},"v":2}\n{"n":{"k":"a"},"v":3}\n'
    out, _, _ = run(["toptable", "-y", "n/k", "-v", "v", "--sort", "n/k"], nested)
    check("toptable sorts by a nested field",
          [line.split("|")[1].strip() for line in out.splitlines() if line.startswith("|")][1:]
          == ["a", "c", "z"], out)

    # grep context prints a record once.
    five = "".join('{"id":%d}\n' % n for n in range(1, 8))
    expect("grep -C prints a record between two matches once",
           ["grep", "-C", "1", "{{id}} == 2 || {{id}} == 4"], five,
           "".join('{"id":%d}\n' % n for n in range(1, 6)))
    expect("grep -B -A with a Perl snippet does the same",
           ["grep", "-B", "1", "-A", "2", "my $n = {{id}}; $n == 2 || $n == 4"], five,
           "".join('{"id":%d}\n' % n for n in range(1, 7)))

    # flatten: an empty value stays, and no field is overwritten.
    expect("flatten keeps an empty hash and an empty array",
           ["flatten", "--deep", "e,l,a"], '{"a":{"b":{},"c":[]},"e":{},"l":[]}\n',
           '{"a-b":{},"a-c":[],"e":{},"l":[]}\n')
    expect("flatten refuses to overwrite a field", ["flatten", "-k", "a"],
           '{"a":{"b":1},"a-b":5}\n', "", status=255, stderr="already has a field a-b")
    expect("flatten with another separator has no clash",
           ["flatten", "--separator", ":", "-k", "a"], '{"a":{"b":1},"a-b":5}\n',
           '{"a-b":5,"a:b":1}\n')

    # A field changes type only when it is assigned.
    typed = '{"f":"3.50","i":7,"l":[1,"2"],"s":"12"}\n'
    for code in ("my $t = {{s}} + {{f}} + {{l/#1}}; 1",
                 'my $t = "{{i}}{{l/#0}}"; $t =~ /7/; 1',
                 '{{s}} > 5 and {{i}} eq "7" and {{f}} == 3.5 and {{i}} =~ /7/'):
        for command in ("grep", "xform"):
            out, _, _ = run([command, code], typed)
            check(f"{command} {code} leaves every type", out == typed, out)
    for args in (["sort", "-k", "i"], ["sort", "-k", "s=n"], ["topn", "-n", "1", "-k", "i"],
                 ["annotate", "-k", "i", 'my $q = "{{i}}" . ({{s}} + 1); 1']):
        out, _, _ = run(args, typed)
        check(f"{' '.join(args)} leaves every type", out == typed, out)
    expect("an assignment changes the type",
           ["xform", 'my $q; {{n}} = {{s}} + 0; {{m}} = "" . {{i}}'], typed,
           '{"f":"3.50","i":7,"l":[1,"2"],"m":"7","n":12,"s":"12"}\n')
    expect("a group key keeps its type", ["collate", "-k", "i,s", "-a", "count"], typed,
           '{"count":1,"i":7,"s":"12"}\n')

    # A number no command changes is printed as the input wrote it.
    spelled = ('{"big":123456789012345678901234567890,"e":1E3,"f":1.50,"h":1e400,"i":7,'
               '"m":-0,"t":3.0,"x":0.1234567890123456789,"z":-0.0}\n')
    for args in (["grep", "1"], ["grep", "{{i}} > 1"], ["grep", "my $q = {{f}} + {{big}}; 1"],
                 ["xform", "my $q = \"$r->{f}$r->{big}$r->{x}\"; 1"], ["sort", "-k", "f=n"],
                 ["topn", "-n", "1", "-k", "f"], ["xform", "-A", "1", "push_output($r)"],
                 ["chain", "recs-grep", "1", "|", "recs-sort", "-k", "e=n"]):
        out, _, _ = run(args, spelled)
        check(f"{' '.join(args)} keeps every number as written", out == spelled, out)
    expect("arithmetic still gives a number of its own",
           ["xform", "{{f}} = {{f}} * 2; {{n}} = {{e}} + {{i}}"], '{"e":1E3,"f":1.50,"i":7}\n',
           '{"e":1E3,"f":3,"i":7,"n":1007}\n')
    expect("a long integer is a number, and its own digits as text",
           ["eval", "{{big}}"], spelled, "123456789012345678901234567890\n")
    expect("equal numbers written differently are one group",
           ["collate", "-k", "f", "-a", "count"], '{"f":1.50}\n{"f":1.5}\n{"f":15e-1}\n',
           '{"count":3,"f":1.50}\n')
    expect("an integer and the float equal to it are one group",
           ["collate", "-k", "v", "-a", "count"],
           '{"v":3000000000000000}\n{"v":3e15}\n{"v":3000000000000000000}\n{"v":3e18}\n',
           '{"count":2,"v":3000000000000000}\n{"count":2,"v":3000000000000000000}\n')
    expect("wide numbers that differ are counted apart",
           ["collate", "-a", "dct,v"],
           '{"v":1.712345678111220992e18}\n{"v":1.712345678111223040e18}\n{"v":1712345678111220992}\n',
           '{"dct_v":2}\n')
    (tmp / "wide").write_text('{"v":2e18,"m":"yes"}\n')
    expect("a join matches an integer with the float equal to it",
           ["join", "v", "v", str(tmp / "wide")], '{"v":2000000000000000000}\n',
           '{"m":"yes","v":2e18}\n')
    table = tmp / "nested.db"
    run(["todb", "--dbfile", str(table), "--table", "t"], '{"a":{"b":1},"n":[1,2],"z":0}\n')
    with sqlite3.connect(table) as db:
        stored = db.execute("select a, n, z from t").fetchall()
    check("todb stores an array or a hash as JSON", stored == [('{"b":1}', "[1,2]", "0")], stored)
    out, _, _ = run(["tohtml", "--noheader"], '{"a":0,"b":"0","c":null,"d":""}\n')
    check("tohtml shows a 0 and leaves null empty",
          out.count("<td >0</td>") == 2 and out.count("<td ></td>") == 2, out)
    spelled = '{"p":1.50,"ts":1700000000.123456}\n'
    expect("tocsv writes a number as the input wrote it", ["tocsv"], spelled,
           "p,ts\n1.50,1700000000.123456\n")
    expect("totable shows a number as the input wrote it", ["totable"], spelled,
           "p      ts               \n----   -----------------\n1.50   1700000000.123456\n")
    out, _, _ = run(["tohtml", "--noheader"], spelled)
    check("tohtml shows a number as the input wrote it",
          "<td >1.50</td>" in out and "<td >1700000000.123456</td>" in out, out)
    run(["todb", "--dbfile", str(table), "--table", "s"], spelled)
    with sqlite3.connect(table) as db:
        stored = db.execute("select p, ts from s").fetchall()
    check("todb stores a number as the input wrote it",
          stored == [("1.50", "1700000000.123456")], stored)
    expect("whole numbers beyond 64 bits that are equal are one group",
           ["collate", "-k", "k", "-a", "ct"],
           '{"k":1e20}\n{"k":100000000000000000000}\n{"k":-9.3e18}\n{"k":-9300000000000000000}\n',
           '{"ct":2,"k":1e20}\n{"ct":2,"k":-9.3e18}\n')
    expect("totable shows a field named #0", ["totable"], '{"#0":1,"a":3}\n{"a":4}\n',
           "#0   a\n--   -\n1    3\n     4\n")
    plain = '{"a":323.832765,"b":-0.0001,"c":123456789.123456,"d":0.123456789012345}\n'
    for args in (["grep", "{{a}} > 1"], ["sort", "-k", "a=n"],
                 ["chain", "recs-xform", "{{x}} = 1", "|", "recs-grep", "{{x}}"]):
        out, _, _ = run(args, plain)
        check(f"{' '.join(args)} keeps an ordinary decimal",
              out.rstrip("\n").removesuffix(',"x":1}').rstrip("}") == plain.rstrip("}\n"), out)
    out, _, _ = run(["xform", "{{h}} = {{a}} / 3; {{w}} = {{a}} * 1e300 * 1e-300"], plain)
    check("a computed number has the fifteen digits Perl prints",
          '"h":107.944255,' in out and '"w":323.832765' in out, out)
    if shutil.which("perl"):
        mixed = '{"f":2.0,"n":7,"s":"12","z":"1.50"}\n'
        expect("a snippet that reads a field as number and as text leaves its type",
               ["xform", 'my $half = {{n}} / 2; my $text = "{{n}} {{f}}"; my $sum = {{s}} + {{z}}; 1'],
               mixed, mixed)
        expect("a snippet's assignment still sets the type",
               ["xform", '{{s}} = {{s}} + 0; {{n}} = "$r->{n}"; 1'], mixed,
               '{"f":2.0,"n":"7","s":12,"z":"1.50"}\n')
        expect("a snippet reads a missing field without adding it, and assigns one",
               ["xform", 'my $none = {{a/b}}; {{c/d}} = 1 unless defined {{q}}; 1'], '{"k":1}\n',
               '{"c":{"d":1},"k":1}\n')
        # A reply from Perl has 15 digits. A number they do not give back
        # is restored only where the snippet left it alone.
        perl = "my @worker = (1); "
        for name, snippet, data, want in (
            ("rounds a long number", "{{v}} = int({{v}} * 100 + 0.5) / 100",
             '{"v":19.990000000000002}', '{"v":19.99}'),
            ("rounds a timestamp and copies it",
             "{{ts}} = sprintf('%.5f', {{ts}}) + 0; {{copy}} = {{ts}}",
             '{"ts":1700000000.123456}', '{"copy":1700000000.12346,"ts":1700000000.12346}'),
            ("sorts an array of numbers", "{{a}} = [sort { $a <=> $b } @{ {{a}} }]",
             '{"a":[0.30000000000000004,0.3]}', '{"a":[0.3,0.3]}'),
            ("leaves a microsecond timestamp", "1",
             '{"ts":1700000000.000001,"x":1}', '{"ts":1700000000.000001,"x":1}'),
            ("leaves a number just under one", "{{b}} = 2",
             '{"a":0.9999999999999999}', '{"a":0.9999999999999999,"b":2}'),
            ("leaves a long number beside one it changes", "{{w/#1}} += 1; {{q}} = \"{{m}}\"",
             '{"m":12345678901234567.5,"w":[1.50,0.30000000000000004]}',
             '{"m":12345678901234567.5,"q":"1.23456789012346e+16","w":[1.50,1.3]}'),
            ("leaves an integer of 19 digits it read as a float and as text",
             '{{c}} = "{{id}}" && {{id}} / 1000 > 1 ? 1 : 0',
             '{"id":1234567890123456789,"n":[18446744073709551615]}',
             '{"c":1,"id":1234567890123456789,"n":[18446744073709551615]}'),
            ("stores a string where an integer of 19 digits was",
             '{{id}} = "1234567890123456789"', '{"id":1234567890123456789}',
             '{"id":"1234567890123456789"}'),
            # No reply has a number for it, and Cpanel::JSON::XS says null.
            ("leaves a number beyond a double and clears one", "{{a}} = undef; {{c}} = 5",
             '{"a":1e400,"b":[-1e400],"c":1e999}', '{"a":null,"b":[-1e400],"c":5}'),
        ):
            expect(f"a Perl snippet {name}", ["xform", perl + snippet], data + "\n", want + "\n")
        expect("a Perl grep leaves a microsecond timestamp", ["grep", perl + "{{x}}"],
               '{"ts":1700000000.000001,"x":1}\n', '{"ts":1700000000.000001,"x":1}\n')
        expect("a Perl snippet in a chain leaves a long number",
               ["chain", "recs-xform", perl + "{{w}} = 1", "|", "recs-grep", perl + "{{v}} > 1"],
               '{"v":19.990000000000002}\n', '{"v":19.990000000000002,"w":1}\n')
        # Before Perl 5.36 nothing says how a scalar was made. The type a
        # field arrived with holds while its value does.
        (tmp / "Before536.pm").write_text(
            "package Before536;\nBEGIN { no warnings; undef &builtin::created_as_number }\n1;\n")
        old = dict(os.environ, PERL5OPT=f"-I{tmp} -MBefore536")
        for name, snippet, data, want in (
            ("a string stored in a number's field stays a string",
             "{{a}} = '007'; {{b}} = 1 if {{a}} == 7", '{"a":5}', '{"a":"007","b":1}'),
            ("a number read as text and a string read as a number keep their types",
             'my $text = "{{a}}"; {{b}} = 1 if {{s}} == 7', '{"a":5,"s":"7"}',
             '{"a":5,"b":1,"s":"7"}'),
            ("a long number is left alone", "{{b}} = 1", '{"ts":1700000000.000001}',
             '{"b":1,"ts":1700000000.000001}'),
            ("a long integer read both ways is left alone", '{{c}} = "{{id}}" && {{id}} / 1000 > 1 ? 1 : 0',
             '{"id":1234567890123456789}', '{"c":1,"id":1234567890123456789}'),
            ("a quoted number that was divided or compared is a string",
             '{{b}} = 1 if {{a}} / 3 > 1 && {{d}} > 1', '{"a":"12","d":"1.5"}', '{"a":"12","b":1,"d":"1.5"}'),
            ("a number read as text and divided is a number",
             'my $text = "{{a}}"; {{b}} = 1 if {{a}} / 3 > 1', '{"a":12}', '{"a":12,"b":1}'),
            ("a string stored over a long integer is a string", '{{id}} = "{{id}}"; {{f}} = "Inf"',
             '{"f":1e400,"id":1234567890123456789}', '{"f":"Inf","id":"1234567890123456789"}'),
        ):
            out, err, _ = run(["xform", perl + snippet], data + "\n", env=old)
            check(f"before Perl 5.36 {name}", out == want + "\n", out + err)
        out, err, _ = run(["xform", "-A", "1", "-B", "1", perl + 'my $text = "{{i}}"; 1'],
                          '{"i":1}\n{"i":2}\n{"i":"3"}\n{"i":1234567890123456789}\n', env=old)
        out2, err2, _ = run(["xform", "-A", "1", perl + 'if (@$A) { my $t = "$A->[0]{i}"; my $n = $A->[0]{p} / 3 } 1'],
                            '{"i":1,"p":"1.5"}\n{"i":2,"p":"2.5"}\n{"i":3,"p":"12"}\n', env=old)
        check("before Perl 5.36 a record read through $A keeps its types",
              out2 == '{"i":1,"p":"1.5"}\n{"i":2,"p":"2.5"}\n{"i":3,"p":"12"}\n', out2 + err2)
        check("before Perl 5.36 a number in a window that was read as text is a number",
              out == '{"i":1}\n{"i":2}\n{"i":"3"}\n{"i":1234567890123456789}\n', out + err)
    else:
        skipped("perl")


def main():
    with tempfile.TemporaryDirectory() as name:
        tmp = Path(name)
        for section, directory in (
            (csv, None), (unreadable, "files"), (chain, None), (multiplex, None),
            (normalizetime, None), (quoted_numbers, None), (toptable, None),
            (partial_input, None), (xml, "xml"), (pcap, "pcap"), (options, None),
            (assertions, "assert"), (chain_stages, "chain"), (numbers, "numbers"),
            (dates, None), (javascript, None), (later, "later"),
            (review, "review"), (javascript_records, None), (update_notice, "notice"),
            (installer, "install"), (correctness, "correct"),
        ):
            args = []
            if directory:
                (tmp / directory).mkdir()
                args.append(tmp / directory)
            try:
                section(*args)
            except Exception as error:
                # Output that is not even records is a failure, not a crash.
                check(f"{section.__name__} ran to its end", False, repr(error))
    print(f"{COUNT - len(FAILED)}/{COUNT} hunt regressions passed")
    return int(bool(FAILED))


if __name__ == "__main__":
    raise SystemExit(main())
