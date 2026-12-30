"""The output of native recs does not depend on the number of threads.

Every case runs once with -j 1, which starts no thread, and again under
several thread counts and split sizes. Standard output, standard error and
the exit status must be the same bytes each time. RECS_JOBS_GRAIN is a test
hook: it sets the size of the pieces handed to worker threads and starts
the pool on inputs of any size, so a few kilobytes cross many boundaries.
"""

import argparse
import json
import os
from pathlib import Path
import random
import re
import subprocess as sp
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
RECS = os.getenv("RECS_NATIVE", str(ROOT / "native/target/release/recs"))
HELP = b"""
Native recs:
   -j N, --jobs N   Use at most N threads. The default is every CPU this
                    process may use. -j 1 runs on a single thread. The
                    output is the same for every N.
"""
# (threads, piece size). None leaves the ordinary sizes and thresholds.
SETTINGS = [(2, None), (4, None), (64, None), (3, 61), (2, 777), (7, 4096), (16, 20000)]
WORDS = ["alpha", "beta", "délta", "東京", "omega", "x" * 300, "", "a,b", 'q"uote', "tab\there"]


def records(count, seed=11):
    rng = random.Random(seed)
    for i in range(count):
        row = {
            "id": i,
            "team": f"t{rng.randrange(17)}",
            "value": rng.choice([rng.random() * 100, rng.randrange(1000), -rng.randrange(50)]),
            "text": " ".join(rng.choice(WORDS) for _ in range(rng.randrange(1, 9))),
            "host": f"h{i % 5}",
        }
        if i % 3 == 0:
            row["nested"] = {"x": rng.randrange(9), "y": [1, "two", None]}
        if i % 7 == 0:
            row["amount"] = str(rng.randrange(100) / 4)
        if i % 11 == 0:
            del row["team"]
        yield row


def jsonl(rows, ending="\n"):
    return "".join(json.dumps(r, ensure_ascii=False) + ending for r in rows).encode()


def csv(rows):
    def cell(v):
        text = "" if v is None else str(v)
        return '"' + text.replace('"', '""') + '"' if any(c in text for c in ',"\n\r') else text
    return "".join(
        ",".join(cell(r.get(k)) for k in ("id", "team", "value", "host")) + "\n" for r in rows
    ).encode()


def run(args, data=None, path=None, env=None, timeout=120):
    environment = {k: v for k, v in os.environ.items() if not k.startswith(("RECS_", "RAYON_"))}
    environment.update(env or {})
    result = sp.run(
        [RECS] + args + ([str(path)] if path else []),
        input=data, capture_output=True, timeout=timeout, env=environment,
        **({} if data is not None else {"stdin": sp.DEVNULL}),
    )
    # Perl prints the address of a reference used as a key. The emulation
    # draws a new one on every run, whatever the thread count.
    address = lambda data: re.sub(rb"\(0x[0-9a-f]+\)", b"(0x0)", data)
    return address(result.stdout), address(result.stderr), result.returncode


def differ(expected, got):
    """Every part that differs, briefly."""
    parts = []
    for name, a, b in zip(("stdout", "stderr", "status"), expected, got):
        if a != b:
            if isinstance(a, int):
                parts.append(f"{name} {a} != {b}")
                continue
            at = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
            parts.append(f"{name} at byte {at} of {len(a)}/{len(b)}: "
                         f"{a[max(0, at - 30):at + 80]!r} != {b[max(0, at - 30):at + 80]!r}")
    return "; ".join(parts) or "nothing"


def with_jobs(args, threads):
    return [args[0], "-j", str(threads)] + args[1:]


