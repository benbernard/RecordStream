#!/usr/bin/env python3
"""Check that JSON tokens stay as written, and compare arithmetic with Perl."""
import argparse
import json
import os
from pathlib import Path
import random
import re
import shutil
import subprocess
import tempfile
from decimal import Decimal

ROOT=Path(__file__).resolve().parents[2]
TOKENS=["1e18","1e+18","1.0","1.50","-0","-0.0","9007199254740991","9007199254740992",
        "9007199254740993","9007199254740993.0","1.000000000000000001e18",
        "18446744073709551615","18446744073709551616","18446744073709551617",
        "-9223372036854775808","-9223372036854775809","1000000000000000000000000000001",
        "1.234567890123456789",'"1e18"','"1.50"']

def run(cmd,data,env,trace=False):
    r=subprocess.run(cmd,env=env,input=data.encode(),capture_output=True,timeout=15,check=True)
    if trace:assert r.stderr==b"recs-backend=rust\n",r.stderr[:100]
    return r.stdout.decode().splitlines()

def check_read_only_arithmetic(exe, env):
    # Exercise both the flat scanner and ordinary path lookup. An operation
    # can coerce its operand without changing an unrelated JSON field.
    values = ["0", "12", "007", "1.25", "1.10", "1e3", "4503599627370497",
              "9007199254740993", "-9007199254740993", "18446744073709551615"]
    for key in ("v", "a/#0"):
        records = [dict(v=v, d="2") if key == "v" else dict(a=[v], d="2") for v in values]
        data = "".join(json.dumps(row)+"\n" for row in records)
        field = "{{" + key + "}}"
        for op in ["+", "-", "*", "/", "%"]:
            expr = "{{x}} = " + field + " " + op + " {{d}}"
            out = run([exe, "xform", expr], data, env, True)
            for source, result in zip(records, map(json.loads, out), strict=True):
                answer = result.pop("x")
                assert result == source, (expr, source, result)
                assert type(answer) in (int, float), (expr, answer)
                if op == "%" and source == records[7]:
                    assert answer == 1, answer
        out = run([exe, "grep", field + " / 2 > 5"], data, env, True)
        assert list(map(json.loads, out)) == [
            row for row, v in zip(records, values) if Decimal(v)/2 > 5]
    # Assignment to the source itself still changes its type.
    assert run([exe, "xform", "{{v}}={{v}}+1"], '{"v":"12"}\n', env, True) == ['{"v":13}']


