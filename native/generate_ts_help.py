#!/usr/bin/env python3
"""Compile the TypeScript documentation into a portable catalog."""
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import time
import zlib


def pages():
    for flag in ["--help","-h","--version","-V","--list","list","help","examples","story"]:
        yield [flag]
    for path in sorted(Path("src/operations").glob("*/*.ts")):
        cmd = path.stem
        body = path.read_text()
        if "export const documentation" not in body:
            continue
        topics = re.findall(r'(?:useHelpType|addCustomHelpType)\(\s*"([^"]+)"', body)
        yield ["help", cmd]
        yield [cmd, "--help"]
        if topics:
            yield [cmd, "--help-all"]
        for topic in sorted(set(topics)):
            yield [cmd, "--help-" + topic]


def render(args):
    result = subprocess.run(["bin/recs", *args], input=b"", capture_output=True, timeout=10)
    if result.stderr or result.returncode:
        raise ValueError((args,result.stderr[:100],result.returncode))
    assert str(Path.cwd()).encode() not in result.stdout
    return "\t".join(args), result.stdout.decode()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp, ThreadPoolExecutor(4) as pool:
        os.environ.update(RECS_RUNTIME=str(Path.cwd()),XDG_CONFIG_HOME=tmp,LC_ALL="C",PAGER="cat")
        (Path(tmp)/"recs").mkdir()
        (Path(tmp)/"recs/last-update-check").write_text(str(int(time.time()*1000)))
        docs=subprocess.check_output(["bun","-e",'import {loadAllDocs} from "./src/cli/help.ts"; console.log(JSON.stringify(loadAllDocs()))'])
        Path("native/ts-docs.json.z").write_bytes(zlib.compress(docs,level=9))
        catalog = dict(pool.map(render,(args for args in pages() if args[:1]!=["help"] or len(args)==1)))
        print(len(catalog), "TypeScript help pages")
        text = json.dumps(catalog, sort_keys=True, ensure_ascii=False, separators=(",", ":"))
        Path("native/ts-help.json.z").write_bytes(zlib.compress(text.encode(), level=9))
