"""Reconstruct the large review inputs without storing 24 MB of JSON lines.

Keep random draws in their original order. Each style shares one stream
across all commands, transports and thread counts.
"""

import json
import random

STR = [
    "",
    "a",
    "b",
    "ab",
    "A",
    "ALL",
    "x y",
    " lead",
    "trail ",
    "10",
    "9",
    "010",
    "1e3",
    "0x1f",
    "-5",
    "3.50",
    "0",
    "0.0",
    "00",
    "1abc",
    "inf",
    "nan",
    "NaN",
    "é",
    "É",
    "ß",
    "日本",
    "😀",
    "e\u0301",
    "a,b",
    'q"q',
    "tab\there",
    "nl\nx",
    "a/b",
    "a|b",
    "<b>&",
    "true",
    "null",
    "\\",
    "'",
    "$x",
    "%s",
    "@l",
    "\u0000z",
    "\u007f",
    "\u2028",
]
NUMT = [
    "0",
    "1",
    "2",
    "3",
    "7",
    "10",
    "-1",
    "-5",
    "100",
    "1.5",
    "2.25",
    "-0.5",
    "0.1",
    "0.2",
    "1e3",
    "1E-3",
    "1.0",
    "2.50",
    "123456789",
    "1000000",
    "99999999999",
    "1e15",
    "1.5e16",
    "1e21",
    "3.14159265358979",
    "0.30000000000000004",
    "-0",
    "1e-7",
    "0.0001",
    "0.00001",
]
SMALLN = ["0", "1", "2", "3", "5", "7", "10", "-1", "-4", "1.5", "2.5", "0.25", "12"]


def js(s):
    return json.dumps(s, ensure_ascii=False)


def scalar(r, small=False):
    x = r.random()
    if x < 0.45:
        return r.choice(SMALLN if small or r.random() < 0.6 else NUMT)
    if x < 0.85:
        return js(r.choice(STR))
    if x < 0.92:
        return "null"
    return r.choice(["true", "false"])


def value(r, d=0):
    x = r.random()
    if d > 2 or x < 0.75:
        return scalar(r)
    if x < 0.88:
        return "[" + ",".join(value(r, d + 1) for _ in range(r.randint(0, 3))) + "]"
    return obj(
        [
            (r.choice(["x", "y", "k", "a b", "é", "0", "xy"]), value(r, d + 1))
            for _ in range(r.randint(0, 3))
        ]
    )


def obj(kv):
    return "{" + ",".join(js(k) + ":" + v for k, v in dict(kv).items()) + "}"


def typed(r):
    """a mostly well-typed record"""
    kv = [
        ("a", r.choice(SMALLN)),
        ("b", r.choice(SMALLN + NUMT[:14])),
        (
            "s",
            js(
                r.choice(
                    [
                        "foo",
                        "bar",
                        "Foo",
                        "baz qux",
                        "",
                        "10",
                        "9",
                        "é",
                        "日本",
                        "a,b",
                        "x\ny",
                    ]
                )
            ),
        ),
        ("n", js(r.choice(["1", "2.0", "10", "-3", "abc", "", "1.50", " 4", "5x"]))),
        ("g", js(r.choice(["p", "q", "r"]))),
        (
            "h",
            obj(
                [
                    ("x", r.choice(SMALLN)),
                    ("y", js(r.choice(["u", "v"]))),
                    ("z", "[1,2]"),
                ]
            ),
        ),
        ("l", "[" + ",".join(r.choice(SMALLN) for _ in range(r.randint(0, 4))) + "]"),
        ("t", r.choice(["true", "false", "null", "1"])),
        ("u", js(r.choice(["é", "É", "ß", "日本", "naïve"]))),
    ]
    return obj([k for k in kv if r.random() < 0.88])


def wild(r):
    return obj(
        [
            (k, value(r))
            for k in r.sample(
                ["a", "b", "c", "k", "abc", "x y", "é", "", "a/b", "#0", "A", "0"],
                r.randint(0, 6),
            )
        ]
    )


def make(style, r):
    mb = 4
    out = []
    n = 0
    i = 0
    while n < mb * 1e6:
        i += 1
        if style == "mixed":
            line = typed(r)
        elif style == "wild":
            line = wild(r)
        elif style == "late":
            # Fuzzy candidates change partway through the stream.
            kv = [
                ("i", str(i)),
                ("g", '"{}"'.format(r.choice("pqr"))),
                ("value", r.choice(SMALLN)),
            ]
            if i > 9000:
                kv = [("va", r.choice(SMALLN))] + kv
            if i % 7 == 0:
                kv = [k for k in kv if k[0] != "value"]
            line = obj(kv)
        elif style == "long":
            line = obj(
                [
                    ("i", str(i)),
                    ("s", js("é" * r.randint(0, 40000))),
                    ("a", r.choice(SMALLN)),
                ]
            )
        elif style == "blank":
            line = r.choice([typed(r), " " + typed(r) + " ", typed(r) + "\r"])
        elif style == "bad":
            line = (
                typed(r)
                if n < mb * 0.7e6
                else r.choice([typed(r)] * 200 + ['{"a":1', "[1]", "{'x':1}"])
            )
        out.append(line)
        n += len(line.encode()) + 1
    return ("\n".join(out) + ("\n" if r.random() < 0.6 else "")).encode()