def compare(name, args, data, directory, failures, settings=SETTINGS):
    """Run args on data as a file and on standard input under every setting."""
    path = directory / "input"
    path.write_bytes(data)
    count = 0
    # chain and multiplex take their input from standard input only: a
    # trailing word belongs to the inner command.
    modes = ("stdin",) if args[0] in ("chain", "multiplex") else ("file", "stdin")
    for mode in modes:
        feed = dict(path=path) if mode == "file" else dict(data=data)
        expected = run(with_jobs(args, 1), **feed)
        for threads, grain in settings:
            env = {"RECS_JOBS_GRAIN": str(grain)} if grain else {}
            got = run(with_jobs(args, threads), env=env, **feed)
            count += 1
            if got != expected:
                failures.append(f"{name} [{mode} -j {threads} grain {grain}]: {differ(expected, got)}")
        # The environment variable is the same limit, and -j overrides it.
        got = run(args, env={"RECS_THREADS": "3", "RECS_JOBS_GRAIN": "500"}, **feed)
        if got != expected:
            failures.append(f"{name} [{mode} RECS_THREADS=3]: {differ(expected, got)}")
        count += 1
    return count


COMMANDS = [
    ["grep", "{{value}} > 49"],
    ["grep", "-v", "{{team}} eq 't3'"],
    ["grep", "{{nested/x}} > 3 || {{amount}}"],
    ["xform", "{{adjusted}} = {{value}} + 1"],
    ["eval", "{{id}} . ' ' . {{host}}"],
    ["tocsv", "-k", "id,team,value,text"],
    ["tocsv", "--noheader", "-k", "id,nested/x"],
    ["tojsonarray"],
    ["sort", "-k", "value=n"],
    ["sort", "-k", "team,text", "-r"],
    ["sort", "-k", "nested/x=n,id=-n"],
    ["sort", "-k", "amount=n"],
    ["sort", "-k", "host", "-k", "value=-n"],
    ["collate", "-k", "team", "-a", "count", "-a", "sum,value", "-a", "max,value"],
    ["collate", "-k", "host,team", "-a", "avg,value", "-a", "first,id", "-a", "last,text"],
    ["collate", "-a", "count", "-a", "var,value", "-a", "perc,90,value", "-a", "uconcat,;,host"],
    ["collate", "--adjacent", "-k", "host", "-a", "count"],
    ["collate", "-k", "team", "--incremental", "-a", "count"],
    ["totable", "-k", "id,team,value"],
    ["totable", "--no-header", "-k", "id,host"],
    ["multiplex", "-k", "host", "recs-collate", "-a", "count"],
    ["topn", "-n", "3", "-k", "host"],
    ["flatten", "-k", "nested"],
    ["annotate", "-k", "host", "{{seen}} = 1"],
    ["delta", "-k", "value"],
    ["toptable", "-x", "host", "-y", "team", "-v", "value"],
    ["tohtml", "-k", "id,team"],
    ["toprettyprint", "-n", "5"],
    ["fromkv"],
    ["decollate", "-d", "split,text, ,word"],
    ["normalizetime", "-k", "id", "-n", "60", "-e"],
    ["stream2table", "-f", "host"],
    ["join", "host", "host", "{db}"],
    ["chain", "recs-grep", "{{value}} > 20", "|", "recs-sort", "-k", "value=n", "|", "recs-tocsv", "-k", "id,value"],
    ["chain", "recs-grep", "{{value}} > 20", "|", "recs-xform", "{{twice}} = {{value}} * 2"],
]
CSV_COMMANDS = [
    ["fromcsv", "-k", "id,team,value,host"],
    ["fromcsv", "--header"],
    ["fromsplit", "-d", ",", "-k", "id,team,value,host"],
    ["fromsplit", "-d", "-j", "-k", "a,b"],
    ["fromre", "-k", "id,team", r"^(\d+),(\w*)"],
]


def equivalence(directory, failures):
    rows = list(records(4000))
    data = jsonl(rows)
    table = csv(rows)
    db = directory / "db"
    db.write_bytes(jsonl({"host": f"h{i}", "site": f"s{i}"} for i in range(4)))
    count = 0
    for commands, text in ((COMMANDS, data), (CSV_COMMANDS, table)):
        for args in commands:
            args = [str(db) if a == "{db}" else a for a in args]
            count += compare(" ".join(args), args, text, directory, failures)
            # A command line that fails the same way at every thread count
            # compares equal and tests nothing.
            out, err, status = run(with_jobs(args, 1), data=text)
            if status or not out:
                failures.append(f"{' '.join(args)}: no output to compare, status {status}: {err[-120:]!r}")
    return count


