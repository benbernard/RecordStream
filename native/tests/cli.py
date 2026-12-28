#!/usr/bin/env python3
"""Execute the original Bun end-to-end assertions against an isolated recs."""
import argparse
import packets
import os
import re
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT=Path(__file__).resolve().parents[2]

def main():
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,default=ROOT/"native/target/release/recs")
    a=p.parse_args()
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
        cli=subprocess.run([shutil.which("bun"),"test",name],env=env,cwd=d)
        env.update(RECS_TRACE_BACKEND="1")
        capture=packets.stage(ROOT,d)
        sdk=subprocess.run([shutil.which("bun"),"test","./tests/snippets",capture],env=env,cwd=d)
        return cli.returncode or sdk.returncode

if __name__=="__main__":
    raise SystemExit(main())