def generate(name):
    r = random.Random("bigs1")
    small = "".join(typed(r) + "\n" for _ in range(3))
    if name == "small":
        return small.encode()
    for style in ("mixed", "wild", "late", "long", "blank", "bad"):
        data = make(style, r)
        if style == name:
            return data
    raise ValueError(name)


def review_three(name, mixed_escapes=True):
    """Generate the third review's mixed records in the original order."""
    if name == "empty":
        return b""
    if name == "sm":
        return b"".join(b'{"id":%d,"nm":"r%d"}\n' % (i, i) for i in range(5))
    size = 30_000
    if name == "csv":
        return b"id,g,t\n" + b"".join(
            b'%d,"g ""%d""\n,x",t%d\n' % (i, i % 5, i) for i in range(size)
        )
    if name == "txt":
        return b"".join(b"k%d=v%d;z=%d\n" % (i % 3, i, i) for i in range(size))
    rng = random.Random(777)
    lines = []
    for i in range(size):
        row = {
            "id": i,
            "g": rng.choice(["a", "b", "c", "é", "d d"]),
            "v": rng.choice([i, i * 0.25, str(i), None, f"x{i}", -i, i / 7]),
            "n": {"x": i % 7, "y": rng.choice([[1, i], {"z": i}, "s"])},
            "t": f"line {i} {'pad' * rng.randint(0, 30)}",
        }
        if i % 11 == 0:
            del row["v"]
        if i % 501 == 0:
            row["late"] = 1
            row["n"] = {"q": {"w": i}}
        if i % 977 == 0:
            row["t"] = 'nl\n"q"\t,\\ ' + "é" * 500
        lines.append(
            json.dumps(row, ensure_ascii=mixed_escapes and bool(i % 2)).encode() + b"\n"
        )
    if name in ("p1", "p2"):
        return b"".join(lines[:20001] if name == "p1" else lines[20001:])
    if name == "bad":
        lines.insert(22500, b'{"id":,}\n')
    if name == "blank":
        return b"".join(
            v + (b"\n" if i % 100 == 0 else b"") for i, v in enumerate(lines)
        )
    if name == "crlf":
        return b"".join(v[:-1] + b"\r\n" for v in lines)
    if name in ("big", "nonl", "bad", "trunc"):
        return b"".join(lines)[: {"nonl": -1, "trunc": -40}.get(name)]
    raise ValueError(name)


def review_four(seed, count, tail):
    """Rebuild the mixed latency records and optional inserted bad record."""
    rng = random.Random(seed)
    rows = []
    for i in range(count):
        row = {
            "i": i,
            "host": rng.choice(["h1", "h2", "h3", 4]),
            "ms": rng.choice(
                [
                    rng.randint(0, 999),
                    round(rng.random() * 100, 3),
                    str(rng.randint(0, 50)),
                    None,
                ]
            ),
            "ctx": {
                "user": {"id": rng.randint(1, 40)},
                "tags": ["a", "é"][: rng.randint(0, 2)],
            },
        }
        if rng.random() < 0.1:
            del row["ms"]
        if rng.random() < 0.05:
            del row["ctx"]
        if rng.random() < 0.2:
            row["pad"] = "x" * rng.randint(0, 300)
        rows.append(json.dumps(row, ensure_ascii=False))
    if tail:
        rows.insert(tail[0], tail[1])
    return ("\n".join(rows) + "\n").encode("utf-8", "surrogateescape")


def review_five(seed, rows, kind):
    """Recreate the nested numeric streams used by the fifth review."""
    rng = random.Random(seed)
    lines = []
    for i in range(rows):
        row = {
            "i": i,
            "g": rng.choice("abcde"),
            "v": round(rng.uniform(-9, 99), 2),
            "m": {"q": rng.randrange(50), "s": rng.choice(["x", "y,z", None])},
            "l": [rng.randrange(5) for _ in range(rng.randrange(4))],
        }
        text = json.dumps(row, separators=(",", ":"))
        if i == rows - 3:
            if kind == "scalar":
                text = '{"i":%d,"g":"a","v":1,"m":5}' % i
            elif kind == "bytes":
                text = '{"i":%d,"g":"\udce9"}' % i
            elif kind == "junk":
                text = '{"i":%d' % i
        lines.append(text)
    ending = "" if kind == "noeol" else "\n"
    return ("\n".join(lines) + ending).encode("utf-8", "surrogateescape")


