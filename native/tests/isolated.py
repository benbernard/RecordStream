#!/usr/bin/env python3
"""Exercise every CLI command in a temporary installation containing just recs."""
import argparse
from contextlib import contextmanager
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
from ts import books

ROOT=Path(__file__).resolve().parents[2]
DATA='{"g":"ab","v":1.5,"n":{"x":1},"a":[2,3],"t":"é"}\n{"g":"bc","v":2.5,"t":"東京"}\n'
LOG='1.2.3.4 - bob [07/Feb/2011:10:59:59 +0900] "GET /i HTTP/1.1" 200 128\n'
FTP='Mon Oct  1 17:09:23 2001 0 127.0.0.1 2611 file with spaces a _ o r user ftp 0 * c\n'

@contextmanager
def mongo():
    from bson.int64 import Int64
    from mockupdb import MockupDB
    server=MockupDB()
    server.run()
    def respond(request):
        name=request.command_name.lower()
        if name in ("ismaster","hello"):
            return request.ok(ismaster=True,maxBsonObjectSize=16777216,maxMessageSizeBytes=48000000,
                              minWireVersion=0,maxWireVersion=17)
        if name=="find":
            assert request.doc["find"]=="zip" and request.doc["filter"]=={"x":"abc"}
            return request.ok(cursor={"id":Int64(0),"ns":"test.zip","firstBatch":[{"zip":2}]})
        return request.ok()
    server.autoresponds(respond)
    try:yield server.uri+"/?serverSelectionTimeoutMS=3000"
    finally:server.stop()

def samples(uri):
    # command => options, input, required output fragment, expected exit
    return {
        "annotate":(["-k","g","{{z}} = {{v}} + 1"], DATA, '"z":2.5'),
        "assert":(["{{v}} > 0"], DATA, '"v":1.5'),
        "chain":(["recs-grep","{{v}} > 1","|","recs-sort","-k","v=n"],DATA,'"v":2.5'),
        "collate":(["-a","sum,v"],DATA,'"sum_v":4'),
        "decollate":(["-d","unarray,a,k"],DATA.splitlines()[0]+'\n','"k":3'),
        "delta":(["-k","v"],DATA,'"v":1'),
        "eval":(["{{v}} + 1"],DATA,"2.5\n3.5\n"),
        "examples":([],"","recs"),
        "flatten":(["--deep","n"],DATA.splitlines()[0]+'\n','x'),
        "fromapache":([],LOG,"1.2.3.4"),
        "fromatomfeed":(["--max","1","file:tests/files/testFeed1"],"","title"),
        "fromcsv":(["--header"],"g,v\nab,1.5\n",'"v":"1.5"'),
        "fromdb":(["--sql","select 1.5 as v","--dbfile",":memory:"],"",'"v":1.5'),
        "fromfixed":(["-k","id:3"],"007\n",'"id":"007"'),
        "fromjsonarray":([],'[{"v":1.5}]\n','"v":1.5'),
        "fromkv":(["--kv-delim","=","--record-delim","%\n"],"g=ab\nv=1.5\n%\n",'"v":"1.5"'),
        "frommongo":(["--host",uri,"--name","test","--collection","zip","--query",'{x:"abc"}'],"",'"zip":2'),
        "frommultire":(["--re","x=^g: (.*)$"],"g: ab\n",'"x":"ab"'),
        "fromps":(["--key","pid,ppid"],"","pid"),
        "fromre":(["-k","x","^g: (.*)$"],"g: ab\n",'"x":"ab"'),
        "fromsplit":(["-k","g,v","-d",","],"ab,1.5\n",'"v":"1.5"'),
        "fromtcpdump":(["--data","tests/files/test-capture1.pcap"],"","{"),
        "fromxferlog":([],FTP,"2611"),
        "fromxml":(["--element","i"],"<r><i>abc</i></r>","abc"),
        # The generator runs a user-specified shell builtin. There is no
        # shell stage, interpreter, or PATH lookup on the other command rows.
        "generate":(["{{cmd}}"],'{"cmd":"echo \'{\\\"v\\\":1.5}\'"}\n','"v":1.5'),
        "grep":(["{{v}} > 2"],DATA,'"v":2.5'),
        "help":(["grep"],"","Usage:",1),
        "join":(["g","g","lookup"],DATA,'"extra":1'),
        "multiplex":(["-k","g","recs-collate","-a","count"],DATA,'"count":1'),
        "normalizetime":(["--epoch","-n","60","-k","date"],'{"date":63}\n',"60"),
        "sort":(["-k","v=n"],DATA,'"v":1.5'),
        "story":([],"","recs"),
        "stream2table":(["--field","g"],DATA,'"ab":'),
        "substream":(["-b","{{v}} > 2"],DATA,'"v":2.5'),
        "tocsv":(["-k","g,v"],DATA,"ab,1.5"),
        "todb":(["--table","sample","--dbfile","table.db"],DATA,""),
        "togdgraph":(["--key","x,v","--png-file","test.png","--dump-use-spec"],'{"x":1,"v":1.5}\n{"x":2,"v":2.5}\n',"field: v"),
        "tognuplot":(["--dump-to-screen","--key","g,v"],DATA,"plot"),
        "tohtml":(["-k","g,v"],DATA,"ab"),
        "tofiles":(["--by","g","output-files"],DATA,""),
        "validate":(["--schema","g:string"],DATA,"ab"),
        "asofjoin":(["--time","v","--field","price","prices"],DATA,'"price":3'),
        "fromarchive":(["sample.zip"],"",'"v":1'),
        "toindex":(["-k","g","sample.idx"],DATA,""),
        "tojsonarray":([],DATA,"["),
        "tojsonl":(["shards"],DATA,""),
        "topn":(["-k","g","-n","1"],DATA,'"v":1.5'),
        "toprettyprint":([],DATA,"ab"),
        "toptable":(["-x","g","-y","t","-v","v"],DATA,"ab"),
        "totable":(["-k","g,v"],DATA,"ab"),
        "xform":(["{{z}} = {{v}} + 1"],DATA,'"z":2.5'),
        "expandjson":(["-k","x"],'{"x":"[1,2]"}\n','"x":[1,2]'),
        "parsedate":(["-k","t","-E"],'{"t":"2000-01-01T00:00:00Z"}\n',"946684800"),
        "fromxls":(["tests/fixtures/data.xlsx"],"","Alice"),
        "tochart":(["-k","v","--dump-spec"],DATA,"v"),
    }

