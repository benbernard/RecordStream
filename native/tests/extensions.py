"""TS-only CLI contracts, including embedded JSON, dates, Excel and SVG."""
import json
import subprocess as sp


def cases(tmp, Case):
    payload = [{"b":'{"z": 1, "a": [true, "null"]}', "a":"0", "t":"true","n":"null", "other":0.0},
               {"x":[{"embedded":' {"a": "[1,2]"} '}],"t":" {bad json}","n":False,"e":1e-7},
               {"n":" \"false\" ", "x/y":"[0,true]"}]
    def rows(values):
        return b"".join((json.dumps(v)+"\n").encode() for v in values)
    for args in [[],["-r"],["-k","t","-k","n"],["--key","x/#0/embedded","--recursive"],["-k",r"x\/y"]]:
        yield Case("expandjson "+" ".join(args), ["expandjson",*args],rows(payload),"ts")
    for args, values in [
            ([],["2024-01-15T12:30:00Z","2000-02-29","bad date", "", None]),
            (["-e"],[1705312200,1.5,-1.5]),
            (["-E","-f","%d/%b/%Y:%H:%M:%S"],["15/Jan/2024:12:30:00"]),
            (["--format","%d/%m/%Y","--output-epoch"],["15/01/2024"]),
            (["-F","%a %d %B %Y %I:%M %p","-z","America/New_York","-o","out/#0"],["2024-07-01T12:34:56Z"]),
            (["-f","%y %b %d %I:%M %p %z"],["99 Apr 1 12:10 am +0400"])]:
        yield Case("parsedate "+" ".join(args),["parsedate","-k","x/d",*args],
                   rows([{"x":{"d":v},"i":i} for i,v in enumerate(values)]+[{}]),"ts")
    yield Case("parsedate missing key",["parsedate"],reference="ts")
    yield Case("fromxls missing file",["fromxls"],reference="ts")
    book = tmp / "book.xlsx"
    sp.run(["bun","-e",'''import ExcelJS from "exceljs";
        const wb = new ExcelJS.Workbook();
        wb.addWorksheet("People").addRows([["name", "age","city"],["Ana",29,"東京"],["John",35,"NYC"]]);
        wb.addWorksheet("Dates").addRows([["time","latency","ok"],[new Date("2024-06-15T13:15:00Z"),"0.125",true]]);
        await wb.xlsx.writeFile(process.argv[1]);''',str(book)],check=True)
    for args in [[],["-n"],["-k","user/name,n,city"],["--all-sheets"],["--sheet","Dates"],["-s","Absent"]]:
        yield Case("fromxls "+" ".join(args),["fromxls",*args,str(book)],reference="ts")
    values=rows([{"a":n,"b":v,"name":k} for n,v,k in [(1,2,"a"),(5,0,"b"),(3.125,7,"東京"),(-1,2.5,"&")]])
    for kind in ["bar","scatter","line","sparkline"]:
        base=["tochart","--type",kind,"--title","A < B & C","--label-key","name","--width","35","--height","9"]
        for args in [["-k","a,b"],["-f","a","--no-color"],["--fields","a,b","--dump-spec"]]:
            yield Case("tochart "+kind+" "+" ".join(args),[*base,*args],values,"ts")
        svg = tmp / f"{kind}.svg"
        yield Case("tochart SVG "+kind,[*base,"-k","a,b","--output-file",str(svg)],values,"ts",artifact=svg)