def shapes(directory, failures):
    """Record boundaries in awkward places."""
    rows = list(records(600, seed=5))
    body = jsonl(rows)
    long = jsonl([{"id": -1, "team": "long", "value": 1, "text": "y" * 70000, "host": "h9"}])
    variants = {
        "no final newline": body[:-1],
        "crlf": jsonl(rows, "\r\n"),
        "blank lines": body.replace(b"\n", b"\n\n", 40),
        "byte order mark": b"\xef\xbb\xbf" + body,
        "one record": jsonl(rows[:1]),
        "one record, no newline": jsonl(rows[:1])[:-1],
        "empty": b"",
        "only newlines": b"\n\n\n",
        "record longer than a piece": body[:9000] + long + body[9000:] + long,
        "only long records": long * 5,
    }
    count = 0
    for name, data in variants.items():
        for args in (["grep", "{{value}} > 20"], ["sort", "-k", "value=n"], ["tocsv", "-k", "id,team"],
                     ["collate", "-k", "host", "-a", "count", "-a", "sum,value"],
                     ["xform", "{{n}} = {{id}} * 2"], ["totable", "-k", "id,host"]):
            count += compare(f"{name}: {' '.join(args)}", args, data, directory, failures)
    quoted = b'id,team,note\n' + b"".join(
        b'%d,t%d,"line one\nline ""two"" %d"\n' % (i, i % 3, i) if i % 50 == 7 else b"%d,t%d,plain\n" % (i, i % 3)
        for i in range(3000)
    )
    for args in (["fromcsv", "--header"], ["fromcsv", "-k", "a,b,c"], ["fromsplit", "-d", ",", "-k", "a,b,c"]):
        count += compare(f"quoted fields: {' '.join(args)}", args, quoted, directory, failures)
    return count


def errors(directory, failures):
    """A bad line in the middle: the same output before it, the same
    message and status, and nothing after it."""
    rows = list(records(3000, seed=3))
    lines = jsonl(rows).splitlines(True)
    count = 0
    for name, bad in {"truncated": b'{"id": 1, "team"\n', "not json": b"oops\n", "array": b"[1,2]\n",
                      "trailing": b'{"id":1} x\n', "bad utf8": b'{"id":"\xff\xfe"}\n'}.items():
        for at in (0, 1, 1500, 2999):
            data = b"".join(lines[:at]) + bad + b"".join(lines[at:])
            for args in (["grep", "{{value}} > 20"], ["xform", "{{n}} = 1"], ["tocsv", "-k", "id,team"],
                         ["sort", "-k", "value=n"], ["collate", "-k", "host", "-a", "count"],
                         ["totable", "-k", "id,host"]):
                count += compare(f"{name} line at {at}: {' '.join(args)}", args, data, directory,
                                 failures, settings=[(4, None), (3, 61), (5, 3000)])
    # A sort key that turns out to be missing or malformed late in the input.
    late = b"".join(lines[:2000]) + b'{"id":"x","team":"t","value":"abc","host":{}}\n' + b"".join(lines[2000:])
    for args in (["sort", "-k", "value=n"], ["sort", "-k", "host"], ["collate", "-k", "host", "-a", "sum,value"]):
        count += compare(f"odd record: {' '.join(args)}", args, late, directory, failures)
    return count


