#!/usr/bin/env python3
"""Byte, diagnostic and status comparisons at the public JSONL boundary."""
import argparse
import json
import os
from pathlib import Path
import random
import subprocess as sp

COMMANDS = [
    ["grep", "1"], ["grep", "{{value}} > 9"], ["grep", "--lang", "fast", ".value > 9"],
    ["xform", "{{adjusted}} = {{value}} + 1"], ["xform", "{{value}} = {{value}} * 2"],
    ["xform", "--lang", "fast", ".more = .value + 2"],
    ["eval", "{{value}} * 3"], ["tocsv", "-k", "team,value,text"],
    ["sort", "-k", "value=n"], ["sort", "-r", "-k", "team,value=-n"],
    ["collate", "-k", "team", "-a", "count", "-a", "sum,value", "-a", "max,value"],
    ["collate", "-k", "team,ok", "-a", "first,text", "-a", "last,text", "-a", "min,value"],
]


def records(rng, count):
    for i in range(count):
        # Alternate repeated shapes with changes late in a record. The
        # command keys stay scalar. Untouched values need full validation.
        v = rng.randrange(-1_000_000, 1_000_000)
        s = rng.choice(["hello", "\0", "😀\t'\r\n", "שלום", "a,b", '"quoted"', "\\", "é", ""])
        row = dict(value=v, team=str(i % 7), text=s, ok=bool(i % 2),
                   arr=[None, {"z": s, "a": [False, v]}])
        case = (i // 32) % 9
        if case == 1:
            row["other"] = {"k": i, "empty": {}, "l": []}
        elif case == 2:
            row = dict(reversed(row.items()))
        elif case == 3:
            row.update({f"k{j}": j + i for j in range(120)})
        elif case == 4:
            row["value"] = v / 8
        elif case == 5:
            row["value"] = str(v)
        elif case == 6:
            row.pop("arr")
            row["key" + str(i)] = None
        elif case == 7:
            row = {"م": s, "a/b": None, "": False, **row}
        else:
            row["plain"] = v * 0.013
        yield (json.dumps(row, ensure_ascii=case == 8, separators=None if case == 1 else (",", ":"))
               + ("\r\n" if case == 2 else "\n")).encode()


def failures(rng, n):
    seed = '{"team":"α","value":18,"text":"a\\t🌲","a":[-1.25e-03,{"q":true}]}'.encode()
    prefix = (seed + b"\n") * 12
    for token in [b"-", b"01", b".1", b"1.", b"+2", b"1e", b"1e+", b"NaN", b"Infinity",
                  b"[1,]", b'{"x":}', b'"\\uD800"', b'"\\uDC00"', b'"\\q"', b'"\x00"',
                  b'"\xc0\xaf"', b'"\xff"', b'"\t"', b'"\xe2\x82"', b'true0', b'null\0']:
        yield prefix + seed.replace(b"-1.25e-03", token) + b"\n" + seed
    for end in range(1, len(seed)):
        yield prefix + seed[:end]
    for _ in range(n):
        s = bytearray(seed)
        j = rng.randrange(1, len(s))
        if rng.getrandbits(1):
            del s[j]
        else:
            s[j] = rng.randrange(256)
        yield prefix + s + b"\n" + seed


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path, default=Path("native/target/release/recs"))
    parser.add_argument("--before", type=Path)
    parser.add_argument("--rows", type=int, default=4096)
    parser.add_argument("--mutations", type=int, default=128)
    args = parser.parse_args()
    rng = random.Random(73021)
    checked = 0

    def run(binary, cmd, data, backend):
        env = dict(os.environ, RAYON_NUM_THREADS="2", RECS_JSON_BACKEND=backend,
                   RECS_TRACE_BACKEND="1", HARNESS_ACTIVE="1")
        p = sp.run([binary, *cmd], input=data, capture_output=True, timeout=30, env=env)
        assert p.returncode >= 0 and p.stderr.startswith(b"recs-backend=rust\n"), (cmd, p.returncode)
        return p.stdout, p.stderr, p.returncode

    def compare(cmd, data, backend="XS"):
        nonlocal checked
        result = run(args.candidate, cmd, data, backend)
        if args.before:
            other = run(args.before, cmd, data, backend)
            for channel, a, b in zip(("stdout", "stderr", "status"), result, other):
                if a != b:
                    if channel == "status":
                        raise AssertionError((cmd, backend, a, b))
                    pos = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
                    raise AssertionError((cmd, backend, channel, pos, a[pos:pos+100], b[pos:pos+100],
                                          data[-160:]))
        checked += 1
        return result

    valid = b"".join(records(rng, args.rows))
    output, err, status = compare(["grep", "--lang", "fast", "1"], valid)
    assert status == 0 and err == b"recs-backend=rust\n"
    assert list(map(json.loads, valid.splitlines())) == list(map(json.loads, output.splitlines()))
    for backend in ("XS", "PP", "JSONXS"):
        for cmd in COMMANDS:
            assert compare(cmd, valid, backend)[2] == 0
        # Negative zero and wide tokens, including fractions that round to
        # integers and whole exponents outside the exact binary64 range.
        numbers = [b"1", b"-0", b"0.0", b"-0.0", b"1e-400", b"1.50", b"1.99e+1",
                   b"-9223372036854775808", b"18446744073709551616", b"9007199254740993.0",
                   b"1.000000000000000001e18", b"1.234567890123456789e-005", b"1e400", b"8"*400]
        numeric = b"".join(b'{"value":' + v + b',"x":[' + v + b'],"team":"a"}\n'
                           for v in numbers * 4)
        for cmd in (COMMANDS[0], COMMANDS[1], COMMANDS[2], COMMANDS[3], COMMANDS[5], COMMANDS[6]):
            compare(cmd, numeric, backend)
        for obj in [b'{"x":2,"x":3}', b'{"x":2,"\\u0078":3}', b'{"x":{"a":1,"a":2}}']:
            compare(COMMANDS[0], (obj + b"\n") * 10, backend)
        for trial, data in enumerate(failures(rng, args.mutations)):
            # A late failure must preserve the entire valid output prefix,
            # the diagnostic text, and the correct nonzero exit status.
            compare(COMMANDS[trial % len(COMMANDS)], data, backend)
    # Exercise output for both sides of a vector boundary, a record across
    # multiple I/O buffers and a final record without a terminator.
    huge = b'{"value":42,"text":"' + b"x" * (4 * 1024 * 1024 + 15) + b'"}'
    for cmd in (COMMANDS[0], COMMANDS[3], COMMANDS[7]):
        compare(cmd, huge + b"\n" + huge)
    print(f"{checked} command checks, {args.rows} records compared with Python json")


if __name__ == "__main__":
    main()
