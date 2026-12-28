#!/usr/bin/env python3
"""Run the original SDK assertions through the isolated executable."""
import argparse
import json
from pathlib import Path
import re
import shutil
import subprocess as sp
import tempfile

ROOT=Path(__file__).resolve().parents[2]
PERL="perl/tests/RecordStream/"


def tap(exe,work,env,source):
    # Reuse the test bodies verbatim, loading the embedded classes instead
    # of modules from the checkout. Test::More is part of core Perl.
    p=(ROOT/source).read_text()
    p=re.sub(r"^use (?:FindBin|lib |RecsSDK).*","",p,flags=re.M)
    p=re.sub(r"use Test::More (?:qw\(no_plan\)|'no_plan');","use Test::More;",p)
    if "done_testing" not in p:p+="\ndone_testing();"
    code='my $success=eval q!'+p.replace('!','\\!')+'\n1;!; die $@ unless $success; ""'
    proc=sp.run([exe,"eval",code],cwd=work,env=env,input=b"{}\n",capture_output=True,timeout=20)
    output=proc.stdout.decode()
    tests=re.findall(r"^ok (\d+)(?: - (.*))?$",output,re.M)
    plan=re.search(r"^1\.\.(\d+)$",output,re.M)
    if (proc.returncode or not plan or len(tests)!=int(plan[1]) or "not ok" in output
            or proc.stderr.count(b"recs-snippet=perl")!=1 or b"recs-backend=rust" not in proc.stderr):
        raise AssertionError((source,proc.stderr[:1300],output[-320:]))
    return [dict(source=source,case=f"{num} "+re.sub(r"Random[0-9]+","Random<N>",name),command="eval",error="") for num,name in tests]


def main():
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,default=ROOT/"native/target/release/recs")
    p.add_argument("--report",type=Path)
    opts=p.parse_args()
    results=[]
    with tempfile.TemporaryDirectory() as tmp:
        work=Path(tmp)
        exe=work/"recs"
        shutil.copy2(opts.binary,exe)
        env=dict(HOME=tmp,PATH=tmp,LC_ALL="C",RECS_TRACE_BACKEND="1",
                 RECS_SNIPPET_PERL=shutil.which("perl"),RECS_NO_ENGINES="1")
        for source in ["tests/snippets/perl_sdk/test_sdk.t",PERL+"Record.t",PERL+"KeySpec.t",PERL+"KeyGroups.t",PERL+"Operation.t",PERL+"OptionalRequire.t"]:
            items=tap(exe,work,env,source)
            print(source,len(items),"passed")
            results.extend(items)
    if opts.report:opts.report.write_text(json.dumps(results,indent=2)+"\n")

if __name__=="__main__":
    main()
