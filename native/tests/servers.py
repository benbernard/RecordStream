#!/usr/bin/env python3
"""Run real PostgreSQL and MariaDB comparisons in disposable, loopback-only containers."""
import argparse
import contextlib
import json
import os
from pathlib import Path
import secrets
import shutil
import subprocess as sp
import tempfile
import time

ROOT=Path(__file__).resolve().parents[2]


@contextlib.contextmanager
def service(pg,folder):
    secret=secrets.token_hex(24)
    if pg:
        image,port='postgres:16-alpine',5432
        settings=dict(POSTGRES_USER='records',POSTGRES_PASSWORD=secret,POSTGRES_DB='sampledb')
        data='/var/lib/postgresql/data'
    else:
        image,port='mariadb:11.4',3306
        settings=dict(MARIADB_USER='records',MARIADB_PASSWORD=secret,MARIADB_DATABASE='sampledb',
                      MARIADB_ROOT_PASSWORD=secrets.token_hex(24))
        data='/var/lib/mysql'
    flags=[s for key in settings for s in ['--env',key]]
    if pg:
        # Only the private socket directory is shared with the container.
        socket=folder/"socket"
        socket.mkdir()
        flags+=["--mount",f"type=bind,src={socket},dst=/var/run/postgresql"]
    cid=sp.check_output(['docker','run','--rm','-d','--tmpfs',data,'-p',f'127.0.0.1::{port}',
                         *flags,image],env=dict(os.environ,**settings)).decode().strip()
    try:
        endpoint=sp.check_output(['docker','port',cid,str(port)]).decode().strip()
        assert endpoint.startswith('127.0.0.1:')
        yield endpoint.split(':')[1],secret
    finally:
        sp.run(['docker','stop','--time','3',cid],stdout=sp.DEVNULL,check=True)


