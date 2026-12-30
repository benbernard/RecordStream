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
        ok &= stderr in err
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


def unreadable(tmp):
    if os.geteuid() == 0:
        return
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
    (tmp / "a2.xml").write_text("<feed><entry><id>a2</id></entry></feed>")
    (tmp / "b.xml").write_text("<feed><entry><id>b1</id></entry></feed>")
    # A feed is finished before the next argument, and a relative link
    # names a page beside the one that contains it.
    expect("fromatomfeed follows a page before the next feed",
           ["fromatomfeed", f"file:{tmp}/a1.xml", f"file:{tmp}/b.xml"], b"",
           '{"id":"a1"}\n{"id":"a2"}\n{"id":"b1"}\n')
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

    class Quiet(http.server.SimpleHTTPRequestHandler):
        def __init__(self, *args):
            super().__init__(*args, directory=str(site))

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
    finally:
        server.shutdown()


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
    version, _, _ = run(["--version"])
    check("--version names the native build", version.startswith("recs/4.0.25 (native, "), version)
    for flag in ("-V", "-v"):
        expect(f"recs {flag} is --version", [flag], b"", version)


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
        csv()
        (tmp / "files").mkdir()
        unreadable(tmp / "files")
        chain()
        multiplex()
        normalizetime()
        quoted_numbers()
        toptable()
        partial_input()
        (tmp / "xml").mkdir()
        xml(tmp / "xml")
        (tmp / "pcap").mkdir()
        pcap(tmp / "pcap")
        options()
        (tmp / "install").mkdir()
        installer(tmp / "install")
    print(f"{COUNT - len(FAILED)}/{COUNT} hunt regressions passed")
    return int(bool(FAILED))


if __name__ == "__main__":
    raise SystemExit(main())