def review_six(seed, rows, kind):
    """Recreate the request streams in the sixth independent review."""
    rng = random.Random(f"{seed}:{kind}")
    lines = []
    for i in range(1, rows + 1):
        row = {
            "id": i,
            "region": rng.choice(["eu", "us", "ap", None]),
            "req": {
                "ms": round(rng.expovariate(0.02), 3),
                "bytes": rng.randint(0, 10**7),
                "tags": [rng.choice("pqr") for _ in range(rng.randint(0, 3))],
            },
            "st": rng.choice([200, 200, "200", 404, "500", None]),
        }
        if rng.random() < 0.02:
            del row["req"]["ms"]
        if rng.random() < 0.01:
            row["note"] = rng.choice(["é" if seed % 2 == 0 else "e", 'a,"b"', "multi\nline", ""])
        lines.append(json.dumps(row, ensure_ascii=rng.random() < 0.5))
    if kind == "scalar":
        lines[-rows // 20] = '{"id":-1,"region":"eu","req":"timeout","st":200}'
    elif kind == "badjson":
        lines[-rows // 20] = '{"id":-1,"region":'
    elif kind == "utf8":
        lines[-rows // 20] = '{"id":-1,"region":"\udcff"}'
    return ("\n".join(lines) + "\n").encode("utf-8", "surrogateescape")


def review_seven(seed, rows, kind):
    """Recreate the sparse records in the seventh independent review."""
    rng = random.Random(seed)
    lines = []
    for i in range(1, rows + 1):
        row = {
            "id": i,
            "g": rng.choice("abcdefgh"),
            "n": rng.randint(-50, 500),
            "f": round(rng.random() * 100, 3),
            "s": rng.choice(["x", "y z", "", "10", "é" if seed % 2 else "e", None]),
        }
        if rng.random() < 0.7:
            row["m"] = {
                "v": rng.choice([1, 2.5, "3", "007", None]),
                "w": rng.choice(["p", "q"]),
            }
        if rng.random() < 0.3:
            row["l"] = [rng.randint(0, 9) for _ in range(rng.randint(0, 4))]
        lines.append(json.dumps(row, ensure_ascii=False))
    if kind == "badjson":
        lines[rows - rows // 10] = '{"id":'
    elif kind == "badutf":
        lines[rows - rows // 10] = '{"id":9,"g":"\udcff"}'
    return ("\n".join(lines) + "\n").encode("utf-8", "surrogateescape")


def review_eight(seed, rows, kind):
    """Recreate the late-binding tests in the eighth independent review."""
    rng = random.Random(seed)
    lines = []
    for i in range(1, rows + 1):
        row = {
            "id": i,
            "g": f"g{rng.randint(0, 7)}",
            "v": rng.choice([
                rng.randint(-99, 9999), rng.randint(0, 400) / 4,
                str(rng.randint(1, 50)), None,
            ]),
        }
        if kind != "sparse" or i > rows * 0.6:
            row["m"] = (
                {"p": rng.randint(0, 9), "d": {"q": rng.randint(0, 3)}}
                if rng.random() < 0.8 else {}
            )
        if rng.random() < 0.5:
            row["l"] = [rng.randint(0, 9) for _ in range(rng.randint(0, 4))]
        if rng.random() < 0.3:
            row["s"] = "é,x" * rng.randint(1, 3)
        lines.append(json.dumps(row, ensure_ascii=False))
    if kind == "badjson":
        lines[int(rows * 0.7)] = '{"id":oops}'
    elif kind == "bad8":
        lines[int(rows * 0.7)] = '{"id":7,"s":"\udce9"}'
    return ("\n".join(lines) + "\n").encode("utf-8", "surrogateescape")


def review_nine(seed, rows, kind):
    """Recreate JSON or CSV from the ninth review, preserving RNG call order."""
    rng = random.Random(seed)
    alphabet = 'abc "\\/\t' if kind.startswith("ascii") else 'abc é"\\/\t€'
    lines = []
    for i in range(rows):
        row = {
            "id": i,
            "host": f"h{rng.randint(0, 40)}",
            "ms": rng.choice([
                rng.randint(0, 5000), round(rng.random() * 100, 3),
                str(rng.randint(0, 99)),
            ]),
            "net": {
                "in": rng.randint(0, 99),
                "q": [rng.randint(0, 3) for _ in range(rng.randint(0, 3))],
            },
            "msg": "".join(rng.choice(alphabet) for _ in range(rng.randint(0, 12))),
        }
        if rng.random() < 0.2:
            row["ms_total"] = rng.randint(0, 9)
        if rng.random() < 0.1:
            del row["ms"]
        if rng.random() < 0.05:
            row["net"] = None
        lines.append(json.dumps(row, ensure_ascii=rng.random() < 0.5, separators=(",", ":")))
    if kind.endswith("-csv"):
        lines = [
            f'{rng.randint(0, 99)},"v{rng.randint(0, 9)}, x",{rng.random():.4f}'
            for _ in range(rows)
        ]
    return ("\n".join(lines) + "\n").encode()


def review_ten(seed, rows):
    """Recreate the multiplex input shared by file and pipe probes."""
    rng = random.Random(seed)
    hosts = [f"web{i}" for i in range(7)]
    lines = []
    for i in range(rows):
        row = {
            "h": rng.choice(hosts),
            "id": i,
            "ms": rng.randint(1, 5000),
            "lvl": rng.choice(["info", "warn", "error"]),
            "msg": "m" * rng.randint(0, 60) + str(i),
        }
        if rng.random() < 0.3:
            row["ms_max"] = rng.randint(1, 9999)
        if rng.random() < 0.5:
            row["net"] = {
                "rx": rng.randint(0, 9**6),
                "rx_err": rng.randint(0, 5),
                "if": [
                    {"n": f"eth{j}", "b": rng.random()}
                    for j in range(rng.randint(0, 3))
                ],
            }
        if rng.random() < 0.05:
            del row["h"]
        if rng.random() < 0.05:
            row["ms"] = None
        lines.append(json.dumps(row) + "\n")
    return "".join(lines).encode()


def review_eleven(seed, rows, kind):
    """Emit the same bytes for redirected, piped and paced input."""
    rng = random.Random(seed)
    data = bytearray()
    for i in range(1, rows + 1):
        row = {"id": i, "host": f"h{rng.randrange(6)}"}
        if rng.random() < 0.85:
            row["mem_used"] = rng.randrange(1000)
        if rng.random() < 0.3:
            row["mem"] = rng.randrange(1000)
        if rng.random() < 0.7:
            row["net"] = {"rx_b": rng.randrange(99)}
            if rng.random() < 0.4:
                row["net"]["rx"] = rng.randrange(9)
        if rng.random() < 0.2:
            row["tag"] = rng.choice(["α", 'é"q', "a,b", "", None])
        if kind == "kv":
            text = f"{row['host']}={row.get('mem', '')};{i}"
        elif kind == "bad" and i == rows * 3 // 4:
            data.extend(b'{"id":%d,"tag":"\xff"}\n' % i)
            continue
        else:
            text = json.dumps(row, ensure_ascii=False, separators=(",", ":"))
        data.extend((text + "\n").encode())
    return bytes(data)


def review_twelve(seed, rows, kind):
    """Review 12 used the same JSON records in pipes and redirects."""
    rng = random.Random(seed)
    data = bytearray()
    for i in range(1, rows + 1):
        if kind == "uniform":
            row = {
                "seq": i,
                "svc": rng.choice(["api", "auth", "img"]),
                "ms": round(rng.random() * 500, 3),
                "st": rng.choice([200, 200, 404, 500]),
            }
        elif kind == "mixed":
            row = {"id": i, "host": rng.choice(["web1", "web2", "db1", "cache"])}
            if rng.random() < 0.7:
                row["mem_used"] = rng.randint(1, 9999)
            if rng.random() < 0.4:
                row["mem"] = rng.randint(1, 99)
            if rng.random() < 0.5:
                row["lat"] = {"p50": rng.randint(1, 50), "p99": rng.randint(50, 900)}
            if rng.random() < 0.3:
                row["tags"] = [rng.choice("abc") for _ in range(rng.randint(0, 3))]
        else:
            raise ValueError(kind)
        data.extend((json.dumps(row, separators=(",", ":")) + "\n").encode())
    return bytes(data)


def review_thirteen(seed, rows):
    """Generate the service records used for file, pipe and paced reads."""
    rng = random.Random(seed)
    data = bytearray()
    for i in range(rows):
        row = {
            "id": i,
            "h": rng.choice(["web1", "web2", "db"]),
            "lat": rng.choice([
                rng.randint(0, 500), round(rng.random() * 9, 2),
                str(rng.randint(1, 99)), None,
            ]),
            "u": {
                "nm": rng.choice(["ann", "bob", "é", ""]),
                "tags": rng.sample(["a", "b", "c"], rng.randint(0, 3)),
            },
        }
        if i > rows // 2 and rng.random() < 0.3:
            row["latency"] = rng.randint(1, 9)
        if rng.random() < 0.1:
            del row["lat"]
        if rng.random() < 0.2:
            row["path/x"] = rng.choice(["p", "q"])
        keys = list(row)
        rng.shuffle(keys)
        text = json.dumps({k: row[k] for k in keys}, ensure_ascii=rng.random() < 0.5)
        data.extend((text + "\n").encode())
    return bytes(data)
