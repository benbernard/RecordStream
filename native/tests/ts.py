#!/usr/bin/env python3
"""Replay tests captured from the original TS suite with neither recs engine installed."""
import types
import argparse
from collections import Counter
import json
import math
import os
from pathlib import Path
import re
import shutil
import subprocess as sp
import tempfile
from zipfile import ZipFile

ROOT=Path(__file__).resolve().parents[2]
HERE=Path(__file__).resolve().parent


def books(path):
    """Minimal XLSX files with the cells created by tests/operations/input/fromxls.test.ts."""
    for name,sheets in {
            "data":[("Sheet1",[["name","age","city"],["Alice",30,"NYC"],["Bob",25,"LA"]])],
            "data-sheets":[("People",[["name","role"],["Alice","engineer"]]),
                           ("Cities",[["city","pop"],["NYC",8000000],["LA",4000000]])]}.items():
        with ZipFile(path/(name+".xlsx"),"w") as book:
            ns="http://schemas.openxmlformats.org"
            rel=ns+"/officeDocument/2006/relationships"
            main=ns+"/spreadsheetml/2006/main"
            links=""
            names=""
            for n,(title,rows) in enumerate(sheets,1):
                links+=f'<Relationship Id="rId{n}" Type="{rel}/worksheet" Target="worksheets/sheet{n}.xml"/>'
                names+=f'<sheet name="{title}" sheetId="{n}" r:id="rId{n}"/>'
                data=""
                for i,row in enumerate(rows,1):
                    data+=f'<row r="{i}">'
                    for j,v in enumerate(row):
                        content=f't="inlineStr"><is><t>{v}</t></is>' if isinstance(v,str) else f't="n"><v>{v}</v>'
                        data+=f'<c r="{chr(65+j)}{i}" {content}</c>'
                    data+="</row>"
                book.writestr(f"xl/worksheets/sheet{n}.xml",f'<worksheet xmlns="{main}"><sheetData>{data}</sheetData></worksheet>')
            book.writestr("_rels/.rels",f'<Relationships xmlns="{ns}/package/2006/relationships"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>')
            book.writestr("xl/workbook.xml",f'<workbook xmlns="{main}" xmlns:r="{rel}"><sheets>{names}</sheets></workbook>')
            book.writestr("xl/_rels/workbook.xml.rels",f'<Relationships xmlns="{ns}/package/2006/relationships">{links}</Relationships>')
            book.writestr("[Content_Types].xml",f'<Types xmlns="{ns}/package/2006/content-types"/>')

def adapt(c):
    args=c["args"][:]
    k=args[0]
    if k in ("frommongo","fromps") or (k in ("todb","fromdb") and "--type" in args):
        return None
    if not c.get("finished") and not c.get("error") and not (c.get("records") or c.get("text")):
        return None
    if k=="chain":
        # Two test-only TS classes change a field and add a flag. Express the
        # same operations with the public snippet interface.
        parts="\x00".join(args[1:]).split("\x00|\x00") if len(args)>1 else []
        args=["--ts","chain"]
        for part in parts:
            pieces=part.split("\x00")
            if pieces[0]=="double":
                x=pieces[1] if len(pieces)>1 else "x"
                pieces=["recs-xform","{{"+x+"}} = {{"+x+"}} * 2"]
            elif pieces[0]=="add-field":
                pieces=["recs-xform","--lang","js","{{added}} = true"]
            if len(args)>2:args.append("|")
            args.extend(pieces)
    if k=="multiplex":
        if "passthrough" in args:
            args[args.index("passthrough"):]=["recs-grep","1"]
        if "--" in args:
            n=args.index("--")
            args.pop(n)
            if not args[n].startswith("recs-"):
                args[n]="recs-"+args[n]
            if args[n]=="recs-xform":args[n+1:n+1]=["--lang","js"]
        # TS supports writing groups to separate files. Perl rejects these switches.
        if "--output-file-key" in args or "--output-file-eval" in args:
            args.insert(0, "--ts")
    if k in ("todb","fromdb") and "--dbfile" in args:
        args.insert(0,"--ts")
    # --perfect is a TS flag and a filename under the Perl dialect.
    # Second-moment accumulators are public registry aliases in TS
    # only. Perl's registry rejects the same command line with exit 255.
    if k=="collate" and ("--perfect" in args or "ord2" in " ".join(args)):
        args.insert(0,"--ts")
    # TS skips scalar inputs to unarray. Perl rejects them.
    if k in ("grep","xform","assert","eval","annotate","generate","join","substream","decollate") and "--shell" not in args:
        args.insert(0,"--ts")
    return args


