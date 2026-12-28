"""Getopt spellings and stream boundaries that are easy to miss on stdin."""
def cases(tmp,Case):
    files=[tmp/"first input",tmp/"last input"]
    values=['{"x":2,"a":{"b":1},"tags":[3,4]}\n','{"x":1,"a":{"b":2},"tags":[6]}\n']
    for path,text in zip(files,values):path.write_text(text)
    for args in [
        ["sort","--ke=x=n"],["sort","--k=x=n"],["sort","--key=a/b=n"],
        ["sort","-k","tags/#0=-n"],["grep","--v","0"],["grep","--e","1"],
        ["collate","--agg=count"],["collate","--aggregator=sum,x"],
        ["collate","--dlaggregator=hi=max(x)"],["topn","--topn=1"],
        ["fromre","--field=first","(.*)"],["delta","--k=x"],
        ["tocsv","--key=x,a/b"],["totable","--field=x"],["toprettyprint","--keys=x"],
        ["flatten","--depth=2","--key=a"],
    ]:
        yield Case("spelling "+" ".join(args),args,"".join(values).encode())
    for args in [
        ["sort","-k","x=n"],["sort","-k","a/b=n"],["collate","-a","count"],
        ["collate","-i","-a","sum,x"],["topn","-k","x"],["totable","-k","x"],
        ["delta","-k","x"],["tocsv","-k","x"],["tojsonarray"],
        ["toprettyprint","-k","x"],["tohtml","-k","x"],["flatten","-k","a"],
        ["decollate","-d","unarray,tags,tag"],["fromre","(.*)"],
        ["fromsplit","-k","content","-d",";"],["grep","1"],["xform","{{y}} = {{x}} + 1"]
    ]:
        for flag in ([],["--fk","source"]):
            argv=[args[0],*flag,*args[1:]]
            yield Case("multiple files "+" ".join(argv),[*argv,*map(str,files)])
    for args in [["fromcsv","--fk","src","-k","x"],["fromsplit","--fk","src","-k","x"],
                 ["fromcsv","--fk","source/name","-k","x"],["grep","--fk","source/name","1"]]:
        yield Case("filename option "+" ".join(args),args,b'{"x":1}\n' if args[0]=="grep" else b"hi\n")
    for args in [["grep","1"],["sort","-k","x=n"],["fromcsv","-k","x"]]:
        yield Case("missing file "+args[0],[*args,str(tmp/"not-a-file")])
