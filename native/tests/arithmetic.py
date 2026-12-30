"""Independent decimal oracles for the order-dependent Perl NV cases."""
from decimal import Decimal
import json
import os
import re

REASON="Exact integer arithmetic, independent of prior floating-point operands"


def wide_json(x,token):
    """Independent oracle for the XS 15-digit exponent or exact original token."""
    if os.environ.get("RECS_JSON_BACKEND")=="PP" or type(x)==int:
        return str(int(x))
    digits,exponent=format(float(x),".14e").split("e")
    canonical=digits.rstrip("0").rstrip(".")+"e"+exponent
    return canonical if Decimal(canonical)==x else token

def cases(Case):
    def exact(label,args,data,out):
        return Case(label,args,data.encode(),"integer",(out.encode(),"silent",0))
    for order in (("23.0", "0.5"), ("0.5", "23.0")):
        data = "".join('{"v":%s}\n' % x for x in order)
        expected = "".join('{"v":%s}\n' % ("23" if x=="23.0" else x) for x in order)
        yield exact("NV operand grep " + " ".join(order),["grep","{{v}} > 0"],data,expected)
        expected = "".join('{"r":%s,"v":%s}\n' % (("24","23") if x=="23.0" else ("1.5","0.5")) for x in order)
        yield exact("NV operand xform " + " ".join(order),["xform","{{r}} = {{v}} + 1"],data,expected)
    for op in ("+", "-"):
        for order in ("1e+18 1e+18 0.5", "0.5 1e+18 1e+18"):
            xs=list(map(Decimal,order.split()))
            ys=[x+(1 if op=="+" else -1) for x in xs]
            src="".join('{"x":%s}\n' % v for v in order.split())
            expected="".join(f"{v:f}\n" for v in ys)
            yield exact(f"NV addition {op} {order}",["eval",f"{{{{x}}}} {op} 1"],src,expected)
            obj="".join('{"r":%s,"x":%s}\n' % (format(y,"f"),wide_json(x,t) if abs(x)>=2**53 else format(x,"f")) for x,y,t in zip(xs,ys,order.split()))
            yield exact(f"NV xform {op} {order}",["xform",f"{{{{r}}}} = {{{{x}}}} {op} 1"],src,obj)
    src='{"x":1e+18}\n{"x":1000000000000000002}\n'
    yield exact("large sum and mean",["collate","-a","sum,x","-a","avg,x"],src,
                '{"avg_x":1000000000000000001,"sum_x":2000000000000000002}\n')
    yield exact("large variance",["collate","-a","var,x"],src,'{"var_x":1}\n')
    # x offsets are [0,2,4,6], y offsets are [6,4,2,0]. The population
    # variance is (9+1+1+9)/4, and y is a perfect decreasing linear fit.
    z, neg = ("0.0", "-1.0") if os.environ.get("RECS_JSON_BACKEND") in ("XS","XS37") else ("0", "-1")
    for order in [(0,2,4,6), (6,4,2,0), (2,4,6,0)]:
        points = "".join(json.dumps({"x":10**16+k, "y":10**16+6-k})+"\n" for k in order)
        # Check the translated coordinates directly against Perl. XS emits
        # the integral regression slope as -1 but the correlation as -1.0.
        args = ["collate","-a","var,x","-a","cov,x,y","-a","corr,x,y","-a","linreg,x,y"]
        offsets = "".join(json.dumps({"x":k, "y":6-k})+"\n" for k in order)
        yield Case("translated statistics " + str(order), args, offsets.encode())
        yield exact("centered statistics " + str(order),
                    args,
                    points, '{"corr_x_y":%s,"cov_x_y":-5,"linreg_x_y":{"alpha":2e+16,'
                    '"alpha_se":%s,"beta":-1,"beta_se":%s},"var_x":5}\n' % (neg,z,z))
    yield exact("large delta",["delta","-k","x"],src,'{"x":2}\n')
    yield exact("large delta reversed", ["delta","-k","x"],
                "".join(reversed(src.splitlines(keepends=True))), '{"x":-2}\n')
    yield exact("large sort",["sort","-k","x=n"],'{"x":1000000000000000001}\n{"x":1e+18}\n',
                '{"x":%s}\n{"x":1000000000000000001}\n'%wide_json(Decimal('1e+18'),'1e+18'))
    yield exact("precise decimal digits",["eval","{{x}} + 1"],
                '{"x":1.000000000000000001e18}\n{"x":"9007199254740993.0"}\n',
                '1000000000000000002\n9007199254740994\n')