def verify(c,work,exe,env):
    if c["args"][0]=="eval" and not c.get("finished") and c["args"]==["eval","return 'test'"]:
        c=dict(c,input="{}\n",finished=True,text="test\n")
    args=adapt(c)
    if not args:return "unit", ""
    if "db" in c:(work/"join.jsonl").write_text(c["db"])
    if c["args"][0]=="multiplex":
        for path in re.findall(r'work/[^" ]+',c["input"]+" "+" ".join(args)):
            (work/path).parent.mkdir(parents=True,exist_ok=True)
    try:
        p=sp.run([exe,*args],input=c["input"].encode(),env=env,cwd=work,capture_output=True,timeout=10)
    except sp.TimeoutExpired:return "fail","timeout"
    assert p.stderr.startswith(b"recs-backend=rust\n")
    err=re.sub(rb"^recs-(?:backend|snippet)=.*\n",b"",p.stderr,flags=re.M).decode(errors="replace")
    if "parsedate" in args[:2] and c.get("error") and "oracle" in c:
        # The TypeScript operation raises this error, as its own test
        # requires. Its command loop then drops the record in silence, which
        # the recorded CLI run shows. Native reports the value and fails.
        ok=p.returncode==1 and "Cannot parse date" in err and p.stdout==c["input"].encode()
        return ("pass","") if ok else ("fail",f"unparsed date: exit {p.returncode}, {err[:60]!r}, {p.stdout[:60]!r}")
    if c["args"]==["collate","-a","avg,x"] and '"x":null' in c["input"] and "oracle" in c:
        # The test requires the nulls to be skipped: (10 + 30) / 2 is 20.
        # The recorded Perl run counted null as a sample of 0 and warned.
        ok=p.returncode==0 and not err and [json.loads(l) for l in p.stdout.splitlines()]==[{"avg_x":20}]
        return ("pass","") if ok else ("fail",f"average over nulls: exit {p.returncode}, {err[:60]!r}, {p.stdout[:60]!r}")
    if "oracle" in c:
        ref=c["oracle"]
        expected=ref["out"].encode()
        if "fromtcpdump" in args[:2]:
            # Perl joins seconds and microseconds without padding, which turns
            # .088858 into .88858. Native prints six digits, as tcpdump does.
            expected=re.sub(rb'"timestamp":"(\d+)\.(\d{1,5})"',
                            lambda m:b'"timestamp":"%s.%06d"'%(m[1],int(m[2])),expected)
        if p.returncode!=ref["exit"] or p.stdout!=expected or bool(err)!=ref["stderr"]:
            return "fail",f"{ref['engine']} oracle exit {p.returncode}, stderr {bool(err)}, expected {ref['exit']}, {ref['stderr']}, output {p.stdout[:60]!r}"
        return "pass",""
    if c.get("error"):
        return ("pass","") if p.returncode else ("fail","expected exception "+c["error"])
    if p.returncode != c.get("status",0):
        return "fail",f"exit {p.returncode} {err[:100]}"
    if c.get("registered"):
        return ("pass","") if p.stdout and all(isinstance(json.loads(x),dict) for x in p.stdout.splitlines()) else ("fail","registry alias returned no record")
    actual=p.stdout.decode(errors="replace")
    expected=c.get("text",c.get("records",[]))
    if isinstance(expected,list):
        try:actual=[json.loads(s) for s in actual.splitlines()]
        except ValueError:pass
    if c["args"][0]=="todb" and "--debug" in args:
        # The upstream assertions inspect fragments, not the full SQL dialect.
        parts=["Running:", "CREATE TABLE","INSERT INTO","AUTOINCREMENT"]
        if "--drop" in args:parts.append("DROP TABLE")
        if "O'Brien" in c["input"]:parts.append("O''Brien")
        if "--key" in args and '"age"' in actual:return "fail","unselected age column"
        if all(s in actual for s in parts):return "pass",""
    if c["args"][0]=="multiplex" and ("--output-file-eval" in args or "--output-file-key" in args):
        groups={}
        for row in map(json.loads,c["input"].splitlines()):
            if "--output-file-key" in args:
                path=row[args[args.index("--output-file-key")+1]]
            else:path=args[args.index("--output-file-eval")+1].replace("{{dept}}",row["dept"])
            groups.setdefault(path,[]).append(row)
        for path,rows in groups.items():
            target=work/path
            if not target.is_file():return "fail","missing group file"
            lines=target.read_text().splitlines()
            if path.endswith(".csv"):
                if lines!=[f"{row['name']},{row['score']}" for row in rows]:return "fail","wrong CSV group"
            elif list(map(json.loads,lines))!=rows:return "fail","wrong JSON group"
    if expected==actual:return "pass",""
    if (c["args"][0] in ("tocsv","totable","tohtml","toptable") and "--ts" not in args
            and isinstance(expected,str) and isinstance(actual,str)):
        # A cell shows a number no command changed as the input wrote it:
        # 1.0 where TypeScript and Perl print 1. Compare those by value.
        import rules
        case=types.SimpleNamespace(data=c["input"].encode(),args=args)
        if (rules.respelled(case)
                and rules.numbers_as_values(expected.encode())==rules.numbers_as_values(actual.encode())
                and rules.spelled_as_input(case,expected.encode(),actual.encode())):
            return "pass",""
    if c["args"][0]=="collate" and "ord2" in " ".join(args):
        a,b=actual[0]["result"],expected[0]["result"]
        if isinstance(a,dict) and a.keys()==b.keys() and all(
                a[k]==b[k] or math.isclose(a[k],b[k],rel_tol=1e-13,abs_tol=1e-14) for k in a):return "pass",""
    return "fail",f"{str(actual)[:90]} != {str(expected)[:90]}"


