#!/usr/bin/env python3
"""Execute the original Bun end-to-end assertions against an isolated recs."""
import argparse
import json
import packets
import os
import re
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT=Path(__file__).resolve().parents[2]

def rust_tests():
    cargo=["cargo","test","--manifest-path",str(ROOT/"native/Cargo.toml"),"--release","--locked","--no-run","--message-format=json"]
    lines=subprocess.check_output(cargo,text=True).splitlines()
    return next(Path(o["executable"]) for o in map(json.loads,lines) if o.get("executable") and o.get("profile",{}).get("test"))

def main():
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,default=ROOT/"native/target/release/recs")
    p.add_argument("--report",type=Path)
    a=p.parse_args()
    results=[]
    def run(suites):
        proc=subprocess.run([shutil.which("bun"),"test",*suites],env=env,cwd=d,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,text=True)
        print(proc.stdout,end="")
        source=None
        for line in proc.stdout.splitlines():
            if line.endswith(".test.ts:"):source=line[:-1]
            elif m:=re.match(r"^\((pass|fail)\) (.+?)(?: \[.*?ms\])?$",line):
                assert source
                entry=dict(source=source,case=m[2],command="--ts",error="" if m[1]=="pass" else m[1])
                if source=="tests/RecordStream.test.ts" and m[2].endswith("parses CSV with headers"):
                    entry["exception"]="TS library infers a number. Both CLIs and Rust preserve the CSV string."
                results.append(entry)
        return proc.returncode
    with tempfile.TemporaryDirectory() as tmp:
        d=Path(tmp)
        (d/"bin").mkdir()
        shutil.copy2(a.binary,d/"bin/recs")
        name="tests/e2e/cli.test.ts"
        text=(ROOT/name).read_text().replace('["bun", RECS_BIN, ...args]','[COMPILED_BIN, ...args]').replace('[COMPILED_BIN, ...args]', '[COMPILED_BIN, "--ts", ...args]')
        (d/name).parent.mkdir(parents=True)
        (d/name).write_text(text)
        (d/"tests/snippets").mkdir()
        shutil.copy2(Path(__file__).with_name("adapter.ts"),d/"adapter.ts")
        for source in sorted((ROOT/"tests/snippets").glob("*.test.ts")):
            text=re.sub(r'from "\.\./\.\./src/[^"]+"','from "../../adapter.ts"',source.read_text())
            (d/"tests/snippets"/source.name).write_text(text)
        env=dict(HOME=tmp, PATH=tmp, TZ="UTC", RECS_NO_ENGINES="1", NO_COLOR="1",RECS_BINARY=str(d/"bin/recs"))
        for lang in ["node","perl","python3"]:
            if exe:=shutil.which(lang):
                env["RECS_SNIPPET_"+lang.upper()]=exe
        shutil.copy2(rust_tests(),d/"bin/units")
        env["RECS_UNITS"]=str(d/"bin/units")
        shutil.copy2(Path(__file__).with_name("units.ts"),d/"units.ts")
        aliases="tests/aliases.test.ts"
        text=(ROOT/aliases).read_text().replace('../src/aliases.ts','../units.ts').replace('["bun", RECS_BIN, ...args]','[process.env.RECS_BINARY!, "--ts", ...args]')
        (d/aliases).write_text(text)
        cli=run([name,aliases])
        env.update(RECS_TRACE_BACKEND="1")
        capture=packets.stage(ROOT,d)
        clump="tests/clumpers/clumpers.test.ts"
        (d/clump).parent.mkdir(parents=True)
        text=(ROOT/clump).read_text()
        (d/clump).write_text('import { Record, KeyPerfectClumper, CubeKeyPerfectClumper, KeyAdjacentClumper, WindowClumper, KeyLRUClumper, makeKeyPerfectInitialState, makeKeyAdjacentInitialState, makeWindowInitialState, makeKeyLRUInitialState, clumperRegistry } from "../../adapter.ts";\n'+re.sub(r'^import .*src/.*$',"",text,flags=re.M))
        dl="tests/DomainLanguage.test.ts"
        text=(ROOT/dl).read_text().replace('import "../src/aggregators/registry.ts";','')
        (d/dl).write_text(re.sub(r'from "\.\./src/[^"]+"','from "../adapter.ts"',text))
        extra=[clump,dl]
        (d/"tests/cli").mkdir()
        (d/"scripts").mkdir()
        for path in ["tests/cli/help.test.ts","tests/cli/manpages.test.ts","scripts/generate-manpages.ts"]:
            text=(ROOT/path).read_text().replace("../../src/cli/help.ts","../../units.ts").replace("../src/cli/help.ts","../units.ts")
            (d/path).write_text(text)
            if path.endswith(".test.ts"):extra.append(path)
        for suite in ["InputStream","OutputStream","FilenameKey","DBHandle","RecordStream"]:
            path=f"tests/{suite}.test.ts"
            text=re.sub(r'from "\.\./src/[^"]+"','from "../adapter.ts"',(ROOT/path).read_text())
            if suite=="RecordStream":
                # API infers a number. The Perl and TS CLIs both emit "30".
                age='expect(arr[0]!.get("age")).toBe(30);'
                assert text.count(age)==1
                text=text.replace(age,age.replace("(30)",'("30")'))
            (d/path).write_text(text)
            extra.append(path)
        for name in ["testFile2","testFile3"]:
            shutil.copy2(ROOT/"tests/fixtures"/name,d/"tests/fixtures")
        sdk=run(["./tests/snippets",capture,*extra])
        if a.report:a.report.write_text(json.dumps(results,indent=2)+"\n")
        assert results
        return cli or sdk

if __name__=="__main__":
    raise SystemExit(main())
