#!/usr/bin/env python3
"""Regenerate the native help catalog from the checked-in Perl implementation."""
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import zlib
import subprocess
import re

from diff import Case, OPTIONAL, PERL, help_cases, invoke


def render(case):
    cmd, *args = case.args
    if cmd == "help" and args and not args[0].startswith("-"):
        cmd, args = args[0], ["--help"]
    if cmd in OPTIONAL:
        case = Case("", [str(Path("native/help.pl").resolve()), cmd, *args])
    output, diagnostic, status = invoke(PERL, case)
    if not output or diagnostic != "silent" or status not in [0, 1]:
        raise ValueError((case.args, diagnostic, status, output[:80]))
    assert str(Path.cwd()).encode() not in output
    return status, output.decode()


def catalog(original, pages, regions, variants):
    # A help screen comprises verbatim examples and independently wrapped
    # paragraphs. Compress each paragraph separately to avoid expanding every
    # possible line break for every topic on a single help request.
    unique = list(dict.fromkeys(map(tuple, regions)))
    assert len(variants) == len(unique)
    payload = bytearray()
    offsets = [0]
    for group in variants:
        assert group
        payload.extend(zlib.compress(json.dumps(group, separators=(",", ":")).encode(), 9))
        offsets.append(len(payload))

    def remap(m):
        index = unique.index(tuple(regions[int(m[1])]))
        return f"\x1e{index}\x1f"

    def page(k):
        if k == "help":
            return "help\t--help"
        if k.startswith("help\t") and not k.startswith('help\t--'):
            return k.split('\t')[1]+"\t--help"
        return k

    result = {}
    for k, (status, value) in original.items():
        template = pages.get(page(k), value)
        template = re.sub(r'\x1e(\d+)\x1f',remap,template)
        def resolve(m):
            group = variants[int(m[1])]
            return next((s for n,s in reversed(group) if n <= 80),group[0][1])
        assert re.sub(r'\x1e(\d+)\x1f',resolve,template) == value, k
        result[k] = (status, template)
    header = json.dumps([result,offsets], sort_keys=True,ensure_ascii=False,separators=(",", ":"))
    compressed = zlib.compress(header.encode(),9)
    Path("native/help.json.z").write_bytes(len(compressed).to_bytes(4,'little')+compressed+payload)


def main():
    os.environ.update(HARNESS_ACTIVE="1", PERL_HASH_SEED="0", PERL_PERTURB_KEYS="0",
                      PERL5LIB=str(Path("perl/fatlib").resolve()), LC_ALL="C", PAGER="cat",
                      LINES="30", COLUMNS="80")
    cases = [c for c in help_cases() if c.reference == "perl"]
    with ThreadPoolExecutor(6) as pool:
        original = {"\t".join(c.args): data for c, data in zip(cases, pool.map(render, cases))}
    Path("native/version.txt").write_text(original["--version"][1],encoding="utf-8")
    Path("native/usage.txt").write_text(original["--help"][1],encoding="utf-8")
    program = [*PERL,str(Path("native/help.pl").resolve())]
    pages, regions = json.loads(subprocess.check_output(program + ["templates"]))
    unique = list(dict.fromkeys(map(tuple, regions)))
    source = "".join(json.dumps(pair)+"\n" for pair in unique).encode()
    lines = subprocess.check_output(program+["line-breaks"],input=source)
    catalog(original,pages,regions,list(map(json.loads,lines.splitlines())))
    print(len(original),"pages,",len(unique),"unique paragraphs")


if __name__ == "__main__":
    main()