def prepare(d,binary):
    (d/"bin").mkdir()
    (d/"tests/fixtures").mkdir(parents=True)
    books(d/"tests/fixtures")
    files=d/"tests/files"
    files.mkdir()
    for f in ["testFeed1","test-capture1.pcap"]:
        shutil.copy2(ROOT/"perl/tests/files"/f,files/f)
    (d/"prices").write_text('{"v":1,"g":"ab","price":3}\n')
    import zipfile
    with zipfile.ZipFile(d/"sample.zip", "w") as z:
        z.writestr("sample.jsonl", '{"v":1}\n')
    with zipfile.ZipFile(d/"csv.zip", "w") as z:
        z.writestr("sample.csv", 'v\n1\n')
    (d/"lookup").write_text('{"g":"ab","extra":1}\n')
    shutil.copy2(binary,d/"bin/recs")
    return dict(PATH=str(d/"bin"),HOME=str(d),TZ="UTC",LC_ALL="C",COLUMNS="100",LINES="30",
                RECS_TRACE_BACKEND="1",XDG_CONFIG_HOME=str(d/"config"))

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary",type=Path,default=ROOT/"native/target/release/recs")
    parser.add_argument("--report",type=Path)
    opts=parser.parse_args()
    results=[]
    with tempfile.TemporaryDirectory() as tmp, mongo() as uri:
        d=Path(tmp)
        env=prepare(d,opts.binary)
        def check(args,data,fragment,code=0):
            p=subprocess.run([d/"bin/recs",*args],cwd=d,env=env,input=data.encode(),capture_output=True,timeout=10)
            ok=p.returncode==code and fragment.encode() in p.stdout and p.stderr==b"recs-backend=rust\n"
            if not ok:print(args[:2],p.returncode,p.stdout[:85],p.stderr[:125])
            results.append(dict(command=" ".join(args[:2] if args[0]=="--ts" else args[:1]),engine="rust" if ok else "check failed",passed=ok))
        rows=samples(uri)
        commands={s.split("\t")[0] for s in (ROOT/"native/options.tsv").read_text().splitlines() if not s.startswith("DBHandle/")}
        assert set(rows)==commands|{"expandjson","parsedate","fromxls","tochart"}
        for command,spec in rows.items():
            check([command,*spec[0]],*spec[1:])
        check(["toarrow", "sample.arrow"], '{"value":7}\n', "")
        check(["fromarrow", "sample.arrow"], "", '"value":7')
        check(["toparquet", "sample.parquet"], '{"value":7}\n', "")
        check(["fromparquet", "sample.parquet"], "", '"value":7')
        check(["fromdb","--table","sample","--dbfile","table.db"],"","ab")
        assert (d/"test.png").read_bytes().startswith(b"\x89PNG")
        check(["--ts","help","grep"],"","grep")
        check(["--ts","explorer","--list"],"","No saved sessions.")
        check(["--ts","alias","high","grep","--lang","fast",".v > 2"],"","")
        check(["--ts","high"],DATA,'"v":2.5')
        check(["--ts","--version"],"","")
        assert list((d/"bin").iterdir())==[d/"bin/recs"]
    if opts.report:opts.report.write_text(json.dumps(results,indent=2)+"\n")
    print(f"{sum(s['passed'] for s in results)}/{len(results)} passed")
    return int(not all(s["passed"] for s in results))

if __name__=="__main__":raise SystemExit(main())
