"""Stable reduced cases from the exploratory reviews, run through the real CLIs."""

import json


def cases(Case):
    def case(args, data, description):
        return Case("review replay " + description, args, data.encode())

    pair = '{"a":1,"b":2,"s":"foo"}\n{"a":3,"b":4,"s":"bar"}\n'
    for description, args in [
        ("low precedence not", ["grep", "not {{a}} == 1 and {{b}} == 2"]),
        ("parenthesized not", ["grep", "not({{a}} == 1) || 1"]),
        ("scalar range", ["eval", "1..2"]),
        ("negative expression", ["eval", "-{{a}}"]),
        ("empty expression", ["eval", ""]),
        ("quoted spec", ["xform", '{{q}} = "pre {{s}} {{a}}"']),
        ("single quoted spec", ["xform", "{{q}} = '{{a}}'"]),
        ("regex interpolation", ["grep", "{{s}} =~ /{{s}}/"]),
        ("list context match", ["xform", "({{q}}) = {{s}} =~ /f(o)/"]),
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
    yield case(["fromjsonarray"], '[1,"k",null,{"x":1}]', "mixed array entries")
    yield case(["decollate", "-d", "unarray,l,x:unhash,x,k"], '{"l":[1]}\n', "nested error")
    yield case(["sort", "-k", "a=n,b=n"], '{"a":2}\n{"a":1}\n{"a":1,"b":3}\n', "lazy comparator")
    yield case(["grep", "-A", "1", "int({{a}}) > 0"], '{"a":1}\n{}\n', "context missing key")
    # A failed record once ran twice and could panic if a reference's
    # address gave a different regex result on the second evaluation.
    # Keep this failure deterministic by testing the reference type.
    yield case(["xform", "{{q}} = {{s}} =~ /^HASH/ || {{n}} % 0"],
               '{"s":{}}\n{"s":[]}\n', "one failure after emitted prefix")

    for n in (1, 2, 7):
        data = "".join(json.dumps({"key": i // 2, "v": i}) + "\n" for i in range(n))
        yield case(["sort", "-k", "key=n,missing,v=-n"], data, f"tie group length {n}")
