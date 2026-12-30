#!/usr/bin/env python3
"""Byte, diagnostic and status comparisons at the public JSONL boundary."""
import argparse
import json
import os
from pathlib import Path
import random
import subprocess as sp
import sys
import tempfile

GROUP = ["collate", "-k", "team", "-a", "count", "-a", "sum,value", "-a", "max,value"]
COMMANDS = [
    ["grep", "1"], ["grep", "{{value}} > 9"], ["grep", "--lang", "fast", ".value > 9"],
    ["xform", "{{adjusted}} = {{value}} + 1"], ["xform", "{{value}} = {{value}} * 2"],
    ["xform", "--lang", "fast", ".more = .value + 2"],
    ["eval", "{{value}} * 3"], ["tocsv", "-k", "team,value,text"],
    ["sort", "-k", "value=n"], ["sort", "-r", "-k", "team,value=-n"],
    GROUP,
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
        yield True, prefix + seed.replace(b"-1.25e-03", token) + b"\n" + seed
    for end in range(1, len(seed)):
        yield True, prefix + seed[:end]
    for _ in range(n):
        s = bytearray(seed)
        j = rng.randrange(1, len(s))
        if rng.getrandbits(1):
            del s[j]
        else:
            s[j] = rng.randrange(256)
        # Some mutations still produce legal JSON, including changes
        # inside a string. Compare the full result when given a control.
        yield False, prefix + s + b"\n" + seed


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--candidate", type=Path, default=Path("native/target/release/recs"))
    parser.add_argument("--before", type=Path)
    parser.add_argument("--rows", type=int, default=4096)
    parser.add_argument("--mutations", type=int, default=128)
    parser.add_argument("--benchmark-corpora", action="store_true",
                        help="only compare the six benchmark commands on small samples of each corpus")
    args = parser.parse_args()
    rng = random.Random(73021)
    checked = 0

    def run(binary, cmd, data, backend, regular=False, threads=2):
        env = dict(os.environ, RECS_THREADS=str(threads), RAYON_NUM_THREADS=str(threads), RECS_JSON_BACKEND=backend,
                   RECS_TRACE_BACKEND="1", HARNESS_ACTIVE="1")
        for flag in ("RECS_PIPE_HANDOFF", "RECS_CHAIN_HANDOFF", "RECS_JOBS_GRAIN",
                     "RECS_JOBS_FORCE", "RECS_TRACE_JOBS"):
            env.pop(flag, None)
        options = dict(capture_output=True, timeout=30, env=env)
        if regular:
            with tempfile.TemporaryFile() as source:
                source.write(data)
                source.seek(0)
                p = sp.run([binary, *cmd], stdin=source, **options)
        else:
            p = sp.run([binary, *cmd], input=data, **options)
        assert p.returncode >= 0 and p.stderr.startswith(b"recs-backend=rust\n"), (cmd, p.returncode)
        return p.stdout, p.stderr, p.returncode

    def compare(cmd, data, backend="XS", regular=False, threads=2, expected=None):
        nonlocal checked
        result = run(args.candidate, cmd, data, backend, regular, threads)
        if regular:
            assert result == run(args.candidate, cmd, data, backend), (cmd, backend)
        if args.before:
            other = expected if expected is not None else run(args.before, cmd, data, backend, regular)
            for channel, a, b in zip(("stdout", "stderr", "status"), result, other):
                if a != b:
                    if channel == "status":
                        raise AssertionError((cmd, backend, a, b))
                    pos = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
                    raise AssertionError((cmd, backend, channel, pos, a[pos:pos+100], b[pos:pos+100],
                                          data[-160:]))
        checked += 1
        return result

    if args.benchmark_corpora:
        if not args.before:
            parser.error("--benchmark-corpora needs --before")
        # Timings discard output. Independently check all output bytes
        # on a bounded sample using exactly the same generator and argv.
        sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "bench"))
        from json_stream import CASES, CHURN, COMMANDS as cases, Corpus, SHAPES
        for shape in SHAPES + CHURN:
            data = b"".join(Corpus(shape, 2_500_000).blocks(1))
            for backend in ("XS", "PP", "JSONXS"):
                for case in cases:
                    cmd = CASES[case]
                    expected = run(args.before, cmd, data, backend, threads=1)
                    assert expected[1:] == (b"recs-backend=rust\n", 0), (shape, backend, case)
                    for threads in (1, 2):
                        compare(cmd, data, backend, threads=threads, expected=expected)
        print(f"{checked} benchmark command checks against the single-thread control")
        return

    valid = b"".join(records(rng, args.rows))
    output, err, status = compare(["grep", "--lang", "fast", "1"], valid)
    assert status == 0 and err == b"recs-backend=rust\n"
    assert list(map(json.loads, valid.splitlines())) == list(map(json.loads, output.splitlines()))
    # Reuse a field across every scalar kind, including borrowed CSV text
    # and values that require conversion before arithmetic or output.
    scalars = [None, False, True, 2, -7, "007", "5.5", 1.75, "a\nb", ""]
    typed = b"".join(
        json.dumps(dict(team=f"t{i % 3}", value=v, text=scalars[-i % len(scalars)],
                        ok=True, pairs=[v, {"v": v}]), separators=(",", ":")).encode() + b"\n"
        for i, v in enumerate(scalars * 100)
    )
    # Keep the compact path active through an unusual or broken last
    # field. Every earlier field still has a valid number and team.
    churn = b"".join(
        b'{"team":"a","value":1,"k%d":[{},{"v":[true,0]}]}\n' % i for i in range(120)
    )
    # Reuse the compact reader through a full backoff interval. Follow a
    # wide row with a key that needs decoding, then a short row. Finally
    # keep the same keys long enough for layout prediction to resume.
    alternating = bytearray()
    canonical = bytearray()
    for i in range(8400):
        key = f"event{i}" if i < 8300 else "event"
        row = {key: i, "value": i % 41, "team": f"t{i % 4}"}
        if i < 8300 and i % 64 == 0:
            row.update({f"x{j}": j for j in reversed(range(40))})
        line = json.dumps(row, separators=(",", ":")).encode()
        if i < 8300 and i % 64 == 1:
            line = line.replace(b'"team"', b'"te\\u0061m"')
        alternating.extend(line + b"\n")
        canonical.extend(json.dumps(row, separators=(",", ":"), sort_keys=True).encode() + b"\n")
    for backend in ("XS", "PP", "JSONXS"):
        for cmd in (COMMANDS[0], COMMANDS[3], COMMANDS[6], COMMANDS[7], COMMANDS[8], GROUP):
            output, err, status = compare(cmd, alternating, backend, threads=1)
            assert status == 0 and err == b"recs-backend=rust\n", (cmd, backend, err)
            if cmd == COMMANDS[0]:
                assert output == canonical, backend
        for cmd in COMMANDS:
            assert compare(cmd, valid, backend)[2] == 0
            compare(cmd, typed, backend)
        for tail in (b'[{"a":2,"a":3}]', b'[{"v":[1,]}]', b'["\xff"]', b'[[[0]]'):
            data = churn + b'{"team":"a","value":2,"last":' + tail + b"}\n"
            for cmd in (COMMANDS[0], COMMANDS[7], COMMANDS[8], GROUP):
                output, err, status = compare(cmd, data, backend)
                if tail.startswith(b'[{"a"'):
                    # A repeated key keeps its last value, and that is
                    # reported. Perl with an XS JSON module refused it.
                    assert status == 0 and b"more than once" in err, (backend, cmd, err)
                else:
                    assert status != 0, (backend, cmd, err)
        # Switch between cached, compact and full records. A missing
        # operand must restart before updating any part of the group.
        changing = [
            b'{"team":"a","value":2,"other":true}',
            b'{"team":"a","value":3,"other":false}',
            b'{"team":"b","value":4,"other":true}',
            b'{"team":"a","other":false}',
            b'{"team":"a","value":null}',
            b'{"te\\u0061m":"b","value":1}',
        ]
        changing.extend(b'{"team":"b","value":1,"k%d":null}' % i for i in range(128))
        output, err, status = compare(GROUP, b"\n".join(changing), backend)
        assert status == 0 and err == b"recs-backend=rust\n", (backend, err)
        assert list(map(json.loads, output.splitlines())) == [
            {"team": "a", "count": 4, "sum_value": 5, "max_value": 3},
            {"team": "b", "count": 130, "sum_value": 133, "max_value": 4},
        ], (backend, output)
        # A non-object can warn during block decoding. If a later record
        # fails, preserve the full sequence of diagnostics from that block.
        for first, middle in [(b"[]", b"{}"), (b"{}", b" \t[]"), (b"{}", b"[1,2]")]:
            data = first + b"\n" + middle + b"\n{\n"
            output, err, status = compare(["collate", "-a", "count"], data, backend)
            assert not output and status == 255, (backend, status, err)
            assert b"Odd number of elements in anonymous hash" in err
            assert b"invalid record:" in err and b"line 3 " in err
        # Negative zero and wide tokens, including fractions that round to
        # integers and whole exponents outside the exact binary64 range.
        numbers = [b"1", b"-0", b"0.0", b"-0.0", b"1e-400", b"1.50", b"1.99e+1",
                   b"-9223372036854775808", b"18446744073709551616", b"9007199254740993.0",
                   b"1.000000000000000001e18", b"1.234567890123456789e-005", b"1e400", b"8"*400]
        numeric = b"".join(b'{"value":' + v + b',"x":[' + v + b'],"team":"a"}\n'
                           for v in numbers * 4)
        for cmd in (COMMANDS[0], COMMANDS[1], COMMANDS[2], COMMANDS[3], COMMANDS[5], COMMANDS[6]):
            compare(cmd, numeric, backend)
        # Force the layout cache to back off. Exercise scalar projection
        # and untouched decimal lexemes on the same changing-key rows.
        irregular = [
            b'{ "team": "a", "value": ' + v + b', "amount": ' + numbers[-2 - i % 12]
            + b', "text": "a\\n\\t\\u0000b", "field %d": true }' % i
            for i, v in enumerate(numbers * 18)
        ]
        data = b"\r\n".join(irregular) + b"\r\n"
        for cmd in [*COMMANDS[:9], ["grep", "--lang", "fast", "1"],
                    ["tocsv", "-k", "value,text,amount,missing"]]:
            compare(cmd, data, backend)
        compare(["fromjsonarray"], b"[" + b",".join(irregular) + b"]\n", backend)
        for obj in [b'{"x":2,"x":3}', b'{"x":2,"\\u0078":3}', b'{"x":{"a":1,"a":2}}']:
            output, err, status = compare(COMMANDS[0], (obj + b"\n") * 10, backend)
            # The last value is kept, and that is reported once. Perl
            # with an XS JSON module refused the record.
            assert status == 0 and err.count(b"more than once") == 1, (backend, err)
            assert list(map(json.loads, output.splitlines())) == [json.loads(obj)] * 10
        for trial, (invalid, data) in enumerate(failures(rng, args.mutations)):
            # A late failure must preserve the entire valid output prefix,
            # the diagnostic text, and the correct nonzero exit status.
            cmd = COMMANDS[trial % len(COMMANDS)]
            output, err, status = compare(cmd, data, backend)
            if invalid:
                try:
                    data.decode("utf-8")
                    expected = 2 if "--lang" in cmd else 255
                except UnicodeDecodeError:
                    expected = 2
                    assert err == b"recs-backend=rust\nrecs: input is not valid UTF-8\n"
                assert status == expected, (cmd, backend, trial, err)
                assert err != b"recs-backend=rust\n"
                lines = {"sort": 0, "collate": 0, "tocsv": 13}.get(cmd[0], 12)
                assert output.count(b"\n") == lines, (cmd, backend, trial)
    # Let sequential binding finish before the bulk pool starts. Repeated
    # layouts, missing operands and escaped keys share a worker piece.
    # A partial projection must not shift the next group's value slots.
    row = b'{"team":"blue","value":12,"text":"' + b"z" * 400 + b'"}\n'
    bulk = (row * 5 + b'{"team":"red","value":-2}\n'
            + b'{"team":"red","v\\u0061lue":4,"text":"end"}\n'
            + b'{"team":"green","value":null,"text":"new"}\n') * 1024
    for backend in ("XS", "PP", "JSONXS"):
        for cmd in [GROUP + ["-a", "last,text"], ["collate", "-a", "count"], COMMANDS[9]]:
            for end in (b"", b'{"broken":\n{"value":"\xff"}\n'):
                data = bulk + end
                serial = run(args.candidate, cmd, data, backend, threads=1)
                parallel = compare(cmd, data, backend, threads=3)
                assert serial == parallel, (backend, cmd, end)
                assert serial[2] == (255 if end else 0), (backend, cmd, serial[1][:120])
    # Two 1 MiB file ranges plus a tail. Check ordering, then make two
    # workers fail differently. Only the earlier failure may be observed.
    # The regular reader must agree with both stdin and the saved binary.
    lines = [b'{"value":%d,"text":"' % i + b'x' * 2000 + b'"}\r\n' for i in range(1, 1153)]
    bom = b"\xef\xbb\xbf"
    output, err, status = compare(["eval", "{{value}}"], bom + b"".join(lines), regular=True)
    assert status == 0 and err == b"recs-backend=rust\n"
    assert output == b"".join(b"%d\n" % i for i in range(1, 1153))
    lines[330] = b'{"value":0}\n'
    lines[730] = b'{"value":"\xff"}\n'
    for error, code in [(b"Illegal division by zero", 255), (b"input is not valid UTF-8", 2)]:
        output, err, status = compare(["eval", "10 / {{value}}"], bom + b"".join(lines), regular=True)
        assert status == code and error in err and output.count(b"\n") == 330, (status, err)
        lines[330], lines[730] = lines[730], lines[330]
    # Exercise output for both sides of a vector boundary, a record across
    # multiple I/O buffers and a final record without a terminator.
    huge = b'{"value":42,"text":"' + b"x" * (4 * 1024 * 1024 + 15) + b'"}'
    for cmd in (COMMANDS[0], COMMANDS[3], COMMANDS[7]):
        output, err, status = compare(cmd, huge + b"\n" + huge)
        assert status == 0 and err == b"recs-backend=rust\n"
        assert output.count(b"x" * (4 * 1024 * 1024 + 15)) == 2
    print(f"{checked} command checks, {args.rows} records compared with Python json")


if __name__ == "__main__":
    main()
