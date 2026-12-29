#!/usr/bin/env python3
"""Run captured CLI cases against a single executable with no engine on PATH."""
import argparse
from collections import Counter
import json
import os
import re
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
from moments import captured_statistic

ROOT = Path(__file__).resolve().parents[2]


def records(s):
    # Test::More::is_deeply compares scalar values as strings. Keep the
    # byte-for-byte comparisons, including number types, in diff.py.
    def perl_scalars(v):
        if isinstance(v, bool):
            return "1" if v else ""
        if isinstance(v, list):
            return list(map(perl_scalars,v))
        if isinstance(v, dict):
            return {k:perl_scalars(x) for k,x in v.items()}
        return v
    return [perl_scalars(json.loads(line, parse_int=str, parse_float=str))
            for line in s.splitlines() if line.strip()]


def run(case, exe, work, env):
    args = list(map(str, case['args']))
    if args[0] == "fromdb" and args[1] == "--dbfile":
        # OperationHelper bypasses the outer CLI's connection argument
        # parser. Check the literal CLI error before replaying the query.
        assert len(args) == 5 and args[3] in ("--sql", "--table")
        rejected = subprocess.run([exe, *args], cwd=work, env=env,
                                  input=case["input"].encode(), capture_output=True, timeout=10)
        if (rejected.returncode != 1 or b"Recs from DB will execute" not in rejected.stdout
                or not rejected.stderr.removeprefix(b"recs-backend=rust\n")):
            return "fromdb accepted a query after the connection options"
        args = [args[0], *args[3:], *args[1:3]]
    if args[:2] == ["collate", "-A"] and args[2].startswith("result=last("):
        # The aggregator suite invokes the implementation directly. The
        # CLI parses last as Perl loop control and exposes _last instead.
        literal = subprocess.run([exe, *args], cwd=work, env=env, input=case["input"].encode(),
                                 capture_output=True, timeout=10)
        if literal.returncode != 1 or not literal.stdout.startswith(b"Usage: recs-collate"):
            return "collate accepted last() as a domain language aggregator"
        args[2] = args[2].replace("=last(", "=_last(", 1)
    if args[0] == "multiplex" and "--" in args:
        # The Perl harness calls the operation directly, bypassing the
        # outer CLI. Check both the literal CLI rejection and the actual
        # operation with the equivalent public command line.
        rejected = subprocess.run([exe, *args], cwd=work, env=env,
                                  input=case['input'].encode(), capture_output=True, timeout=10)
        if rejected.returncode != 255 or rejected.stdout or b'Script not named recs-*: --' not in rejected.stderr:
            return "multiplex accepted a delimiter that perl/recs rejects"
        args.remove("--")
    if case["source"].endswith("/FilenameKey.t"):
        # This operation fixture places a global option after filenames.
        # The public Perl CLI stops parsing options at its first operand.
        assert args[-2:] == ["--filename-key", "fn"]
        literal = subprocess.run([exe, *args], cwd=work, env=env, input=case["input"].encode(),
                                 capture_output=True, timeout=10)
        if not literal.stderr.removeprefix(b"recs-backend=rust\n") or b'"fn":' in literal.stdout:
            return "late filename option was not treated as input"
        if literal.returncode != (0 if args[0] == "xform" else 2):
            return f"unexpected missing-file exit {literal.returncode}"
        args = [args[0], *args[-2:], *args[1:-2]]
    cmd = [exe, *args]
    try:
        p = subprocess.run(cmd, cwd=work, env=env, input=case['input'].encode(),
                           capture_output=True, timeout=10)
        if p.stderr.splitlines().count(b'recs-backend=rust') != 1:
            return f'exit {p.returncode} {p.stderr[:100]!r}'
        if any(s.startswith(b'recs-backend=') and s != b'recs-backend=rust'
               for s in p.stderr.splitlines()):
            return 'legacy engine'
        # These original Perl tests wrap do_match in eval and check the
        # exception. They do not assert the keeper's partial output.
        args = case['args']
        if case.get("cast_failure"):
            if p.returncode == 1 and p.stdout.startswith(b"Usage: recs-collate") and b"invalid arguments for collate" in p.stderr:
                return ""
            return f"expected invalid cast, got {p.returncode} {p.stdout[:90]!r} {p.stderr[:90]!r}"
        errors = []
        if args[0] == "assert" and not case['expected']:
            errors = [r'\{\{zoo\}\}',r'Line:\s*2']
            if '-v' in args:
                errors += ['ohhai',r'Record: \$r = \{.*?boo2']
        if args[0] == "fromcsv" and not case['expected'] and '--strict' in args:
            line = 1 + case['input'].splitlines().index('foo "bar" bat')
            errors = ['fromcsv: parse error:',fr'position \d, line {line}, file NONE']
        if args == ["fromapache","--fast","--strict"]:
            errors = ["only one option from 'strict' or 'fast' required"]
        if args[0] == 'fromapache' and args[-1]=='["common"':
            errors = [fr'eval of option {args[1][2:]} failed\. syntax error at']
        if errors:
            if p.returncode and all(re.search(pattern,p.stderr.decode(),re.S) for pattern in errors):
                return ''
            return f"expected error {errors}, got {p.stderr[:150]!r}"
        if p.returncode:
            return f'exit {p.returncode} {p.stderr[:100]!r}'
        actual, expected = p.stdout.decode(), case['expected']
        if args[0]=='toptable' and '--sa' in args:
            # The CLI writes this debug output directly, bypassing the
            # operation helper's keeper. Compare it as well as its table.
            expected=''.join(f'creating comp for {args[args.index(a)+1]}\n' for a in ['--x','--y'])+expected
        if case['records']:
            actual, expected = records(actual), records(expected)
            captured_statistic(case, expected)
        if actual != expected:
            return f'got {str(actual)[:110]!r}, expected {str(expected)[:110]!r}'
    except (ValueError, subprocess.TimeoutExpired) as e:
        return str(e)
    return ''


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('commands', nargs='*')
    parser.add_argument('--binary', type=Path, default=ROOT/'native/target/release/recs')
    parser.add_argument('--report', type=Path)
    opts = parser.parse_args()
    cases = [json.loads(line) for fixture in ('perl.jsonl', 'aggregates.jsonl') for line in Path(__file__).with_name(fixture).read_text().splitlines()]
    results = []
    with TemporaryDirectory() as tmp:
        work = Path(tmp)
        exe = work / 'recs'
        shutil.copy2(opts.binary, exe)
        (work/'tests').mkdir()
        shutil.copytree(ROOT/'perl/tests/files', work/'tests/files')
        env = dict(PATH=str(work), HOME=tmp, COLUMNS='100', LINES='30',
                   RECS_TRACE_BACKEND='1', RECS_NO_ENGINES='1', LC_ALL='C')
        for language in ("perl", "python3", "node"):
            path=shutil.which(language)
            if path:
                env["RECS_SNIPPET_"+language.upper()]=path
        for case in cases:
            if opts.commands and case['args'][0] not in opts.commands:
                continue
            error = run(case, exe, work, env)
            results.append(dict(source=case['source'], case=case['case'], command=case['args'][0], error=error))
            if error:
                print(case['source'].split('/')[-1], case['case'], error)
    if opts.report:
        opts.report.write_text(json.dumps(results,indent=2)+'\n')
    failures = Counter(r['command'] for r in results if r['error'])
    print(f"{len(results)-sum(failures.values())}/{len(results)} passed. Failures {dict(failures)}")
    return int(bool(failures))


if __name__ == '__main__':
    raise SystemExit(main())
