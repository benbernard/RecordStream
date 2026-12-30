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
            expect(f"unreadable file among several, {args[0]}", args + files, b"",
                   want, stderr="Can't open no: Permission denied", cwd=tmp)
        for args in (["xform", "{{b}}=1"], ["grep", "1"], ["sort", "-k", "a"],
                     ["fromsplit"]):
            out, err, code = run(args + ["no"], cwd=tmp)
            check(f"unreadable only file, {args[0]}",
                  out == "" and "Can't open no: Permission denied" in err
                  and code == (1 if args[0] == "grep" else 0), (out, err, code))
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
            (installer, "install"),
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
