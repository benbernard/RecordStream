"""Stable reduced cases from the exploratory reviews, run through the real CLIs."""

import json
import os
import statistics
import shutil
import subprocess
import sys


def cases(Case, tmp):
    def case(args, data, description):
        return Case("review replay " + description, args, data.encode())

    pair = '{"a":1,"b":2,"s":"foo"}\n{"a":3,"b":4,"s":"bar"}\n'
    for description, args in [
        ("low precedence not", ["grep", "not {{a}} == 1 and {{b}} == 2"]),
        ("fuzzy after assignment", ["xform", "{{total}} = 1; {{tot}} = 5"]),
        ("negative condition", ["grep", "-{{a}} < 0"]),
        ("read input line", ["eval", "$."]),
        ("function not", ["grep", "not({{a}} > 1) && {{a}} < 3"]),
        ("spaced not with match", ["grep", "not ({{s}} . $r->{'b'}) =~ /(.)(.)/"]),
        ("parenthesized not", ["grep", "not({{a}} == 1) || 1"]),
        ("scalar range", ["eval", "1..2"]),
        ("negative expression", ["eval", "-{{a}}"]),
        ("empty expression", ["eval", ""]),
        ("quoted spec", ["xform", '{{q}} = "pre {{s}} {{a}}"']),
        ("single quoted spec", ["xform", "{{q}} = '{{a}}'"]),
        ("regex interpolation", ["grep", "{{s}} =~ /{{s}}/"]),
        ("list context match", ["xform", "({{q}}) = {{s}} =~ /f(o)/"]),
        ("empty interpolated array", ["xform", "{{@absent}}=4"]),
        ("interpolated errno", ["xform", "{{!b$!full!sort}}=1"]),
        ("dynamic spec", ["xform", "my $k = 'a'; {{q}} = {{$k}}"]),
        ("line in field name", ["xform", "{{col$line}} = 1"]),
        ("decrement", ["xform", "--{{a}}; {{b}}--"]),
        ("post without record", ["xform", "--post-snippet", "{{z}} = 9", "1"]),
        ("cached post lookup", ["xform", "--post-snippet", "{{z}} = 9", "{{z}} = 1"]),
        ("sort without field", ["sort", "-r"]),
        ("sort comparator", ["sort", "-k", "a=invalid"]),
        ("sort trailing slash", ["sort", "-k", "a/"]),
        ("table trailing slash", ["totable", "-k", "a/,b"]),
        ("pivot trailing slash", ["stream2table", "-f", "a/"]),
        ("multiplex non-input command", ["multiplex", "-L", "s", "recs-fromcsv"]),
        ("multiplex CLI delimiter", ["multiplex", "-k", "a", "--", "recs-collate", "-a", "ct"]),
        ("quoted aggregator", ["collate", "-A", "r=ii_agg('0', '$a+{{a}}', '$a')"]),
        ("empty chain", ["chain"]),
        ("post-expression filename", ["grep", "{{a}} == 1", "--fk", "f"]),
        ("fuzzy filename", ["grep", "--fk", "@s", "1"]),
        ("replacement annotation", ["annotate", "-k", "a", "$r = {x=>1}"]),
        ("xform-only helper", ["grep", "push_output({x=>1}); 0"]),
        ("chain first command", ["chain", "--show-chain", "-n", "grep", "1"]),
        ("clumper whitespace", ["collate", "-c", "window, 1", "-a", "count"]),
        ("literal field space", ["collate", "-a", "sum, a"]),
        ("literal delimiter space", ["collate", "-a", "concat, ,a"]),
        ("unknown aggregator", ["collate", "-a", "ord2uni,a"]),
        ("unknown clumper", ["collate", "-c", "key,a", "-a", "count"]),
        ("missing domain name", ["collate", "-A", "sum(a)"]),
        ("domain count arity", ["collate", "-A", "v=count(1)"]),
        ("typed percentile list", ["collate", "-A", "v=percmap([25,75], a)"]),
        ("quoted delimiter", ["collate", "-A", r'v=concat("\n",a)']),
        ("bad split arity", ["decollate", "-d", "split,s,/,/,p"]),
        ("bad array access", ["decollate", "-d", "unarray,s,t"]),
        ("bad hash access", ["decollate", "-d", "unhash,s,t"]),
    ]:
        yield case(args, pair, description)

    fuzzy = '{"value":3}\n{"va":1,"value":5}\n{"va":2}\n'
    yield case(["collate", "-a", "sum,@va"], fuzzy, "first aggregate binding")
    yield case(["totable", "-k", "@va"], fuzzy, "first table binding")
    yield case(["sort", "-k", "@va=n"], fuzzy, "first comparator binding")
    for cmd in ("flatten", "delta", "topn"):
        yield case([cmd, "-k", "h/x"], '{}\n{"h":{"x":1}}\n{}\n', cmd + " missing parent")
    yield case(["collate", "--fk", "source", "-a", "count"], "", "empty filename")
    yield case(["fromcsv"], '"a"ab"c",d\n', "loose quotes in quoted field")
    yield case(["fromcsv", "--quote", "'", "--escape", "'"], "'a,b','c''d'\n", "custom quote and escape")
    yield case(["collate", "-k", "a", "-a", "count"], '{"a":{}}\n{"a":[]}\n' * 32, "distinct reference keys")
    yield case(["xform", "{{q}} = <STDIN>"], pair * 3, "read buffered stdin")
    yield case(["normalizetime", "-n", "3", "-k", "b"], '{"b":1.5}\n{"b":"3/4/2001"}\n', "short dates")
    yield case(["decollate", "-d", "split,s,,p"], '{"s":"ab"}\n', "split empty delimiter")
    grouped = ('{"x":"p","l":[1,2],"h":{"q":1,"w":2}}\n'
               '{"x":"p","l":[10,20,30],"h":{"q":5}}\n')
    for desc, code in [
        ("append", "push @{$r->{l}}, 9"),
        ("index", "$r->{l}[3] = 7"),
        ("nested", "{{h/w}}++; {{z}} = {{h/w}}"),
        ("delete", "delete $r->{h}{q}"),
        ("same value", "$r->{h}{q} = 1"),
        ("shift", "shift @{$r->{l}}"),
    ]:
        yield case(["annotate", "-k", "x", code], grouped, "annotate " + desc)
    yield case(["topn", "-k", "x,h/q"], grouped, "multiple nested keys")
    for spec in ("^a", "[ab]", "a.", "c$"):
        yield case(["collate", "-a", "array,@" + spec], '{"abc":5,"b":7}\n', "fuzzy pattern " + spec)
    yield case(["eval", "{{a.c}}"], '{"abc":5,"b":7}\n', "snippet pattern")
    yield case(["tocsv", "-k", "@^a"], '{"abc":5,"b":7}\n', "CSV pattern")
    yield case(["collate", "-k", "a/#-1", "-a", "count"], '{"a":[5]}\n', "invalid array index")
    for key in ("h/q", "l/#0"):
        yield case(["multiplex", "-k", key, "recs-xform", "{{z}}=1"], grouped, "multiplex nested " + key)
    for code in (";", "# only a comment", "scalar @_", "join(':', map { ref } @_)"):
        yield case(["eval", code], pair, "executor " + code)
    yield case(["xform", "{{n}} = scalar @_"], pair, "xform argument count")
    yield case(["xform", '{{w}} = {{v}} * 2; {{k}} = "{{g}}-{{id}}"'],
               '{"id":13,"g":"c","v":1.8571428571428572}\n' * 5, "worker preserves floating operands")
    for second in ("{{z}}=2", ";{{z}}=2", "+2"):
        yield case(["xform", "-e", "{{y}}=1", "-e", second], pair, "literal concatenation " + second)
    unused = tmp / "later.jsonl"
    unused.write_text(pair)
    first, second = tmp / "first.csv", tmp / "second.csv"
    first.write_text("a,b\n1,2\n")
    second.write_text("b,a\n3,4\n")
    for cmd in ("fromsplit", "fromcsv"):
        yield case([cmd, "--header", str(first), str(second)], "", "two headers " + cmd)
    yield case(["chain", "recs-xform", "{{z}}=1", "|", "recs-collate", "-a", "ct", str(unused), str(unused)], pair, "later file operands")
    yield case(["multiplex", "-k", "a", "recs-topn", "-n", "2", str(unused)], pair, "child file operands")
    flags = '{"a":1,"g":"x","b":false\t}\n{"a":2,"g":"y","b":true}\n'
    for producer in (["recs-xform"], ["recs-annotate", "-k", "g"]):
        for consumer in (["recs-tocsv", "-k", "v,b"], ["recs-totable", "-k", "v,b"],
                         ["recs-eval", '"<{{v}}><{{b}}>"'], ["recs-xform", '{{w}}="$r->{v}"']):
            yield case(["chain", *producer, "{{v}} = {{a}} > 1", "|", *consumer], flags,
                       "scalar comparison " + producer[0] + " " + consumer[0])
    collision = '{"a":1,"n":{"p":"one"}}\n{"a":3,"n":{"p":"one"}}\n'
    yield case(["collate", "-k", "n/p", "-a", "n/p=sum,a"], collision, "nested group wins")
    yield case(["collate", "-k", "n/p", "-a", "n=ct"], collision, "nested group conflicts with scalar")
    # JSON::XS enumerates a newly tied hash in hash order. Keep the
    # source's first tied container to one key, and check siblings when
    # replaying the stored parent into a regular hash on the second row.
    for expr, existing in [("{{q/w}}={{n/y/#0}}", {"y": [4]}), ("{{q}}={{n/z/p}}", {"z": {"p": 4}})]:
        holes = json.dumps({"id": 0, "n": existing}) + '\n{"id":1,"n":{}}\n{"id":1,"n":{"x":3,"y":[5]}}\n'
        yield case(["annotate", "-k", "id", expr], holes, "read absent parent " + expr)
    for pre in ("{{z}} = 9", 'print "abc"; die "oops"', "exit 255", "exit 4"):
        yield case(["xform", "--pre-snippet", pre, "1"], pair, "pre-hook " + pre)
    split_groups = ('{"k":"a","n":{"x":1},"v":1}\n{"k":"b","v":10}\n'
                    '{"k":"b","n":{"x":2},"v":20}\n')
    for opts in (["recs-collate", "-k", "n/x", "-a", "sum,v"],
                 ["recs-topn", "-k", "n/x", "-n", "1"],
                 ["recs-tocsv", "-k", "v,n/x"]):
        yield case(["multiplex", "-k", "k", *opts], split_groups, "shared child lookup " + opts[0])
    epoch = '{"t":1700000000.123456,"g":"x"}\n{"t":1700000000.123459,"g":"x"}\n'
    for label, argv in [
        ("compare", ["grep", "my $c=1700000000.123457; {{t}} > $c"]),
        ("format", ["eval", 'sprintf("%.6f", {{t}})']),
        ("condition", ["xform", '{{z}} = {{t}} > 1700000000.123457 ? "late" : "early"']),
        ("ordered", ["chain", "recs-xform", "{{e}}={{t}}+1", "|", "recs-eval", 'sprintf("%.6f", {{e}})']),
        ("worker", ["chain", "recs-xform", "my $x=1; {{e}}={{t}}+$x", "|", "recs-eval", 'sprintf("%.6f", {{e}})']),
        ("grouped", ["multiplex", "-k", "g", "recs-grep", "{{t}} > 1700000000.123457"]),
    ]:
        yield case(argv, epoch, "epoch precision " + label)
    for key in ("p/q/r", "l/#1", "@ge"):
        yield case(["generate", "--keychain", key, "\"echo '{\\\"get\\\":1}'\""], pair, "generate path " + key)
    for i, flag in enumerate(("-o", "-O", "--output-file-key", "--output-file-eval", "--lru")):
        # TS supports output files. Always contain those in the test directory.
        path = str(tmp / f"multiplex-{i}.csv")
        arg = "dest" if flag in ("-o", "--output-file-key") else "2" if flag == "--lru" else path
        data = json.dumps({"x": "p", "h": 1, "dest": path}) + "\n"
        yield case(["multiplex", "-k", "x", flag, arg, "recs-tocsv", "-k", "h"], data, "unknown multiplex flag " + flag)
    yield case(["tocsv", "-k", "h/q"], grouped + '{"h":"str"}\n', "later scalar container")
    for op in ("grep", "xform", "eval"):
        for control in ("last", "next", "return undef"):
            yield case([op, control + " if {{a}}==2; {{z}}=1"], '{"a":1}\n{"a":2}\n{"a":3}\n', op + " " + control)
    yield case(["xform", "--post-snippet", 'print "post\\n"', "last if {{a}}==1"], pair, "last followed by post hook")
    skip = "if({{a}}==2){next} {{z}}=1"
    for j, stages in enumerate((
        ["xform", "-B", "1", skip], ["assert", skip], ["annotate", "-k", "a", skip],
        ["chain", "recs-xform", skip, "|", "recs-collate", "-a", "ct"],
        ["multiplex", "-k", "b", "recs-xform", skip],
    )):
        yield case(stages, '{"a":1,"b":1}\n{"a":2,"b":1}\n{"a":3,"b":1}\n', f"next in stage {j}")
    for j, opts in enumerate((["-k", "h"], ["-k", "h/q"], ["-k", "x", "--no-bucket"])):
        yield case(["collate", *opts, "-a", "h/z=count"], grouped, f"colliding parent {j}")
    yield case(["collate", "-k", "h", "-a", "h/z=count"], '{"h":"a"}\n', "scalar parent")
    for key in ("h/q", "l/#2"):
        for j, data in enumerate((grouped + '{"x":"p"}\n', '{"x":"p"}\n' + grouped)):
            yield case(["multiplex", "-k", key, "recs-xform", "{{z}}=1"], data, f"missing multiplex parent {key}/{j}")
            yield case(["collate", "-k", key, "-a", "records"], data, f"missing group parent {key}/{j}")
            yield case(["annotate", "-k", "x", "{{" + key + "}}=4"], data, f"missing annotation parent {key}/{j}")
    yield case(["multiplex", "-k", "x", "recs-tojsonarray"], grouped, "multiplex arrays")
    yield case(["toprettyprint", "-k", "h/q,l/#1"], grouped + '{}\n', "pretty parent later missing")
    yield case(["toptable", "-x", "x", "-y", "h/q", "-v", "l/#0", "--sort", "x", "--sa"], grouped, "incompatible table sorts")
    for dl in ("unarray({{l}},'z')", "unarray('{{l}}','z')", "split('x',',','z')", "unarray(<<{{l}}>>,'z')"):
        yield case(["decollate", "--dldeaggregator", dl], grouped, "deaggregation binding " + dl)
    yield case(["decollate", "--dldeaggregator", "unarray(<<$r->{l}>>,'x')"], grouped, "deaggregation snippet")
    yield case(["flatten", "-1", "h", "-k", "!.!rr"], '{"a":1,"h":{"x":{"y":{"z":3}}}}\n', "sequential flatten groups")
    for table in ("totable", "tohtml"):
        yield case([table, "-k", "h/a,x"], '{"x":1}\n{"x":2,"h":{"a":1}}\n', table + " late nested key")
    yield case(["fromcsv", "--header"], 'x,y\na,"b"\nc,"d"', "quoted field at physical EOF")
    yield case(["fromjsonarray"], '[1,"k",null,{"x":1}]', "mixed array entries")
    yield case(["decollate", "-d", "unarray,l,x:unhash,x,k"], '{"l":[1]}\n', "nested error")
    yield case(["sort", "-k", "a=n,b=n"], '{"a":2}\n{"a":1}\n{"a":1,"b":3}\n', "lazy comparator")
    yield case(["grep", "-A", "1", "int({{a}}) > 0"], '{"a":1}\n{}\n', "context missing key")
    # A failed record once ran twice and could panic if a reference's
    # address gave a different regex result on the second evaluation.
    # Keep this failure deterministic by testing the reference type.
    yield case(["xform", "{{q}} = {{s}} =~ /^HASH/ || {{n}} % 0"],
               '{"s":{}}\n{"s":[]}\n', "one failure after emitted prefix")

    for code in ("{{ans}} = 1", "my $v = 1; {{ans}} = $v"):
        yield case(["annotate", "-k", "h/q", code], '{}\n' + grouped + '{}\n', "late group binding " + code)
    # The isolated binary has no tools on PATH. Give both implementations
    # the same explicit external stage.
    cat = shutil.which("cat")
    assert cat is not None, "chain tests need the cat executable"
    for j, stages in enumerate([
        ["recs-sort", "-k", "a", "|", "recs-grep", "{{a}}>9"],
        ["recs-sort", "-k", "a", "|", "recs-grep", "my $v = {{a}}; $v > 9"],
        ["recs-grep", "0", "|", "recs-tojsonarray"],
        ["recs-grep", "0", "|", cat, "|", "recs-tojsonarray"],
        ["recs-grep", "1", "|", cat, "|", "recs-grep", "0"],
    ]):
        yield case(["chain", *stages], pair, f"chain tail status {j}")

    for n in (1, 2, 7):
        data = "".join(json.dumps({"key": i // 2, "v": i}) + "\n" for i in range(n))
        yield case(["sort", "-k", "key=n,missing,v=-n"], data, f"tie group length {n}")

    db = tmp / "bindings.jsonl"
    db.write_text('{"b":1}\n')
    for name in ("a", "b", "unbound"):
        yield case(
            ["join", "--operation", "$d->{x}={{" + name + "}}", "a", "b", str(db)],
            pair, "join prebound " + name,
        )
    for expression in ("{{v}} > 1.5", "128.0 <= {{v}}", "{{v}} + 1.5"):
        yield case(
            ["xform", "{{z}} = " + expression],
            '{"v":128.0}\n{"v":"5"}\n{"v":3}\n',
            "float operand " + expression,
        )

    for description, args in [
        ("numeric separators", ["topn", "-n", "1_0"]),
        ("file after topn", ["topn", "-n", "invalid"]),
        ("perfect operand", ["collate", "-k", "s", "--perfect", "-a", "ct"]),
        ("unknown csv header", ["tocsv", "--no-header", "-k", "s"]),
        ("unknown child header", ["multiplex", "-k", "s", "recs-tocsv", "--header"]),
        ("reduce without record", ["collate", "--mr-agg", "t", "0", "$a+{{a}}", "$a*2"]),
        ("combine with record", ["collate", "--ii-agg", "t", "0", "$a+{{a}}", "$a*2"]),
        ("squish without record", ["collate", "--mr-agg", "t", "{{a}}", "$a+$b", "{{b}}"]),
    ]:
        yield case(args, pair, "argument binding " + description)

    for opts in (
        ["toprettyprint", "--aligned", "l", "-n", "1"],
        ["toprettyprint", "-k", "a,s", "--aligned", "right"],
        ["collate", "-a", "x/y=ct:x/z=sum,a"],
        ["decollate", "--list", "unused.json"],
        ["decollate", "-A", 'split("a",",","b")'],
    ):
        yield case(opts, pair, "registry syntax " + " ".join(opts))
    for key, data in (
        ("m/k", '{"n":1}\n{"n":2,"m":{}}\n{"n":3,"m":{"k":""}}\n'),
        ("l/#0", '{"n":1}\n{"n":2,"l":[]}\n{"n":3,"l":[null]}\n'),
        ("m/k/j", '{"n":1}\n{"n":2,"m":{"k":{}}}\n{"n":3,"m":{"k":{"j":""}}}\n'),
    ):
        for code in ('{{o}}=sprintf("%s",{{n}})', '{{o}}={{n}}'):
            yield case(["annotate", "-k", key, code], data,
                       f"annotation group identity {key} {code}")
    yield case(["annotate", "-k", "g", '{{out/p}}=join "-",{{n}},$line'],
               '{"g":"a","n":1}\n{"g":"a","n":2}\n{"g":"b","n":3}\n',
               "review six annotation execution index")
    for alignment in ["l", "left", "right"]:
        yield case(["toprettyprint", "--aligned", alignment],
                   '{"longer":1,"a":2}\n{"x":1,"ab":2}\n{}\n{"x":3}\n',
                   "review six changing key widths " + alignment)
    for flag in ["--ii-agg", "--mr-agg"]:
        for count in range(1, 4):
            yield case(["collate", flag] + ["x", "0", "$a+1"][:count], pair,
                       f"review six partial {flag} {count}")
    yield case(["collate", "--ii-agg", "x", "0", "$a+{{net/rx}}", "$a"],
               '{"net":{"rx":1}}\n{"net":"down"}\n', "review six nested fold")
    yield case(["chain", "recs-grep", "1", "|", "recs-collate", "-a", "ct:first,t:last,t"],
               pair, "review six invalid nested stage")
    for pattern in ['qr{/}', 'qr{(/)}', 'qr{/+}', '"/"']:
        yield case(["decollate", "--dldeaggregator", f'_split("n/s",{pattern},w)'],
                   '{"n":{"s":"a/b//"}}\n{"n":{"s":""}}\n', "review six DL split " + pattern)
    pivot_data = ('{"v":1,"dc":"a","n":{"k":"z"},"b":true}\n'
                  '{"v":2,"dc":"b","n":{"k":"c"},"b":false}\n'
                  '{"v":3,"dc":null,"n":{"k":"a"},"b":0}\n')
    for args in [["-x", "dc,b", "--noheaders"], ["-x", "dc", "--sort", "dc=-lex,n/k"],
                 ["-x", "dc", "--pin", "dc=a"]]:
        yield case(["toptable", "-y", "n/k", "-v", "v", *args], pivot_data,
                   "review six pivot " + args[-1])
    yield case(["stream2table", "--field", "dc"], pivot_data, "review six null pivot key")
    yield case(["collate", "-a", "linreg,v,v"], pivot_data, "review six whole regression")
    for call in ["_unarray(l,v)", "_unhash(h,k,v)", "_split(hosts,qr/, */,host)",
                 "_split(hosts,qr/:/,host)", '_split("hosts",qr{, *},"host")']:
        yield case(["decollate", "--dldeaggregator", call],
                   '{"hosts":"a, b:c","l":[1,2],"h":{"k":3}}\n', "review six DL alias " + call)
    join_db = tmp / "review-six.json"
    join_db.write_text('{"id":1,"label":"db"}\n')
    for code in ["$d=$i", "$d->{matched}=1; return $i", "undef $d"]:
        yield case(["join", "--inner", "--operation", code, "n", "id", str(join_db)],
                   '{"n":1,"x":7}\n', "review eighteen join binding " + repr(code))
    for code in ["", "0"]:
        yield case(["join", "--inner", "--operation", code, "n", "id", str(join_db)],
                   '{"n":1,"x":7}\n', "review six false join operation " + repr(code))
    yield case(["fromre", "(.*)", "-k", "no-file-here"], "sample\n",
               "review six options after regex")
    for child in [["recs-chain", "recs-topn", "-n", "2"],
                  ["recs-decollate", "-d", "split,t,/,/,w"]]:
        yield case(["multiplex", "-k", "a", *child], pair, "review six child " + child[0])
    yield case(["multiplex", "-k", "a", "recs-collate", "-a", "ct", "extra.json"],
               pair, "review six child with own file")
    yield case(["collate", "-k", "g", "-a", "perc,0,n/v", "-a", "percmap,0 100,n/v"],
               "".join(json.dumps({"g": i, "n": {"v": v}}) + "\n"
                       for i, v in enumerate(["94", "0", "6.5", "1.0", "0007", "7up"])),
               "review six singleton percentile numeric flags")
    for pre, data, label in [
        ("push_output({l=>$line,f=>$filename})", pair, "undefined before input"),
        ("$line=5", pair, "pre hook assignment"),
        ("push_output({l=>$line})", "", "empty stream"),
    ]:
        yield case(["xform", "--pre-snippet", pre, "--post-snippet",
                    "push_output({l=>$line,f=>$filename})", "{{n}}=$line"],
                   data, "review six interpreter counter " + label)
    yield case(["eval", "my $v=$line; $line+=2; $v"], pair,
               "review six interpreter counter mutation")
    yield case(["multiplex", "-k", "g", "recs-annotate", "-k", "s",
                '{{l}}=sprintf("%d",$line)'],
               '{"g":"a","s":1}\n{"g":"b","s":1}\n{"g":"a","s":1}\n{"g":"a","s":2}\n',
               "review six interpreter counter per group")
    for head, tail, rows, label in [
        (["recs-grep", "1"], [], pair + '{"a":\n', "malformed"),
        (["recs-grep", "1"], ["|", "recs-collate", "-a", "ct"],
         pair + '{"a":\n', "downstream count"),
        (["recs-xform", 'die "stop\n" if {{a}}==3'], [], pair, "snippet death"),
        (["recs-xform", "{{x/y}}=1"], [], pair + '{"x":"bad"}\n', "bad path"),
        (["recs-collate", "-a", "ct"], [], pair + '{"a":\n', "incomplete aggregate"),
    ]:
        yield case(["chain", *head, "|", cat, *tail], rows, "review six shell prefix " + label)
    table_rows = [
        '{"x":"p","y":1,"m":{"v":5}}\n',
        '{"x":"p","y":2}\n',
        '{"x":"p","y":3,"m":null}\n',
        '{"x":"q","y":4,"m":{}}\n',
    ]
    for label, rows in [("first", table_rows), ("last", table_rows[::-1]),
                        ("absent", table_rows[1:3])]:
        for flags in [[], ["--recs"], ["--pin", "x=p", "--noheaders"]]:
            yield case(["toptable", "-x", "x", "-y", "y", "-v", "m/v", *flags],
                       "".join(rows), f"review seven pivot {label} {flags}")
    for flags in [["-x", "m/v", "-v", "x"], ["-x", "x", "-v", "m/v"]]:
        yield case(["toptable", "-y", "y", "--recs", *flags], "".join(table_rows),
                   "review seven pivot axis " + flags[1])
        yield case(["toptable", "-y", "y", "--recs", *flags],
                   table_rows[0] + '{"x":"p","y":2,"m":"down"}\n',
                   "review seven pivot scalar " + flags[1])
    checks = '{"id":1,"l":1}\n{"id":2}\n{"id":3,"l":1}\n'
    for test in ['exists $r->{l}', 'scalar keys %$r > 1', '!grep { !defined $_ } ($r->{l})']:
        assertion = ["recs-assert", test]
        for label, args in [
            ("standalone", ["assert", test]),
            ("first", ["chain", *assertion, "|", "recs-collate", "-a", "ct"]),
            ("last", ["chain", "recs-grep", "1", "|", *assertion]),
            ("group", ["multiplex", "-k", "id", *assertion]),
        ]:
            yield case(args, checks, f"review seven assertion {label} {test}")
    tail, sort, grep = (shutil.which(name) for name in ("tail", "sort", "grep"))
    assert tail and sort and grep, "shell stage tests need tail, sort and grep"
    for n, stage in enumerate([
        [f"{tail} -n 1"],
        [f"{sort} -r", "|", "recs-xform", "{{c}}=$line"],
        [f"{grep} 2 | {cat}"],
        [grep, "-F", "$var | cat"],
    ]):
        yield case(["chain", "recs-xform", "{{b}}=1", "|", *stage], checks,
                   f"review seven shell stage {n}")
    for cmd in ["toprettyprint", "totable"]:
        yield case([cmd, "-k", "!m!d2!"], checks, f"review seven invalid key group {cmd}")
    for sep in ["&", "||", "->"]:
        data = f"a=1{sep}b=2\n{sep}\n\nb=3{sep}\n{sep}{sep}\n{sep}c=1\n"
        yield case(["fromkv", "-f", "=", "-e", sep, "-r", "\n"], data,
                   f"review eight trailing delimiters {sep}")
    yield case(["fromsplit", "--header"], "a,b,,d\nx,y,z,w\n", "review eight blank split key")
    yield case(["tocsv"], '{"":1,"a":2}\n', "review eight blank CSV key")
    yield case(["flatten", "-0", "missing-input"], pair, "review eight flatten operand")
    yield case(["collate", "-k", "a", "--cube", "--cube-default", "ZZ", "-a", "ct"], pair,
               "review eight cube operand")
    for n, args in enumerate([
        ["collate", "-k", "m/#1", "-a", "ct"],
        ["collate", "-k", "@m/#1", "-a", "ct"],
        ["topn", "-n", "2", "-k", "m/#1"],
        ["tocsv", "-k", "m/#1"],
        ["totable", "-k", "m/#1"],
        ["toptable", "-x", "x", "-y", "y", "-v", "m/#1", "--recs"],
    ]):
        yield case(args, '{"x":"p","y":2,"m":{"#1":"oops"}}\n',
                   f"review eight array index on object {n}")
    aliases = ('{"id":1,"net_total":5}\n{"id":2,"net_total":6,"net":1}\n'
               '{"id":3,"net":2,"net_total":7}\n{"id":4,"net":3}\n')
    for n, code in enumerate([
        "{{net}}={{net_total}}*2",
        "my $v={{net_total}}; {{net}}=defined $v ? $v*2 : -1",
    ]):
        for child in (["recs-sort", "-k", "net=n"], ["recs-collate", "-a", "sum,net"]):
            yield case(["chain", "recs-xform", code, "|", *child], aliases,
                       f"review ten chain binding {n} {child[0]}")
    yield case(["chain", "recs-grep", "{{net}}||1", "|", "recs-flatten", "net"],
               aliases, "review ten flatten ignores downstream file")
    for n, child in enumerate([
        ["grep", "a"], ["wc", "-l"], [], ["recs-nosuch"],
        ["recs-delta", "--key", "a", "unused.json"],
        ["recs-chain", "recs-grep", "1", "|", "recs-collate", "-a", "ct"],
    ]):
        yield case(["multiplex", "-k", "s", *child], pair, f"review ten invalid child {n}")
    for args in [["tohtml", "--keys", "a", "--pretty", "--rowattributes", "class=x"],
                 ["toprettyprint", "--1", "--nested", "-k", "a"],
                 ["frommultire", "--start", "m=(.*)", "--re", "s=(.*)"]]:
        yield case(args, pair, "review ten positional operand " + args[0])
    delayed = ('{"id":1,"mem_used":50}\n{"id":2,"mem_used":10}\n'
               '{"id":3,"mem_used":70,"mem":4}\n{"id":4,"mem_used":20,"mem":6}\n')
    for n, parent in enumerate([
        ["recs-xform", "{{zz}}={{mem}} if {{id}}>2"],
        ["recs-grep", "{{id}}<3 || {{mem}}>5"],
        ["recs-grep", "{{id}}==1 || {{mem}}"],
    ]):
        for j, child in enumerate([
            ["recs-xform", "{{yy}}={{mem}}"],
            ["recs-xform", "my $v={{mem}}; {{yy}}=$v"],
            ["recs-sort", "-k", "mem=n"],
            ["recs-collate", "-k", "mem", "-a", "ct"],
            ["recs-tocsv", "-k", "id,mem"],
            ["recs-totable", "-k", "id,@mem"],
            ["recs-topn", "-n", "3", "-k", "@mem"],
            ["recs-delta", "-k", "@mem"],
        ]):
            yield case(["chain", *parent, "|", *child], delayed,
                       f"review eleven delayed binding {n} {j}")
    for n, value in enumerate([
        "2024-03-01 01:00", "Mar 1 2024", "1 Mar 2024 13:05",
        "2024-03-01 1:02 PM", "10/Oct/2000:13:55:36 -0700",
        "20240301", "2024-03-01 01:02:03 +0530", "2024-03-01 01:02:03.5",
    ]):
        yield case(["normalizetime", "-s", "-k", "t", "-n", "60"],
                   json.dumps({"t": value})+"\n", f"review eleven date {n}")
    plot1, plot2 = tmp / "plot-one", tmp / "plot-two"
    plot1.write_text('{"id":1,"m":{"x":3}}')
    plot2.write_text('{"id":2,"m":{"x":4}}\n')
    yield case(["tognuplot", "--dump-to-screen", "--lines", "-k", "id,m/x",
                str(plot1), str(plot2)], "", "review eleven plot files")
    for n, expr in enumerate(["{{note}}", "my $v={{note}}; $v"]):
        yield case(["eval", "--chomp", expr], '{}\n{"note":null}\n{"note":""}\n',
                   f"review twelve chomp undef {n}")
    for n, (a, b) in enumerate([
        ("1e20", "0.5"), ("1e20", "0.49"), ("-1e20", "2.8"), ("1e20", "-2.5"),
        ("7.8", "1e20"), ("10", "0.5"), ("10", "0"), ("1e20", "0"),
    ]):
        yield case(["xform", "{{r}}={{a}}%{{b}}"], '{"a":'+a+',"b":'+b+'}\n',
                   f"review twelve modulus {n}")
    skipped = ('{"id":1,"error_count":7}\n{"id":2,"error_count":0,"error":9}\n'
               '{"id":3,"error_count":0}\n{"id":4,"error_count":1,"error":8}\n')
    for n, args in enumerate([
        ["grep", "{{error_count}}>5 || {{error}}>5"],
        ["grep", "-v", "{{error_count}}>5 || {{error}}>5"],
        ["grep", "{{error_count}}<5 && {{error}}>5"],
        ["grep", "{{error_count}}>5 or {{error}}>5"],
        ["grep", "$line>1 && {{error}}>5"],
        ["chain", "recs-grep", "{{error_count}}>5 || {{error}}>5", "|", "recs-collate", "-a", "ct"],
    ]):
        yield case(args, skipped, f"review nine skipped read {n}")
    yield case(["grep", "{{n/err_ct}}>5 || {{n/err}}>5"],
               '{"n":{"err_ct":7}}\n{"n":{"err_ct":0,"err":10}}\n', "review nine skipped nested read")
    aliases = '{"cpu_total":5,"id":1}\n{"cpu":1,"cpu_total":6,"id":2}\n{"cpu":4,"cpu_total":7,"id":3}\n'
    for head in (["recs-sort", "-k", "cpu=n"], ["recs-delta", "-k", "cpu"]):
        for tail in (["recs-xform", "{{note}}={{cpu}}"], ["recs-annotate", "-k", "id", "{{q}}={{cpu}}"],
                     ["recs-collate", "-a", "sum,@cpu"], ["recs-grep", "{{cpu}}>4"]):
            yield case(["chain", *head, "|", *tail], aliases,
                       f"review nine prior literal {head[0]} {tail[0]}")
    for n, stage in enumerate([
        ["recs-annotate", "-k", "cpu", "1"],
        ["recs-flatten", "-k", "cpu"],
        ["recs-normalizetime", "-k", "cpu", "-e", "-n", "5"],
        ["recs-collate", "-k", "id", "-a", "sum,cpu", "-a", "first,cpu_total", "--no-bucket"],
    ]):
        yield case(["chain", *stage, "|", "recs-eval", '{{id}}.":".{{cpu}}'], aliases,
                   f"review nine literal reader {n}")
    for n, tail in enumerate([
        ["recs-totable", "-k", "id,@cpu"],
        ["recs-xform", "{{cpu}}*=2; my $z"],
    ]):
        yield case(["chain", "recs-sort", "-k", "cpu=n", "|", *tail], aliases,
                   f"review nine bound helper {n}")
    for n, args in enumerate([
        ["collate", "-a", "sum,@req_ms", "-a", "sum,@req"],
        ["collate", "-k", "@req_ms,@req", "-a", "ct"],
        ["totable", "-k", "@req_ms,@req"],
    ]):
        yield case(args, '{"id":1}\n{"id":2,"req_ms":3,"req":10}\n',
                   f"review nine selector order {n}")
    for n, (key, arr) in enumerate([
        ("a/b", '[{"a":{"b":1}},{"a":5},{"a":{"b":3}}]'),
        ("a/#0", '[{"a":[1]},{"a":{"k":1}},{"a":[3]}]'),
        ("a/b", '[{"a":{"b":1}},{"a":[3]}]'),
        ("a/b", '[{"a":{"b":1}},{"a":true}]'),
        ("a/b,a", '[{},{"a":null},{"a":{"b":3}}]'),
        ("a/b", '[{"a":{"b":1}}] [{"a":5}'),
    ]):
        yield case(["fromjsonarray", "-k", key], arr, f"review nine projection {n}")
    for n, opts in enumerate([[], ["-B", "1"], ["-A", "1"], ["-C", "1"]]):
        yield case(["xform", *opts, "{{p}}=defined $B?1:0; {{q}}=ref $A"], aliases,
                   f"review nine context {n}")
    yield case(["normalizetime", "-k", "t", "-n", "5 minutes"], '{"t":"Mar 5 2022 3pm"}\n',
               "review nine clock")
    short = '{"id":1}\n{"id":2,"cpu_sys":3,"cpu":10}\n{"id":3,"cpu_sys":4,"cpu":20}\n'
    for n, args in enumerate([
        ["xform", "{{sum}}={{cpu_sys}}+{{cpu}}"],
        ["xform", "{{sum}}={{cpu}}+{{cpu_sys}}"],
        ["xform", "{{x}}={{cpu_sys}}||{{cpu}}"],
        ["grep", "{{cpu_sys}}+{{cpu}}>13"],
        ["grep", "{{cpu_sys}}>1 && {{cpu}}>5"],
        ["eval", "{{cpu_sys}}+{{cpu}}"],
        ["substream", "-b", "{{cpu_sys}}+{{cpu}}>13"],
        ["collate", "-a", "ct,,"],
        ["collate", "-a", "sum,cpu,"],
        ["collate", "-a", "concat,;,cpu,"],
    ]):
        yield case(args, short, f"review nine ordered reads {n}")
    data = '{"id":1}\n{"id":2,"bytes_out":30}\n{"id":3,"bytes_out":12}\n{"id":4,"bytes":9}\n'
    for n, stage in enumerate([
        ["recs-sort", "-k", "bytes=-n"],
        ["recs-xform", "{{q}}={{bytes}}", "|", "recs-totable"],
        ["recs-collate", "-k", "bytes", "-a", "ct"],
        ["recs-topn", "-n", "1", "-k", "bytes"],
        ["recs-delta", "-k", "bytes"],
        ["recs-stream2table", "-f", "bytes"],
        ["recs-flatten", "-k", "bytes"],
    ]):
        yield case(["chain", "recs-xform", "{{bytes}}={{bytes_out}}*2", "|", *stage],
                   data, f"review nine chain names {n}")
    sparse = '{"id":1}\n{"id":2,"hostname":"h2","cpu_total":3}\n'
    for n, code in enumerate([
        "{{host}}={{hostname}}", "{{cpu}}={{cpu_total}}*2",
        "{{total}}={{cpu_total}}/2", "{{host}}=lc({{hostname}})",
        "{{host}}={{hostname}} eq 'h2'", "{{u}}={{user/name}}",
        "{{host}}=0 && {{hostname}}", "{{host/x}}={{hostname}}",
    ]):
        yield case(["xform", code], sparse, f"review eight target binding {n}")
    yield case(["annotate", "-k", "id", "{{cpu}}={{cpu_total}}*2"], sparse,
               "review eight tied target binding")
    yield case(["chain", "recs-xform", "{{cpu}}={{cpu_total}}*2", "|", "recs-collate",
                "-a", "sum,cpu_total", "-a", "sum,cpu"], sparse, "review eight chained target binding")
    yield case(["chain", "recs-xform", "{{cpu}}={{cpu_total}}*2", "|", cat, "|",
                "recs-collate", "-a", "sum,cpu"], sparse, "review eight shell resets alias")
    slashes = '{"id":1,"a/b":"lit","a":{"b":"nest"}}\n{"id":2,"a/b":"diff","a":{"b":"nest"}}\n'
    for n, args in enumerate([
        ["collate", "-k", r"a\/b", "-a", "ct"],
        ["collate", "-a", r"array,a\/b"],
        ["totable", "-k", r"a\/b"],
        ["tocsv", "-k", r"a\/b"],
        ["topn", "-n", "1", "-k", r"a\/b"],
    ]):
        yield case(args, slashes, f"review eight escaped group {n}")
    yield case(["annotate", "-k", r"a\/b", "{{z}}=$line"], slashes + '{"a":{"b":1}}\n',
               "review eight escaped annotation")
    yield case(["collate", "--dlk", r"k=n/a\/b", "-a", "ct"], slashes, "review eight invalid dlkey")
    yield case(["xform", "{{w}}={{v}}/3"], '{"v":-0.0}\n{"v":0.0}\n', "review eight division sign")
    for op in ("max", "min"):
        yield case(["collate", "-k", "g", "-a", op + ",v"],
                   '{"g":0}\n{"g":0,"v":"9"}\n{"g":1,"v":"9"}\n{"g":1,"v":"9"}\n',
                   "review eight first defined " + op)
    for child in [["recs-sort", "-k", "a"], ["recs-xform", "{{b}}=1"],
                  ["recs-assert", "exists $r->{a}"], ["recs-grep", "1"]]:
        yield case(["multiplex", "-k", "a", *child, "absent-input"], pair,
                   "review eight child operand " + child[0])
    array_file = tmp / "review-eight-array.json"
    array_file.write_text('[{"a":5},{"a":3}]')
    first = ["chain", "recs-fromjsonarray"]
    for n, stage in enumerate([
        [],
        [str(array_file), str(array_file), "|", "recs-collate", "-a", "ct"],
        [str(array_file), str(tmp / "missing-array")],
        [str(array_file), str(tmp / "missing-array"), "|", "recs-collate", "-a", "ct"],
        ["--fk", "path", str(array_file), "|", "recs-xform", "{{b}}=1"],
        ["|", "recs-grep", "0"],
        ["|", "recs-tocsv", "-k", "q"],
    ]):
        yield case([*first, *stage], '[{"q":1},{"q":2}]', f"review eight array source {n}")
    for n, stage in enumerate([
        ["recs-decollate", "-d", "split,host,/,/,h"],
        ["recs-xform", "{{a}}=1", "|", "missing-external-tool-xyz arg"],
        ["recs-xform", "{{a}}=1", "|", "missing-external-tool-xyz", "arg", "|", "recs-collate", "-a", "ct"],
        ["recs-xform", "{{a}}=1", "|", "exit 3"],
        ["recs-xform", "{{a}}=1", "|"],
    ]):
        yield case(["chain", *stage], checks, f"review eight shell errors {n}")
    fk_data = tmp / "review-seven.json"
    fk_data.write_text(pair)
    missing = str(tmp / "review-seven-absent")
    for n, stage in enumerate([
        ["recs-assert", "exists $r->{l}", missing],
        ["recs-xform", "-e", "{{b}}=1", str(fk_data), missing],
        ["recs-grep", "{{id}}", missing],
        ["recs-sort", "-k", "id", missing, "|", "recs-topn", "-n", "1"],
        ["recs-fromcsv", "--header", missing, "|", "recs-topn", "-n", "1"],
        ["recs-annotate", "-k", "a", "{{b}}=1", missing, str(fk_data)],
        ["recs-grep", "1", str(fk_data), missing, str(fk_data), "|", "recs-tocsv"],
    ]):
        yield case(["chain", *stage], checks, f"review seven missing file {n}")
    for cmd in [["annotate", "-k", "a"], ["xform"], ["grep"], ["eval"]]:
        yield case([*cmd, "-fk", "fn", "{{o}}=1", str(fk_data)], "",
                   "review seven single dash filename " + cmd[0])
    segments = '{"i":1,"b":1,"e":1}\n{"i":2,"b":0,"e":0}\n{"i":3,"b":1,"e":1}\n'
    segment = ["recs-substream", "-b", "{{b}}", "-e", "{{e}}"]
    yield case(["multiplex", "-k", "g", *segment],
               '{"g":"x","b":1,"e":1}\n{"g":"y","b":1,"e":1}\n{"g":"x","b":0,"e":0}\n',
               "segment termination multiplex")
    for idx, stages in enumerate((
        [*segment, "|", "recs-eval", "{{i}}"],
        ["recs-grep", "1", "|", *segment],
        ["recs-sort", "-k", "i=n", "|", *segment, "|", "recs-collate", "-a", "ct"],
    )):
        yield case(["chain", *stages], segments, f"segment termination {idx}")
    mixed = '{"nest":{"p":1},"v":3}\n{"nest":100,"v":4}\n{"nest":{"p":3},"v":5}\n'
    for description, args in [
        ("scalar in worker", ["xform", "{{nest/new}} = {{v}} if {{v}}"]),
        ("scalar in worker array", ["xform", "{{list/#1}}++"]),
        ("scalar in aggregate", ["collate", "-a", "sum,nest/p"]),
        ("scalar in valuation", ["collate", "-A", "x=sum(snip(<<{{nest/p}}*2>>))"]),
        ("scalar in split", ["decollate", "-d", "split,nest/p,1,part"]),
        ("scalar in group", ["collate", "-k", "nest/p", "-a", "ct"]),
        ("scalar in end", ["substream", "-b", "1", "-e", "{{nest/p}} == 3"]),
    ]:
        data = '{"list":[1,2]}\n{"list":42}\n' if "array" in description else mixed
        yield case(args, data, "late container " + description)
    for opts in (
        ["--ii-agg", "t", "0", "$a+{{nest/p}}", "$a"],
        ["--ii-agg", "t", "0", "$a.{{nest/p}}", "$a"],
        ["--mr-agg", "t", "{{nest/p}}", "$a+$b", "$a"],
        ["-K", "k=snip(<<{{nest/p}}>>)", "-a", "ct"],
        ["-A", "x=array(sub{$_[0]->{v}})"],
        ["-A", "x=array(val(sub{$_[0]->{v}}))"],
    ):
        yield case(["collate", *opts], mixed, "late container fold " + " ".join(opts))
    for parent in ("[]", "null", "{}"):
        yield case(["collate", "-A", "x=sum(snip(<<{{nest/p}}*2>>))"],
                   mixed.replace("100", parent), "late container valuation " + parent)
    yield case(["toprettyprint", "-k", "n/a,n,n/l,n/l/#0"],
               '{"n":{"l":[]}}\n', "late container referenced leaves")

    yield case(["xform", "apply_row(); sub apply_row { {{z}}={{a}} }"], pair,
               "named subroutine lexical binding")
    data = '{"v":"x"}\n{"v":2}\n'
    for aggregate in ("min,v", "max,v", "sum,v", "avg,v", "perc,50,v"):
        yield case(["collate", "-a", aggregate], data, "numeric warning " + aggregate)
    yield case(["sort", "-k", "v=n"], data, "numeric warning sort")
    yield case(["sort", "-k", "v=n"], '{"v":"x"}\n', "numeric warning singleton")

    lookup = tmp / "join-bound.jsonl"
    lookup.write_text('{"id":1}\n{"id":null}\n')
    yield case(["join", "@ui", "id", str(lookup)], '{"uid":1}\n{"v":2}\n',
               "first fuzzy join key")
    yield case(["frommultire", "--re", "x=x=(.*)", "--post-re", "end"],
               'x=a\nend\n', "first unknown multire operand")

    yield case(["normalizetime", "-k", "@ui", "-n", "2", "-e"],
               '{"uid":1}\n{"build":2}\n{"v":3}\n', "first fuzzy time key")
    yield case(["fromcsv", "--header", "--noheader"], 'a,b\n1,2\n',
               "first unknown csv operand")

    for j, row in enumerate(['{}', '{"n":null}', '{"n":7}', '{"n":[]}']):
        yield case(["flatten", "-k", "n/a"], '{"n":{"a":1}}\n' + row + '\n',
                   f"flatten changed parent {j}")
    yield case(["chain", "recs-multiplex", "-k", "a", "--", "grep", "1", "|", "recs-grep", "1"],
               pair, "invalid chain child delimiter")

    for child in [
        ["recs-tocsv", "--header"],
        ["recs-toptable", "-x", "a", "-y", "s", "-v", "b", "-s", "a=n"],
        ["recs-toptable", "-x", "a", "-y", "s", "-v", "b", "-o"],
    ]:
        yield case(["chain", "recs-grep", "1", "|", *child], pair,
                   "table chain operands " + child[-1])
    yield case(["tohtml", "-k", "n/q/r"], '{"n":{"q":{"r":1}}}\n{"n":{"q":[]}}\n',
               "table chain operands invalid HTML path")

    refs = '{"i":1,"nest":{"p":1}}\n{"i":2,"nest":{"p":2}}\n'
    for cmd in (["topn", "-k", "nest", "-n", "1"],
                ["annotate", "-k", "nest", "{{z}}=$line"],
                ["annotate", "-k", "nest", "my $x=1; {{z}}=$line"]):
        yield case(cmd, refs, "record references " + cmd[0] + " " + cmd[-1])
    yield case(["substream", "-b", "my $x = {{m/q}}; {{z}}=2; 1", "-e", "0"],
               pair, "substream predicate changes")

    for opts in ([], ["--strict"]):
        yield case(["normalizetime", "-k", "t", "--epoch", "-n", "1 hour", *opts],
                   '{"t":3600}\n{"t":7200}\n{"t":10800}\n', "reuse time bin " + str(len(opts)))

    for n, stamp in enumerate([
        "2025/02/28 04:05:06", "02/28/2025 5pm", "Friday, February 28, 2025",
        "2024-02-29 24:00:00", "2025-02-28 01:02:03 EST", "Feb 28 13:05:01 2025",
        "1:02:03 28 Feb 2025", "2025-W09-5", "20250228T010203", "20250228T010203Z",
    ]):
        yield case(["normalizetime", "-s", "-k", "t", "-n", "1"],
                   json.dumps({"t": stamp})+"\n", f"review twelve date {n}")

    for stamp in ("2025-02-28 24:01:00", "garbage"):
        yield Case("review replay review twelve invalid date " + stamp,
                   ["normalizetime", "-s", "-k", "t", "-n", "1"],
                   (json.dumps({"t": stamp})+"\n").encode(), reference="date-error")

    for n, opts in enumerate([
        ["-b", '$filename =~ /plot-two$/'],
        ["-e", '$filename =~ /plot-two$/'],
        ["-b", '$filename =~ /plot-one$/', "-e", '$filename =~ /plot-two$/'],
    ]):
        yield case(["substream", *opts, str(plot1), str(plot2)], "",
                   f"review twelve predicate filename {n}")
    yield case(["tognuplot", "--dump-to-screen", "-k", "a,b,s"], pair,
               "review twelve plot third column")
    for expr in ["last('a')", "last(snip(<<$filename>>))", "_last('a')"]:
        yield case(["collate", "-A", "v=" + expr], pair, "review twelve last " + expr)

    for n, stamp in enumerate([
        "4 July 2023 at 5:06 pm", "2023-07-04 5:06:07 PM", "2023-185",
        "2023070401:02:03", "7/4/23", "07-04-2023", "epoch 1688432523",
        "2023-07", "Jul 2023", "noon Jul 4 2023", "midnight 2023-07-04",
        "Sun Jul  4 09:08:07 UTC 2021", "Jul-04-2023", "04-Jul-2023 23:59",
        "first Monday in July 2023", "2023-07-04T01", "12/31/99", "1/2/05",
        "07/04/23 10:11:12", "7/4/23 5pm", "Jan 2024", "December 2021",
        "Mar 15", "Mar 15 10:00", "Fri Mar 15 10:00:00 UTC 2024",
        "Fri 15 Mar 2024 10:00:00 AM UTC", "15/Mar/2024", "15Mar2024",
        "2024.03.15", "last day of Feb 2024", "last Friday in September 2024",
    ]):
        yield case(["normalizetime", "-s", "-k", "t", "-n", "60"],
                   json.dumps({"t": stamp})+"\n", f"review thirteen date {n}")
    yield Case("review replay review thirteen clock padding",
               ["normalizetime", "-s", "-k", "t", "-n", "1"],
               b'{"t":"2023-7-4 1:2:3"}\n', reference="date-error")
    for n in (1, 2):
        yield case(["xform", "-A", str(n), "{{src}}=$filename", str(plot1), str(plot2)],
                   "", f"review thirteen lookahead filename {n}")

    empty = tmp / "chain-empty"
    empty.write_text("")
    files = [str(plot1), str(plot2), str(empty)]
    for i, stages in enumerate([
        ["recs-substream", "-b", '$filename =~ /plot-two$/', *files, "|",
         "recs-xform", "{{src}}=$filename; {{i}}=$line"],
        ["recs-xform", "{{src}}=$filename", *files, "|", "recs-substream",
         "-b", '$filename =~ /plot-one$/', "-e", '$filename =~ /plot-two$/'],
        ["recs-grep", "1", *files, "|", "recs-substream", "-b", '$filename =~ /two$/',
         "|", "recs-eval", '"$filename:$line"'],
        ["recs-sort", "--fk", "src/f", "-k", "a=-n", *files, "|",
         "recs-xform", "{{name}}=$filename"],
        ["recs-grep", "--fk", "src", "1", *files, "|", cat, "|",
         "recs-xform", "{{name}}=$filename"],
        ["recs-grep", "1", *files, "|", "recs-sort", "--filename-key", "file", "-k", "a"],
        ["recs-collate", "-a", "ct", "|", "recs-xform", "{{src}}=$filename"],
    ]):
        yield case(["chain", *stages], "", f"review thirteen chain source {i}")

    early, late = '{"n":"a","lat":1}\n', '{"name":"b","latency":8}\n'
    for i, opts in enumerate([["-y","n","-v","@lat"], ["-y","@n","-v","lat"],
                              ["-y","n","-x","FIELD","-v","@lat"],
                              ["-y","n","-x","FIELD","-v","!lat!"]]):
        for j, data in enumerate([early + late, late + early]):
            yield case(["toptable", *opts], data, f"review thirteen pivot binding {i} {j}")
    yield case(["toptable","-x","n","-v","@s/v"], '{"n":"a","s":{"v":1}}\n{"n":"b","sv":2}\n',
               "review thirteen nested parent")
    yield case(["stream2table","--field","@n"], early + late, "review thirteen stream key")
    yield case(["collate","-k","user/name","--no-bucket","-a","ct"],
               '{"user":{"name":"ann"},"host/n":"h1"}\n', "review thirteen no bucket")

    for n, expr in enumerate([
        'xform(recs(), <<scalar @$r>>)', 'xform(recs(), <<join ",", map { $_->{a} } @$r>>)',
        'xform(array("a"), <<[sort { $b <=> $a } @$r]>>)', 'xform(array("a"), <<$#$r>>)',
        'xform(vk("a","b"), <<join ",", sort keys %$r>>)', 'xform(recs(), <<{{#1/a}} - {{#0/a}}>>)',
        'xform(ct(), <<"n=$r">>)', 'subset_agg(<<{{a}}>1>>, xform(recs(), <<scalar @$r>>))',
        '$f=2; sum(<<f|{{a}} * $f>>)', 'my $f=3; sum(<<f|{{a}}+$f>>)',
        '$f=2;$g=1; sum(<<f,g|{{a}}*$f+$g>>)', '$a1=sum("a"); $a1',
        '$f=2; uconcat(",", <<f|{{a}} * $f>>)',
    ]):
        yield case(["collate", "-A", "res=" + expr], pair, f"review thirteen aggregate {n}")

    for i, tz in enumerate(["UTC", "America/Los_Angeles", "America/New_York",
                            "Europe/Berlin", "Australia/Sydney", "Asia/Kolkata"]):
        stamps = ["2021-06-07T09:10:11+02", "2021-06-07T09:10:11-03",
                  "2021-06-07 09:10:11 +02", "2021-06-07 09:10:11+0200",
                  "7/8/21 09:10", "1/8/21 09:10", "2021-03-14 02:30:00",
                  "2021-11-07 01:30:00", "2021-03-28 02:30:00"]
        data = "".join(json.dumps({"t": stamp}) + "\n" for stamp in stamps)
        yield Case(f"review replay review fourteen zone {i}",
                   ["normalizetime", "-k", "t", "-s", "-n", "60"],
                   data.encode(), timezone=tz)

    csv_a, csv_b = tmp / "a.csv", tmp / "b.csv"
    csv_a.write_text("a,b\n1,2\n3,4\n")
    csv_b.write_text("a,b\n5,6\n")
    array_a, array_b = tmp / "a.json", tmp / "b.json"
    array_a.write_text('[{"n":1},{"n":2}]')
    array_b.write_text('[{"n":3}]')
    for i, (source, raw) in enumerate([
        (["recs-fromcsv", "--header", "--fk", "f", str(csv_a), str(csv_b)], ""),
        (["recs-fromcsv", "--header", str(csv_a), str(csv_b)], ""),
        (["recs-fromcsv", "--header", "--fk", "where"], "a,b\n1,2\n"),
        (["recs-fromjsonarray", str(array_a), str(array_b)], ""),
        (["recs-fromjsonarray", "--fk", "where"], '[{"a":5}]'),
    ]):
        yield case(["chain", *source, "|", "recs-xform", "{{name}}=$filename; {{n}}=$line"],
                   raw, f"review fourteen source {i}")

    for i, rows in enumerate([
        [{"c":"x"}, {"c":{"v":1}}, {"c":[1,2]}],
        [{"z":1}, {"c":{"v":1234}}, {"c":1}],
        [{"cpu":5,"cpu_max":{"x":1}}, {"cpu":{"x":1},"cpu_max":7}],
    ]):
        data = "".join(json.dumps(r) + "\n" for r in rows)
        for flag in ([], ["--no-header"], ["--spreadsheet"]):
            yield case(["totable", "-k", "!^c!", *flag], data,
                       f"review fourteen mixed column {i} {flag}")
    for n, data in enumerate([
        '{"i":0}\n{"label":"a-b"}\n',
        '{"lab":"a-b"}\n{"i":0}\n{"label":"c-d"}\n',
    ]):
        yield case(["decollate", "-d", "split,@la,-,out"], data,
                   f"review fourteen split binding {n}")

    setup_data = '{"g":"a","t":3,"x1":1}\n{"g":"a","t":5,"x1":4}\n{"g":"b","t":8,"x1":7}\n'
    for i, code in enumerate([
        '$k="t"; sum($k)', 'my $k="t"; avg($k)', '$p=90; perc($p,"t")',
        '$d=";"; concat($d,"t")', 'sum("t" . "")', 'my %k=(a=>"t"); sum($k{a})',
        '@l=map {"$_"} qw(t x1); sum($l[0])', 'if (1) { ct() } else { sum("t") }',
        'sub mk { sum(shift) } mk("x1")', '$a=ct(); xform($a, <<$r*2>>)',
        '1 ? ct() : sum("t")', 'return sum("t")', 'sum("t");', 'sum(q(t))',
        'sum $x="t"', 'use List::Util qw(max); xform(recs(), <<scalar(@$r)>>)',
    ]):
        yield case(["collate", "-k", "g", "-A", "m=" + code], setup_data,
                   f"review fourteen computed aggregate {i}")
    for i, code in enumerate([
        'my $z=2; <<z|{{x1}} % $z>>', '$z=2; val(sub{$_[0]{x1} % $z})',
        '<<uc({{g}})>>;',
    ]):
        yield case(["collate", "-K", "k=" + code, "-a", "ct"], setup_data,
                   f"review fourteen computed key {i}")
    yield case(["decollate", "--dldeaggregator", '$f="a"; unarray(<<{{v}}>>,$f)'],
               '{"v":[1,2]}\n', "review fourteen computed deaggregator")

    for n, inputs in enumerate(["", pair]):
        for m, dest in enumerate([["recs-tocsv"], ["recs-xform","{{extra}}=2"],
                                   ["recs-collate","-a","ct"]]):
            yield case(["chain", "recs-xform", "--pre-snippet", "push_output({s=>1})",
                        "1", "|", *dest], inputs, f"review fourteen pre output {n} {m}")
    refs = "".join(json.dumps({"h":{"q":1}, "a":[1], "v":i}) + "\n" for i in range(6))
    for key in ("h","a"):
        yield case(["chain", "recs-toptable", "--records", "-x", "FIELD", "-y", key,
                    "-v", "v", "|", "recs-sort", "-k", "FIELD/v=n"], refs,
                   "review fourteen reference pivot " + key)
        args = ["chain", "recs-stream2table", "-f", key, "|", "recs-eval", "scalar keys %$r"]
        yield Case("review replay review fourteen reference stream " + key, args,
                   refs.encode(), reference="reference-columns")
        # A nested field remains in the record. Perl cannot recycle its
        # address before finalizing the table, so require exact agreement.
        nested = "".join(json.dumps({"p": json.loads(line)}) + "\n" for line in refs.splitlines())
        yield case([*args[:3], "p/" + key, *args[4:]], nested,
                   "review fourteen retained column " + key)
    yield case(["fromre", "-k", "a/b,#0", r"(\w)(\w)(\w)"], "abc\n",
               "review fourteen array on object")
    yield case(["generate", '"echo {}"', "--passthrough"], pair,
               "review fourteen generate option as file")

    for i, code in enumerate([
        'sum(qq{t})', 'perc(100-50,"t")', 'sum("t") if 1', 'foreach (1) {} sum("t")',
        'sum(val(sub { $_[0]->{t} / 5 }))', 'sum(valuation(sub { my $r=shift; length $r->{g} }))',
        'xform(recs(), <<scalar @{$_[0] || []}>>)', '$lim=3; subset_agg(<<lim|{{t}} > $lim>>, ct())',
        'first("t") ; last("t")', 'first("t"); sum("t")',
    ]):
        yield case(["collate", "-k", "g", "-A", "m=" + code], setup_data,
                   f"review fifteen aggregate {i}")
    yield case(["collate", "-K", 'k="g"', "-a", "ct"], setup_data, "review fifteen scalar key")
    for i, code in enumerate([
        r'my $d=qr/\s*,\s*/; _split("hosts",$d,"host")',
        r'_split("ho" . "sts",qr/[,\d]+/,"h");',
    ]):
        yield case(["decollate", "--dldeaggregator", code], '{"hosts":"a1, b2,c3"}\n',
                   f"review fifteen computed regex {i}")
    yield case(["totable", "-k", "h,!p!d=2"],
               '{"h":"a","lat":{"p1":3}}\n{"h":"b","lat":"flat"}\n',
               "review fifteen later scalar")
    for i, clock in enumerate(["20191103T081500+01", "20191103T081500+0100"]):
        yield case(["normalizetime", "-s", "-k", "d", "-n", "300"],
                   json.dumps({"d":clock}) + "\n", f"review fifteen compact date {i}")
    for mode in ["-lex*", "lex*", "-n*", "n*"]:
        yield case(["toptable", "-x", "h", "-y", "g", "-v", "ct", "--sort", "h="+mode],
                   ''.join(json.dumps(dict(h=h, g="g", ct=2))+"\n" for h in ["3","15","ALL"]),
                   "review fifteen pivot " + mode)
    for i, code in enumerate([
        'perc(5**2,"t")', 'perc((90),"t")', 'perc(int(50.7),"t")',
        'concat(chr(59),"g")', 'concat("," x 2,"g")', 'sum("t"),',
        'my $lo=2; $hi=7; subset_agg(<<lo,hi|{{t}} > $lo && {{t}} < $hi>>, ct())',
        '$s="-"; uconcat($s, <<s|{{g}} . $s>>)', '$c="t"; for_field(qr/^t$/, <<c|max($f)>>)',
    ]):
        yield case(["collate", "-k", "g", "-A", "m=" + code], setup_data,
                   f"review fifteen argument {i}")
    yield case(["assert", "0", "-d", "not-a-file"], pair, "review fifteen positional diagnostic")
    yield case(["toprettyprint", "--n", "-k", "a,b"], pair, "review fifteen unknown nested")
    yield case(["grep", "{{a}}>1", "-v"], pair, "review fifteen grep late flag")
    yield case(["chain", "recs-collate", "-k", "g", "--dla", 'v=perc(100-50,"t")',
                "|", "recs-sort", "-k", "g"], setup_data, "review fifteen chained alias")
    yield case(["collate", "-k", "g", "-A", 'v=$c=1; for_field(qr/^t/, <<sum($f)>>)'],
               setup_data, "review fifteen field setup")
    yield case(["toptable", "-x", "!q!d=2", "-y", "g", "-v", "ct"],
               '{"g":"a","bb":[0,5],"ct":2}\n{"g":"b","bb":{"q":1},"ct":1}\n',
               "review fifteen incompatible pivot")
    yield case(["collate", "-A", 'v=min("t") || max("t")'], setup_data,
               "review fifteen alternate constructor")

    for i, code in enumerate([
        '0 || avg("t")', 'do { min("t") }', 'percmap([10,50+40],"t")',
        'my @p=(20,50); percmap(\\@p,"t")', 'concat(ucfirst("hi"),"g")',
        'perc(2 << 4,"t")', 'sum("x" . 1)', 'sum(substr("t1",0,1))',
    ]):
        yield case(["collate", "-k", "g", "-A", "v=" + code], setup_data,
                   f"review sixteen expression {i}")
    yield case(["collate", "-K", "p=$n=1; snip(<<n|substr({{g}},0,$n)>>)", "-a", "ct"],
               setup_data, "review sixteen snip key")
    yield case(["collate", "-a", "v=cov,x,y"], '{"x":7,"y":-12}\n{"x":31,"y":-11}\n',
               "review sixteen fractional covariance")
    yield Case("review replay review sixteen negative compact offset",
               ["normalizetime", "-k", "t", "-n", "60"],
               b'{"t":"20210709T101112-0530"}\n', reference="date-error")
    for i, args in enumerate([
        ["grep","-vA1","{{a}}==3"], ["grep","-vB","1","{{a}}==3"],
        ["topn","-n2"], ["sort","-ka=n"], ["totable","--KEY","a,b"],
        ["toprettyprint","--n","2","-k","a"], ["toprettyprint","--n=1"],
        ["collate","-A","x=concat(\"/\", <<{{s}} . 'q\\\\n'>>)"],
        ["collate","-A","x=subset_agg(<<{{a}} >> 1>>,ct())"],
    ]):
        yield case(args, pair, f"review sixteen option or inline {i}")
    for i, expr in enumerate([
        'percmap(["50"],"t")', "percmap(['10',90],\"t\")",
        'percmap([qw(10 90)],"t")', 'my @p=("25","75"); percmap(\\@p,"t")',
        '[ct(),sum("t")]->[1]', '+{q=>sum("t")}->{q}',
    ]):
        yield case(["collate", "-k", "g", "-A", "v=" + expr], setup_data,
                   f"review sixteen constructor {i}")
    for i, (op, code) in enumerate([
        ("xform", 'system("/bin/echo sys $line"); 1'),
        ("grep", 'system("/bin/echo checking"); {{a}}>1'),
        ("xform", 'system(q(/bin/echo "{}")); {{q}}=1'),
        ("xform", r'open my $p, "|-", "/bin/cat"; print $p "p$line\n"; close $p; 1'),
        ("eval", r'syswrite(STDOUT,"sw\n"); {{a}}'),
    ]):
        yield case([op, code], pair, f"review sixteen child stdout {i}")

    for i, expr in enumerate([
        'percmap(["10"," 40","1e1",-25],"t")',
        'sub { sum($_[0]) }->("t")',
        'mr_agg(<<system("/bin/echo mapped"); {{t}}>>,<<$a+$b>>)',
    ]):
        yield case(["collate", "-k", "g", "-A", "v=" + expr], setup_data,
                   f"review seventeen aggregate {i}")
    for i, code in enumerate([
        '{{h}}=`/usr/bin/head -c 5` if $line==1',
        'system("/bin/cat >/dev/null"); {{k}}=1',
        'close STDOUT; {{a}}=1',
    ]):
        yield case(["xform", code], pair, f"review seventeen descriptors {i}")
    yield case(["chain", "recs-xform", 'system("/bin/echo stage"); {{q}}=1', "|",
                "recs-grep", 'system(q(echo "{}")); {{a}}>1'], pair,
               "review seventeen chain side effects")
    yield case(["collate","-1","--key","g","--list-agg"], "",
               "review seventeen late registry listing")
    for i, expr in enumerate(['sum(snip("{{t}}"))', "sum(snip('{{t}}'))"]):
        yield case(["collate","-A","v="+expr], setup_data,
                   f"review seventeen interpolation {i}")
    for i, expr in enumerate(['int({{x}})', '{{x}} % 7', '7 % {{x}}']):
        yield case(["eval",expr], '{"x":"NaN"}\n{"x":"Inf"}\n{"x":"-Inf"}\n',
                   f"review seventeen nonfinite {i}")
    for i, code in enumerate([
        r'$s += {{a}}; END { print "total $s\n" }',
        r'$,=","; print 1,2; print "\n"; {{z}}=1',
        r'$\="!"; print "hello"; {{z}}=1',
        r'select STDERR; print "diagnostic\n"; {{z}}=1',
        r'open(STDIN,"<","/dev/null"); {{n}}=`/usr/bin/wc -c`+0',
    ]):
        yield case(["xform",code], pair, f"review seventeen handle {i}")
    yield case(["collate","-A",'v=my $mk=sub { max(shift) }; $mk->("t")'],
               setup_data, "review seventeen anonymous constructor")
    yield case(["collate", "-k", "k", "-a", "max,v", "-a", "min,v", "-a", "recformax,v"],
               '{"k":"a","v":"nan"}\n{"k":"a","v":3}\n{"k":"b","v":3}\n{"k":"b","v":"nan"}\n',
               "review seventeen unordered record selection")
    yield case(["collate", "-A", 'p=percmap(["10 20","90"],"t")'], setup_data,
               "review seventeen percentile warning")
    for i, code in enumerate([
        'sub slot { "user" } {{z}}=slot(); {{x}}={{a}}+1',
        'sub read_request { 9 } sub send_result { 8 } {{z}}=read_request()+send_result()',
        'END { $? = 3 } {{x}}=1', 'close STDIN; {{c}}=1',
        '{{n}}=$.; {{f}}=$ARGV; {{last}}=1 if eof', '{{next}}=<>; 1',
        '{{x}}=eof() ? "end" : "more"', 'binmode(STDIN); {{last}}=eof(STDIN)?1:0',
        r'{{v}}=`/usr/bin/printf "\\303\\251"`',
    ]):
        yield case(["xform",code], pair, f"review eighteen input or namespace {i}")
    yield case(["chain","recs-grep",'print qq({"a":50}\n); {{a}}>0',"|","/bin/cat","|",
                "recs-collate","-a","sum,a"], pair, "review eighteen direct shell output")
    for i, code in enumerate([
        'sub push_record { "custom" } {{z}}=push_record()',
        '{{chars}}=read(STDIN,my $b,4); {{prefix}}=$b', '{{char}}=getc STDIN',
    ]):
        yield case(["xform", code], pair, f"review nineteen handles and helpers {i}")
    yield case(["chain","recs-xform","END { $?=5 }","|","recs-sort","-k","a"],
               pair, "review nineteen END in chain")
    for code in ['{{left}}=scalar(@ARGV)', '{{idx}}=$.; close ARGV if eof']:
        yield case(["xform",code,str(join_db),str(join_db)],"",
                   "review nineteen ARGV " + code)
    yield case(["xform","-MDigest::SHA=sha1_hex","{{hash}}=sha1_hex({{s}})"],
               '{"s":"café"}\n{"s":"日本"}\n', "review nineteen imported byte function")
    yield case(["xform",'{{x}}=("q{{n}}" / 2); {{y}}=("s{{n}}" / 2)'],
               '{"n":"nan"}\n{"n":"NAN"}\n', "review nineteen nonfinite coercion")
    for i, (args, text) in enumerate([
        (["fromcsv","-k","p,q/r,#0"],"a,b\na,b,c\n"),
        (["fromcsv","--quote",""],'a,"z"\r\nb,c\r\n'),
        (["fromcsv","--header","-fk","src/f"],"a,b\n1,2\n"),
        (["fromre","-fk","f","(.*)"],"two\n"),
        (["fromkv","-f","","-e",""],"ab 1\nEND\n"),
        (["fromkv","-f",""],"ab\ncd\nEND\n"),
    ]):
        yield case(args, text, f"review nineteen parsers {i}")
    for i, code in enumerate([
        'push_output(1, "abc", undef, [1,2], {x=>1})',
        'sub push_output { "mine" } {{z}}=push_output({{a}})',
        'sub push_input { "mine" } {{z}}=push_input({{a}})',
        'END { $? = 7 } {{z}}=length `/usr/bin/printf hello`',
    ]):
        yield case(["xform",code], pair, f"review nineteen scalar queue {i}")
    yield case(["delta","-k","q"], '{"a":1}\n\ufeff{"a":1}\n{"a":true,"b":null}\n',
               "review nineteen inner byte order mark")
    for i, code in enumerate([
        'unpack("H*",{{s}})', 'unpack("%32C*",{{s}})',
        'my $n=""; open my $f,">",\\$n; print $f "é-",{{s}}; close $f; $n',
        'open my $f,">","/dev/null"; my $n=syswrite($f,"é"); close $f; $n',
    ]):
        yield case(["eval",code], '{"s":"Zürich"}\n{"s":"plain"}\n',
                   f"review twenty byte literals {i}")
    for i, (args, text) in enumerate([
        (["fromcsv", "--escape", "\\","--delim","\t"], '"a" \tb\nc\td\n'),
        (["fromcsv", "--strict", "--quote", ""], '"un"x"\n"c\\d"'),
        (["fromsplit", "-d", "("], "a\n"),
        (["fromsplit", "-d", "("], ""),
    ]):
        yield case(args, text, f"review twenty parser {i}")
    for i, args in enumerate([
        ["eval", "--chomp", 'pack("C*",137,80,255)'],
        ["eval", r'"\xff\xfe"'],
        ["xform", 'binmode STDOUT; print pack("C*",137,80,255,10)'],
        ["xform", 'END { binmode STDOUT; print pack("C*",128,255) } 1'],
    ]):
        yield case(args, pair, f"review twenty byte output {i}")
    for i, code in enumerate([
        'my $q=`/usr/bin/printf hi`; {{s}}=~/ö/',
        '# open file\n{{s}}=~/ö/',
    ]):
        yield case(["grep",code], '{"s":"Köln"}\n{"s":"Bonn"}\n', f"review twenty literal match {i}")
    for i, code in enumerate([
        'my $b=pack("C",1); {{k}}=$r->{"é"}',
        'my $b=pack("C",1); {{k}}={{é}}',
        'my $b=pack("C",1); $r->{"é"}=3',
        'my $b=pack("C",1); {{k}}=$r->{ {{index}} }',
        'my $b=pack("C",1); {{k}}=$r->{obj}{"é"}',
        'my $b=pack("C",1); {{日本}}=1',
        'my $b=pack("C",1); {{k}}=$r->{"日本"}',
        'my $b=pack("C",1); {{k}}=$prev->{"é"} if $prev; $prev=$r',
    ]):
        yield case(["xform", code], '{"é":"Zürich","日本":5,"index":"é","obj":{"é":9}}\n' * 2,
                   f"review twenty one UTF-8 keys {i}")
    # The isolated worker has no PERL5LIB. Test the optional URI module
    # only where the system interpreter can load it in that environment.
    if (perl := shutil.which("perl")) and subprocess.run(
        [perl, "-MURI::Escape", "-e", "1"], env={}, capture_output=True
    ).returncode == 0:
        yield case(["xform", "-MURI::Escape", "{{u}}=uri_escape({{s}}); {{v}}=uri_unescape({{u}})"],
                   '{"s":"Málaga"}\n{"s":"Łódź"}\n', "review twenty one URI octets")
    yield case(["xform", r'''({{b}}//"")=~/(ok)/; {{g}}="$&|$`|$'"; {{match}}=$1'''],
               '{"b":"no"}\n{"b":"_ok_"}\n{"b":null}\n', "review twenty one match variables")
    for i, code in enumerate([
        'my $m=5; mr_agg(<<m|{{pts}}*$m>>, <<$a+$b>>)',
        'my $m=5; mr_agg(<<{{pts}}>>, <<$a+$b>>, <<m|$a*$m>>)',
        'my $m=5; mr_agg(<<m|{{pts}}*$m>>, <<$a+$b>>, <<m|$a/$m>>)',
        'my $m=5; ii_agg(<<m|$m>>, <<m|$a+$m>>, <<m|$a.":".$m>>)',
        'my ($k,$v)=(2,3); mr_agg(<<k,v|{{pts}}*$k+$v>>, <<$a+$b>>)',
        'my @scale=(3,2); ii_agg(<<scale|$scale[0]>>, <<scale|$a+$scale[1]>>)',
        'my $m=2; for_field(qr/^(pts|fee)$/, <<m|sum(val(sub { $_[0]{$f}*$m }))>>)',
        '$m=2; for_field(qr/^p/, <<m|sum(val(sub { $_[0]{$f}*$m }))>>)',
        'my ($m,$n)=(2,1); for_field(qr/^p/, <<m,n|my $z=$m+$n; sum(val(sub { $_[0]{$f}*$z }))>>)',
    ]):
        yield case(["collate", "-A", "r="+code],
                   '{"pts":3,"fee":2}\n{"pts":8,"fee":5}\n{"pts":-1,"fee":7}\n',
                   f"review twenty five captures {i}")
    for i, code in enumerate(['my $w=2; window($w)', 'window(1+1)', 'window("2")']):
        yield case(["collate", "--dlclumper", code, "-a", "sum,x"],
                   '{"x":1}\n{"x":2}\n{"x":4}\n', f"review twenty five window {i}")
    for i, code in enumerate([
        '{{d}}=[map { decode("UTF-8",$_) } split / /,encode("UTF-8",{{w}})]',
        '{{d}}=join ",",map { decode("UTF-8",$_) } split / /,encode("UTF-8",{{w}})',
        '{{d}}=decode("UTF-8",join("",encode("UTF-8",{{w}}),"!"))',
        '{{d}}=[map { decode_utf8($_) } sort map { encode_utf8($_) } {{w}},"é"]',
        'my $b={{w}}; utf8::encode($b); $b="<$b>"; utf8::decode($b); {{d}}=$b',
    ]):
        yield case(["xform", "-MEncode", code], '{"w":"naïve café"}\n{"w":"日本語"}\n{"w":"plain"}\n',
                   f"review twenty five processed octets {i}")
    for i, code in enumerate([
        'concat(type_scalar("-"),tag)', 'uconcat(type_scalar("/"),tag)',
        'perc(type_scalar(50),pts)', 'percmap(type_scalar("50 90"),pts)',
        'my $m=2; subset_agg(<<m|{{fee}}>$m>>,mr_agg(<<m|$m>>,<<$a+$b>>))',
        '$m=2; subset_agg(<<1>>,sum(<<m|{{pts}}*$m>>))',
        'my $m=2; for_field(qr/^p/,qr/^f/,<<m|sum(val(sub { $_[0]{$f1}*$_[0]{$f2}*$m }))>>)',
        'my $d=","; for_field(qr/^p/,<<d|uconcat($d,$f)>>)',
        'my $p=50; for_field(qr/^p/,<<p|perc($p,$f)>>)',
        'array(y)', 'array("y")', 'cov(pts,y)',
        'subset_agg(<<{{pts}}>3>>,recs())',
        'subset_agg(<<{{flag}}=1;1>>,recs())',
    ]):
        yield case(["collate", "-A", "r="+code],
                   '{"pts":3,"fee":2,"tag":"a","y":2}\n{"pts":"8","fee":5,"tag":"b","y":7}\n',
                   f"review twenty five typed inputs {i}")
    yield case(["decollate", "--dldeaggregator", '$d="-"; _split(<<d|join $d,{{a}},{{b}}>>,qr/-/,"part")'],
               '{"a":"q","b":"z"}\n', "review twenty five split capture")
    for i, code in enumerate([
        'our $g=5; sum(<<g|{{qty}}+$g>>)',
        'my $a=7; ii_agg(<<0>>, <<a|$a+{{qty}}>>)',
        'my $c=2; my $x=sub { my $q=shift; mr_agg(<<c|{{qty}}+$c>>,<<$a>$b?$a:$b>>) }; $x->(1)',
        'my $c=3; my $x=sub { ii_agg(<<0>>,<<c|$a+{{qty}}*$c>>,<<$a+1>>) }; $x->()',
        'my $k=3; percmap([50,$k*30],<<k|{{qty}}*$k>>)',
        'my $q="crew"; concat(type_scalar("tip"),$q)',
        'my $m=2; my $d=join(",",qw(a b)); concat($d,<<m|{{qty}}*$m>>)',
    ]):
        yield case(["collate", "-A", "r="+code],
                   '{"qty":4,"crew":"n"}\n{"qty":9,"crew":"s"}\n{"qty":-2,"crew":"n"}\n',
                   f"review twenty six computed calls {i}")
    for i, code in enumerate(["window(type_scalar(2))","window(sqrt(4))","my $w=3; window($w-1)"]):
        yield case(["collate", "--dlclumper", code, "-A", 'r=concat(",",n)'],
                   '{"n":3}\n{"n":1}\n{"n":4}\n', f"review twenty six window {i}")
    for i, code in enumerate([
        'our ($m,$n)=(2,3); sum(<<m,n|{{pts}}*$m+$n>>)',
        'our $m=2; ii_agg(<<0>>,<<m|$a+{{pts}}*$m>>)',
        'our $m=2; for_field(qr/^p/,<<m|sum(val(sub { $_[0]{$f}*$m }))>>)',
        'local $m=2; sum(<<m|{{pts}}*$m>>)',
        'my $a=100; sum(<<a|{{pts}}+$a>>)',
        'my $b=3; mr_agg(<<{{pts}}>>, <<b|$a+$b>>)',
        'my $m=2; my $z=sum(<<m|{{pts}}*$m>>); $m=100; $z',
        'my $m=2; { my $m=3; sum(<<m|{{pts}}*$m>>) }',
        r'sum(<<{{gate}}=~/^\\w\\d+$/ ? 1:0>>)',
        r'subset_agg(<<{{gate}}=~/\\d/>>, ct())',
        r'for_field(qr/^p/,<<concat("\\t",$f)>>)',
        r"sum(snip('{{gate}}=~/\\d/ ? 1:0'))",
        r'xform(uarray(gate),<<join "\\>", @$r>>)',
        'percmap([100/2, 75],<<{{pts}}*2>>)',
    ]):
        yield case(["collate", "-A", "r="+code],
                   '{"gate":"n1","pts":20}\n{"gate":"s22","pts":5}\n{"gate":"w","pts":3}\n',
                   f"review twenty six bindings {i}")
    yield case(["collate", "-K", r'g=<<{{gate}}=~/(\\d+)/ ? $1 : 0>>', "-a", "ct"],
               '{"gate":"n1"}\n{"gate":"s22"}\n', "review twenty six key escaping")
    yield case(["decollate","--dldeaggregator",r'unarray(<<[split /\\s+/, {{l}}]>>,"v")'],
               '{"l":"a b"}\n', "review twenty six deaggregator escaping")
    for i, code in enumerate([
        'my ($a,$b)=(3,4); sum(<<a,b|{{n}}*$a-$b>>)',
        'my $a=2; my $b=3; sum(<<a,b|{{n}}*$a+$b>>)',
        'our ($a,$b)=(2,3); sum(<<a,b|{{n}}*$a+$b>>)',
        '($a,$b)=(2,3); sum(<<a,b|{{n}}*$a+$b>>)',
        'my ($b,$c)=(2,3); sum(<<b,c|{{n}}*$b+$c>>)',
        'my $a=2; mr_agg(<<a|{{n}}*$a>>,<<$a+$b>>)',
        'my $b=3; mr_agg(<<b|{{n}}*$b>>,<<$a+$b>>)',
        'my $a=2; mr_agg(<<{{n}}>>,<<$a+$b>>,<<$a*10>>)',
        'my $b=2; ii_agg(<<0>>,<<b|$a+{{n}}*$b>>)',
        'my $b=2; mr_agg(<<{{n}}>>,<<$a+$b>>,<<b|$a*$b>>)',
        r"""for_field(qr/^n$/,'xform(sum($f),"\$r*2")')""",
    ]):
        yield case(["collate", "-A", "r="+code], '{"n":3}\n{"n":5}\n{"n":1}\n',
                   f"review twenty seven operand bindings {i}")
    for i, code in enumerate([
        *(f'my ${key}=4; sum(<<{key}|{{{{n}}}}*${key}>>)'
          for key in ("code", "line", "args", "filename", "A", "B", "init", "mode")),
        'my $code=4; ii_agg(<<0>>,<<code|$a+$code>>)',
        'my $agg; foreach my $w (1..3) { $agg=sum(<<w|{{n}}*$w>>) } $agg',
        'my $x; if(1) { my $w=2; $x=sum(<<w|{{n}}*$w>>) } $x',
        'my $i=0; my $s; while($i<2){ $i++; $s=sum(<<i|{{n}}*$i>>) } $s',
        'BEGIN { $w=3 } sum(<<w|{{n}}*$w>>)',
        'for_field(qr/^n/,<<xform(sum($f),snip(q($r*2)))>>)',
        'for_field(qr/^n/,<<subset_agg(snip(q({{g}}==1)),sum($f))>>)',
        "for_field(qr/^n/,'xform(max($f),q($r+1))')",
        "for_field(qr/^n/,'ii_agg(q(0),q($a+1))')",
        "xform(sum('n'),snip(q($r*2)))",
        'for_field(qr/^n/,sub { 1 })',
        'for_field(qr/^z/,sub { 1 })',
        'my $q=2**60; concat("|",<<q|$q>>)',
        'my $q=2**60; array(<<q|$q>>)',
        'concat("|",<<2**60+{{n}}>>)',
    ]):
        yield case(["collate", "-A", "r="+code], '{"n":3,"g":1}\n{"n":5,"g":2}\n{"n":1,"g":1}\n',
                   f"review twenty seven setup scope {i}")
    yield case(["decollate", "-D", 'my ($a,$b)=("-",1); _split(<<a,b|{{k}}.$a.$b>>,$a,"v")'],
               '{"k":"p-q"}\n', "review twenty seven captured delimiter")
    for i, code in enumerate([
        'sum(snip(q({{ta}}*2)))',
        'sum(snip(q(2)))',
        'sum(snip(q{2}))',
        'sum(snip("2"))',
        'for_field(qr/^t/,<<sum(snip(q(2)))>>)',
        'for_field(qr/^t/,<<sum(snip(q({{ta}}*2)))>>)',
        "for_field(qr/^t/,'sum(snip(q({{ta}}*2)))')",
        "for_field(qr/^t/,'concat(q(/),snip(q({{u}})))')",
        "for_field(qr/^t/,'xform(sum($f),q{$r*2})')",
        'for_field(qr/^t/,q(xform(sum($f),q($r*2))))',
        'for_field(qr/^t/,q(sum($f)))',
        'for_field(qr/^t/,q{sum($f)})',
        'my $x=2; for_field(qr/^t/,"xform(sum(\\$f),q(\\$r*$x))")',
        'my $x=2; for_field(qr/^t/,<<x|xform(sum($f),snip(q($r*2)))>>)',
        'my $code=2; sum(<<code|{{ta}}*$code>>)',
        'my $code=2; my $g=4; mr_agg(<<code|{{ta}}*$code>>,<<g|$a+$b+$g>>)',
        'my $s; for my $i (1,2) {$s=mr_agg(<<i|{{ta}}*$i>>,<<$a+$b>>)} $s',
        'my $s; for my $a (1,2) {$s=mr_agg(<<a|{{ta}}*$a>>,<<$a+$b>>)} $s',
        'my $x=3; xform(sum("ta"),<<x|$r*$x>>)',
        'my $code=4; xform(sum("ta"),<<code|$r*$code>>)',
        'sum(snip(q/3/))',
        'my $rate=5; sum(snip("{{ta}}*$rate"))',
        'my $rate=5; sum(snip(q({{ta}}*$rate)))',
        'my $code=5; sum(snip(q({{ta}}+$code)))',
        'my $factor=3; xform(sum("ta"),snip("\\$r*$factor"))',
        'my $rate=2; for_field(qr/^t/,<<rate|xform(sum($f),snip("\\$r*$rate"))>>)',
        'my $x=2; sum(<<{{ta}}+$x>>)',
        'my $x=2; concat(",",<<{{ta}}+$x>>)',
    ]):
        yield case(["collate", "-A", "r="+code],
                   '{"ta":3,"tb":1,"u":"OK"}\n{"ta":2,"tb":4,"u":"no"}\n',
                   f"review twenty seven computed bindings {i}")
    for i, code in enumerate([
        'my $s; unless(0){my $t=2; $s=xform(sum("tb"),<<t|$r**$t>>)} $s',
        'my $s; for my $t (2,3){$s=xform(sum("tb"),<<t|$r*$t>>)} $s',
        'my $s; if(1){my $t=3; $s=subset_agg(<<t|{{tb}}>$t>>,ct())} $s',
        'my $s; if(1){my $t=3; $s=xform(subset_agg(<<t|{{tb}}>$t>>,ct()),<<t|$t*$r>>)} $s',
        'my $s; if(1){my $t=3; $s=subset_agg(<<t|{{tb}}>$t>>,xform(array("tb"),<<scalar @$r>>))} $s',
        'my $s; if(1){my $t=3; $s=xform(mr_agg(<<t|{{tb}}+$t>>,<<$a+$b>>),<<$r*3>>)} $s',
        'my $s; if(1){my $t=3; $s=xform(ii_agg(<<t|$t>>,<<$a+{{tb}}>>),<<$r*3>>)} $s',
        'my $s; if(1){my $t=3; $s=xform(array("tb"),<<t|$r->[0]+$t>>)} $s',
        'my $s; if(1){my $t=3; $s=xform(sum(<<t|$t*{{tb}}>>),<<t|$r+$t>>)} $s',
    ]):
        yield case(["collate", "-A", "r="+code], '{"tb":4}\n{"tb":7}\n{"tb":2}\n',
                   f"review twenty eight nested callbacks {i}")
    for i, code in enumerate([
        'my $t=2; # comment\nsum("tb")',
        'no strict; $t=2; sum(<<t|{{tb}}*$t>>)',
        'my $t=2; my $q=q(a}b); sum(<<t|{{tb}}*$t>>)',
        '# comment {\nmy $t=2; # more }\nsum(<<t|{{tb}}*$t>>)',
        'my $s; OUTER: for my $t (1..5){$s=sum(<<t|{{tb}}*$t>>); last OUTER if $t==2} $s',
        'my $x=2; ($x>1) ? sum(<<x|$x*{{tb}}>>) : ct()',
        'my $x=2; ($x>1) ? ii_agg(<<x|$x>>,<<$a+{{tb}}>>) : for_field(qr/^t/,<<x|sum($f)>>)',
        'my $x=2; ($x>1) ? for_field(qr/^t/,<<x|xform(sum($f),snip(q($r+1)))>>) : ct()',
        'my $x=2; ($x>1) ? for_field(qr/^t/,<<x|perc($x*25,$f)>>) : ct()',
        'my $x=3; my $mk=sub { my $n=shift; return xform(min(<<x,n|{{ta}}*$x+$n>>),<<x|$r+$x>>) }; $mk->(7)',
        'my $x=2; ($x>1) ? xform(sum(<<x|{{tb}}*$x>>),<<x|$r+$x>>) : ct()',
        'sum()', 'min()', 'type_agg("ct")', 'type_agg(3)', 'type_agg(ct())',
        'type_agg(sum("tb"))', 'type_agg(sum())', 'xform(sum(),<<$r>>)',
    ]):
        yield case(["collate", "-A", "r="+code], '{"ta":10,"tb":4}\n{"ta":20,"tb":7}\n',
                   f"review twenty eight aggregate plans {i}")
    for option in ["--no-bucket", "--incremental"]:
        yield case(["collate", option, "-A", "r=for_field(qr/^t/,<<sum($f)>>)"],
                   '{"tb":4}\n{"tb":7}\n', f"review twenty eight finalizer {option}")
    for i, spec in enumerate([
        'my $t=2; # divisor\n<<t|{{tb}}%$t>>',
        'my $t=2; 1 ? <<t|{{tb}}%$t>> : <<1>>',
        'no strict; my $t=2; <<t|{{tb}}%$t>>',
        '# divisor\nmy $t=2; <<t|{{tb}}%$t>>',
    ]):
        yield case(["collate", "-a", "ct", "-K", "q="+spec],
                   '{"tb":4}\n{"tb":7}\n{"tb":2}\n', f"review twenty eight computed key {i}")
    for i, spec in enumerate(['concat(",")', 'uconcat("tb")', 'perc(50)', 'percmap([50])',
                               'cov("x")', 'corr("x")', 'linreg("x")', 'vk("x")']):
        yield case(["collate", "-A", "r="+spec], '{"x":1}\n', f"review twenty eight missing operand {i}")
    yield case(["collate", "--ii-agg", "n", "7", "$a+1", "$a"], "", "review twenty eight empty inject")
    for i, spec in enumerate([
        'subset_agg(<<0>>,ii_agg(<<5>>,<<$a+1>>))',
        'subset_agg(<<0>>,ii_agg(<<[]>>,<<[@$a,1]>>,<<scalar @$a>>))',
        'my $t=5; subset_agg(<<{{tb}}>5>>,ii_agg(<<t|[$t]>>,<<[@$a,{{tb}}]>>,<<join "-",@$a>>))',
        'my $t=5; subset_agg(<<{{tb}}>5>>,ii_agg(<<t|$t>>,<<$a+1>>,<<$a*2>>))',
    ]):
        for flag in ([], ["--incremental"]):
            yield case(["collate", *flag, "-A", "r="+spec], '{"tb":2}\n{"tb":4}\n{"tb":7}\n',
                       f"review twenty eight empty subset {i} {bool(flag)}")
    yield case(["toptable", "-x", "x", "-y", "y", "-v", "v"],
               '{"x":2,"y":"foo","v":1}\n{"x":true,"y":true,"v":2}\n{"x":false,"y":false,"v":3}\n',
               "review twenty eight boolean after nonzero label")
    for i, data in enumerate(['"a"', 'x,"a""b"', '"a\nb"', 'x,"a\nb"',
                              '"a""', 'x,"a""b","z"', '"a""b","a""b","a""b"']):
        for mode in ([], ["--strict"]):
            yield case(["fromcsv", *mode], data,
                       f"review twenty eight CSV at EOF {i} {bool(mode)}")
    for i, code in enumerate([
        'sum("a"); # end', 'sum("a"); #', 'my $v=1; sum("a"); # end',
        'my $v=2; sum(<<v|$v*{{a}}>>); # end', 'sum("a") # end',
        'sub dbl { $_[0]*2 } sum(<<dbl({{a}})>>)',
        '$v=100; sum(<<$v + {{a}}>>)', 'sum(<<++$v>>)',
        'my $v=100; sum(<<++$v>>)', 'my $v=2; sum(<<v|++$v>>)',
        'my $s=2; sum(<<s|$s++>>)', 'my $a=1; sum(<<a|$a++>>)',
        'sum(<<$x + >>)', 'subset_agg(<<0>>, sum(<<$x + >>))',
        'my $v=3; subset_agg(<<0>>,sum(<<v|$v + >>))',
        'subset_agg(<<0>>,ii_agg(<<{}>>,<<$a->{{{z}}}++; $a>>,<<scalar keys %$a>>))',
        'my %code=(foo=>1); sum(<<code|$code{{{s}}}>>)',
        'my $t={foo=>5}; sum(<<t|$t->{{{s}}}>>)',
    ]):
        yield case(["collate", "-A", "r="+code], pair, f"review twenty nine callback scope {i}")
    for i, vals in enumerate([[0.5], [0.5, 2.5], [1.5, 1.5], [2, 4], [2.0], [0.5, -0.5]]):
        yield case(["collate", "-a", "var,x", "-A", "r=var(<<{{x}}>>)"],
                   "".join(json.dumps({"x": v})+"\n" for v in vals), f"review twenty nine fractional variance {i}")
    yield case(["fromjsonarray", str(array_file), str(array_file), "--fk", "src"], "",
               "review twenty nine post-file switch")
    for i, code in enumerate([
        'my $k=7; my $g=xform(_first("a"),<<k|"$r:$k">>); $g',
        'my $k=7; _xform(_subset_agg(<<1>>,_first(<<k|{{a}}-$k>>)),<<k|"$r:$k">>)',
        'my $k=7; my $g=_sum(<<k|{{a}}-$k>>); $g',
        'my $k=7; for_field(qr/^a/,<<k|_sum($f)>>)',
    ]):
        yield case(["collate", "-A", "r="+code], pair, f"review twenty nine registry alias {i}")
    for i, source in enumerate(['{}\n', '{"h":{}}\n', '{"h":{"x":3}}\n{}\n', '{"h":3}\n']):
        for key in ("h/x", "absent", "p/q/r"):
            yield case(["xform", '{{got}}=$r->has_key_spec("'+key+'")?1:0'], source,
                       f"review thirty one throwing lookup {i} {key}")
    for i, steps in enumerate([
        ["recs-xform", '{{o}}=App::RecordStream::Record->new({v=>{{a}}})'],
        ["recs-xform", '{{o}}=App::RecordStream::Record->new({v=>{{a}}}); push_output($r)'],
        ["recs-collate", "-a", "o=firstrec", "|", "recs-xform", '{{note}}=1'],
        ["recs-collate", "-a", "o=firstrec", "|", "recs-grep", '$r->get("o")'],
        ["recs-stream2table", "--field", "g"],
    ]):
        yield case(["chain", *steps, "|", "recs-xform", '{{t}}=ref {{o}}; {{o}}->rename("v","x")'],
                   '{"g":"o","v":4,"a":5}\n', f"review thirty two record classes {i}")
    for i, steps in enumerate([
        ["recs-xform", "$main::sum+={{n}}", "|", "recs-collate", "-a", "ct", "|",
         "recs-xform", "{{mean}}=$main::sum/{{ct}}"],
        ["recs-xform", "$Foo::T+={{n}}", "|", "recs-grep", "$Foo::T>5"],
        ["recs-xform", "sub main::twice { 2*shift } 1", "|", "recs-xform", "{{x}}=main::twice({{n}})"],
        ["recs-xform", "$main::m={{n}}", "|", "recs-sort", "-k", "n=n", "|", "recs-xform", "{{u}}=$main::m"],
        ["recs-xform", "{{t}}=$main::T", "|", "recs-xform", "$main::T.={{g}}"],
        ["recs-xform", "$main::x{$r->{g}}++", "|", "recs-xform", "{{c}}=scalar keys %main::x"],
        ["recs-xform", "-B", "1", "{{p}}=$B->[0]", "|", "recs-eval", 'ref({{p}})." ".({{p}} ? {{p}}->get("n") : "")'],
        ["recs-xform", "-A", "1", "{{p}}=$A->[0]", "|", "recs-xform", '{{q}}={{p}}->get("n") if {{p}}'],
    ]):
        yield case(["chain", *steps], '{"g":"u","n":3}\n{"g":"v","n":8}\n{"g":"u","n":5}\n',
                   f"review thirty two shared interpreter {i}")
    for i, steps in enumerate([
        ["recs-xform", "$main::x+={{n}}", "|", "recs-collate", "-k", "g", "--dla", "m=sum(snip(<<$main::x>>))", "|", "recs-tocsv"],
        ["recs-collate", "-k", "g", "--mr-agg", "t", "$main::q+={{n}}", "$a+$b", "$a", "|", "recs-xform", "{{q}}=$main::q"],
        ["recs-xform", "$main::x+={{n}}", "|", "recs-substream", "-b", "$main::x>5"],
        ["recs-xform", "$main::x+={{n}}", "|", "recs-multiplex", "-k", "g", "recs-xform", "{{x}}=$main::x"],
        ["recs-multiplex", "-k", "g", "recs-xform", "$main::c++", "|", "recs-xform", "{{c}}=$main::c"],
    ]):
        yield case(["chain", *steps], '{"g":"u","n":3}\n{"g":"v","n":8}\n{"g":"u","n":5}\n',
                   f"review thirty three shared operation state {i}")
    for i, steps in enumerate([
        ["recs-xform", "{{o}}=qr/b/", "|", "recs-grep", "{{s}} =~ $r->{o}", "|", "recs-xform", "delete $r->{o}"],
        ["recs-xform", "{{o}}=qr/b/", "|", "recs-collate", "-k", "g", "-a", "last,o", "-a", "last,s",
         "|", "recs-xform", "{{m}}={{last_s}}=~{{last_o}}?1:0; delete $r->{last_o}"],
        ["recs-xform", '{{o}}=bless [{{n}}],"Pt"; sub Pt::x{$_[0][0]}', "|", "recs-sort", "-k", "n=n",
         "|", "recs-xform", "{{v}}={{o}}->x; delete $r->{o}"],
        ["recs-xform", "{{o}}=[sub{$_[0]*2}]", "|", "recs-xform", "{{v}}=$r->{o}[0]->({{n}}); delete $r->{o}"],
        ["recs-xform", r'{{o}}=\"txt"', "|", "recs-xform", "{{v}}=${$r->{o}}; delete $r->{o}"],
    ]):
        yield case(["chain", *steps], '{"s":"aa","n":8,"g":"x"}\n{"s":"bb","n":2,"g":"y"}\n{"s":"cc","n":6,"g":"x"}\n',
                   f"review thirty three live references {i}")
    yield case(["chain", "recs-xform", "delete {{b}}"], pair, "review thirty seven invalid chain snippet")
    yield case(["xform", "--bogus", "1"], pair, "review thirty seven unknown switch as expression")
    history = '{"n":1}\n{"n":2}\n{"n":3}\n{"n":4}\n'
    for i, args in enumerate([
        ["-B", "1", "{{before_val}}=$B->[0]"],
        ["-B", "1", "{{total}}=($B->[0]{total}||0)+{{n}}"],
        ["-B", "2", '{{keys}}=join ",",map{join "+",sort keys %$_}@$B'],
        ["-C", "1", '{{s}}=($B->[0]{s}||0)."/".scalar(@$A)'],
        ["-A", "2", "$A->[0]{from}={{n}} if @$A; $A->[1]{far}={{n}} if @$A>1"],
        ["-A", "1", "$A->[0]={a=>9} if @$A"],
        ['eval { die "oops\\n" }; {{caught}}=$@'],
    ]):
        yield case(["xform", *args], history, f"review thirty seven context and lookups {i}")
    shared = '{"g":"a","a":[1,2],"h":{"v":1}}\n{"g":"b","a":[3],"h":{"v":1}}\n{"g":"a","a":[4],"h":{"v":2}}\n'
    reference_db = tmp / "alias-db.jsonl"
    reference_db.write_text('{"g":"a","m":{"k":"x"}}\n{"g":"b","m":{"k":"x"}}\n')
    db_join = ["recs-join", "g", "g", str(reference_db)]
    for i, steps in enumerate([
        [*db_join, "|", "recs-collate", "-k", "m", "-a", "ct"],
        [*db_join, "|", "recs-topn", "-k", "m", "-n", "1"],
        [*db_join, "|", "recs-xform", "{{m/c}}++"],
        ["recs-decollate", "-d", "unarray,a,p", "|", "recs-collate", "-k", "h", "-a", "ct"],
        ["recs-xform", "$r=[{%$r},{%$r}]", "|", "recs-collate", "-k", "h", "-a", "ct"],
        ["recs-xform", "push_output($r,{%$r})", "|", "recs-collate", "-k", "a", "-a", "ct"],
        ["recs-xform", "{{m}}=$main::o||={x=>1}", "|", "recs-collate", "-k", "m", "-a", "ct"],
        ["recs-xform", "{{m}}=$main::o||=App::RecordStream::Record->new({x=>1})", "|", "recs-collate", "-k", "m", "-a", "ct"],
        ["recs-annotate", "-k", "g", "{{m}}={z=>$line}", "|", "recs-xform", "{{m/c}}++"],
        ["recs-annotate", "-k", "g", "{{m}}={z=>$line}", "|", "recs-collate", "-k", "m", "-a", "ct"],
        ["recs-collate", "-k", "g", "-a", "lastrec", "-a", "firstrec", "|", "recs-grep", "{{lastrec}} == {{firstrec}}"],
        ["recs-collate", "-k", "g", "--cube", "-a", "lastrec", "|", "recs-collate", "-k", "lastrec", "-a", "ct"],
        ["recs-generate", "--passthrough", "--keychain", "up", '"echo {}"', "|", "recs-grep", "{{n}}++ < 2"],
    ]):
        yield case(["chain", *steps], shared if i != 12 else history, f"review thirty seven shared containers {i}")
    yield case(["collate", "-k", r"a\/b", "-a", "records"], history, "review thirty seven literal group probe")
    yield case(["xform", "-A", "1", 'push_input({n=>9}) if {{n}}==2; {{nx}}=$A->[0]{n}'], history,
               "review thirty eight inserted after lookahead")
    yield case(["xform", "-B", "1", "--fk", "src", "{{prev}}=$B->[0]{src}", str(fk_data)], history,
               "review thirty eight buffered filename")
    edit = ["recs-xform", "-B", "1", "$B->[0]{next}={{n}} if @$B"]
    duplicate = ["recs-xform", "push_output($r,$r)", "|", "recs-xform", "{{n}}++"]
    collect = ["recs-xform", "our $S||=[]; push @$S,{{n}}; {{all}}=$S"]
    for i, steps in enumerate([
        [*edit, "|", "recs-sort", "-k", "n=n"],
        [*edit, "|", "recs-collate", "-a", "recs"],
        [*edit, "|", "recs-collate", "-a", "s=sum,next", "-a", "ct"],
        duplicate,
        [*duplicate, "|", "recs-sort", "-k", "n=n"],
        [*collect, "|", "recs-collate", "-a", "last,all", "-a", "first,all"],
        [*collect, "|", "recs-sort", "-k", "n=n"],
        [*collect, "|", "recs-totable", "-k", "n,all"],
        ["recs-xform", "$r=[$r,$r,$r]", "|", "recs-xform", "{{c}}=$line", "|", "recs-collate", "-a", "recs"],
        ["recs-sort", "-k", "n", "|", "recs-xform", "-B", "1", "{{b}}=$B->[0]", "|",
         "recs-xform", "{{b/n}}=0 if {{b}}", "|", "recs-sort", "-k", "n=n"],
    ]):
        yield case(["chain", *steps], history, f"review thirty eight late edits {i}")
    for i, steps in enumerate([
        [*db_join, "|", "recs-xform", "push @{$r->{m}{tags}},$line", "|", "recs-sort", "-k", "g"],
        ["recs-collate", "--no-bucket", "-k", "g", "-a", "firstrec", "-a", "ct", "|", "recs-xform", "{{firstrec/u}}++"],
        ["recs-collate", "-n", "2", "-k", "g", "-a", "lastrec", "-a", "recs", "|", "recs-xform", "{{lastrec/u}}=1"],
        ["recs-collate", "--cube", "-k", "g,h/v", "-a", "recs", "|", "recs-xform",
         "$_->{t}++ for @{{recs}}", "|", "recs-sort", "-k", "g,h/v"],
    ]):
        yield case(["chain", *steps], shared, f"review thirty eight aggregate aliases {i}")
    yield case(["xform", "-A", "2", 'push_input({n=>20},{n=>21}) if {{n}}==1; {{nx}}=[map {$_->{n}} @$A]'],
               history, "review thirty eight cap extra inserted lookahead")
    yield case(["xform", "--fk", "file", 'our $prev; {{p}}=$prev->{file} if $prev; $prev=$r', str(fk_data)],
               history, "review thirty eight annotation outside window")
    yield case(["fromcsv", "--delim"], history, "review thirty eight incomplete CSV option")
    yield case(["collate", "-a", "recs", "-A", 'x=uconcat(",",<<$r->{n}++>>)'], history,
               "review thirty eight aggregate mutation")
    yield case(["chain", "recs-generate", "--passthrough", 'echo "oops"', "|", "recs-collate", "-a", "recs"],
               history, "review thirty eight generate compile failure")
    for i, steps in enumerate([
        [*edit, "|", "recs-xform", "-A", "1", "{{s}}=1"],
        [*edit, "|", "recs-stream2table", "--field", "n"],
        ["recs-xform", "-B", "1", "$B->[0]{n}=0 if @$B", "|", "recs-delta", "-k", "n"],
        ["recs-xform", 'our @h; $_->{later}++ for @h; push @h,$r; {{later}}=0', "|", "recs-sort", "-k", "n=n"],
    ]):
        yield case(["chain", *steps], history, f"review thirty eight held rows {i}")
    for i, code in enumerate(["push @{$d->{m}{items}},$i->{a}[0]", "$d->{m}{hits}++; $d->{p}=$i->{a}[0]"]):
        yield case(["join", "--operation", code, "g", "g", str(reference_db)], shared,
                   f"review thirty eight join accumulates edits {i}")
    double_db = tmp / "double-db.jsonl"
    double_db.write_text('{"g":"a","z":1}\n{"g":"a","z":2}\n')
    yield case(["join", "--operation", "$i->{h}{v}++; $d->{n}=$i->{h}{v}", "g", "g", str(double_db)], shared,
               "review thirty eight shared input in join")
    series = '{"s":"p","n":1}\n{"s":"q","n":2}\n{"s":"p","n":3}\n{"s":"r","n":4}\n'
    for i, opts in enumerate([["-n", "1"], ["-n", "2"], ["--adjacent"]]):
        yield case(["collate", "-K", "k=<<{{s}}>>", *opts, "-a", "array,n"], series,
                   f"review thirty nine computed group limit {i}")
    yield case(["multiplex", "-K", "k=<<{{s}}>>", "--adjacent", "recs-collate", "-a", "array,n"], series,
               "review thirty nine computed multiplex limit")
    yield case(["collate", "-K", "k=<<$r->{q}={{n}}; {{s}}>>", "-a", "recs", "-n", "1"], series,
               "review thirty nine computed key writes")
    for i, steps in enumerate([
        ["recs-xform", "push_output($r,$r)", "|", "recs-xform", "{{c}}++", "|", "recs-grep", "1", "|", "recs-sort", "-k", "n=-n"],
        ["recs-xform", "push_output($r,$r)", "|", "recs-xform", "{{an/f}}++", "|", "recs-xform", "{{i/v}}+=1", "|", "recs-tojsonarray"],
        ["recs-xform", "our @k; push @k,$r; $k[0]{seen}=$line", "|", "recs-xform", "{{i/v}}+=1", "|", "recs-collate", "-c", "window,2", "-a", "recs"],
        ["recs-annotate", "-k", "s", "{{an}}={f=>{{n}}}", "|", "recs-xform", "{{an/f}}++", "|", "recs-xform", "{{i/v}}+=1", "|", "recs-totable"],
        [*edit, "|", "recs-toptable", "-x", "s", "-y", "n", "-v", "next"],
        [*edit, "|", "recs-toptable", "-x", "s", "-y", "n", "--recs"],
        [*edit, "|", "recs-topn", "-n", "2", "-k", "s", "|", "recs-toptable", "-x", "s", "-y", "n", "-v", "next"],
        [*edit, "|", "recs-grep", "-B", "1", "{{n}}==3"],
        [*edit, "|", "recs-grep", "-C", "1", "{{n}}==3"],
        [*edit, "|", "recs-collate", "--no-bucket", "-k", "s", "-a", "ct"],
        ["recs-xform", "push_output($r,$r,$r)", "|", "recs-grep", "{{n}}++ % 2", "|", "recs-totable"],
        ["recs-xform", 'our $sh//={c=>0}; {{sh}}=$sh; $sh->{c}++', "|", "recs-toptable", "-x", "s", "-v", "sh/c"],
        ["recs-xform", "{{n}}+=1", "|", "recs-toprettyprint", "--n", "2", "--aligned", "left"],
        ["recs-xform", "1", "|", "recs-tognuplot", "-k", "n", "--dump-to-screen"],
        [*edit, "|", "recs-tognuplot", "-k", "n,next", "--dump-to-screen"],
    ]):
        yield case(["chain", *steps], series, f"review thirty nine chain consumer {i}")
    yield case(["collate", "-k", "s", "-a", "recs", "--mr-agg", "t", "$r->{z}=1; {{n}}", "$a+$b", "$a"],
               series, "review thirty nine mapped record changes")
    yield case(["tohtml", "-k", "s,n", "--nh"], series, "review thirty nine unknown HTML switch")
    grouped = ''.join(json.dumps({"id": i, "k": k, "v": i*2}) + "\n" for i, k in enumerate("aabab", 1))
    touch = ["recs-xform", "-B", "1", "$B->[0]{nx}={{id}} if @$B"]
    annotation = ["recs-annotate", "-k", "k", "{{an}}={{id}}"]
    for i, steps in enumerate([
        ["recs-xform", "push_output($r,$r)", "|", *annotation],
        ["recs-xform", "-B", "1", "{{before_val}}=$B->[0]", "|", *annotation],
        [*annotation, "|", "recs-xform", '{{an}}.="+"'],
        [*touch, "|", "recs-normalizetime", "-k", "id", "-e", "-n", "3", "|", "recs-sort", "-k", "id=-n"],
        [*touch, "|", "recs-stream2table", "--field", "k", "|", "recs-collate", "-c", "window,2", "-a", "recs"],
        [*touch, "|", "recs-grep", "-C", "1", "{{id}}==3", "|", "recs-substream", "-b", "{{id}}==2", "-e", "{{id}}==5", "|", "recs-collate", "-a", "recs"],
        ["recs-xform", "push_output($r)", "|", *annotation, "|", "recs-xform", "{{w}}={{an}}*2"],
        [*touch, "|", *annotation],
        [*touch, "|", "recs-xform", "1", "|", "recs-annotate", "-k", "k", "{{an}}={{nx}}"],
        [*touch, "|", "recs-annotate", "-k", "k", "{{an}}={{nx}}", "|", "recs-sort", "-k", "id=-n"],
        [*annotation, "|", "recs-xform", "-B", "1", '$B->[0]{an}.="+" if @$B', "|", "recs-totable"],
        [*touch, "|", "recs-xform", "1", "|", "recs-collate", "-k", "k", "--no-bucket", "-a", "sum,nx"],
        [*touch, "|", "recs-grep", "-C", "1", "{{v}}==4", "|", "recs-collate", "-k", "k", "-n", "1", "-a", "recs"],
        ["recs-xform", "-B", "2", "$_->{w}+=1 for @$B", "|", "recs-delta", "-k", "id", "|", "recs-sort", "-k", "id=n"],
    ]):
        yield case(["chain", *steps], grouped, f"review forty edits through connected stages {i}")
    yield case(["collate", "-K", "group=k", "--adjacent", "-a", "array,id"], grouped,
               "review forty bare valuation name")
    for i, args in enumerate([
        ["recs-sort", "--bogus"],
        ["recs-sort", "-k", "id=-n", "ignored.json"],
        ["recs-sort", "-z", "-k", "id=-n"],
        ["recs-topn", "-n", "2", "--bad"],
    ]):
        yield case(["chain","recs-xform","1","|",*args],grouped,
                   f"review forty one connected file operands {i}")
    transient = ["recs-xform", "$last->{nx}={{id}} if $last; $last=$r"]
    for i, steps in enumerate([
        [*transient, "|", "recs-sort", "-k", "id=-n"],
        [*transient, "|", "recs-xform", "1", "|", "recs-sort", "-k", "id=-n"],
        [*transient, "|", "recs-grep", "-C", "1", "{{id}}==3", "|", "recs-sort", "-k", "id=-n"],
        [*transient, "|", "recs-delta", "-k", "id"],
        [*transient, "|", "recs-normalizetime", "-k", "v", "-e", "-n", "5", "|", "recs-collate", "-a", "recs"],
        ["recs-xform", "$r=[$r,$r]", "|", "recs-stream2table", "--field", "k", "|", "recs-collate", "-a", "recs"],
        [*touch, "|", *annotation, "|", "recs-tocsv", "-k", "id,k,nx,cnt,an"],
        [*annotation, "|", "recs-tocsv", "-k", "id,k,nx,an"],
        [*annotation, "|", "recs-totable", "-k", "id,n1,n2,an"],
        [*annotation, "|", "recs-sort", "-k", "id=n", "|", "recs-tocsv", "-k", "id,n1,n2,an"],
        [*annotation, "|", "recs-tohtml", "-k", "id,n1,an"],
        [*annotation, "|", "recs-toprettyprint", "-k", "id,n1,an"],
        [*annotation, "|", "recs-collate", "-k", "n1", "-a", "ct"],
        [*annotation, "|", "recs-topn", "-n", "1", "-k", "k,n1"],
        [*annotation, "|", "recs-delta", "-k", "id,n1"],
        ["recs-collate", "-c", "window,2", "-a", "recs", "|", "recs-xform", "{{recs/#0/s}}.=$line", "|", "recs-sort", "-k", "id=n"],
    ]):
        yield case(["chain", *steps], grouped, f"review forty one last reference {i}")
    for i, steps in enumerate([
        ["recs-xform", "-B", "1", "$B->[0]{nx}={{g}} if @$B", "|", "recs-flatten", "--key", "h", "|", "recs-xform", "-A", "1", "{{z}}=1"],
        ["recs-xform", "-B", "1", "$x={{h/v}}; $B->[0]{nx}=$x if @$B", "|", "recs-flatten", "--deep", "h"],
        ["recs-xform", "-B", "1", "$B->[0]{nx}={{h/v}} if @$B", "|", "recs-flatten", "--separator", ":", "--deep", "h"],
        ["recs-xform", "$h->{nx}={{h/v}} if $h; $h=$r->{h}"],
        ["recs-xform", "push @$list, {{h/v}} if $list; $list=$r->{a}"],
        ["recs-xform", "-B", "1", "$B->[0]{nx}={{h/v}} if @$B", "|", "recs-flatten", "--deep", "h"],
        ["recs-xform", "-B", "1", "$B->[0]{h}{nx}={{h/v}} if @$B", "|", "recs-flatten", "--deep", "h"],
        ["recs-xform", "-B", "1", "$B->[0]{h}{nx}={{h/v}} if @$B", "|", "recs-decollate", "-d", "unarray,a,el"],
    ]):
        yield case(["chain", *steps, "|", "recs-sort", "-k", "g"], shared,
                   f"review forty one retained nested record {i}")
    alternated = "".join(json.dumps(dict(k=k, n=n, host={"ip": n, "name": name}, v=n*3)) + "\n"
                         for n, (k, name) in enumerate(zip("xyxyx", ["wet", "dry", "dry", "wet", "dry"]), 1))
    flat = ["recs-flatten", "--deep", "host"]
    win = ["recs-collate", "-c", "window,2", "-a", "recs"]
    inc = ["recs-collate", "-k", "k", "--incremental", "-a", "recs"]
    alias = ["recs-xform", "{{copy}}={{host}}"]
    raw_hash = ["recs-xform", "$r={%$r}"]
    for i, steps in enumerate([
        ["recs-collate", "-a", "firstrec:lastrec", "|", "recs-xform", "1"],
        [*flat, "|", "recs-grep", "{{host}}"],
        [*flat, "|", "recs-eval", "{{host}}"],
        [*flat, "|", "recs-sort", "-k", "@host"],
        [*flat, "|", "recs-collate", "-a", "max,@host"],
        [*flat, "|", "recs-sort", "-k", "n=n", "|", "recs-xform", "{{x}}={{host}}"],
        [*flat, "|", "recs-xform", '{{host}}="updated"'],
        [*alias, "|", "recs-xform", "{{copy/ip}}+=1"],
        [*alias, "|", "recs-xform", "{{copy/ip}}=2"],
        [*alias, "|", "recs-xform", "{{host/ip}}={{host/ip}}+1", "|", "recs-grep", "{{copy/ip}}>2"],
        ["recs-xform", "push_output($r,$r)", "|", "recs-substream", "-b", "{{n}}++>2", "|", "recs-totable"],
        [*alias, "|", "recs-sort", "-k", "n=n", "|", "recs-xform", "{{copy/ip}}+=1"],
        [*alias, "|", "recs-collate", "-k", "k", "-a", "recs", "|", "recs-xform", "{{recs/#0/copy/ip}}+=1"],
        [*win, "|", "recs-xform", "{{recs/#1/mark}}=$line", "|", "recs-sort", "-k", "recs/#0/n=n"],
        [*win, "|", "recs-xform", "{{recs/#1/mark}}=1"],
        [*win, "|", "recs-annotate", "-k", "k", "{{recs/#1/mark}}=$line", "|", "recs-sort", "-k", "recs/#0/n=n"],
        ["recs-collate", "-c", "window,2", "-a", "array,host", "|", "recs-xform", "$r->{array_host}[1]{z}=$line; {{seen}}=$r->{array_host}[0]{z}"],
        [*inc, "|", "recs-xform", "$_->{inc}++ for @{{{recs}}}", "|", "recs-sort", "-k", "k"],
        [*inc, "|", "recs-xform", "shift @{{{recs}}}; {{len}}=@{{{recs}}}"],
        [*inc, "|", "recs-xform", "push @{{{recs}}},{n=>0}; {{len}}=@{{{recs}}}"],
        ["recs-collate", "--no-bucket", "-k", "k", "-a", "recs", "|", "recs-xform", "$_->{c}++ for @{{{recs}}}"],
        ["recs-xform", "--post-snippet", "$s->{last}=1; undef $s", "$s=$r", "|", "recs-sort", "-k", "n=n"],
        ["recs-grep", "$s->{next}={{n}} if $s; $s=$r;1", "|", "recs-xform", "push_output($r); push_output($p) if $p; $p=$r"],
        ["recs-xform", "push_output($r,$r)", "|", "recs-delta", "-k", "n", "|", "recs-sort", "-k", "v=n,n=n"],
        [*raw_hash, "|", "recs-sort", "-k", "n=n"],
        [*raw_hash, "|", "recs-collate", "-a", "sum,n"],
        [*raw_hash, "|", "recs-collate", "-a", "ct"],
        ["recs-xform", "$r=[{%$r}]", "|", "recs-sort", "-k", "n=n"],
        ["recs-sort", "--bogus", "|", "recs-xform", "1"],
        ["recs-xform", "1", "|", "recs-collate", "-a", "sum,v:ct,x"],
    ]):
        yield case(["chain", *steps], alternated, f"review forty two chain {i}")
    grouped = "".join(json.dumps(dict(k=k, n=str(n), id=i, host={"ip": n}, o={"t": "red"})) + "\n"
                      for i, (k, n) in enumerate(zip("xxxyxx", [16, 16, 18, 7, 21, 8])))
    original = ["recs-collate", "-k", "k", "--no-bucket"]
    annotation = ["recs-annotate", "-k", "k", "{{an}}=$line"]
    begin = ["recs-substream", "-b", "{{start}}=$line; {{id}}>=1"]
    end = ["recs-substream", "-e", "{{v}}=5; {{id}}==2"]
    for i, steps in enumerate([
        [*original, "-a", "r=recs", "|", "recs-xform", "pop @{ {{r}} }; {{left}}=@{ {{r}} }"],
        [*original, "-a", "arr=array,o", "|", "recs-xform", '{{arr/#0/t}}.="!"'],
        [*original, "-a", "o1=first,o", "|", "recs-xform", "{{o1/n}}++", "|", "recs-totable", "-k", "o1/n,k"],
        [*win, "|", "recs-sort", "-k", "recs/#0/n=n", "|", "recs-xform", "{{recs/#0/m}}=$line"],
        [*inc, "|", "recs-grep", "@{ {{recs}} } > 1", "|", "recs-xform", "shift @{ {{recs}} }"],
        ["recs-collate", "-k", "k", "--incremental", "--dla", "u=ii_agg(<<[]>>,<<push @$a,{{n}}; $a>>)",
         "|", "recs-xform", 'push @{ {{u}} },"m"'],
        [*alias, "|", "recs-annotate", "-k", "k", "{{copy/w}}=$line"],
        [*annotation, "|", *begin, "|", "recs-sort", "-k", "id=-n"],
        [*annotation, "|", *begin, "|", "recs-xform", "{{q}}={{start}}"],
        [*annotation, "|", "recs-xform", "{{t}}={{n}}+1", "|", "recs-topn", "-n", "4", "-k", "k"],
        [*end, "|", "recs-sort", "-k", "id=-n"],
        [*end, "|", "recs-collate", "-a", "recs"],
        [*end, "|", "recs-xform", "1"],
        [*flat, "|", "recs-topn", "-k", "@host", "-n", "1"],
    ]):
        yield case(["chain", *steps], grouped, f"review forty three connected edits {i}")
    for tail in (["recs-sort", "-k", "id"], ["recs-totable"]):
        yield case(["chain", "recs-annotate", "-k", "k", "{{al/an}}=$line", "|", "recs-flatten",
                    "--separator", "/", "-2", "h", "|", *tail],
                   '{"k":"x","id":0}\n{"k":"x","id":1,"h":{"v":3}}\n',
                   "review forty three absent tied key " + tail[0])
    yield case(["toprettyprint"], '{"":1,"a":{"":2}}\n', "review forty three empty root key")
    yield case(["xform", "--fk", "f/n", "{{l}}=$line; {{fn}}=$filename"], pair,
               "review forty three filename key prefix")
    members = "".join(json.dumps(dict(g=g, id=i, h={"x": 70+i})) + "\n"
                      for i, g in enumerate("pppq", 1))
    same = ["recs-xform", "{{hh}}={{h}}", "|"]
    tag = ["recs-annotate", "-k", "g", "{{hh/w}}=$line", "|"]
    select_members = ["recs-substream", "-b", "{{h/bb}}=$line; {{id}}>=2"]
    for i, steps in enumerate([
        [*same, *tag, *select_members],
        [*same, *tag, *select_members, "|", "recs-collate", "-k", "g", "-a", "sum,h/x"],
        [*tag, "recs-substream", "-b", "$r->{h}{x}+=1000; {{id}}>=2"],
        [*tag, "recs-substream", "-e", "{{seen}}=$line; {{id}}==3", "|", "recs-xform", "{{q}}={{seen}}"],
        [*tag, "recs-substream", "-e", "push @{$r->{l}},$line; {{id}}==3", "|", "recs-collate", "-k", "g", "-a", "recs"],
        ["recs-collate", "-k", "g", "--no-bucket", "-a", "all=recs", "|", *tag, *select_members],
        [*same, *tag, "recs-xform", "{{h/bb}}=$line"],
        [*same, *tag, "recs-grep", "{{h/bb}}=$line; 1"],
        [*same, *tag, "recs-sort", "-k", "id=-n", "|", "recs-xform", "{{h/bb}}=1"],
        [*same, *tag, "recs-flatten", "--key", "h", "|", "recs-xform", "{{hh/q}}=$line"],
        [*same, *tag, "recs-decollate", "-d", "unhash,h,k,v", "|", "recs-xform", "{{hh/q}}=$line"],
        ["recs-annotate", "-k", "g", "{{hh}}={{h}}", "|", "recs-xform", "{{h/bb}}=$line"],
        [*tag, "recs-flatten", "--separator", "/", "-2", "h"],
        [*tag, "recs-xform", "-A", "1", "{{next}}=$A->[0]", "|", "recs-xform", "delete $r->{next}"],
        [*tag, "recs-xform", "-A", "1", "$r->{next}=$A->[0] if @$A", "|", "recs-collate", "-k", "g", "-a", "ct"],
        ["recs-xform", "$r->{me}=$r", "|", "recs-xform", "delete $r->{me}"],
        ["recs-xform", "$r->{me}=$r", "|", "recs-collate", "-k", "g", "-a", "ct"],
        ["recs-collate", "-k", "g", "--incremental", "-a", "f=first,h", "|", "recs-xform", "{{f/x}}+=100"],
        ["recs-collate", "-k", "g", "--incremental", "-a", "f=last,h", "|", "recs-xform", '{{f/x}}.="!"'],
        ["recs-collate", "-k", "g,t/x", "-a", "array,id", "-a", "f=first,t"],
    ]):
        yield case(["chain", *steps], members, f"review forty four shared field {i}")
    yield case(["chain", "recs-xform", "$r->{l2}=$r->{l}", "|", "recs-annotate", "-k", "g",
                'push @{$r->{l2}},"t"', "|", "recs-substream", "-b", "push @{$r->{l}},$line; {{id}}>=2"],
               '{"id":1,"g":"a","l":[1]}\n{"id":2,"g":"a","l":[2]}\n',
               "review forty four conflicting tied array writes")
    # A native assignment between annotate and a later Perl operation
    # must be visible through the live tied object. Select scalar fields
    # to avoid depending on the enumeration order of JSON::XS tied hashes.
    tied = ["recs-annotate", "-k", "id", "{{tag}}=$line", "|"]
    mark = ["recs-xform", "{{h/b}}=$line", "|"]
    dump = ["|", "recs-tocsv", "-k", "id,g,h/b,h/x,c/b,c/x"]
    flattened = ["recs-flatten", "-k", "h", "|"]
    ending = ["recs-substream", "-e", "{{seen}}=$line; {{id}}>=3", "|"]
    for i, steps in enumerate([
        [*tied, *mark, "recs-xform", "{{h/x}}*=2", *dump],
        ["recs-xform", "{{c}}={{h}}", "|", *tied, *mark, "recs-xform", "{{c/x}}*=2", *dump],
        [*tied, "recs-grep", "{{h/b}}=1", "|", "recs-xform", "{{h/x}}*=2", *dump],
        [*tied, *mark, "recs-sort", "-k", "id=-n", "|", "recs-xform", "delete $r->{h}{x}", *dump],
        [*tied, "recs-collate", "-k", "g", "-a", "sum,h/missing", "-a", "recs"],
        [*tied, "recs-xform", "delete $r->{h}{x}", "|", "recs-sort", "-k", "h/x=n"],
        [*tied, "recs-xform", "delete $r->{h}{x}", "|", "recs-totable", "-k", "id,h/x,h"],
        [*flattened, "recs-collate", "-k", "g", "-a", "sum,h/x"],
        [*flattened, "recs-xform", "{{q}}={{h/x}}"],
        [*flattened, "recs-xform", "{{h/x}}=5"],
        [*flattened, "recs-grep", "{{h/x}}>72"],
        [*flattened, "recs-sort", "-k", "h/x=-n"],
        [*ending, "recs-xform", '{{seen}}="before"', "|", "recs-collate", "-k", "g", "--no-bucket", "-a", "ct"],
        [*ending, *flattened, "recs-collate", "--clumper", "window,2", "-a", "avg,h/x"],
        ["recs-xform", "-B", "1", "{{prev}}=$B->[0]{h} if @$B", "|", *ending, "recs-delta", "-k", "id",
         "|", "recs-xform", "push @{$r->{list}},$line"],
    ]):
        yield case(["chain", *steps], members, f"review forty five chained keys {i}")
    yield case(["chain", *flattened, "recs-decollate", "-d", "unarray,h/l,item"],
               '{"h":{"l":[4,7]}}\n', "review forty five flattened array")
    yield case(["chain", "recs-fromcsv", "--header", "|", "recs-annotate", "-k", "g", "{{m/r}}=uc {{g}}",
                "|", "recs-xform", "{{m/a}}={{v}}*2", "|", "recs-xform", "{{m/b}}={{v}}*3"],
               "g,v\np,1\nq,2\np,3\n", "review forty five repeated tied fetch")
    yield case(["multiplex", "--clumper", "window,3", "recs-delta", "-k", "id"], members,
               "review forty five overlapping delta")
    yield case(["multiplex", "-k", "g", "recs-collate", "-a", "ct:max,id"], members,
               "review forty five bad child aggregator")
    for cmd, kind in [("collate", "aggregator"), ("collate", "clumper"), ("decollate", "deaggregator")]:
        yield case([cmd, "--show-" + kind, "no_such_name"], "", "review forty five unknown " + kind)
    flattened_db = tmp / "flattened.json"
    flattened_db.write_text('{"cpu":55,"ok":1}\n')
    lookup_rows = '{"h":{"x":40},"g":"a"}\n{"h":{"x":55},"g":"b"}\n'
    for i, tail in enumerate([
        ["recs-stream2table", "-f", "h/x"],
        ["recs-decollate", "--dldeaggregator", '_split("h/x",qr/5/,"v")'],
        ["recs-decollate", "-d", "split,h/x,/5/,v"],
        ["recs-tognuplot", "--keys", "g,h/x", "--file", "plot"],
        ["recs-collate", "-k", "g", "-A", 'n=sum("h/x")'],
        ["recs-collate", "-A", "n=sum(field('h/x'))"],
        ["recs-collate", "-A", "n=sum(key('h/x'))"],
        ["recs-collate", "-A", "n=sum(type_scalar('h/x'))"],
        ["recs-join", "h/x", "cpu", str(flattened_db)],
        ["recs-normalizetime", "-k", "h/x", "-e", "-n", "20", "-s"],
        ["recs-totable", "-k", "id,h/x,h-x"],
        ["recs-totable", "-s", "-k", "h-x,h/x,id"],
        ["recs-totable", "-s", "-k", "id,h/x"],
    ]):
        yield case(["chain", *flattened, *tail], lookup_rows, f"review forty six flattened lookup {i}")
    for i, args in enumerate([
        ["toptable", "-x"],
        ["frommultire", "--no-record-re", "x=^S(.)", "-k", "x", "--re", "q=q(.)"],
        ["flatten", "--depth", "1.5"],
    ]):
        yield case(args, "", f"review forty six invalid option {i}")
    for i, tail in enumerate([[], ["|", cat], ["|", "recs-totable"], ["|", "recs-grep", "1"]]):
        yield case(["chain", "--show-chain", "recs-xform", "{{b}}=1", "|", cat, *tail], pair,
                   f"review forty six shell plan {i}")
    # A literal x-y accessor also serves x/y in a later chain stage.
    # Use a different grouping key to check name resolution on output too.
    for i, tail in enumerate([
        ["recs-normalizetime", "-k", "@h/x", "-e", "-n", "10", "-s"],
        ["recs-collate", "--clumper", "keylru,h/x,2", "-a", "ct"],
        ["recs-collate", "--clumper", "keyperfect,h/x", "-a", "ct"],
        ["recs-multiplex", "-L", "h/x", "-k", "g", "recs-fromsplit", "-d", " "],
        ["recs-xform", "$r={%$r}", "|", "recs-join", "h/x", "cpu", str(flattened_db)],
        ["recs-collate", "--bogus"],
        ["recs-collate", "-K", 'g="h/x"', "-a", "ct"],
        ["recs-collate", "--dlclumper", 'keylru("h/x",2)', "-a", "ct"],
        ["recs-normalizetime", "-n", "10"],
        ["recs-tognuplot", "-k", "h/x,h/y", "--dump-to-screen"],
    ]):
        yield case(["chain", *flattened, *tail], lookup_rows, f"review forty seven downstream accessor {i}")
    yield case(["collate", "--bogus"], pair, "review forty seven unknown file")
    observations = ('{"v":4,"k":"a","h":{"p":1},"l":[1]}\n'
                    '{"v":2,"k":"b","h":{"p":2},"l":[2]}\n'
                    '{"v":9,"k":"a","h":{"p":9},"l":[9]}\n')
    for i, steps in enumerate([
        ["recs-collate", "--incremental", "-a", "array,v", "|", "recs-sort", "-k", "v", "|",
         "recs-xform", 'push @{$r->{array_v}},"X"'],
        ["recs-collate", "-a", "first,l", "-a", "last,l", "-a", "firstrec", "|",
         "recs-xform", 'push @{$r->{first_l}},8'],
        ["recs-collate", "-k", "k", "--cube", "-a", "first,h", "|", "recs-xform", "{{first_h/p}}*=10"],
        ["recs-annotate", "-k", "k", "{{m}}=$line", "|", "recs-xform", "{{d}}={{missing}}/3"],
        ["recs-delta", "-k", "h/p", "|", "recs-stream2table", "-f", "k", "|", "recs-tocsv", "-k", "v,h/p"],
    ]):
        yield case(["chain", *steps], observations, f"review forty seven references {i}")
    for i, consumer in enumerate([
        ["recs-tocsv"], ["recs-tohtml"], ["recs-tohtml", "-k", "g"], ["recs-toprettyprint"],
        ["recs-flatten", "-k", "h"], ["recs-annotate", "-k", "g", "{{v}}=1"],
        ["recs-tognuplot", "-k", "g", "--dump-to-screen"], ["recs-topn", "-n", "1"],
    ]):
        yield case(["chain", "recs-xform", "$r={%$r}", "|", *consumer], '{"g":1}\n',
                   f"review forty seven plain hash consumer {i}")
    lookup = tmp / "nested-join.json"
    lookup.write_text('{"id":1}\n{"id":2}\n')
    repeated = '{"h":{"v":1,"u":1}}\n{"h":{"v":2,"u":2}}\n{"h":{"v":1,"u":3}}\n'
    for i, (source, target) in enumerate([
        (["recs-join", "h/v", "id", str(lookup)], ["recs-collate", "-k", "h/v", "-a", "ct"]),
        (["recs-multiplex", "-k", "h/v", "recs-xform", "{{z}}=1"], ["recs-sort", "-k", "h-v,h-u=-n"]),
        (["recs-multiplex", "-k", "h/v", "recs-collate", "-a", "sum,h/u"], ["recs-totable"]),
        (["recs-collate", "-k", "h/v", "-a", "sum,h/u"], ["recs-collate", "-k", "h/v", "-a", "ct"]),
    ]):
        yield case(["chain", *source, "|", "recs-flatten", "-k", "h", "|", *target], repeated,
                   f"review forty seven bound nested key {i}")
    for cmd in ["collate", "tocsv", "delta"]:
        yield case([cmd, "-k", "!req!", *(["-a", "ct"] if cmd == "collate" else [])],
                   '{"req/s":1}\n{"req/s":2}\n', f"review forty seven slash group {cmd}")
    yield case(["collate", "-A", "m=perc(50,snip(<<{{v}}+{{w}}>>))"], observations,
               "review forty seven numeric percentile")
    # Population moments must be invariant under translation and reversal.
    # Derive them from exact integer offsets, never from a Perl version's
    # subtraction of two rounded squares.
    for i, offsets in enumerate([[1, 2, 4], [8, 272], [154, 300, 338, 119, 198, 284, 351]]):
        variance = statistics.pvariance(offsets)
        deviation = format(statistics.pstdev(offsets), ".15g")
        if "." not in deviation and os.environ.get("RECS_JSON_BACKEND") in ("XS", "XS37"):
            deviation += ".0"
        expected = '{"stddev_t":%s,"var_t":%.15g}\n' % (deviation, variance)
        for base in (1_700_000_000, 10**18):
            for order in (offsets, offsets[::-1]):
                dates = "".join(json.dumps({"t": base + v}) + "\n" for v in order)
                name = f"review replay review forty seven timestamp moments {i} {base} {order[0]}"
                yield Case(name, ["collate", "-a", "var,t", "-a", "stddev,t"], dates.encode(),
                           "timestamp-variance", (expected.encode(), "silent", 0))
    # A compiled lookup for h/v affects where flatten writes h-v.
    # A different path h/u can still refer to the flat h-u column.
    sibling = ('{"id":"x","h":{"v":"r","u":100}}\n{"id":"x","h":{"v":"w","u":130}}\n'
               '{"id":"y","h":{"v":"r","u":180}}\n{"id":"y","h":{"v":"w","u":175}}\n')
    early = ["recs-multiplex", "-k", "h/v", "recs-xform", "{{i}}=$line"]
    first = ["recs-sort", "-k", "h/v"]
    for i, (before, after) in enumerate([
        (early, ["recs-tocsv", "-k", "id,h/v,h/u"]),
        (early, ["recs-toptable", "--x", "h/v", "--y", "id", "--v", "h/u"]),
        (early, ["recs-tocsv", "-k", "id,h-u,h-v"]),
        (early, ["recs-collate", "-k", "h-v", "-a", "sum,h-u"]),
        (first, ["recs-tohtml", "--keys", "id,h/u"]),
        (first, ["recs-toprettyprint", "--keys", "id,h/u"]),
        (first, ["recs-topn", "-n", "1", "-k", "h/u"]),
        (first, ["recs-multiplex", "-k", "h/u", "recs-collate", "-a", "ct"]),
        (["recs-grep", '{{h/v}} ne "skip"'], ["recs-delta", "-k", "h/u"]),
        (["recs-sort", "-k", "h/v,h/u=-n"], ["recs-totable", "-k", "h/v,h/u"]),
        (["recs-sort", "-k", "id,h/v,h/u=-n"], ["recs-xform", "{{new}}=1"]),
        (["recs-topn", "-n", "1", "-k", "h/v"], ["recs-xform", "{{h/new}}=1"]),
        (["recs-annotate", "-k", "h/v", "{{tag}}=1"], ["recs-tocsv", "-k", "h/v,h/u"]),
        (["recs-delta", "-k", "h/u"], ["recs-tocsv", "-k", "h/u"]),
    ]):
        yield case(["chain", *before, "|", "recs-flatten", "-k", "h", "|", *after], sibling,
                   f"review forty eight sibling {i}")
    yield case(["chain", *flattened, "recs-multiplex", "--clumper", "keyperfect,h/x", "recs-collate", "-a", "ct"],
               lookup_rows, "review forty eight explicit multiplex label")
    yield case(["chain", "recs-normalizetime", "-k", "@clock/sta", "-e", "-n", "60", "-s", "|", "recs-tocsv", "-k", "clock/start,n_clock/start"],
               '{"clock":{"start":1700000005}}\n{"clock":{"start":1700000070}}\n', "review forty eight fuzzy time prefix")
    yield case(["collate", "-K", "g=h/u", "-a", "ct"], sibling, "review forty eight unquoted valuation")
    yield case(["flatten", "-k", "m"], '{"":{"x":1}}\n{"":{"x":2}}\n', "review forty eight empty name")
    yield case(["delta", "-k", "m/key"], '{"m":5}\n', "review forty eight no complete pair")
    if sys.platform.startswith("linux"):
        broken = tmp / "bad source.json"
        broken.write_text('{"m":39,"host":"one"}\n')
        for i, args in enumerate([
            ["chain", "recs-annotate", "-k", "host", "{{m/a}}=1", str(broken), "|", "recs-stream2table", "-f", "host"],
            ["grep", "{{m/a}}", str(broken)], ["topn", "-n", "2", "-k", "m/a", str(broken)],
        ]):
            yield case(args, "", f"review forty eight named input status {i}")
    nested = '{"p":{"a":{"x":1,"y":5}},"i":1}\n{"p":{"a":{"x":4,"y":6}},"i":2}\n'
    access = ["chain", "recs-grep", "{{p/a/x}}", "|", "recs-flatten", "-k", "p/a", "|"]
    for i, command in enumerate([
        ["recs-delta", "-k", "p/a/y"], ["recs-delta", "-k", "p/a-y"],
        ["recs-collate", "-k", "p/a/x", "-a", "sum,p/a/y"], ["recs-eval", "{{p/a/y}}"],
        ["recs-sort", "-k", "p/a/y=-n"], ["recs-tocsv", "-k", "i,p/a/y"],
        ["recs-stream2table", "--field", "p/a/y"],
    ]):
        yield case([*access, *command], nested, f"review forty nine nested flatten {i}")
    yield case([*access[:-2], "p,p/a", "|", "recs-tocsv", "-k", "p/a/y,i"], nested,
               "review forty nine overlapping paths")
    yield case(["collate", "-n", "abc", "-k", "host", "-a", "ct"], pair, "review forty nine bad count")
    yield case(["chain", "recs-multiplex", "-k", "host", "recs-collate", "-a", "ct", "extra.json"],
               pair, "review forty nine multiplex trailing operand")
    if sys.platform.startswith("linux"):
        for i, args in enumerate([
            ["chain", "recs-annotate", "-k", "m/a", "{{note}}=$line", str(broken)],
            ["chain", "recs-xform", "-B", "1", "{{prev}}=$B->[0]{m}", str(broken),
             "|", "recs-topn", "-n", "7", "|", "recs-collate", "-k", "@m/a", "-a", "ct"],
        ]):
            yield case(args, "", f"review forty nine file status {i}")
    # Keep all six timestamp digits, independently of Perl's NV formatter.
    stamps = [1700000000123456, 1700000000123461, 1700000000123458]
    ticks = "".join('{"s":%d.%06d}\n' % divmod(us, 1_000_000) for us in stamps)
    micros = ["chain", "recs-xform", "{{us}} = {{s}} * 1e6", "|", "recs-grep", "{{us}} > 0"]
    reference = tmp / "micros.json"
    reference.write_text('{"us":1700000000123456,"hit":1}\n{"us":1700000000123458,"hit":2}\n')
    for i, command in enumerate([
        ["recs-tocsv"], ["recs-topn", "-n", "1", "-k", "us"],
        ["recs-collate", "-k", "us", "-a", "ct"], ["recs-collate", "-a", "dct,us", "-a", "max,us"],
        ["recs-join", "us", "us", str(reference)], ["recs-eval", '"$r->{us}"'],
    ]):
        if command[-1] == "max,us":
            expected = '{"dct_us":%d,"max_us":%d}\n' % (len(set(stamps)), max(stamps))
            yield Case("microsecond count and maximum", [*micros, "|", *command], ticks.encode(),
                       "integer", (expected.encode(), "silent", 0))
        else:
            yield case([*micros, "|", *command], ticks, f"review forty nine microseconds {i}")
    # Overwrite seconds so a backend's formatting of that unused input
    # cannot influence this check of the integer result.
    expected = "".join('{"us":%d}\n' % us for us in stamps)
    yield Case("microseconds after comparison",
               ["chain", "recs-xform", "{{us}} = {{us}} * 1e6", "|", "recs-grep", "{{us}} > 0"],
               ticks.replace('"s"', '"us"').encode(), "integer", (expected.encode(), "silent", 0))
    yield case(["chain", "recs-xform", "-B", "1", "{{prev}}=$B->[0]{id}", "|", "recs-grep", "{{n}}>3",
                "|", "recs-tohtml", "-k", "n"], '{"n":1000000000000000.0,"id":9}\n',
               "review forty nine lookbehind html")
    if subprocess.run(["perl", "-MDBD::SQLite", "-e1"], capture_output=True).returncode == 0:
        db = tmp / "micros.sqlite"
        yield Case("review replay review forty nine microseconds SQLite",
                   [*micros, "|", "recs-todb", "--table", "sample", "-k", "us=TEXT", "--dbfile", str(db)],
                   ticks.encode(), artifact=db)
    ticks = ''.join('{"s":' + t + '}\n' for t in (
        '1712345678.111221', '1712345678.111223', '1712345678.111218', '1712345699.5'))
    nanos = ["chain", "recs-xform", "{{ns}} = {{s}} * 1e9", "|"]
    reference = tmp / "nanos.json"
    reference.write_text('{"ns":1.71234567811122e+18}\n' * 3 + '{"ns":1.7123456995e+18}\n')
    for i, command in enumerate([
        ["recs-collate", "-k", "ns", "-a", "ct"],
        ["recs-grep", "{{ns}} > 0", "|", "recs-collate", "-k", "ns", "-a", "ct"],
        ["recs-sort", "-k", "ns=n", "|", "recs-collate", "-k", "ns", "-a", "ct"],
        ["recs-join", "ns", "ns", str(reference), "|", "recs-collate", "-a", "ct"],
        ["recs-topn", "-n", "1", "-k", "ns"], ["recs-collate", "-a", "dct,ns"],
        ["recs-tocsv"], ["recs-totable"], ["recs-eval", "{{ns}}"],
    ]):
        yield case([*nanos, *command], ticks, f"review fifty nanoseconds {i}")
    if subprocess.run(["perl", "-MDBD::SQLite", "-e1"], capture_output=True).returncode == 0:
        db = tmp / "nanos.sqlite"
        yield Case("review replay review fifty nanoseconds SQLite",
                   [*nanos, "recs-todb", "--table", "sample", "-k", "ns=TEXT", "--dbfile", str(db)],
                   ticks.encode(), artifact=db)
    yield case(["chain", "recs-collate", "-a", "n=sum,s", "|", "recs-xform",
                "{{n}} *= 1e9; {{q}}={{n}} > 5", "|", "recs-eval", "{{n}}"],
               ticks, "review fifty nanoseconds sum")
    yield case(["chain", "recs-xform", "{{u}}={{s}}*{{s}}", "|", "recs-grep", "{{u}} == 1.5 or 1",
                "|", "recs-collate", "-k", "u", "-a", "ct"],
               '{"s":4294967296}\n{"s":3037000500}\n{"s":94906267}\n', "review fifty wide square")
    yield case(["collate", "-a", "sum,n"], '{"n":"1.0"}\n{"n":"2.0"}\n', "review fifty sum decimal strings")
    yield case(["totable", "-k", ""], pair, "review fifty empty columns")
    yield case(["tohtml", "--noheaders"], pair, "review fifty unknown file")
    yield case(["chain", "recs-sort", "-k", "a=bogus", "|", "recs-nosuch"], pair,
               "review fifty invalid comparator at eof")
    yield case(["collate", "-k", "b", "-A", "q=xform(sum(a),<<{{$_}}//$_>>)"], pair,
               "review fifty aggregate scalar lookup")
    literal_ns = ('{"v":1.712345678111220992e18}\n{"v":1.712345678111223040e18}\n'
                  '{"v":1.712345678111217920e18}\n{"v":1.65e18}\n')
    yield case(["tocsv"], literal_ns, "review fifty literal nanoseconds text")
    yield case(["collate", "-a", "dct,v"], literal_ns, "review fifty literal nanoseconds count")
    # XS prints integral floating-point expressions in exponent form.
    # Join a computed field to existing text and numeric keys, and verify
    # that summing float inputs preserves the same key across stages.
    numbers = '{"n":1}\n{"n":2}\n{"n":2.5}\n{"n":2}\n'
    wide = ["chain", "recs-xform", "{{k}} = {{n}} * 1e18", "|"]
    lookup = tmp / "wide-lookup"
    lookup.write_text('{"k":1e18,"tag":"one"}\n{"k":2e18,"tag":"two"}\n{"k":2.5e18,"tag":"fraction"}\n')
    yield case([*wide, "recs-join", "k", "k", str(lookup)], numbers, "review fifty one join decimal keys")
    yield case([*wide, "recs-collate", "-k", "k", "-a", "ct", "|", "recs-tocsv"],
               numbers, "review fifty one decimal csv")
    yield case(["eval", "length({{n}} * 1e18)"], numbers, "review fifty one decimal length")
    yield case(["grep", '{{n}} * 1e18 eq "2e+18"'], numbers, "review fifty one decimal predicate")
    from tests.arithmetic import wide_decimal_cases
    yield from wide_decimal_cases(Case, tmp)
    # Span several worker batches. A numeric token and a string with
    # identical display text must keep their separate types on every row.
    yield case(["xform", 'my $n=1; $r->{q}=$n; 1'],
               '{"a":[1e18,"1e+18",-1e18,"-1e+18"]}\n' * 100,
               "wide numeric and quoted worker fields")
    yield case(["grep", "$line % 2", "-C", "1"], pair, "review fifty one context after expression")
    yield case(["chain", "recs-xform", "{{z}}=0", "|", "recs-grep", "{{a}}==1", "-C", "1"],
               pair, "review fifty one context after chained expression")
    yield case(["decollate", "--dldeaggregator", "_split(s,qr/[ ,]/,word)"],
               pair, "review fifty one bare substitution")
    yield case(["decollate", "--dldeaggregator", "_split('s',qr/[ ,]/,word)"],
               pair, "review fifty one quoted split")
    nonfinite = ('{"v":"inf"}\n{"v":"-inf"}\n{"v":"nan"}\n{"v":"1e400"}\n{"v":3}\n')
    for i, operation in enumerate((["recs-collate", "-k", "o", "-a", "ct", "-a", "concat,;,o"],
                                   ["recs-tocsv"], ["recs-eval", 'sprintf("%s", {{o}})'])):
        yield case(["chain", "recs-xform", "{{o}} = {{v}} * 100", "|", *operation],
                   nonfinite, f"review fifty one nonfinite {i}")
    yield case(["eval", "int({{v}})"], '{"v":"-9223372036854775809"}\n{"v":"-9223372036854775808"}\n',
               "review fifty one int underflow")
    yield case(["xform", "{{o}} = 0 - {{v}}"], '{"v":"0 but true"}\n',
               "review fifty one true zero")
    yield case(["chain", "recs-xform", "{{x}} = {{v}} / 3", "|", "recs-tojsonarray"],
               '{"v":1}\n{"v":2}\n', "review fifty one array precision")
    # A join reads its lookup file during chain construction, so a
    # destination that looks like an existing field must resolve exactly.
    orders = '{"subtotal":4,"total_tax":3}\n{"subtotal":10.5,"total_tax":2}\n'
    tiers = tmp / "tier-lookup"
    tiers.write_text('{"total":8,"tier":"a"}\n{"total":21,"tier":"b"}\n')
    for i, snippet in enumerate(("my $t = {{subtotal}} * 2; {{total}} = $t", "{{total}} = {{subtotal}} * 2")):
        yield case(["chain", "recs-xform", snippet, "|", "recs-join", "total", "total", str(tiers)],
                   orders, f"review fifty two literal join destination {i}")
    deltas = '{"v":1e18}\n{"v":3e18}\n{"v":5.5e18}\n{"v":6e18}\n'
    yield case(["xform", "{{k}} = abs({{v}})"], '{"v":-2e18}\n{"v":7e18}\n', "review fifty two magnitude")
    yield case(["xform", "{{k}} = {{v}} / 10"], '{"v":2e16}\n{"v":7.5e16}\n', "review fifty two quotient")
    yield case(["xform", "{{k}} = {{v}} % 1000"], deltas, "review fifty two remainder")
    yield case(["chain", "recs-xform", "my $x = {{v}} * 2; {{k}} = $x", "|", "recs-collate", "-k", "k", "-a", "ct"],
               deltas, "review fifty two Perl stage")
    yield case(["collate", "--mr-agg", "k", "{{v}}", "$a > $b ? $a : $b", "$a"],
               deltas, "review fifty two Perl aggregate")
    yield case(["grep", '{{n}} * 1e18 eq "3e+18"'], '{"n":3}\n{"n":3.0}\n{"n":1.25}\n',
               "review fifty two numeric operand")
    yield case(["chain", "recs-xform", "{{o}} = {{v}} * 100", "|", "recs-topn", "-n", "1", "-k", "o"],
               nonfinite, "review fifty two nonfinite grouping")
    yield case(["chain", "recs-xform", "{{o}} = {{v}} * 100", "|", "recs-xform",
                '{{p}} = {{o}} . "x"; {{q}} = {{o}} * 0'], nonfinite, "review fifty two nonfinite text")
    ids = '{"id":"9007199254740993","ratio":0.25}\n{"id":"1234567890123456","ratio":1.5}\n'
    yield case(["grep", "{{ratio}} <= {{id}}"], ids, "review fifty two quoted identifiers")
    yield case(["xform", "{{z}} = 0.1 + {{id}}"], ids, "review fifty two quoted addition")
    stages = ('{"g":"x","n":4,"t":1700000001,"h":{"x":1}}\n'
              '{"g":"y","n":10,"t":1700000061,"h":{"x":2}}\n'
              '{"g":"x","n":7,"t":1700000400,"h":{"x":1}}\n')
    for i, stage in enumerate((
        ["recs-normalizetime", "-k", "t", "-e", "-t", "60"],
        ["recs-normalizetime", "-k", "t", "-e", "--thresh", "60"],
        ["recs-flatten", "--sep", "_", "--1", "h"],
        ["recs-flatten", "--2", "h", "|", "recs-sort", "-k", "h-x=n"],
        ["recs-totable", "--spread", "--no-head"],
        ["recs-tocsv", "--nohead", "-k", "g,n"],
        ["recs-tohtml", "--nohead", "--k", "g"],
        ["recs-delta", "--ke", "n"],
        ["recs-multiplex", "--ke", "g", "recs-collate", "-a", "ct"],
        ["recs-toptable", "--x", "g", "--y", "n", "--v", "t", "--rec"],
        ["recs-grep", "{{n}} > 4", "|", "recs-normalizetime", "-k", "t", "-e", "-t", "60"],
        ["recs-stream2table", "--fi", "g"],
    )):
        yield case(["chain", *stage], stages, f"review fifty three chain flags {i}")
    yield case(["chain", "recs-fromcsv", "--head", "|", "recs-sort", "--k", "a"],
               'a,b\n2,x\n1,y\n', "review fifty three source flags")
    for i, stage in enumerate((
        ["recs-collate", "--agg", "ct"], ["recs-sort", "--rev", "-k", "n=n"],
        ["recs-topn", "--top", "1"], ["recs-flatten", "--1", "h"],
        ["recs-normalizetime", "-k", "t", "-e", "-t", "60"],
    )):
        yield case(["multiplex", "-k", "g", *stage], stages, f"review fifty three child flags {i}")
    # Check mixed numeric operations by value. A Perl version's spelling
    # of the operands after a comparison is not part of the assertion.
    def numeric_case(args, data, description):
        return Case("review replay " + description, args, data.encode(), reference="numeric-records")

    mixed = ('{"g":"p","v":1000000000000000000}\n{"g":"p","v":1e18}\n'
             '{"g":"q","v":1e18}\n{"g":"q","v":1000000000000000000}\n')
    yield numeric_case(["collate", "-k", "g", "-a", "max,v", "-a", "min,v", "-a", "recformax,v"],
               mixed, "review fifty three mixed extrema")
    yield numeric_case(["collate", "-k", "g", "--dla", "x=max(<<{{v}}>>)", "--dla", "n=min(<<{{v}}>>)"],
               mixed, "review fifty three mixed valuations")
    table = tmp / "mixed-extrema"
    table.write_text('{"v":2e18,"matched":"yes"}\n')
    yield case(["chain", "recs-collate", "-k", "g", "--dla", "v=max(<<{{v}} * 2>>)",
                "|", "recs-join", "v", "v", str(table)], mixed, "review fifty three extremum join")
    yield case(["chain", "recs-flatten", "-d", "1", "h", "|", "recs-collate", "-a", "ct"],
               stages, "review fifty three ambiguous option file operands")
    # Exercise both operand orders, field-to-field expressions and division.
    big = ('{"v":3000000000000000000,"w":1.5}\n{"v":3e18,"w":2.5}\n'
           '{"v":4,"w":0.5}\n')
    for i, condition in enumerate(("0.5 < {{v}}", "{{v}} > 0.5", "{{w}} < {{v}}", "{{v}} > {{w}}")):
        yield numeric_case(["grep", condition], big, f"review fifty four floating comparisons {i}")
    for i, expression in enumerate(("1.5 * {{v}}", "{{v}} * {{w}}", "0.5 + {{v}}",
                                    "{{v}} / 7", "{{v}} / 3", "100 / {{v}}", "int({{v}} / 7)")):
        yield numeric_case(["xform", "{{o}} = " + expression], big, f"review fifty four floating operands {i}")
    yield case(["chain", "recs-xform", "{{o}} = {{v}} / 7", "|", "recs-collate", "-k", "v", "-a", "ct"],
               big, "review fifty four in-process grouping")
    for i, reducer in enumerate((["--mr-agg", "m", "{{v}}", "$a > $b ? $a : $b", "$a"],
                                 ["--ii-agg", "m", "0", "$a > {{v}} ? $a : {{v}}", "$a"])):
        yield numeric_case(["collate", *reducer], '{"v":2000000000000000000}\n{"v":2.5}\n',
                   f"review fifty four reducer {i}")
    yield case(["collate", "-a", "max,v", "-a", "min,v"],
               '{"v":"5000000000000000001"}\n{"v":1.5}\n{"v":"-3e2"}\n',
               "review fifty four preserve string maximum")
    for i, args in enumerate((["chain", "recs-collate", "-kg", "-act"],
                              ["chain", "recs-totable", "--bogus"],
                              ["multiplex", "-k", "g", "recs-tocsv", "--NOHEADER", "-k", "g,n"])):
        yield case(args, stages, f"review fifty four invalid stage flag {i}")
    # Below 2^53, XS can cache an integer on an integral floating
    # operand. Grouping distinguishes this from its exponent spelling.
    for order in range(2):
        rows = ('{"v":3000000000000000,"w":1}\n', '{"v":3e15,"w":2}\n')
        keys = "".join(rows[::-1] if order else rows)
        for i, expression in enumerate(("{{v}} * 1.0", "3.0 * {{v}}", "{{v}} / 1.0",
                                        "{{v}} == {{v}} / 1.5")):
            yield case(["chain", "recs-xform", "{{o}} = " + expression, "|",
                        "recs-collate", "-k", "v", "-a", "ct", "-a", "sum,w"],
                       keys, f"review fifty five integral float keys {order} {i}")
        yield case(["grep", "{{v}} == 3e15 or {{v}} > 1.0"], keys,
                   f"review fifty five exponent comparison {order}")
    operands = '{"v":3e15,"u":7000000000000000}\n{"v":6000000000000000,"u":7e15}\n'
    for i, expression in enumerate(("{{v}} < {{u}}", "{{v}} - {{u}}", "{{v}} * {{u}}")):
        yield numeric_case(["xform", "{{o}} = " + expression], operands,
                   f"review fifty five mixed numeric fields {i}")
    for i, args in enumerate((["recs-xform", "1"], ["recs-totable"], ["recs-tocsv"])):
        yield case(["chain", *args, "|", "recs-unavailable-stage-55"], pair,
                   f"review fifty five missing program {i}")
    # A numeric read of a tied annotation must never turn into an
    # assignment to each later record with the same group key.
    annotated = ["chain", "recs-annotate", "-k", "g", "{{label}} = uc({{g}})", "|"]
    incoming = ('{"g":"a","n":"12"}\n{"g":"a","n":"250"}\n{"g":"b","n":"31"}\n'
                '{"g":"a","n":"7.5"}\n{"g":"b","n":"900"}\n')
    for i, clauses in enumerate((["-b", "{{n}} > 100"], ["-e", "{{n}} == 900"],
                                 ["-b", "$r->{n} > 100"], ["-b", "{{n}} > 5", "-e", "{{n}} < 0"])):
        sub = ["recs-substream", *clauses]
        for j, between in enumerate(([], ["recs-grep", "1", "|"], ["recs-topn", "-k", "g", "-n", "2", "|"])):
            yield case([*annotated, *between, *sub], incoming,
                       f"review fifty six annotated boundary {i} {j}")
    yield case([*annotated, "recs-substream", "-e", "{{n}} == 900", "|", "recs-collate",
                "-k", "g", "-a", "sum,n"], incoming, "review fifty six annotated sum")
    yield case(["chain", "recs-fromcsv", "--header", "|", *annotated[1:], "recs-substream",
                "-e", "{{n}} >= 90", "|", "recs-collate", "-k", "g", "-a", "sum,n", "-a", "ct"],
               "g,n\nred,10\nblue,20\nred,35\nblue,45\nred,60\n", "review fifty six annotated CSV")
    yield case([*annotated, "recs-normalizetime", "-k", "t", "-e", "-n", "60"], incoming,
               "review fifty six tied timestamp")
    yield case(["chain", "recs-substream", "-b", "{{n}}>5", "-e", "{{n}}<0", "|",
                *annotated[1:], "recs-stream2table", "--field", "g"], incoming,
               "review fifty six delayed annotation")
    for i, cmd in enumerate((["collate", "-k", "g,", "-a", "ct"], ["tocsv", "-k", "g,,"],
                              ["collate", "-k", "g,,n", "-a", "ct"], ["tocsv", "-k", ","])):
        yield case(cmd, incoming, f"review fifty six empty selector {i}")
    malformed = tmp / "invalid-index.json"
    malformed.write_text('{"h":[1,2]}\n')
    for i, cmd in enumerate((["collate", "-a", "sum,h/p"], ["collate", "-a", "sum,#0"],
                              ["tocsv", "-k", "h/p"])):
        yield case([*cmd, str(malformed)], "", f"review fifty six named key error {i}")
    yield case(["tocsv", "--nope"], pair, "review forty two csv unknown operand")
    yield case(["chain", "recs-stream2table", "--field", "kind", "|", "recs-xform", "{{x}}=$r->{a}; {{y}}={{kind}}"],
               '{"kind":"a","q":1}\n{"kind":"kinder","q":2}\n', "review forty two pivot key")
    if subprocess.run(["perl", "-MDBD::SQLite", "-e1"], capture_output=True).returncode == 0:
        db = tmp / "flattened.sqlite"
        yield Case("review replay review forty six flattened SQLite values",
                   ["chain", *flattened, "recs-todb", "--table", "sample", "-k", "h/x=INT", "--dbfile", str(db)],
                   lookup_rows.encode(), artifact=db)
        for i, steps in enumerate([[], ["recs-xform", "{{n}}*=2", "|"], ["recs-sort", "-k", "n=-n", "|"]]):
            db = tmp / f"chain-{i}.sqlite"
            yield Case(f"review replay review thirty nine chained SQLite writer {i}",
                       ["chain", *steps, "recs-todb", "--table", "sample", "-k", "s=TEXT,n=REAL", "--dbfile", str(db)],
                       series.encode(), artifact=db)
        yield case(["chain", "recs-fromdb", "--sql", "select 1 as n", "--dbfile", ":memory:", "|", "recs-xform", "{{n}}+=2"],
                   "", "review thirty nine chained SQLite reader")
    if subprocess.run(["perl", "-MGD::Graph::points", "-e1"], capture_output=True).returncode == 0:
        png = tmp / "chain-plot.png"
        yield Case("review replay review thirty nine chained GD graph",
                   ["chain", "recs-xform", "{{n}}+=1", "|", "recs-togdgraph", "--dump-use-spec", "-k", "n", "--png-file", str(png)],
                   series.encode(), artifact=png)
    for i, tail in enumerate([
        ["recs-collate", "-k", "lastrec", "-a", "ct"],
        ["recs-topn", "-k", "lastrec", "-n", "1"],
        ["recs-totable", "-k", "lastrec/a,lastrec"],
    ]):
        yield case(["chain", "recs-collate", "-k", "s", "-a", "lastrec", "|", *tail], pair,
                   f"review thirty six nested record as group {i}")
    for i, args in enumerate([
        ["generate", "--fk", "source/file", '"echo {}"', str(fk_data)],
        ["generate", "--filename-key", "fn", "--passthrough", '{{n}}=$filename; "echo {}"', str(fk_data)],
        ["chain", "recs-generate", "--passthrough", '{{t}}.="!"; "echo {}"', "|", "recs-xform", "{{w}}=$line"],
    ]):
        yield case(args, pair, f"review thirty six generator filename and passthrough {i}")
    for i, steps in enumerate([
        ["recs-xform", 'package Flag{use overload "bool"=>sub{$_[0]{v}>2}} {{o}}=bless {v=>{{a}}},"Flag"',
         "|", "recs-collate", "-a", "array,o"],
        ["recs-collate", "-a", "lastrec", "|", "recs-totable", "--spreadsheet"],
        ["recs-collate", "-a", "recformax,a", "-a", "records", "|", "recs-totable"],
        ["recs-stream2table", "--field", "s", "|", "recs-totable"],
    ]):
        yield case(["chain", *steps], pair, f"review thirty six nested table and boolean overload {i}")
    yield case(["generate", "--passthrough", '{{d}}=5; {{l}}=[1,{{a}}]; "echo {}"'], pair,
               "review thirty five generate mutated record")
    yield case(["chain", "recs-xform", "-MTime::Seconds", "{{b}}=Time::Seconds->new({{a}})"], pair,
               "review thirty five scalar overload")
    if subprocess.run(["perl", "-MGD::Graph::points", "-e1"], capture_output=True).returncode == 0:
        png = tmp / "repeated.png"
        yield Case("review replay review thirty five repeated GD key", ["togdgraph", "-k", "x,x", "--png-file", str(png)],
                   b'{"x":1}\n{"x":2}\n{"x":5}\n', artifact=png)
    for i, steps in enumerate([
        ["recs-xform", "-MTime::Piece", "{{t}}=gmtime({{n}}*86400)"],
        ["recs-xform", "-Mversion", '{{b}}=version->parse("2.3.4")', "|", "recs-tojsonarray"],
        ["recs-xform", "--pre-snippet", 'package Temp; use overload q("")=>sub{$_[0][0]."C"},fallback=>1;',
         '{{b}}=bless [{{n}}],"Temp"', "|", "recs-collate", "-k", "b", "-a", "ct"],
        ["recs-xform", "-MTime::Piece", "{{b}}=gmtime({{n}}*86400)", "|", "recs-collate", "-a", "var,b"],
        ["recs-xform", "-MMath::BigInt", "{{b}}=Math::BigInt->new({{n}})", "|", "recs-annotate", "-k", "n", "{{c}}={{b}}*3;"],
        ["recs-xform", "-MMath::BigInt", "{{b}}=Math::BigInt->new({{n}})", "|", "recs-collate", "--dla", "t=sum(snip(<<{{b}}*2>>))"],
        ["recs-xform", "-MMath::BigInt", "{{b}}=Math::BigInt->new({{n}})", "|", "recs-collate", "-a", "v=var,b",
         "|", "recs-eval", 'ref({{v}})." ".{{v}}'],
    ]):
        yield case(["chain", *steps], '{"n":4}\n{"n":-2}\n{"n":4}\n',
                   f"review thirty five overloaded values {i}")
    for i, steps in enumerate([
        ["recs-xform", "{{p}}=qr/a,b/", "|", "recs-tocsv"],
        ["recs-xform", "{{p}}=qr/z/", "|", "recs-totable"],
        ["recs-xform", "{{p}}=qr/i/", "|", "recs-tojsonarray"],
        ["recs-xform", "{{p}}=qr/i/", "|", "recs-collate", "-k", "p", "-a", "ct", "|", "recs-eval", "ref($r->{p})"],
        ["recs-xform", 'use Math::BigInt; {{b}}=Math::BigInt->new(10)**20+{{n}}', "|", "recs-xform", '{{b}}="".($r->{b}*2)'],
        ["recs-xform", 'use Math::BigInt; {{b}}=Math::BigInt->new("9007199254740993")', "|", "recs-collate", "-a", "t=sum,b",
         "|", "recs-eval", '"".$r->{t}'],
        ["recs-xform", 'use Math::BigInt; {{b}}=Math::BigInt->new(100)-int({{n}})', "|", "recs-sort", "--key", "b=n",
         "|", "recs-eval", '$r->{s}." ".$r->{b}'],
        ["recs-xform", 'use Scalar::Util qw(dualvar); {{d}}=dualvar(5,"five")', "|", "recs-xform",
         '{{e}}=$r->{d}+1; {{f}}="$r->{d}"; delete $r->{d}'],
        ["recs-xform", 'our $keep||={c=>0}; $keep->{c}++; {{k}}=$keep', "|", "recs-sort", "--key", "s", "|",
         "recs-xform", '$r->{k}{c}+=10; {{v}}=$r->{k}{c}; delete $r->{k}'],
        ["recs-xform", 'my $h={}; $h->{me}=$h; {{h}}=$h', "|", "recs-xform",
         '{{ok}}=($r->{h}{me}{me}{me}==$r->{h})?1:0; delete $r->{h}'],
    ]):
        yield case(["chain", *steps], '{"s":"aa","n":8}\n{"s":"bb","n":2}\n{"s":"cc","n":6}\n',
                   f"review thirty four Perl operands {i}")
    for i, steps in enumerate([
        ["recs-xform", "-m", "Time::Piece", "{{t}}=Time::Piece::gmtime(86400*{{n}}); {{u}}=Time::Piece::gmtime(172800)",
         "|", "recs-grep", "$r->{t} > $r->{u}", "|", "recs-eval", "{{s}}"],
        ["recs-xform", "my $p={name=>'x'}; push @{$p->{kids}},{up=>$p}; {{t}}=$p", "|", "recs-eval", "$r->{t}{kids}[0]{up}{name}"],
        ["recs-xform", "my $a=[1]; {{p}}=$a; {{q}}=$a", "|", "recs-xform", "push @{$r->{p}},2; {{l}}=scalar @{$r->{q}}"],
        ["recs-xform", r'$main::f="@"; {{e}}="a\@b"', "|", "recs-decollate", "--dldeaggregator", '_split("e",$main::f,"o")'],
    ]):
        yield case(["chain", *steps], '{"s":"a","n":1}\n{"s":"c","n":4}\n',
                   f"review thirty four chain values {i}")
    for i, tail in enumerate([["recs-tojsonarray"], ["recs-totable", "-k", "s,b"], ["recs-tohtml", "--keys", "s,b"],
                              ["recs-delta", "-k", "b"], ["recs-collate", "-a", "m=avg,b"]]):
        yield case(["chain", "recs-xform", "-M", "Math::BigInt", "{{b}}=Math::BigInt->new({{n}}*2)", "|", *tail],
                   '{"s":"x","n":4}\n{"s":"y","n":-2}\n{"s":"z","n":0}\n',
                   f"review thirty four live operands {i}")
    for key in ("u/n=-n", "u/n=n,u/a"):
        yield case(["chain", "recs-stream2table", "--field", "g", "|", "recs-sort", "-k", key,
                    "|", "recs-eval", 'ref({{u}})." ".{{u}}->get("n")'],
                   '{"g":"u","n":3,"a":2}\n{"g":"v","n":9}\n{"g":"u","n":5,"a":1}\n',
                   "review thirty two sorted record types "+key)
    for agg, path in (("recs", "recs/#0"), ("lastrec", "lastrec"), ("firstrec", "firstrec")):
        yield case(["chain", "recs-collate", "-a", agg, "|", "recs-xform",
                    '{{f}}={{'+path+'}}->get("a")'], pair, f"review thirty one chain record {agg}")
    yield case(["collate", "-A", "r=array([<<{{a}}>>,<<{{s}}>>])"], pair,
               "review thirty one array reference as key")
    for i, code in enumerate([
        'xform(ii_agg(<<undef>>,<<$r>>),<<ref $r>>)',
        'ii_agg(<<undef>>,<<$r>>,<<$a->rename("a","other"); $a>>)',
        'mr_agg(<<$r>>,<<$a->{a}>$b->{a}?$a:$b>>,<<ref $a>>)',
        '1 && ii_agg(<<undef>>,<<$r>>,<<$a->get("s")>>)',
        'ii_agg(<<[]>>,<<[@$a,$r]>>,<<$a->[0]->get("s")>>)',
        'ii_agg(<<{}>>,<<$a->{foo}=$r; $a>>,<<$a->{foo}->get("s")>>)',
        'xform(first("k"),<<ref $r>>)',
        'xform(firstrec(),<<$r->remove("s"); $r>>)',
        'xform(recformin("a"),<<{{s}}>>)',
        'xform(subset_agg(<<{{b}}>2>>,firstrec()),<<$r->prune_to("s"); $r>>)',
        '1 && mr_agg(<<{{a}}>>,<<$a+$b>>)',
        '1 && for_field(qr/^a/,<<sum($f)>>)',
        'sum("a"); # 1 << 2',
        'my $k=1; sum(<<k|{{a}}+$k>>); # <<k|{{b}}>>',
        'array("s"); # <<x>>',
        '1 && ii_agg(<<[]>>,<<[@$a,{{s}}]>>,<<join "+",@$a>>)',
        '0 or mr_agg(<<{{a}}>>,<<$a+$b>>)',
        'xform(recformax("a"),<<ref $r>>)',
        'sub {return subset_agg(<<{{a}}>0>>,xform(recformax("b"),<<ref $r>>))}->()',
        'xform(firstrec(),<<$r->get("s")>>)', 'xform(lastrec(),<<ref $r>>)',
        'xform(records(),<<ref $r->[0]>>)', 'xform(array(rec()),<<$r->[1]->get("a")>>)',
        'xform(vk("s",rec()),<<ref $r->{foo}>>)',
        'my $g=firstrec(); xform($g,<<ref $r>>)',
    ]):
        yield case(["collate", "-A", "r="+code], pair.replace('{"a":', '{"k":{},"a":'),
                   f"review thirty computed and record values {i}")
    yield case(["chain", "recs-tocsv", "|", "recs-fromcsv", "--header"], pair,
               "review twenty nine CSV header between connected stages")
    yield case(["sort", "-k", "a,b/#0"], '{"a":1}\n{"a":2}\n{"a":3,"b":true}\n{"a":3,"b":[2]}\n',
               "review twenty nine late invalid sort key")
    yield case(["toprettyprint", "--keys", "!!f"], '{"k":{"x":1,"y":[1,2]}}\n',
               "review twenty nine pretty prefix")
    for i, code in enumerate([
        '(ct(),subset_agg(<<{{a}}>0>>,ii_agg(<<7>>,<<$a+{{a}}>>,<<$a*2>>)))[1]',
        'undef // subset_agg(<<{{a}}<9>>,ii_agg(<<0>>,<<$a+{{a}}>>,<<$a*2>>))',
        'LBL: for (1) { next LBL } # {{a}} "x\n my $str="a;b"; 1 ? sum("a") : ct()',
        'undef // _first(<<({{a}}>1?1:0)>>)',
        'if (1) { ii_agg(<<0>>,<<$a+{{a}}>>) } else { ct() }',
        'sum("a"); __END__ x', 'sum("a"); __DATA__ x', 'sum("__END__")',
    ]):
        yield case(["collate", "-A", "r="+code], pair, f"review twenty nine computed fallback {i}")
    if perl and subprocess.run(
        [perl, "-MHTTP::Request", "-MLWP::UserAgent", "-MList::MoreUtils", "-MXML::Twig", "-e", "1"],
        capture_output=True
    ).returncode == 0:
        for i, xml in enumerate([
            '<b><![CDATA[x]]> <![CDATA[y]]></b>', '<b> <!-- space --> </b>',
            '<b> <?pi x?> z</b>', '<b id="1">\n  <!-- note -->\n  new value\n</b>',
            '<b id="1"><!-- note -->\n  &gt; text</b>', '<b>x<!-- note -->  y</b>',
            '<b><![CDATA[text]]></b>', '<b> <![CDATA[ a<b ]]> </b>', '<b> <![CDATA[x]]></b>',
            '<b><![CDATA[a]]><![CDATA[b]]></b>', '<b>x<![CDATA[a]]>y</b>',
            '<b><q>t<![CDATA[hi]]></q></b>', '<b><![CDATA[x]]> </b>',
            '<b content="a">x</b>', '<b><q>one</q><q/></b>',
            '<b><![CDATA[ e ]]>&#65;a b</b>', '<b>\n  &lt;x&gt;\n</b>',
            '<b>a<q>z</q>\n  </b>', '<b>a<![CDATA[y]]>&amp;\n  </b>',
        ]):
            yield case(["fromxml", "--element", "b"], "<r>"+xml+"</r>\n", f"review twenty nine CDATA {i}")
        for i, xml in enumerate(["", "\n", "<r><b>1</b></r><x/>", "<r/>extra"]):
            yield case(["fromxml", "--element", "b"], xml, f"review twenty nine XML document {i}")
    for i, (pattern, data) in enumerate([("(a", "a\n"), ("(a", ""), ("", "x\n0\n")]):
        yield case(["fromre", pattern], data, f"review twenty one fromre {i}")
    for i, data in enumerate(['a,""', 'a, """"', 'a,"""', 'a","', 'a""', 'a",x', 'a",x\n']):
        yield case(["fromcsv", "--quote", "'"], data, f"review twenty one escaped EOF {i}")
    for i, code in enumerate([
        'my $u=Encode::decode("UTF-8", {{s}}); {{n}}=length $u',
        'my $u=decode("UTF-8", {{s}}); {{n}}=length $u',
    ]):
        yield case(["xform", "-MEncode", code], '{"s":"Málaga"}\n{"s":"Łódź"}\n',
                   f"review twenty one decode {i}")
    for i, data in enumerate(['a,b""', 'a,b"', 'a,"b"', 'a,""']):
        yield case(["fromcsv"], data, f"review twenty one final loose quote {i}")
    yield case(["xform", 'binmode STDOUT; print {{s}},"\\n"; 1'], '{"s":"Zoë"}\n',
               "review twenty one raw stdout field")
    yield case(["xform", '{{u}}={{s}}; {{u}}=~s/([^A-Za-z0-9])/sprintf("%%%02X",ord($1))/ge'],
               '{"s":"Málaga"}\n{"s":"Łódź"}\n', "review twenty one percent encoded octets")
    yield case(["grep", '{{s}}=~/$ENV{RECS_UNSET_TEST_PATTERN}/'], '{"s":"ok"}\n',
               "review twenty one empty pattern in environment")
    for i, template in enumerate([
        '<<$f eq "tx" ? sum($f) : max($f)>>',
        '<<my $k=$f; sum($k)>>',
        '<<perc(50,$f)>>',
        'sum("$f")',
        'sum("tx")',
        r'"sum(\$f)"',
        "'sum($f)'",
        'q{sum($f)}',
        '"sum($f)"',
    ]):
        yield case(["collate", "-A", f"r=for_field(qr/^t/, {template})"],
                   '{"tx":3,"ty":4}\n{"tx":5,"ty":1}\n', f"review twenty two field factory {i}")
    for i, code in enumerate([
        'my $k="n"; sum(val(sub { $_[0]{$k} }))',
        '$k="n"; my $v=val(sub { $_[0]{$k} }); sum($v)',
        'my @k=("n","q"); sum(val(sub { my $t=0; $t+=$_[0]{$_} for @k; $t }))',
        'do { my $k="n"; sum(val(sub { $_[0]{$k} })) }',
        'sub mul { $_[0]*3 } sum(val(sub { mul($_[0]{n}) }))',
        '{a=>1,b=>[2,3]}', '[sum("n")]', '{n=>sum("n")}', '[]', '{}',
        'valuation(sub { my $q=shift; $q->{n}+$q->{q} })',
    ]):
        yield case(["collate", "-k", "g", "-A", "r="+code],
                   '{"g":"a","n":4,"q":1}\n{"g":"b","n":7,"q":9}\n',
                   f"review twenty four domain valuation {i}")
    yield case(["decollate", "--dldeaggregator", 'my $k="l"; unarray(val(sub { $_[0]{$k} }),"z")'],
               '{"l":[1,2]}\n{"l":[3]}\n', "review twenty four deaggregation closure")
    for i, code in enumerate([
        'my $m="encode"; {{n}}=length Encode->can($m)->("UTF-8",{{w}}); {{d}}=decode("UTF-8",encode("UTF-8",{{w}}))',
        '{{d}}=decode_utf8(encode_utf8({{w}}))',
        'my $b=encode("UTF-8",{{w}}); {{d}}=decode("UTF-8",$b)',
        'my $t={{w}}; utf8::encode($t); utf8::decode($t); {{d}}=$t; {{eq}}=$t eq {{w}} ? 1 : 0',
    ]):
        yield case(["xform", "-MEncode", code], '{"w":"Zoë"}\n{"w":"日本"}\n{"w":"plain"}\n',
                   f"review twenty four UTF-8 round trip {i}")
    for i, data in enumerate(["", "x\n"]):
        yield case(["frommultire", "--re", "a=("], data, f"review twenty four invalid multire {i}")
    yield case(["xform", "push_record({q=>1}); push_output({q=>2})"], '{"x":1}\n',
               "review twenty four undefined push_record")
    for i, factory in enumerate([
        'my $g=$f; val(sub { $_[0]->{$g} }); sum(val(sub { $_[0]->{$g} * 3 }))',
        'my $key=$f; my $k=2; sum(valuation(sub { $_[0]->{$key} + $k }))',
        'my $g=$f; my $i=0; array(val(sub { $_[0]->{$g} + ++$i }))',
        'max(snip("length {{tag}}"))',
        r'mr_agg(snip("{{tx}}"), snip("\$a+\$b"))',
    ]):
        yield case(["collate", "-k", "group", "-A", f"w=for_field(qr/^t[xy]$/, <<{factory}>>)"],
                   '{"group":"a","tx":3,"ty":4,"tag":"A"}\n{"group":"a","tx":5,"ty":1,"tag":"BC"}\n'
                   '{"group":"b","tx":2,"ty":8,"tag":"DEF"}\n',
                   f"review twenty four field closures {i}")
    field_rows = ('{"__field1":"mine","__field2":4,"rx":30,"tx":7}\n'
                  '{"__field1":"yours","rx":12,"tx":90}\n{"rx":25,"tx":8}\n')
    for i, template in enumerate([
        'for_field(qr/x$/, <<recformax($f)>>)',
        'for_field(qr/^rx$/, <<recs()>>)',
        'for_field(qr/^rx$/, qr/^tx$/, <<firstrec()>>)',
        'for_field(qr/x$/, <<$f eq "rx" ? recformin($f) : lastrec()>>)',
        'for_field(qr/x$/, <<sum(val(sub { $_[0]->{$f} ** 2 }))>>)',
        r'for_field(qr/x$/, <<xform(sum($f), snip("\$r*2"))>>)',
    ]):
        yield case(["collate", "-A", "r=" + template], field_rows,
                   f"review twenty three field records {i}")
    for i, template in enumerate([
        r'for_field(qr/^t/, <<mr_agg(snip("1"), snip("\$a+\$b"))>>)',
        r'for_field(qr/^t/, <<ii_agg(snip("0"), snip("\$a+1"))>>)',
        "mr_agg(snip('1'), snip('$a+$b'), snip('$a*2'))",
        "ii_agg(snip('0'), snip('$a+{{tx}}'))",
    ]):
        yield case(["collate", "-A", "r=" + template],
                   '{"tx":3,"ty":4}\n{"tx":5,"ty":1}\n{"tx":2,"ty":8}\n',
                   f"review twenty three explicit snippet fold {i}")
    for i, code in enumerate([
        r'my $j=JSON::PP->new->utf8; my $m="decode"; {{v}}=$j->$m("[\"{{s}}\"]")->[0] eq "ok" ? 1 : 0',
        r'my $j=JSON::PP->new->utf8; $j->incr_parse("[{{n}},\"{{s}}\"]"); {{v}}=$j->incr_parse->[0]',
        r'my ($d,$n)=JSON::PP->new->utf8->decode_prefix("[{{n}}]{{s}}"); {{v}}=$d->[0]; {{len}}=$n',
    ]):
        yield case(["xform", "-MJSON::PP", code],
                   '{"s":"Zoë","n":1}\n{"s":"Київ 日","n":2}\n{"s":"ok","n":3}\n',
                   f"review twenty three JSON decoder {i}")
    yield case(["collate", "-K", "n=<<CODE\nlen({{g}})\nCODE", "-a", "ct"],
               '{"g":"x"}\n', "review twenty two unterminated key snippet")
    if perl and subprocess.run(
        [perl, "-MApache::Log::Parser", "-e", "1"], capture_output=True
    ).returncode == 0:
        yield case(["fromapache", "--strict", '[[qr/;/,[qw(rhost logname user datetime request status bytes vhost)],sub{1}]]'],
                   'a;-;amy;[11/Mar/2026:08:15:02 +0000];"GET /x HTTP/1.1";200;5;web\n',
                   "review thirty four qr Apache separator")
        yield case(["fromapache", "--fast", '[[qw(refer path agent duration)], "combined", "common"]'],
                   '1.1.1.1 - u [10/Oct/2000:13:55:36 -0700] "GET /k HTTP/1.0" 200 5 "r" "UA x" "a" "1"\n',
                   "review thirty six Apache layout overwrites path")
        yield case(["fromapache", "--fast", '"combined"'],
                   '1.1.1.1 - u [10/Oct/2000:13:55:36 -0700] "GET /k HTTP/1.0" 200 5 "r" "UA x"\n',
                   "review thirty five scalar Apache option")
        yield case(["fromapache", "--strict", '[[qr/(;)/,[qw(rhost logname user datetime request status bytes)],sub{1}]]'],
                   'a;-;amy;[11/Mar/2026:08:15:02 +0000];"GET /x HTTP/1.1";200;5\n',
                   "review thirty five captured Apache separator")
        for i, spec in enumerate(['[["a","b"]]', '[[qw(referer agent userid usertrack)],"combined","common"]']):
            yield case(["fromapache", "--fast", spec],
                       '1.1.1.1 - u [10/Oct/2000:13:55:36 -0700] "GET /k HTTP/1.0" 200 5 "r" "UA x" "uid" "trk"\n'
                       '2.2.2.2 - u [10/Oct/2000:13:55:36 -0700] "GET /k HTTP/1.0" 200 5\n',
                       f"review thirty four fast Apache fields {i}")
        yield case(["fromapache", "--strict", '[["|",[qw(rhost logname user datetime request status bytes vhost)],sub{1}]]'],
                   'a|-|amy|[11/Mar/2026:08:15:02 +0000]|"GET /x HTTP/1.1"|200|5|web\n',
                   "review thirty four empty regex separator match")
        for i, check in enumerate(["", ",sub{my $x=shift; defined($x->{vhost})}",
                                   ',sub{$_[0]{vhost} eq "web"}']):
            layout = r'[["\t",[qw(rhost logname user datetime request status bytes vhost)]'+check+'],"common"]'
            yield case(["fromapache", "--strict", layout],
                       '192.0.2.2\t-\tamy\t[11/Mar/2026:08:15:02 +0000]\t"GET /x HTTP/1.1"\t200\t5\tweb\n'
                       '192.0.2.3\t-\tamy\t[11/Mar/2026:08:15:03 +0000]\t"GET /s HTTP/1.1"\t200\t6\tapi\n'
                       '192.0.2.4 - - [11/Mar/2026:08:15:04 +0000] "GET / HTTP/1.1" 200 1\n',
                       f"review thirty three custom strict Apache layout {i}")
        for i, args in enumerate([[], ['["combined"]'], ['[qw(debug combined common)]'],
                                  ['[qw(common combined)]'], ['["vhost_common"]']]):
            entries = ['"GET /p HTTP/1.1" 200 44 0.021', '"GET / HTTP/1.1" - - "-" "ag ent" 4',
                       '"POST /a b HTTP/2" 20x 1.5 r a', '"GET / HTTP/1.0" 200 - "r" "user" "x"',
                       '"GET / HTTP/1.0" 200 1 "r" "unclosed', '"GET /old" 200 7 "-" "u" 4.5']
            data = "".join('192.0.2.1 - - [11/Mar/2026:08:15:00 +0000] '+v+'\n' for v in entries)
            yield case(["fromapache", "--strict", *args], data+"host "+data.splitlines()[0]+"\n",
                       f"review thirty two strict Apache layouts {i}")
        for i, args in enumerate([[], ["--fast"], ["--fast", '["combined"]'],
                                  ["--fast", "[qw(debug combined common)]"]]):
            yield case(["fromapache", *args],
                       "".join('192.0.2.10 - bob [01/Mar/2025:03:04:05 +0000] '+entry+'\n'
                               for entry in ('"GET /old" 200 15', '"HEAD /" 304 0 "-" "curl/7"',
                                             '"GET /x HTTP/2" - - 1.5 2.5 9', '"GET /x HTTP/1.0" 200 1k 3 "q r"',
                                             '"POST /v HTTP/1.1" abc 77 "ref" "agent',
                                             '"GET /v HTTP/1.1" 200 1 "a "b" c" "d"')),
                       f"review thirty one Apache token fields {i}")
        yield case(["fromapache", "--strict", '["common","combined"]'],
                   '10.0.0.1 - ann [03/Feb/2025:04:05:06 +0000] "GET /q1 HTTP/1.1" 200 41 1234\n',
                   "review thirty strict common Apache prefix")
        yield case(["fromapache"],
                   '10.0.0.2 - bob [12/Mar/2024:10:02:01 +0000] "POST /x HTTP/1.0" 404 - "-" "Mo "z""\n'
                   '10.0.0.3 - bob [12/Mar/2024:10:02:01 +0000] "POST /x HTTP/1.0" 404 - 77\n',
                   "review thirty Apache unescaped quote")
        yield case(["fromapache", "--verbose"],
                   '1.2.3.4 - - [02/Feb/2021:10:00:00 +0530] "-" 408 -\n'
                   '1.2.3.4 - - [02/Feb/2021:10:00:00 +0530] "GET /  HTTP/1.1" 304 -\n',
                   "review twenty three verbose rejected Apache requests")
        yield case(["fromapache", "--strict"],
                   "".join(f'1.2.3.4 - - [02/Feb/2021:10:00:00 +0530] "{req}" 200 42\n'
                           for req in ("GET /x HTTP/2", "POST / HTTP/2.0", "GET  /no-protocol",
                                       "GET /with spaces HTTP/1.1", "GET /odd HTTP/10.1")),
                   "review twenty two strict Apache protocol")
    yield case(["collate", "-A",
                'r=for_field(qr/^t/, qr/^w/, <<$f1 lt $f2 ? cov($f1,$f2) : ct()>>)'],
               '{"tx":3,"ty":4,"w":7}\n{"tx":5,"ty":1,"w":8}\n', "review twenty two pair factory")
    for i, args in enumerate([
        ["xform", "-MJSON::PP", r'{{id}}=JSON::PP->new->utf8->decode("{\"id\":{{n}},\"s\":\"{{s}}\"}")->{id}'],
        ["xform", "-MJSON::PP", r'my $j=JSON::PP->new->utf8; {{ok}}=length $j->decode("[\"{{s}}\"]")->[0]'],
        ["xform", '{{v}}=vec({{s}},3,8)'],
    ]):
        yield case(args, '{"s":"José","n":1}\n{"s":"Łódź","n":2}\n',
                   f"review twenty two byte helpers {i}")
    if cat:
        after_pipe = tmp / "field-after-pipe.json"
        after_pipe.write_text('{"s":"from file"}\n')
        for i, tail in enumerate([
            ["recs-xform", "{{y}}=2", str(after_pipe)],
            ["recs-tocsv", "-k", "s", str(after_pipe)],
            ["recs-xform", "{{y}}=2", "-", str(after_pipe)],
        ]):
            yield case(["chain", "recs-xform", "{{x}}=1", "|", cat, "|", *tail],
                       '{"s":"from pipe"}\n', f"review twenty two file after shell {i}")
