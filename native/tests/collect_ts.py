#!/usr/bin/env python3
"""Regenerate TypeScript operation fixtures using the original test assertions."""
import json
import os
from pathlib import Path
import re
import shutil
import subprocess as sp
import tempfile

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent


def reference(work, item, case):
    """Preserve TS assertions alongside the Perl CLI oracle where the two differ."""
    args=case["args"]
    cmd=args[0]
    if case.get("registered"):
        return
    if cmd=="totable" and not case["input"].isascii():
        # The agreed Unicode contract uses the TS terminal cell widths.
        return
    if case.get("error"):
        if cmd!="parsedate" or case["error"]!="acceptRecord":
            return
        # Operation.acceptRecord throws, but the CLI catches the exception and
        # goes on to the next record. Test both layers separately.
        engine="ts-cli"
        ref=[ROOT/"bin/recs"]
    else:
        # Exercise shared commands with the same options and no TS-only syntax.
        if cmd not in {"fromapache","fromxml","fromtcpdump","collate","togdgraph","tognuplot","tohtml","toptable","totable"}:
            return
        if (cmd=="collate" and any(a=="--perfect" or "ord2" in a for a in args)) or not case.get("finished"):
            return
        engine="perl"
        ref=["perl", ROOT/"perl/recs"]
    env=dict(os.environ,HARNESS_ACTIVE="1",PERL_HASH_SEED="0",PERL_PERTURB_KEYS="0",
             TZ="UTC",LC_ALL="C",RECS_RUNTIME=str(ROOT),XDG_CONFIG_HOME=str(work))
    run=sp.run([*ref,*args],input=case["input"].encode(),cwd=work,env=env,capture_output=True,timeout=20)
    if b"Missing module" in run.stderr or b"Can't locate" in run.stderr:
        raise RuntimeError("Install the Perl test drivers before regenerating "+cmd)
    actual=run.stdout.decode()
    expected=case.get("text",case.get("records",[]))
    if isinstance(expected,list):
        try:observed=[json.loads(line) for line in actual.splitlines()]
        except ValueError:observed=actual
    else:observed=actual
    if run.returncode or observed!=expected or case.get("error"):
        case["oracle"]=dict(engine=engine,exit=run.returncode,out=actual,stderr=bool(run.stderr))

def collect():
    with tempfile.TemporaryDirectory() as directory:
        tmp = Path(directory)
        for name in ["src", "tests/fixtures", "tests/operations", "tests/aggregators", "tests/deaggregators"]:
            shutil.copytree(ROOT / name, tmp / name)
        shutil.copy2(ROOT / "package.json", tmp / "package.json")
        shutil.copy2(HERE / "capture.ts", tmp / "capture.ts")
        (tmp / "node_modules").symlink_to(ROOT / "node_modules", target_is_directory=True)
        path = tmp / "src/Operation.ts"
        text = path.read_text().replace("this.next = next ?? new PrinterReceiver();",
                    "this.next = next ?? new PrinterReceiver();\n    attach(this);")
        path.write_text('import {attach} from "../capture.ts";\n' + text)
        for path in sorted((tmp / "tests").rglob("*.test.ts")):
            source = path.relative_to(tmp).as_posix()
            text = path.read_text()
            # The original checks for optional live DBs at module load time.
            # Never contact them. The disposable server suite runs separately.
            if path.name == "fromdb.test.ts":
                text = text[:text.index("let pgAvailable")] + "const pgAvailable=false,mysqlAvailable=false;\n" + text[text.index('describe("FromDb"'):]
            text, n = re.subn(r'\btest\b(?=[^}]*\} from "bun:test")', 'test as originalTest', text, count=1)
            assert n, source
            text = text.replace("return agg.squish(state);","return recordAggregate(spec,records,agg.squish(state));")
            text = text.replace("return deagg.deaggregate(record);","return recordDeaggregate(spec,record,deagg.deaggregate(record));")
            imports = os.path.relpath(tmp / "capture.ts",path.parent)
            text=re.sub(r"\b((?:de)?aggregatorRegistry)\.has\(", r"has(\1,", text)
            path.write_text(f'import {{register,recordAggregate,recordDeaggregate,has}} from "{imports}";\n'
                            f'const test=register("{source}",originalTest);\n' + text)
        env = dict(os.environ, CAPTURE=str(tmp / "capture.jsonl"), TMPDIR=directory,
                   HOME=directory, TZ="UTC", RECS_RUNTIME=directory)
        sp.run(["bun","test","./tests"],cwd=tmp,env=env,check=True)
        result = []
        for row in (tmp / "capture.jsonl").read_text().splitlines():
            row=row.replace(directory+"/tests/fixtures/", "tests/fixtures/").replace(directory, "work")
            row=re.sub(r"recs-multiplex-test-\d+-\d+","multiplex",row)
            obj=json.loads(row)
            for case in obj["runs"]:
                reference(tmp,obj,case)
            result.append(obj)
        result.sort(key=lambda item:(item["source"],item["name"]))
        return result

if __name__ == "__main__":
    items=collect()
    (HERE/"ts.jsonl").write_text("".join(json.dumps(item, ensure_ascii=False,separators=(',',':'))+"\n" for item in items))
    print(len(items),"tests",sum(len(t["runs"]) for t in items),"invocations")
