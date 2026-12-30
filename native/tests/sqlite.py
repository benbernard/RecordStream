#!/usr/bin/env python3
"""Exercise the SQLite shorthand with only the native executable installed."""
import json
from pathlib import Path
import shutil
import sqlite3
import subprocess
from tempfile import TemporaryDirectory


def main():
    with TemporaryDirectory() as tmp:
        work = Path(tmp)
        exe = work/'recs'
        shutil.copy2('native/target/release/recs',exe)
        def call(*args,rows=(),error=False):
            p = subprocess.run([exe,*args],cwd=work,env={'PATH':tmp,'HOME':tmp,'RECS_TRACE_BACKEND':'1'},
                               input=''.join(json.dumps(v,ensure_ascii=False)+'\n' for v in rows).encode(),
                               capture_output=True,timeout=10)
            assert p.stderr.startswith(b'recs-backend=rust\n')
            if error:
                assert p.returncode!=0 and b'sqlite error:' in p.stderr,(args,p.stderr)
                return p.stderr
            assert p.returncode==0 and p.stderr==b'recs-backend=rust\n',(args,p.stderr)
            return [json.loads(line) for line in p.stdout.splitlines()]
        sample={'id':7,'名':'Zoë 🌙','a/b':'001','n':3.25,'tags':['a',1,False],'child':{'x':1},'active':True,'empty':None}
        call('todb','sample.sqlite',rows=[sample])
        assert call('fromdb','sample.sqlite')==[sample]
        text="a'b"+'é'*1024
        call('todb','sample.sqlite','other table',rows=[{'key"':text},{'extra':3}])
        assert call('fromdb','sample.sqlite','other table')==[{'key"':text,'extra':None},{'key"':None,'extra':3}]
        call('todb','--sqlite','sample.sqlite','--table','other table',rows=[{'a':1}])
        assert call('fromdb','--sqlite','sample.sqlite','--table','other table')[-1]=={'a':1,'key"':None,'extra':None}
        call('todb','--sqlite','nodot','--table','select',rows=[{'x':'001'},{'x':3}])
        assert call('fromdb','--sqlite','nodot','--table','select')==[{'x':'001'},{'x':3}]
        call('todb','sample.sqlite','--drop',rows=[{'z':1}])
        assert call('fromdb','sample.sqlite')==[{'z':1}]
        call('todb','missing/out.db',rows=[sample],error=True)
        assert not (work/'missing').exists()
        invalid=work/'data.sqlite3'
        invalid.write_bytes(b'this is not a database')
        call('todb',invalid,rows=[sample],error=True)
        assert invalid.read_bytes()==b'this is not a database'
        call('fromdb','missing.db',error=True)
        assert not (work/'missing.db').exists()
        call('todb','empty.db',rows=[{}],error=True)
        call('todb','--dbfile','legacy.sqlite',rows=[{'s':text},{'s':None,'t':1}])
        assert call('fromdb','--table','recs','--dbfile','legacy.sqlite')==[{'id':1,'s':text[:255]},{'id':2,'s':''}]
        with sqlite3.connect(work/'required.db') as db:
            db.execute('CREATE TABLE recs (id INTEGER PRIMARY KEY, field TEXT NOT NULL)')
        # An option is read wherever it stands before the first input, as
        # the examples in the help write them. The Perl CLI stopped at
        # --dbfile or --type, took --table and --drop for input files and
        # wrote to the table recs.
        call('todb','--table','sample','--dbfile','guard.db',rows=[{'s':'keep'}])
        late = subprocess.run([exe,'fromdb','--dbfile','late.db','--table','t'],cwd=work,
                              capture_output=True,timeout=10)
        assert late.returncode == 2 and b'no such table: t' in late.stderr, late
        assert (work/'late.db').read_bytes() == b''
        for opts in ([], ['--type','sqlite']):
            assert call('fromdb',*opts,'--dbfile','guard.db','--sql','SELECT s FROM sample')==[{'s':'keep'}]
            assert call('fromdb',*opts,'--dbfile','guard.db','--table','sample')==[{'id':1,'s':'keep'}]
        assert call('--ts','fromdb','--dbfile','guard.db','--sql','SELECT s FROM sample')==[{'s':'keep'}]
        call('todb','--dbfile','guard.db','--table','other',rows=[{'s':'aside'}])
        with sqlite3.connect(work/'guard.db') as conn:
            assert conn.execute('select s from sample').fetchall()==[('keep',)]
            assert conn.execute('select s from other').fetchall()==[('aside',)]
        call('todb','--dbfile','guard.db','--table','sample','--drop',rows=[{'s':'replace'}])
        with sqlite3.connect(work/'guard.db') as conn:
            assert conn.execute('select s from sample').fetchall()==[('replace',)]
        (work/'one.json').write_bytes(b'{"s":"first"}')
        (work/'two.json').write_bytes(b'{"s":"second"}\n')
        call('todb','--table','sample','--dbfile','guard.db','one.json','two.json')
        with sqlite3.connect(work/'guard.db') as conn:
            assert conn.execute('select s from sample order by id').fetchall()==[('replace',),('first',),('second',)]
        call('todb','--type','sqlite','one.json')
        call('todb','--type','sqlite','--table','q','--drop','two.json')
        assert call('fromdb','--table','recs','--type','sqlite') == [{'id':1, 's':'first'}]
        assert call('fromdb','--type','sqlite','--table','q') == [{'id':1, 's':'second'}]
        unknown = subprocess.run([exe,'todb','--dbfile','guard.db','--tabel','sample'],cwd=work,
                                 input=b'{"s":"lost"}\n',capture_output=True,timeout=10)
        assert unknown.returncode == 1 and b'Unknown option: tabel' in unknown.stderr, unknown
        with sqlite3.connect(work/'guard.db') as conn:
            assert conn.execute('select count(*) from sample').fetchone()==(3,)
        for db, status in [(':memory:',255),('testDb',2)]:
            for opts in [('--table','absent'),('--sql','select * from absent')]:
                missing = subprocess.run([exe,'fromdb',*opts,'--dbfile',db],cwd=work,
                                         capture_output=True,timeout=10)
                assert missing.returncode == status and b"no such table" in missing.stderr, missing
        for status in (2, 255):
            invalid = subprocess.run([exe, 'fromdb', '--sql', 'select broken from',
                                      '--dbfile', 'new-query.db'], cwd=work,
                                     capture_output=True, timeout=10)
            assert invalid.returncode == status and b'incomplete input' in invalid.stderr, invalid
        for opts in (['bad-input.db'], ['--dbfile', 'bad-input.db']):
            invalid = subprocess.run([exe,'todb',*opts],cwd=work,
                                     input=b'{"a":1}\n{"a":"\xff"}\n',
                                     capture_output=True,timeout=10)
            assert invalid.returncode == 2 and b'not valid UTF-8' in invalid.stderr, invalid
            with sqlite3.connect(work/'bad-input.db') as conn:
                assert conn.execute("SELECT count(*) FROM sqlite_master WHERE name='recs'").fetchone() == (0,)
        call('todb','required.db',rows=[{'id':1,'field':'ok'},{'id':2}],error=True)
        assert call('fromdb','required.db')==[] # rollback the first insert too
        call('todb','sample.sqlite','--drop',rows=[{'n':1.25}])
        assert call('fromdb','sample.sqlite','--sql','select n * 2 as val from recs')==[{'val':2.5}]
    print('SQLite creation, round-trip, operand ordering and error checks passed')


if __name__=='__main__':
    main()