def repeated_keys(directory, failures):
    """A key written twice keeps its last value and is reported once. The
    key named is that of the first such line of the input, for every
    thread count, although a later piece may be parsed first."""
    rows = list(records(3000, seed=9))
    lines = jsonl(rows).splitlines(True)
    count = 0
    for first, second in ((0, 2999), (1500, 1501), (2999, 40), (700, 2100)):
        data = list(lines)
        data[first] = b'{"id":1,"value":3,"team":"t1","host":"h1","value":77}\n'
        data[second] = b'{"id":2,"team":"t0","team":"t2","value":5,"host":"h2"}\n'
        data = b"".join(data)
        for args in (["grep", "{{value}} > 20"], ["xform", "{{n}} = {{value}} + 1"],
                     ["tocsv", "-k", "id,team,value"], ["sort", "-k", "value=n"],
                     ["collate", "-k", "team", "-a", "count", "-a", "sum,value"],
                     ["totable", "-k", "id,team,value"],
                     ["chain", "recs-grep", "{{value}} > 20", "|", "recs-xform", "{{n}} = 1"]):
            count += compare(f"repeated keys at {first} and {second}: {' '.join(args)}", args,
                             data, directory, failures, settings=[(4, None), (3, 61), (5, 3000)])
            expected = run(with_jobs(args, 1), data=data)
            named = b'"value"' if first < second else b'"team"'
            if expected[1].count(b"more than once") != 1 or named not in expected[1]:
                failures.append(f"repeated keys at {first} and {second}: {' '.join(args)}: "
                                f"expected one report naming {named!r}, got {expected[1][:200]!r}")
            count += 1
    return count


def early_close(directory, failures):
    """A reader that stops early ends the command the same way."""
    path = directory / "big"
    path.write_bytes(jsonl(records(60000, seed=9)))
    count = 0
    for args in (["grep", "{{value}} > 1"], ["xform", "{{n}} = 1"], ["tocsv", "-k", "id,team"],
                 ["sort", "-k", "id=-n"], ["totable", "-k", "id,host"]):
        outcomes = []
        for threads, grain in [(1, None), (4, None), (6, 5000)]:
            env = {k: v for k, v in os.environ.items() if not k.startswith(("RECS_", "RAYON_"))}
            if grain:
                env["RECS_JOBS_GRAIN"] = str(grain)
            with sp.Popen([RECS] + with_jobs(args, threads) + [str(path)], stdout=sp.PIPE, stderr=sp.PIPE, env=env) as p:
                first = p.stdout.readline()
                p.stdout.close()
                try:
                    status = p.wait(timeout=30)
                except sp.TimeoutExpired:
                    p.kill()
                    failures.append(f"early close: {' '.join(args)} -j {threads} did not exit")
                    continue
                outcomes.append((first, status, p.stderr.read()))
            count += 1
        if len(set(outcomes)) > 1:
            failures.append(f"early close: {' '.join(args)} differs: {outcomes}")
    return count


def latency(failures):
    """A line from a slow producer comes out before the next one is sent."""
    count = 0
    for args in (["grep", "{{a}} > 0"], ["xform", "{{b}} = {{a}} + 1"], ["tocsv", "-k", "a"]):
        for env in ({"RECS_JOBS_FORCE": "1"}, {"RECS_JOBS_GRAIN": "100000"}):
            environment = {k: v for k, v in os.environ.items() if not k.startswith(("RECS_", "RAYON_"))}
            environment.update(env)
            with sp.Popen([RECS] + with_jobs(args, 4), stdin=sp.PIPE, stdout=sp.PIPE, env=environment) as p:
                try:
                    os.set_blocking(p.stdout.fileno(), False)
                    seen = b""
                    for i in range(1, 4):
                        p.stdin.write(b'{"a":%d}\n' % i)
                        p.stdin.flush()
                        want = 1 + i if args[0] == "tocsv" else i
                        deadline = time.monotonic() + 10
                        while seen.count(b"\n") < want and time.monotonic() < deadline:
                            seen += p.stdout.read() or b""
                            time.sleep(0.005)
                        if seen.count(b"\n") < want:
                            failures.append(f"latency: {' '.join(args)} {env} held line {i} back")
                            break
                    p.stdin.close()
                    p.wait(timeout=10)
                finally:
                    if p.poll() is None:
                        p.kill()
            count += 1
    return count


