#!/usr/bin/env python3
"""Port the CLI-visible assertions made outside the Perl keeper helpers."""
import argparse
from cli import rust_tests
from pathlib import Path
import json
import re
import shutil
import subprocess as sp
import tempfile

ROOT=Path(__file__).resolve().parents[2]
BASE='perl/tests/RecordStream/'


def main():
    p=argparse.ArgumentParser()
    p.add_argument("--binary",type=Path,default=ROOT/"native/target/release/recs")
    p.add_argument("--report",type=Path)
    opts=p.parse_args()
    results=[]
    with tempfile.TemporaryDirectory() as d:
        work=Path(d)
        exe=work/'recs'
        shutil.copy2(opts.binary,exe)
        for directory in ['files','lib']:
            shutil.copytree(ROOT/'perl/tests'/directory,work/'tests'/directory)
        # The upstream mixed chain explicitly invokes Unix grep.
        (work/'grep').symlink_to(shutil.which("grep"))
        def check(source,name,args,data='',expected=None,records=None,patterns=(),**env):
            sandbox=dict(PATH=d,HOME=d,LC_ALL="C",RECS_TRACE_BACKEND="1",RECS_SNIPPET_PERL=shutil.which('perl'))
            sandbox.update(env)
            proc=sp.run([exe,*args],cwd=d,env=sandbox,input=data.encode(),capture_output=True,timeout=8)
            out=proc.stdout.decode()
            ok=proc.returncode==0 and proc.stderr.startswith(b'recs-backend=rust\n')
            if expected is not None:ok&=expected==out
            if records is not None:
                try:ok &= list(map(json.loads,out.splitlines()))==records
                except ValueError:ok=False
            for pattern,present in patterns:ok &= bool(re.search(pattern,out))==present
            error="" if ok else f"exit {proc.returncode} {proc.stderr[:125]!r}, stdout {out[:130]!r}"
            if error:print(source,name,error)
            results.append(dict(source=BASE+source+'.t',case=name,command=args[0],error=error))

        data=(work/'tests/files/file1').read_text()
        sample=json.loads(data)
        for label,args,stdin,count in [('Basic Input',[],data,1),('String Basic Input',[],data.rstrip(),1),
                ('Multiple string input',[],data*2,2),('File input',['tests/files/file1'],'',1),
                ('Chain input',['tests/files/file1','tests/files/file2'],'',3),
                ('Magic input',['tests/files/file1','tests/files/file2'],'',3),('Empty String stream ends',[],'',0),
                ('Returns Record Object',[],data,1)]:
            if label=="Returns Record Object":
                check('InputStream',label,['eval','ref $r'],stdin,'App::RecordStream::Record\n')
            else:check('InputStream',label,['grep','1']+args if count else ['xform','{{x}} = 1'],stdin,records=[sample]*count)
        check('InputStream','InputStream handles key+values with wide characters',['grep','1'],'{"foo☺":"bar☺"}',records=[{'foo☺':'bar☺'}])
        sample['zoo']['key-☺']='value-☺'
        check('OutputStream','got the same thing out as was put in',['grep','1'],json.dumps(sample),records=[sample])
        check('Aggregator','map_initial, map_combine and map_squish',
              ['collate','-a','count','-a','sum,x','-a','sumy=sum,y','-a','biz/zap=count','-a','uuu/liz=firstrec'],
              '{"x":"1","y":"2"}\n{"x":"3","y":"4"}\n',records=[dict(sum_x=4,sumy=6,count=2,biz=dict(zap=2),uuu=dict(liz=dict(x='1',y='2')))])
        check('DBHandle','SQLite filename consumed before positional argument',
              ['fromdb','--sql','SELECT 1 AS foo','--type','sqlite','--dbfile','tests/files/testDb','foo'],records=[{'foo':1}])
        rec='{"a":"b","c":"d"}\n'
        rec2='{"0":"zero"}\n'
        for title,code,lines,expected in [
                ("Test special lookup","{{a}}",rec,"b\n"),
                ("test special assign return","{{a}} = 3 . $line",rec,"31\n"),
                ("test $r assign return",'$r->{foo} = "bar"',rec,"bar\n"),
                ("test number only in special lookup","{{0}}",rec2,"zero\n"),
                ("Test Global variables 1 and 4","$global += 2; $global",rec+rec2,"2\n4\n"),
                ("Test named input and input2",'my $input=$line == 1 ? "bar" : "foo"; {{input}} = $input',
                 rec+rec2,"bar\nfoo\n")]:
            check('Executor',title,['eval',code],lines,expected)
        check('Executor','test special assign',['xform','{{a}} = 3 . $line'],rec,records=[dict(a='31',c='d')])
        check('Executor','test $r assign',['xform','$r->{foo} = "bar"'],rec,records=[dict(a='b',c='d',foo='bar')])
        spec=['recs-xform','$r->rename("foo", "zoo");','tests/files/testFile','|','recs-sort','--key','zoo=-n','|']
        text=(ROOT/(BASE+'Operation/chain.t')).read_text()
        for marker,args in [('SOLUTION',['--n',*spec,'recs-totable','|','recs-grep','|','bar']),
                            ('OUTPUT',[*spec,'grep','3','|','recs-totable']),('SOLUTION2',[*spec,'recs-totable'])]:
            expected=text.split('<<'+marker+';\n')[1].split('\n'+marker+'\n')[0]+'\n'
            expected=expected.replace('\\$r','$r').replace('$test_file','tests/files/testFile')
            check('Operation/chain',marker,['chain',*args],expected=expected)
        # The upstream TODO compares an unserializable blessed DNS object.
        # Perl CLI emits null, while the TS assertions check the DNS fields.
        text=(ROOT/(BASE+"Operation/fromtcpdump.t")).read_text()
        packets=[json.loads(s) for s in text.split("<<SOLUTION;\n")[1].split("\nSOLUTION")[0].splitlines()]
        for row in packets:row["dns"]=None
        # Perl joins seconds and microseconds without padding, which turns
        # .088858 into .88858. Native prints six digits, as tcpdump does.
        for row in packets:
            seconds,micros=row["timestamp"].split(".")
            row["timestamp"]=f"{seconds}.{int(micros):06}"
        check("Operation/fromtcpdump","Net::DNS::Packet serialization (CLI)",["fromtcpdump","tests/files/test-capture1.pcap"],records=packets)
        # The Perl test supplies a fake process table and UID converter.
        # Use its four rows and converter in the native /proc test harness.
        name="processes::linux::original_mock_table"
        test=work/"units"
        shutil.copy2(rust_tests(),test)
        result=sp.run([test,"--exact",name],cwd=d,env=dict(PATH=d,HOME=d),capture_output=True,timeout=10)
        passed=result.returncode==0 and b"1 passed;" in result.stdout
        results.append(dict(source=BASE+"Operation/fromps.t",case="MockTable and UID converter",
                            command="fromps",unit=name,error="" if passed else "mock table failed"))
        source='recs-fatpack'
        # The native executable names its own build after Perl's version number.
        check(source,'fatpacked version reports fatpacked',['--version'],
              patterns=[(r'\Arecs/[0-9.]+ \(native, (commit [0-9a-f]{7,12}|local build)\)\n\Z',True),('fatpacked',False)])
        check(source,'CSV json matches',['fromcsv'],'foo,bar,baz\n',records=[{'0':'foo','1':'bar','2':'baz'}])
        ops=(ROOT/'perl/lib/App/RecordStream/Operation').glob('*.pm')
        check(source,'-l outputs all the core ops',['-l'],patterns=[(f'(?m)^{x.stem}$',True) for x in ops])
        check(source,'count json matches',['collate','-a','count'],'{}\n','{"count":1}\n')
        for argv in [['./tests/files/load-test.pl'],['--','tests/files/load-test.pl']]:
            check(source,'loaded module '+argv[0],argv,patterns=[('^FatPacked::',True)])
        check(source,'args passed',['--','tests/files/load-test.pl','foo','bar','baz'],expected='foo bar baz\n')
        (work/'probe.pl').write_text('use App::RecordStream::Operation::fromcsv;\n'
            'my $op=App::RecordStream::Operation::fromcsv->new(["-k","a,b"]);\n'
            'while(my $line=<STDIN>){chomp $line; $op->accept_line($line)} $op->finish();\n')
        check(source,'bundled operation really processes script input',['./probe.pl'],'cat,1\ndog,2\n',
              records=[dict(a='cat',b='1'),dict(a='dog',b='2')])
        for dirs in [(),('INC',),('EnvSiteLib',),('Home',),('INC','EnvSiteLib','Home')]:
            env={}
            if 'INC' in dirs:env['PERL5LIB']=str(work/'tests/lib')
            if 'Home' in dirs:env['HOME']=str(work/'tests/files')
            if 'EnvSiteLib' in dirs:env['RECS_SITELIB']=str(work/'tests/lib')
            patterns=[('Recs::Site::'+name,name in dirs) for name in ['INC','EnvSiteLib','Home']]
            check('Site',','.join(dirs) or 'defaults',['eval','App::RecordStream::Site::bootstrap(); ""'],'{}\n',patterns=patterns,**env)
    if opts.report:opts.report.write_text(json.dumps(results,indent=2)+'\n')
    n=sum(not r['error'] for r in results)
    print(f'{n}/{len(results)} passed')
    return int(n!=len(results))

if __name__=='__main__':raise SystemExit(main())