def generated(case,perl):
    """Change only exact integer tokens affected by rounding or scalar history.

    Preserve the Perl check of every other byte, status, warning and row order.
    Rebuild eligible tokens from original input via Decimal, never Rust output.
    """
    if case.group=="properties" and os.environ.get("RECS_JSON_BACKEND") in ("XS","XS37"):
        # Perl sometimes leaves .0 on a numeric operand after reading a
        # fraction. In this generator v and info/x hold exact quarters.
        # Only the referenced field may lose its .0. Context-only rows
        # were evaluated too. Keep all unrelated values and bytes intact.
        if case.name in ("predicate v >", "numeric v", "code file grep", "code file xform",
                         "records chain recs-grep {{v}}>0 | recs-sort -k id=n"):
            token=rb'("v":-?[0-9]+)\.0(?=[,}])'
        elif case.name in ("predicate maybe >", "numeric maybe"):
            token=rb'("maybe":-?[0-9]+)\.0(?=[,}])'
        elif case.name in ("predicate info/x >", "numeric info/x"):
            token=rb'("x":-?[0-9]+)\.0(?=[,}])'
        else:
            return None
        return (re.sub(token,rb"\1",perl[0]),*perl[1:])
    if not case.name.startswith("generated ") or case.args[0] not in ("grep","xform","eval"):
        return None
    # Plain eval stringifies its operand. XS uses the reference NV
    # spelling. PP emits integers, where we preserve the exact digits
    # instead of first rounding the decimal input through binary64.
    if case.args == ["eval", "{{x}}"] and os.environ.get("RECS_JSON_BACKEND") != "PP":
        return None
    fields={}
    for blob in case.data.splitlines():
        row=json.loads(blob,parse_float=Decimal)
        x=row.get("x")
        if "id" not in row or type(x) not in (int,Decimal) or not (-2**63<=x<2**64) or int(x)!=x:
            continue
        if type(x)==int and abs(x)<2**53:continue
        if x==-2**63 and os.environ.get("RECS_JSON_BACKEND")=="JSONXS":continue
        fields[row["id"]]=(x,re.search(rb'"x":([^,}]+)',blob)[1].decode())
    if not fields:return None
    result=[]
    cmd,code=case.args
    for i,blob in enumerate(perl[0].splitlines(keepends=True)):
        index=i if cmd=="eval" else int(re.search(rb'"id":(\d+)',blob)[1])
        if index in fields:
            x,token=fields[index]
            n=int(x)
            value=n+1 if code.endswith("+ 1") else n*2 if code.endswith("* 2") else n
            if cmd=="eval":
                if abs(x)>=2**53 and -2**63<=value<2**64:blob=f"{value}\n".encode()
            else:
                if abs(x)>=2**53 or (os.environ.get("RECS_JSON_BACKEND") in ("XS","XS37") and abs(x)<10**15 and
                                     (cmd=="xform" or " > " in code or " < " in code)):
                    spelling="-0" if x==0 and str(x).startswith("-") else str(n)
                    if abs(x)>=2**53:spelling=wide_json(x,token)
                    blob=re.sub(rb'("x":)[^,}]+',lambda m:m[1]+spelling.encode(),blob)
                if cmd=="xform" and abs(x)>=2**53 and -2**63<=value<2**64:
                    # Retain XS float notation for an integral decimal
                    # operand only if it recovers every digit of the result.
                    output=str(value)
                    if type(x)==Decimal and abs(value)>=2**53:
                        output=wide_json(Decimal(value), output)
                    blob=re.sub(rb'("result":)[^,}]+',lambda m:m[1]+output.encode(),blob)
        result.append(blob)
    return (b"".join(result),*perl[1:])


def wide_decimal_cases(Case, tmp):
    """Check the same computed keys with different order and magnitudes.

    Derive the result from exact decimals. The order in which a Perl
    process happened to encounter floating operands is irrelevant.
    """
    def check(label, args, data, stable):
        name = "review replay " + label
        return Case(name, args, data.encode(), "integer", (stable.encode(), "silent", 0))

    def records(values):
        return "".join('{"v":%s}\n' % v for v in values)

    def token(value):
        return wide_json(value, str(int(value)))

    fields = ["4e18", "1e18", "2500000000000000000", '"3e18"']
    total = sum(Decimal(v.strip('"')) for v in fields)
    mean = total / len(fields)
    template = '{"avg_v":%s,"sum_v":%s}\n'
    stable = template % (token(mean), token(total))
    for suffix, order in [("", fields), (" reversed", fields[::-1])]:
        yield check("review fifty one decimal aggregates" + suffix,
                    ["collate", "-a", "sum,v", "-a", "avg,v"], records(order),
                    stable)

    lookup = tmp / "delta-lookup"
    lookup.write_text('{"v":2e18,"o":"x"}\n{"v":2.5e18,"o":"y"}\n{"v":5e17,"o":"z"}\n')
    keys = {Decimal("2e18"): "x", Decimal("2.5e18"): "y", Decimal("5e17"): "z"}
    for suffix, values in [("", ["1e18", "3e18", "5.5e18", "6e18"]),
                           (" equal steps", ["1e18", "3e18", "5e18", "7e18"])]:
        steps = [Decimal(b) - Decimal(a) for a, b in zip(values, values[1:])]
        tokens = [token(step) for step in steps]
        rows = ['{"o":"%s","v":%s}\n' % (keys[step], token(step)) for step in steps]
        yield check("review fifty two delta keys" + suffix, ["delta", "-k", "v"],
                    records(values), records(tokens))
        yield check("review fifty two delta join" + suffix,
                    ["chain", "recs-delta", "-k", "v", "|", "recs-join", "v", "v", str(lookup)],
                    records(values), "".join(rows))


