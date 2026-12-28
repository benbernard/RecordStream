#!/usr/bin/env python3
"""Regenerate the native help catalog from the checked-in Perl implementation."""
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import zlib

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


def main():
    os.environ.update(HARNESS_ACTIVE="1", PERL_HASH_SEED="0", PERL_PERTURB_KEYS="0",
                      PERL5LIB=str(Path("perl/fatlib").resolve()), LC_ALL="C", PAGER="cat", LINES="30")
    catalog = {}
    for width in ("80", "100"):
        os.environ["COLUMNS"] = width
        cases = [c for c in help_cases() if c.reference == "perl"]
        with ThreadPoolExecutor(6) as pool:
            catalog[width] = {"\t".join(c.args): data for c, data in zip(cases, pool.map(render, cases))}
        print(width, len(catalog[width]), flush=True)
    assert catalog["80"]["--help"] == catalog["100"]["--help"]
    Path("native/version.txt").write_text(catalog["80"]["--version"][1], encoding="utf-8")
    Path("native/usage.txt").write_text(catalog["80"]["--help"][1], encoding="utf-8")
    text = json.dumps(catalog, sort_keys=True, ensure_ascii=False, separators=(",", ":"))
    Path("native/help.json.z").write_bytes(zlib.compress(text.encode(), level=9))


if __name__ == "__main__":
    main()