def threads_of(args, data):
    """The Threads line of /proc/PID/status while the command waits for the
    end of its input, after it has read all of data."""
    env = {k: v for k, v in os.environ.items() if not k.startswith(("RECS_", "RAYON_"))}
    with sp.Popen([RECS] + args, stdin=sp.PIPE, stdout=sp.DEVNULL, stderr=sp.DEVNULL, env=env) as p:
        try:
            p.stdin.write(data)
            p.stdin.flush()
            time.sleep(0.5)
            return Path(f"/proc/{p.pid}/status").read_text().splitlines()
        finally:
            p.stdin.close()
            p.wait(timeout=30)


def limit(directory, failures):
    """The process never has more threads than -j allows, on Linux: sampled
    from /proc while sort reads enough to write several runs."""
    if not sys.platform.startswith("linux"):
        return 0
    path = directory / "runs"
    with path.open("wb") as f:
        for start in range(0, 600000, 20000):
            f.write(jsonl({"id": i, "text": "x" * 200, "value": (i * 7919) % 100003} for i in range(start, start + 20000)))
    env = {k: v for k, v in os.environ.items() if not k.startswith(("RECS_", "RAYON_"))}
    count = 0
    for args in (["sort", "-k", "value=n"], ["sort", "-k", "text,value"], ["collate", "-k", "value", "-a", "count"],
                 ["grep", "{{value}} > 5"]):
        for threads in (1, 2, 3):
            most = 0
            with sp.Popen([RECS] + with_jobs(args, threads) + [str(path)], stdout=sp.DEVNULL, env=env) as p:
                while p.poll() is None:
                    try:
                        most = max(most, len(os.listdir(f"/proc/{p.pid}/task")))
                    except OSError:
                        break
                    time.sleep(0.002)
            count += 1
            if most > threads:
                failures.append(f"limit: {' '.join(args)} -j {threads} ran {most} threads")
    return count


def csv_error(directory, failures):
    """An unfinished quoted field names the same line at every thread count:
    the physical line in the input where the scanner stopped."""
    good = b"".join(b"%d,plain\n" % i for i in range(60000))
    data = good + b'1,"abc\n' + good
    count = compare("unfinished quote", ["fromcsv", "-k", "a,b"], data, directory, failures,
                    settings=[(2, None), (4, None), (3, 3000), (6, 70000)])
    err = run(["fromcsv", "-j", "1", "-k", "a,b"], data=data)[1].decode()
    if "line 120001," not in err:
        failures.append(f"unfinished quote: wrong line in {err[-160:]!r}")
    blank = b"\n" * (3 << 20)
    one = run(["--ts", "tocsv", "-j", "1", "-k", "a"], data=blank)
    for threads, env in ((4, {}), (3, {"RECS_JOBS_GRAIN": "4096"})):
        count += 1
        got = run(["--ts", "tocsv", "-j", str(threads), "-k", "a"], data=blank, env=env)
        if got != one:
            failures.append(f"blank input to tocsv -j {threads}: {differ(one, got)}")
    return count + 1