def restore_strings(rows, output, key):
    """Preserve only a read-only numeric string, checking all other bytes as before."""
    token = re.compile(rb'("' + key.encode() + rb'":)(-?[0-9]+(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?)(?=[,}])')
    result = []
    for row, line in zip(rows, output.splitlines(keepends=True), strict=True):
        original = row.get(key)
        if isinstance(original, str) and (match := token.search(line)):
            assert Decimal(match[2].decode()) == Decimal(original)
            line = line[:match.start(2)] + json.dumps(original).encode() + line[match.end(2):]
        result.append(line)
    return b"".join(result)


# A comparison reads these fields. Perl with Cpanel::JSON::XS then prints
# the compared numeric string as a number; the input spelling is kept.
COMPARED = {
    "generated grep {{x}} > 0": "x",
    "review replay review twenty five typed inputs 12": "pts",
    "review replay review fifty six delayed annotation": "n",
    **{f"review replay review fifty six annotated boundary {i} {j}": "n"
       for i in range(4) for j in range(3)},
}


def compared_strings(case, expected):
    """Quote a number Perl unquoted. Only the input decides which.

    A value is quoted when the input holds it quoted and never bare for
    this field. Where the input holds both, the record's id decides.
    """
    key = COMPARED.get(case.name)
    if key is None:
        return expected
    name = b'"' + key.encode() + b'":'
    number = rb'(-?[0-9]+(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?)'
    quoted, bare, by_id = {}, set(), {}
    for line in case.data.splitlines():
        for q, token in re.findall(name + rb'("?)' + number + rb'\1(?=[,}])', line):
            value = Decimal(token.decode())
            if q:
                quoted.setdefault(value, token)
                if match := re.search(rb'"id":(\d+)[,}]', line):
                    by_id[(match[1], value)] = token
            else:
                bare.add(value)
    result = []
    for line in expected.splitlines(keepends=True):
        row = re.search(rb'"id":(\d+)[,}]', line)

        def spelling(match):
            value = Decimal(match[1].decode())
            if value in quoted and value not in bare:
                return name + b'"' + quoted[value] + b'"'
            if row and (row[1], value) in by_id:
                return name + b'"' + by_id[(row[1], value)] + b'"'
            return match[0]
        result.append(re.sub(name + number + rb'(?=[,}])', spelling, line))
    return b"".join(result)


def arithmetic_sources(case, output):
    """These fixtures use arithmetic to set a different field."""
    keys = {
        "generated xform {{result}} = {{x}} + 1": "x",
        "generated xform {{result}} = {{x}} * 2": "x",
        "numeric string xform {{n}} = {{x}} + 1": "x",
        "numeric maybe": "maybe",
        "review replay float operand {{v}} + 1.5": "v",
        # A comparison reads its operand as well. It does not retype it.
        "review replay float operand {{v}} > 1.5": "v",
        "review replay float operand 128.0 <= {{v}}": "v",
        "numeric string grep {{x}} > 0": "x",
        "predicate maybe >": "maybe",
        "review replay review forty three connected edits 9": "n",
        "review replay review forty five repeated tied fetch": "v",
    }
    key = keys.get(case.name)
    if not key:
        return output
    if "recs-fromcsv" in case.args:
        import csv
        rows = csv.DictReader(case.data.decode().splitlines())
    else:
        rows = list(map(json.loads, case.data.splitlines()))
        if "recs-topn" in case.args or case.args[0] == "grep" and all("id" in row for row in rows):
            by_id = {row["id"]: row for row in rows}
            rows = [by_id[json.loads(line)["id"]] for line in output.splitlines()]
    return restore_strings(rows, output, key)
