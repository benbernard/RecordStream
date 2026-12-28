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
    yield exact("large delta",["delta","-k","x"],src,'{"x":2}\n')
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
    if not case.name.startswith("generated ") or case.args[0] not in ("grep","xform","eval"):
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
                if abs(x)>=2**53 or (os.environ.get("RECS_JSON_BACKEND")=="XS" and abs(x)<10**15 and
                                     (cmd=="xform" or " > " in code or " < " in code)):
                    spelling="-0" if x==0 and str(x).startswith("-") else str(n)
                    if abs(x)>=2**53:spelling=wide_json(x,token)
                    blob=re.sub(rb'("x":)[^,}]+',lambda m:m[1]+spelling.encode(),blob)
                if cmd=="xform" and abs(x)>=2**53 and -2**63<=value<2**64:
                    blob=re.sub(rb'("result":)[^,}]+',lambda m:m[1]+str(value).encode(),blob)
        result.append(blob)
    return (b"".join(result),*perl[1:])