def check_read_in_perl(exe, env):
    # A Perl snippet that reads a number as a float, as text or as both
    # leaves it as it was written. Cpanel::JSON::XS printed an integer of
    # 19 digits that had been read as a float with 15 of them, and one
    # that had also been read as text as a string.
    env = dict(env, RECS_SNIPPET_PERL=shutil.which("perl"))
    tokens = ["1234567890123456789", "-1234567890123456789", "18446744073709551615",
              "9999999999999999999", "1700000000.000001", "9007199254740993.0",
              "1e400", "-1e400", "12", "1.50", "-0.0", "-0", "0.0", "1E3"]
    data = "".join('{"a":[%s],"v":%s}\n' % (t, t) for t in tokens)
    for code in ('{{v}} / 1000 > 1 || 1', 'my $text = "{{v}}"; my $part = {{v}} / 1000; 1',
                 'my $text = "$r->{a}[0]"; my $part = $r->{a}[0] / 7; 1',
                 'my $more = {{v}} + 1; my $text = "{{v}}"; 1'):
        out = run([exe, "grep", "my @worker = (1); " + code], data, env)
        assert out == data.splitlines(), (code, out)
    # The same where the snippet stores another field.
    out = run([exe, "xform", 'my @worker = (1); my $more = {{v}} + 1; my $text = "{{v}}"; {{w}} = 1'], data, env)
    assert out == [line[:-1] + ',"w":1}' for line in data.splitlines()], out
    # A string stored where such a number was is a string.
    out = run([exe, "xform", 'my @worker = (1); {{v}} = "1234567890123456789"'],
              '{"v":1234567890123456789}\n', env)
    assert out == ['{"v":"1234567890123456789"}'], out


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--report",type=Path)
    p.add_argument("--binary",type=Path,default=ROOT/"native/target/release/recs")
    args=p.parse_args()
    rows=[]
    env=dict(os.environ,RECS_RUNTIME=str(ROOT),HARNESS_ACTIVE="1",PERL_HASH_SEED="0",PERL_PERTURB_KEYS="0")
    # Query the decoder used by the fatpacked CLI rather than an unrelated
    # installed JSON library. Native profiles are selected before any input.
    sample=run(["perl","perl/recs","grep","1"],'{"v":1.0}\n{"v":1e18}\n',env)
    kind="XS" if sample[0]=='{"v":1.0}' else "JSONXS" if sample[1]=='{"v":1e+18}' else "PP"
    with tempfile.TemporaryDirectory() as d:
        exe=str(Path(d)/"recs")
        shutil.copy2(args.binary,exe)
        isolated=dict(PATH=d,HOME=d,RECS_TRACE_BACKEND="1",RECS_JSON_BACKEND=kind)
        check_read_only_arithmetic(exe, isolated)
        check_read_in_perl(exe, isolated)
        rng=random.Random(20261228)
        stress=TOKENS+[f'{rng.randrange(-10**20,10**20)}.{rng.randrange(10**8):08d}E{rng.randrange(-100,100):+04d}' for _ in range(256)]
        data="".join('{"a":[%s,{"x":%s}],"v":%s}\n'%(t,t,t) for t in stress)
        assert run([exe,"grep","--lang","fast","true"],data,isolated,True)==data.splitlines()
        expected=[s[:-1]+',"z":1}' for s in data.splitlines()]
        assert run([exe,"xform","--lang=fast",".z = 1"],data,isolated,True)==expected
        for op,expr,fast in [("untouched","{{a}} = 1",".a = 1"),("increment","{{a}} = {{v}} + 1",".a = .v + 1")]:
            for order in [TOKENS,TOKENS[::-1]]:
                data="".join('{"v":'+t+'}\n' for t in order)
                outputs=[run([*cmd,"xform",expr],data,env) for cmd in [["perl","perl/recs"],["bin/recs"]]]
                outputs.append(run([exe,"xform",expr],data,isolated,True))
                outputs.append(run([exe,"xform","--lang","fast",fast],data,isolated,True))
                for t,perl,ts,native,preserve in zip(order,*outputs,strict=True):
                    assert preserve.endswith(',"v":'+t+'}'),(t,preserve)
                    # Reject unclassified differences even when both orders
                    # agree. These two input tokens lose digits in Perl.
                    precision=t in ["9007199254740993.0","1.000000000000000001e18"]
                    coerced=op=="increment" and t in ["1e18","1e+18","1.0","-0.0","18446744073709551615"]
                    # A field no expression assigns is printed as the input
                    # wrote it, in both engines. Perl respells most of these.
                    # What the expression computed is compared with Perl.
                    computed=lambda line:re.search(r'"a":([^,}]+)',line)[1]
                    assert native==preserve or op=="increment",(kind,op,t,native,preserve)
                    assert native.endswith(',"v":'+t+'}'),(kind,op,t,native)
                    if not (precision or coerced):
                        assert computed(native)==computed(perl),(kind,op,t,native,perl)
                    if op=="untouched":
                        assert preserve=='{"a":1,"v":'+t+'}'
                    else:
                        n=Decimal(t.strip('"'))
                        if n==int(n) and -2**63<=n<2**64-1:
                            for actual in [native,preserve]:
                                assert json.loads(actual,parse_float=Decimal)["a"]==n+1,(t,actual)
                    rows.append(dict(profile=kind,operation=op,order="forward" if order is TOKENS else "reverse",token=t,perl=perl,ts=ts,native=native,fast=preserve))
                for k in ("native","fast"):
                    if order is not TOKENS:
                        n=len(TOKENS)
                        assert [r[k] for r in rows[-n:]]==[r[k] for r in rows[-2*n:-n][::-1]]
    if args.report:args.report.write_text(json.dumps(rows,indent=2)+"\n")
    print(f"{kind} compared {len(rows)} literal rows in both orders and {len(stress)*2} nested fast records")
if __name__=="__main__":main()
