#!/usr/bin/env python3
"""Execute the original Bun end-to-end assertions against an isolated recs."""
import argparse
import os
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
        env=dict(HOME=tmp, PATH=tmp, TZ="UTC", RECS_NO_ENGINES="1", NO_COLOR="1")
        for lang in ["node","perl","python3"]:
            if exe:=shutil.which(lang):
                env["RECS_SNIPPET_"+lang.upper()]=exe
        return subprocess.run([shutil.which("bun"),"test",name],env=env,cwd=d).returncode

if __name__=="__main__":
    raise SystemExit(main())