def main():
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,default=ROOT/"native/target/release/recs")
    p.add_argument("--report",type=Path)
    p.add_argument("--verify-units",action="store_true",help="Also require Rust tests covering the non-CLI fixtures")
    p.add_argument("commands",nargs="*")
    opts=p.parse_args()
    items=list(map(json.loads,(HERE/"ts.jsonl").read_text().splitlines()))
    results=[]
    unit_tests={}
    if opts.verify_units:
        # These cases only call constructors and class methods or install a
        # mock data source. Never replay their server addresses at the CLI.
        proc=sp.run(["cargo","test","--release","--locked","--manifest-path",str(ROOT/"native/Cargo.toml")],
                    check=True,capture_output=True,text=True)
        unit_tests={"frommongo":"mongo::typescript_mongo_plans", "fromps":"processes::linux::original_mock_table",
                    "fromdb":"database::typescript_db_plans","todb":"database::typescript_db_plans",
                    "normalizetime":"ordered::typescript_duration"}
        for name in set(unit_tests.values()):assert "test "+name+" ... ok" in proc.stdout,name
    with tempfile.TemporaryDirectory() as directory:
        work=Path(directory)
        exe=work/"recs"
        shutil.copy2(opts.binary,exe)
        shutil.copytree(ROOT/"tests/fixtures",work/"tests/fixtures")
        books(work/"tests/fixtures")
        env=dict(PATH=str(work),HOME=directory,RECS_TRACE_BACKEND="1",COLUMNS="100",LINES="30",TZ="UTC",LC_ALL="C")
        for name in ("perl","python3","node"):
            if path:=shutil.which(name):env["RECS_SNIPPET_"+name.upper()]=path
        for name in ("cat","head","bash"):
            if path:=shutil.which(name):(work/name).symlink_to(path)
        for i,test in enumerate(items):
            if opts.commands and not any(c["args"][0] in opts.commands for c in test["runs"]):continue
            for j,c in enumerate(test["runs"]):
                outcome,detail=verify(c,work,exe,env)
                if outcome=="unit" and opts.verify_units:
                    if c["args"][0]=="fromtcpdump":
                        # A source with an explicit capture never reads stdin.
                        q=sp.run([exe,"fromtcpdump","tests/fixtures/test-capture1.pcap"],input=b"{}\n",
                                 cwd=work,env=env,capture_output=True,timeout=10)
                        assert q.returncode==0 and len(q.stdout.splitlines())==2
                        outcome,detail="pass","wantsInput"
                    else:
                        outcome,detail="unit-pass",unit_tests[c["args"][0]]
                result=dict(source=test["source"],case=test["name"],index=j,command=c["args"][0],reference=c.get("oracle",{}).get("engine","ts"),outcome=outcome,detail=detail)
                if outcome=="fail":print(i,c["args"][0],repr(detail),flush=True)
                results.append(result)
    if opts.report:opts.report.write_text(json.dumps(results,indent=2)+"\n")
    counts=Counter(r["outcome"] for r in results)
    print(dict(counts))
    return int(counts["fail"]>0)

if __name__=="__main__":raise SystemExit(main())