def check(pg,folder,endpoint):
    port,secret=endpoint
    kind='pg' if pg else 'mysql'
    native=folder/'recs'
    engines={'perl':['perl','perl/recs'],'ts':['bin/recs'],'native':[str(native)]}
    results=[]
    def invoke(engine,cmd,options,data=b'',auth='argument'):
        host='127.0.0.1'
        # The fatpacked DBHandle omits --port even for pg. DBI permits
        # the port in the host portion of both connection strings.
        if engine=='perl':
            host+=';port='+port
        flags=['--type',kind,'--user','records']
        if engine!='perl' and auth!="socket":
            flags+=['--port',port]
        env=dict(os.environ,RECS_RUNTIME=str(ROOT),XDG_CONFIG_HOME=str(folder/"recs-config"),HARNESS_ACTIVE='1',
                 PERL_HASH_SEED='0',PERL_PERTURB_KEYS='0',LC_ALL='C')
        if engine=='native':
            env={'PATH':str(folder),'HOME':str(folder),'RECS_TRACE_BACKEND':'1'}
        if auth=='socket':
            assert engine=="native" and pg
            env["PGHOST"]=str(folder/"socket")
            env["PGPASSWORD"]=secret
        elif auth=='env':
            env['PGPASSWORD' if pg else 'MYSQL_PWD']=secret
        elif auth=='file':
            env['PGPASSFILE']=str(folder/'passfile')
        else:
            flags+=['--password',secret if auth=='argument' else secret+'invalid']
        flags+=['--db' if pg else '--dbname','sampledb']
        if auth!='socket':flags+=['--host',host]
        # No exceptions or process representations with argv in a failure log.
        proc=sp.Popen([*engines[engine],cmd,*options,*flags],stdin=sp.PIPE,stdout=sp.PIPE,stderr=sp.PIPE,env=env)
        try:
            out,err=proc.communicate(data,timeout=20)
        except sp.TimeoutExpired:
            proc.kill()
            proc.wait()
            raise RuntimeError(f'{engine} {kind} {cmd} timed out') from None
        if secret.encode() in out+err:
            raise RuntimeError(f'{engine} {kind} exposed a credential')
        if engine=='native':
            assert err.startswith(b'recs-backend=rust\n')
            err=err.removeprefix(b'recs-backend=rust\n')
        return proc.returncode,out,("wide character" if b"Wide character" in err else bool(err))

    def compare(label,cmd,opts,data=b'',reason=None):
        results_by_engine={e:invoke(e,cmd,opts,data) for e in engines}
        p,t,n=results_by_engine.values()
        if label=='ordered rows' and p[2]=="wide character":
            assert p[:2]==n[:2] and not n[2] and n[0]==0
            reason="Perl wide character warning"
        elif reason=='binary':
            assert p[0]==0 and b'\xfe' in p[1]
            assert n==(0,p[1].replace(b'\xfe','þ'.encode()),False)
        elif reason=='postgres identity':
            assert pg and p[0]!=0 and n==(0,b'',False)
        elif p!=n or n[0]:
            raise AssertionError((kind, label, p,n))
        results.append(dict(driver=kind,case=label,engine='rust',perl_status=p[0],ts_status=t[0],native_status=n[0],
                            ts_matches_perl=t==p,native_matches_perl=n==p,exception=reason))
        return n[1]

    for _ in range(90):
        status,_,_=invoke('native','fromdb',['--sql','select 1'])
        if not status:
            break
        time.sleep(1)
    else:
        raise RuntimeError(f'{kind} did not start')
    opts=['--sql','select 42 as n']
    assert invoke('native','fromdb',opts,auth='invalid')[0]!=0
    assert invoke('native','fromdb',opts,auth='env')==(0,b'{"n":42}\n',False)
    if pg:
        f=folder/'passfile'
        f.touch(mode=0o600)
        f.write_text(f'127.0.0.1:{port}:sampledb:records:{secret}\n')
        assert invoke('native','fromdb',opts,auth='file')==(0,b'{"n":42}\n',False)
        f.unlink()
    compare('typed columns','fromdb',['--sql',
            "select 0 as z, -45 as i, 1000000000000 as b, 1.125 as d, 2.5e0 as f, true as t, false as no, null as n, '00123' as s, 'café 東京' as words, cast('2020-02-03' as date) as dt"])
    binary="decode('0061fe','hex')" if pg else "unhex('0061fe')"
    compare('binary octets','fromdb',['--sql',f'select {binary} as payload'],reason='binary')
    compare('empty result','fromdb',['--sql','select 1 as n where 1=0'])
    schema=['--table','amounts','-k','n=INTEGER,s=TEXT','--drop']
    first=b'{"n":1,"s":"O\'Brien"}\n'
    compare('create and insert','todb',schema,first,reason='postgres identity' if pg else None)
    assert json.loads(compare('created row','fromdb',['--table','amounts']))['s']=="O'Brien"
    # Each engine gets an existing table with an equivalent schema.
    sample='{"n":2,"s":"東京 café"}\n{"n":3,"s":null}\n{"n":4}\n'.encode()
    outcomes={}
    for e in engines:
        table='rows_'+e
        assert invoke('native','todb',['--table',table,'-k','n=INTEGER,s=TEXT','--drop'],first)[0]==0
        status,_,_=invoke(e,'todb',['--table',table,'-k','n=INTEGER,s=TEXT'],sample)
        code,raw,_=invoke('native','fromdb',['--sql',f'select * from {table} order by id'])
        assert code==0
        outcomes[e]=status,raw
    p,t,n=outcomes.values()
    note=None
    if p!=n:
        # The Perl CLI may read UTF-8 as Latin-1 and encode it a second
        # time through DBI. Permit that precise difference only.
        assert p==(0,n[1].decode("latin1").encode("utf8")),(kind,p,n)
        note="Perl double-encodes non-ASCII input"
    assert n[0]==0
    assert [row['s'] for row in map(json.loads,n[1].splitlines())]==["O'Brien",'東京 café','','']
    results.append(dict(driver=kind,case='append and round trip',engine='rust',perl_status=p[0],ts_status=t[0],native_status=n[0],
                        ts_matches_perl=t==p,native_matches_perl=n==p,exception=note))
    compare('ordered rows','fromdb',['--sql','select * from rows_native order by n desc'])
    assert invoke('native','todb',['--table','odd table','-k','select=TEXT'],b'{"select":"quoted"}\n')[0]==0
    assert json.loads(invoke('native','fromdb',['--table','odd table'])[1])['select']=='quoted'
    # Run the seven original server-dependent tests without the probes
    # for pre-existing developer databases in the upstream test module.
    rows=[dict(id=i,foo=str(i)) for i in range(1,11)]
    lines=b"".join(json.dumps({"foo":r["foo"]}).encode()+b"\n" for r in rows)
    assert invoke("native","todb",["--table","recs","--key","foo=TEXT","--drop"],lines)==(0,b"",False)
    def original(label,opts,expected,auth="argument"):
        status,out,err=invoke("native","fromdb",opts,auth=auth)
        assert status==0 and not err and list(map(json.loads,out.splitlines()))==expected,(kind,label)
        results.append(dict(driver=kind,case=label,source="tests/operations/input/fromdb.test.ts",
                            engine="rust",native_status=0,reference="upstream TS assertion"))
    original("dump entire table via --type "+kind,["--table","recs"],rows)
    original("run SQL query with WHERE clause",["--sql","SELECT * FROM recs WHERE id > 6 ORDER BY id"],rows[6:])
    original("supports --port option",["--sql","SELECT 1 AS val"],[{"val":1}])
    if pg:
        original("connects via Unix socket by default (no --host)",["--sql","SELECT 1 AS val"],[{"val":1}],"socket")
    print(kind,len(results),'comparisons plus authentication and quoted identifiers passed',flush=True)
    return results


def main():
    p=argparse.ArgumentParser()
    p.add_argument('--report',type=Path)
    args=p.parse_args()
    results=[]
    with tempfile.TemporaryDirectory() as tmp:
        folder=Path(tmp)
        shutil.copy2(ROOT/'native/target/release/recs',folder/'recs')
        (folder/'recs-config/recs').mkdir(parents=True)
        (folder/'recs-config/recs/last-update-check').write_text(str(int(time.time()*1000)))
        for pg in [True,False]:
            with service(pg,folder) as endpoint:
                results.extend(check(pg,folder,endpoint))
    if args.report:
        args.report.write_text(json.dumps(results,indent=2)+'\n')


if __name__=='__main__':
    main()
