#!/usr/bin/env python3
"""Compare the benchmark workloads and core options with a physically isolated executable."""
import argparse
from fractions import Fraction
import json
import math
import os
from pathlib import Path
import re
import shutil
import statistics
import subprocess as sp
import sys
import tempfile
import types

from arithmetic import restore_strings
import rules

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'bench'))
from run import BINS, CASES, FORMATS, SIZES, command, generate


def run(cmds, data, env, native):
    codes = []
    diagnostic = []
    for cmd in cmds:
        p = sp.run(cmd, input=data, capture_output=True, env=env, timeout=45)
        if native:
            assert p.stderr.startswith(b'recs-backend=rust\n'), cmd
            assert b'recs-snippet=' not in p.stderr and p.stderr.count(b'recs-backend=') == 1, cmd
            diagnostic.append(p.stderr.removeprefix(b'recs-backend=rust\n'))
        else:
            diagnostic.append(p.stderr)
        data=p.stdout
        codes.append(p.returncode)
    return data, codes, diagnostic


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--records', type=int, default=2048)
    parser.add_argument('--report', type=Path)
    args = parser.parse_args()
    results=[]
    with tempfile.TemporaryDirectory() as d:
        work=Path(d)
        exe=work/'recs'
        shutil.copy2(BINS['rust'][0],exe)
        BINS['rust']=[str(exe)]
        db=work/'lookup.jsonl'
        db.write_text(''.join(json.dumps({'team':f't{i}','label':i})+'\n' for i in range(16)))
        SIZES['short']=args.records
        data={}
        for fmt in ('json','csv','array'):
            generate(work/'data','short',fmt)
            data[fmt]=(work/'data').read_bytes()
        ref=dict(os.environ,HARNESS_ACTIVE='1',PERL_HASH_SEED='0',PERL_PERTURB_KEYS='0',LC_ALL='C',COLUMNS='100',LINES='30')
        isolated=dict(PATH=d,HOME=d,LC_ALL='C',COLUMNS='100',LINES='30',RECS_TRACE_BACKEND='1')
        def compare(name,perl,native,blob):
            p=run(perl,blob,ref,False)
            n=run(native,blob,isolated,True)
            expected = p[0]
            if name in ("xform", "grep", "chain", "pipe"):
                # Neither the sum nor the comparison retypes its operand.
                by_id = {r["id"]: r for r in map(json.loads, blob.splitlines())}
                rows = [by_id[json.loads(line)["id"]] for line in p[0].splitlines()]
                expected = restore_strings(rows, p[0], "value")
            if name == "xform {{copy}} = {{missing}}":
                # Reading a field the record lacks does not add it.
                expected = re.sub(rb',"missing":null|"missing":null,', b"", expected)
            # A number no command changed is printed as the input wrote it,
            # where Perl prints its own 15 digits: compare those by value.
            case = types.SimpleNamespace(
                data=blob if isinstance(blob, bytes) else blob.encode(), args=[])
            output_ok = expected == n[0] or (
                rules.numbers_as_values(expected) == rules.numbers_as_values(n[0])
                and rules.spelled_as_input(case, expected, n[0]))
            if name == "collate" and not output_ok:
                # max hands back the value its record has, quoted or not and
                # as written. Perl with an XS JSON module makes it a number.
                rows = list(map(json.loads, blob.splitlines()))
                theirs = list(map(json.loads, expected.splitlines()))
                mine = list(map(json.loads, n[0].splitlines()))
                output_ok = len(theirs) == len(mine)
                for perl_row, row in zip(theirs, mine):
                    largest = max((r["value"] for r in rows if r["team"] == row["team"]), key=float)
                    output_ok &= (type(row["max_value"]) is type(largest)
                                  and row["max_value"] == largest
                                  and math.isclose(float(perl_row.pop("max_value")),
                                                   float(row.pop("max_value")), rel_tol=1e-14)
                                  and perl_row == row)
            if name == "pipe" and not output_ok:
                # The second command computes from what the first printed.
                # Perl's first command rounded every number to 15 digits,
                # so its sums differ from the exact ones in the last digit.
                def close(a, b):
                    if isinstance(a, dict) and isinstance(b, dict):
                        return list(a) == list(b) and all(close(a[k], b[k]) for k in a)
                    if isinstance(a, list) and isinstance(b, list):
                        return len(a) == len(b) and all(map(close, a, b))
                    if isinstance(a, float) and isinstance(b, float):
                        return math.isclose(a, b, rel_tol=1e-13)
                    return type(a) is type(b) and a == b
                theirs, mine = expected.splitlines(), n[0].splitlines()
                output_ok = len(theirs) == len(mine) and all(
                    close(json.loads(a), json.loads(b)) for a, b in zip(theirs, mine))
            if name == "collate -a var,value":
                values = [Fraction(str(r["value"])) for r in map(json.loads, blob.splitlines())]
                actual = json.loads(n[0])
                assert list(actual) == ["var_value"] and len(n[0].splitlines()) == 1
                output_ok = math.isclose(actual["var_value"], statistics.pvariance(values), rel_tol=2e-14)
            ok=output_ok and p[1:]==n[1:] and not any(n[1]) and not any(n[2])
            results.append({'case':name,'engine':'rust','passed':ok})
            if not ok:
                print('FAIL',name, p[1:],n[1:],len(p[0]),len(n[0]),flush=True)
                for i,(a,b) in enumerate(zip(p[0].splitlines(),n[0].splitlines())):
                    if a!=b:
                        print('line',i+1,a[:120],b[:120])
                        break
        for name in CASES:
            compare(name,command(name,'perl',db),command(name,'rust',db),data[FORMATS.get(name,'json')])
        for opts in [
            ['grep','{{latency}} > 990'],['grep','{{nested/x}} > 45'],
            ['eval','{{value}} + 1'],['xform','{{copy}} = {{missing}}'],
            ['collate','-k','team,host','-a','count'],['collate','-k','team,host','--cube','-a','count'],
            ['collate','-c','keylru,team,3','-a','count'],
            ['collate','--dlaggregator','p=perc(50,snip(<<{{value}}+1>>))'],
            ['chain','recs-collate','-k','team','-a','count','|','recs-sort','-k','team'],
            ['chain','recs-sort','-k','id=n','|','recs-totable','-k','id,value'],
            ['multiplex','-k','team','recs-collate','-a','count'],
            ['decollate','-d','unarray,tags,tag'],
            ['totable','-k','id,value,ok'],['toptable','-x','team','-y','host','-v','value'],
            *[['collate','-a',op] for op in ['perc,75,value','dcount,value','concat,/,team','first,value','var,value','mode,team','records','array,value']],
        ]:
            blob=data['json']
            if opts[-1]=='mode,team':
                # Teams are uniformly distributed. Give one team a clear
                # plurality for a byte test, then check the tie separately.
                blob+=b'{"team":"t0"}\n'
            compare(' '.join(opts),[['perl','perl/recs',*opts]],[[str(exe),*opts]],blob)
        ties=b'{"team":"a"}\n{"team":"b"}\n{"team":"a"}\n{"team":"b"}\n{"team":"c"}\n'
        for cmd, env, native in [(['perl','perl/recs'],ref,False),([str(exe)],isolated,True)]:
            answer,codes,err=run([[*cmd,'collate','-a','mode,team']],ties,env,native)
            assert json.loads(answer)['mode_team'] in (('b',) if native else ('a','b')) and codes==[0] and err==[b'']
        results.append({'case':'tied modes (Rust selects lexicographically last)','engine':'rust','passed':True})
    if args.report:
        args.report.write_text(json.dumps(results,indent=2)+'\n')
    n=sum(row['passed'] for row in results)
    print(f'{n}/{len(results)} isolated comparisons passed, {args.records} records per case')
    return int(n!=len(results))


if __name__=='__main__':
    raise SystemExit(main())
