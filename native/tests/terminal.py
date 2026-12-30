#!/usr/bin/env python3
"""Run all upstream tmux assertions on the standalone native application."""
import argparse,json,os,re,shutil,subprocess,tempfile
from pathlib import Path
from cli import ROOT

p=argparse.ArgumentParser()
p.add_argument("--report",type=Path)
p.add_argument("--binary",type=Path,default=ROOT/"native/target/release/recs")
a=p.parse_args()
with tempfile.TemporaryDirectory() as tmp:
    d=Path(tmp)
    src=ROOT/"tests/explorer/e2e"
    name="tests/explorer/e2e/tui-smoke.test.ts"
    dest=(d/name).parent
    dest.mkdir(parents=True)
    shutil.copy2(ROOT/name,d/name)
    shutil.copy2(a.binary,d/"recs")
    (d/"tmux").symlink_to(shutil.which("tmux"))
    text=(src/"tmux-harness.ts").read_text().replace('import { nanoid } from "nanoid";','const nanoid=(n:number)=>crypto.randomUUID().slice(0,n);')
    text=text.replace('["bun", "run", "bin/recs.ts", "explorer",','["./recs", "explorer",')
    (dest/"tmux-harness.ts").write_text(text)
    env=dict(HOME=tmp,PATH=tmp,TMUX_TMPDIR=tmp,NO_COLOR="1",SHELL="/bin/sh",RUN_E2E="1",TERM="xterm-256color",LANG="C.UTF-8")
    proc=subprocess.run([shutil.which("bun"),"test",name],cwd=d,env=env,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,text=True,timeout=420)
    results=[]
    for line in proc.stdout.splitlines():
        if m:=re.match(r"^\((pass|fail)\) (.+?)(?: \[[0-9.]+ms\])?$",line):
            results.append(dict(source=name,case=m[2],command="explorer",error="" if m[1]=="pass" else m[1]))
    if a.report:a.report.write_text(json.dumps(results,indent=2)+"\n")
    print(proc.stdout)
    assert len(results)==10 and not proc.returncode