def switch(directory, failures):
    """The -j switch itself."""
    data = jsonl(records(50))
    path = directory / "few"
    path.write_bytes(data)
    plain = run(["grep", "{{value}} > 20"], path=path)
    count = 0

    def check(label, ok):
        nonlocal count
        count += 1
        if not ok:
            failures.append(f"switch: {label}")

    for spelling in (["-j", "3"], ["--jobs", "3"], ["-j3"], ["--jobs=3"], ["-j=3"], ["-j", "0"], ["-j", "1"],
                     ["-j", "100000"]):
        check(" ".join(spelling), run(["grep"] + spelling + ["{{value}} > 20"], path=path) == plain)
    check("after another option", run(["grep", "-v", "-j", "2", "{{value}} > 20"], path=path)
          == run(["grep", "-v", "{{value}} > 20"], path=path))
    for bad in (["-j"], ["-j", "x"], ["-j", "-1"], ["--jobs", "1.5"], ["--jobs="]):
        out, err, status = run(["grep"] + bad)
        check(f"rejects {' '.join(bad)}", status == 2 and not out and b"-j" in err)
    # After the first operand, and after --, the words are data.
    out, err, status = run(["grep", "{{value}} > 20", "-j", "2"], data=b"")
    check("an operand named -j is a file", status != 2)
    check("a delimiter named -j", run(["fromsplit", "-d", "-j", "-k", "a,b"], data=b"1-j2\n")[0]
          == b'{"a":"1","b":"2"}\n')
    # A chain stage that is another program keeps its own -j.
    check("a shell stage keeps -j", run(["chain", "recs-grep", "-j", "2", "{{id}} == 1", "|", "echo", "-j", "2"],
                                        data=data)[0] == b"-j 2\n")
    inner = ["chain", "recs-multiplex", "-k", "host", "recs-collate", "-a", "count"]
    plain = run(inner, data=data)
    check("a multiplex inside a chain", plain[0] and plain[2] == 0
          and run(inner[:5] + ["-j", "2"] + inner[5:], data=data) == plain)
    check("an optional value written apart", run(["toprettyprint", "--aligned", "left", "-j", "2"], data=data)
          == run(["toprettyprint", "--aligned", "left"], data=data))
    listing = run(["--list-commands"])[0].decode().split() or run(["-l"])[0].decode().split()
    check("command list", len(listing) > 40)
    for command in listing:
        out, err, status = run(["help", command])
        page = out + err
        check(f"help {command} names -j", HELP in page)
        if command in ("help", "story", "examples"):
            continue
        flagged = run([command, "-j", "2", "--help"])
        check(f"{command} -j 2 --help", flagged == run([command, "--help"]) and HELP in flagged[0] + flagged[1])
    if sys.platform.startswith("linux"):
        big = directory / "pool"
        big.write_bytes(jsonl(records(30000, seed=2)))
        for args in (["grep", "{{value}} > 20"], ["sort", "-k", "id=n"], ["collate", "-a", "count"]):
            for threads in (1, 2, 3, 5):
                err = run(with_jobs(args, threads), path=big, env={"RECS_TRACE_JOBS": "1"})[1].decode()
                used = [int(line.split("threads=")[1].split()[0]) for line in err.splitlines() if line.startswith("recs-jobs")]
                check(f"{args[0]} -j {threads} used {used}",
                      (not used if threads == 1 else bool(used)) and all(n <= threads for n in used))
        if len(os.sched_getaffinity(0)) > 1:
            err = run(["grep", "-j", "0", "{{value}} > 20"], path=big, env={"RECS_TRACE_JOBS": "1", "RECS_THREADS": "1"})[1]
            check("-j 0 overrides RECS_THREADS", b"recs-jobs threads=" in err and b"threads=1 " not in err)
        # Many short records in less than 1 MiB: still no thread.
        short = b"".join(b'{"x":%d}\n' % (i * 7919 % 100003) for i in range(40000))
        check("many short records start no thread",
              len(short) < 1 << 20 and all(not line.startswith("Threads:\t") or line.split()[1] == "1"
                                           for line in threads_of(["sort", "-k", "x=n"], short)))
        small = run(["grep", "{{value}} > 20"], path=path, env={"RECS_TRACE_JOBS": "1"})[1]
        check("a small input starts no pool", b"recs-jobs" not in small)
    return count


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--report")
    opts = parser.parse_args()
    failures = []
    counts = {}
    with tempfile.TemporaryDirectory() as name:
        directory = Path(name)
        counts["switch"] = switch(directory, failures)
        counts["equivalence"] = equivalence(directory, failures)
        counts["shapes"] = shapes(directory, failures)
        counts["errors"] = errors(directory, failures)
        counts["repeated keys"] = repeated_keys(directory, failures)
        counts["csv"] = csv_error(directory, failures)
        counts["limit"] = limit(directory, failures)
        counts["early close"] = early_close(directory, failures)
        counts["latency"] = latency(failures)
    if opts.report:
        Path(opts.report).write_text(json.dumps({"checks": counts, "failures": failures}, indent=1) + "\n")
    for failure in failures[:40]:
        print("FAIL", failure)
    print("thread checks", counts, "failures", len(failures))
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
