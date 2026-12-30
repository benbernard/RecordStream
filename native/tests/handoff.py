"""Linux integration tests for optional native handoff. Run from the checkout root."""
import fcntl
import os
import select
import shutil
import signal
import socket
import subprocess as sp
import sys
import tempfile
import time
from pathlib import Path

RECS = os.environ.get("RECS_NATIVE", "native/target/release/recs")
OLD = os.environ.get("RECS_PREVIOUS", RECS)
ENV = dict(os.environ, RAYON_NUM_THREADS="1", RECS_PIPE_HANDOFF="1",
           RECS_CHAIN_HANDOFF="1", RECS_TRACE_HANDOFF="1", HARNESS_ACTIVE="1",
           RECS_JSON_BACKEND="Cpanel")
ENV.pop("RECS_NO_HANDOFF", None)
OFF = dict(ENV, RECS_NO_HANDOFF="1")
GREP = ["grep", "1"]
XFORM = ["xform", "{{next}} = {{v}} + 1"]
GROUP = ["collate", "-a", "count", "-a", "sum,next"]
DATA = ('{"v":1,"_recs":1,"z":"東京🌙","a":[true,null,{"x":"\\u0000"}]}\r\n'
        '{"v":1.2345678901234567,"n":-0,"x":18446744073709551615}\n'
        '{"v":9e-22,"n":-9223372036854775808,"b":true}\n'
        '{"v":"1","n":3.0,"note":"\\t\\n"}\n').encode()


def listening(fd, env=ENV):
    # Match this exact pipe, independent of scheduling on a busy runner.
    st = os.fstat(fd)
    backend = {"PP": 1, "JSONXS": 2}.get(env.get("RECS_JSON_BACKEND"), 0)
    name = f"@recs-v1-{os.getuid()}-{st.st_dev}-{st.st_ino}-{backend}"
    end = time.monotonic() + 5
    while name not in Path("/proc/net/unix").read_text(errors="replace"):
        if time.monotonic() >= end:
            raise AssertionError(f"listener missing for {name}")
        time.sleep(.005)


def run(stages, data, env=ENV, ready=False, check_unread=False, packets=False):
    """Create readers first to separate protocol tests from the scheduling race."""
    with tempfile.TemporaryFile() as src, tempfile.TemporaryFile() as dst:
        src.write(data)
        src.seek(0)
        edges = [os.pipe2(os.O_DIRECT) if packets and i == len(stages) - 1 else os.pipe()
                 for i in range(1, len(stages))]
        processes = []
        for i in reversed(range(len(stages))):
            inp = edges[i - 1][0] if i else src
            out = edges[i][1] if i + 1 < len(stages) else dst
            p = sp.Popen(stages[i], stdin=inp, stdout=out, stderr=sp.PIPE, env=env)
            processes.insert(0, p)
            if i:
                if ready and stages[i][0] == RECS:
                    listening(inp, env)
                os.close(inp)
            if i + 1 < len(stages):
                os.close(out)
        try:
            logs = [p.communicate(timeout=15)[1] for p in processes]
        finally:
            for p in processes:
                if p.poll() is None:
                    p.kill()
                    p.wait()
        if check_unread:
            assert src.tell() < len(data), "head did not stop the file producer early"
        dst.seek(0)
        return [p.returncode for p in processes], dst.read(), logs


def compare(args, data, sockets, env=ENV):
    stages = [[RECS, *cmd] for cmd in args]
    base = run([[OLD, *cmd] for cmd in args], data, dict(env, RECS_NO_HANDOFF="1"))
    result = run(stages, data, env, ready=bool(sockets))
    assert base[:2] == result[:2], (args, base[0], result[0], base[1][:200], result[1][:200], result[2])
    assert sum(b"stdout=socket" in log for log in result[2]) == sockets, result[2]
    assert sum(b"stdin=socket" in log for log in result[2]) == sockets, result[2]
    return result


def adversaries(tmp):
    sample = b'{"_recs":1,"v":4}\n'
    expected = run([[OLD, *GREP]], sample, OFF)[1]
    for reader in (["cat"], ["tee", str(tmp / "tee")], ["head", "-n", "1"],
                   ["sh", "-c", "sleep .05; exec cat"], ["perl", "perl/recs", *GREP],
                   ["jq", "-c", "."]):
        if not shutil.which(reader[0]):
            continue
        rc, out, logs = run([[RECS, *GREP], reader], sample)
        assert rc == [0, 0] and out == expected and b"stdout=socket" not in logs[0], (reader, rc, out, logs)
    assert (tmp / "tee").read_bytes() == expected
    assert run([[RECS, *GREP]], sample)[1] == expected
    other = shutil.copy2(RECS, tmp / "copy")
    for incompatible in {other, OLD} - {RECS}:
        for a, b in ((RECS, incompatible), (incompatible, RECS)):
            rc, out, logs = run([[a, *GREP], [b, *GREP]], sample)
            assert rc == [0, 0] and out == expected and all(b"=socket" not in s for s in logs)
    for key in ("RECS_TEST_SSH", "RECS_TEST_TS"):
        if key in os.environ:
            tail = [os.environ[key]] + (GREP if key.endswith("TS") else [])
            rc, out, logs = run([[RECS, *GREP], tail], sample)
            assert rc == [0, 0] and out == expected and b"stdout=socket" not in logs[0], (rc, out, logs)
    # A native process reading a file must never accept its ignored stdin.
    path = tmp / "in"
    path.write_bytes(sample)
    rc, out, logs = run([[RECS, *GREP], [RECS, *GREP, str(path)]], sample)
    assert out == expected and b"stdin=socket" not in logs[1]
    # --fk wraps a byte-oriented stage even inside a chain with row handoff.
    chain = [[RECS, "chain", "recs-grep", "--fk", "src", "1", str(path),
              "|", "recs-xform", "{{v}} = {{v}} + 1", "|", "recs-grep", "1"]]
    base = run(chain, b"", OFF)
    rc, out, logs = run(chain, b"")
    assert (rc, out) == base[:2] and rc == [0] and bytes(path) in out, (rc, out, logs)
    # A named FIFO has an inode but can be reopened by unrelated processes.
    fifo = tmp / "fifo"
    os.mkfifo(fifo)
    with sp.Popen(["cat", fifo], stdout=sp.PIPE) as cat:
        with fifo.open("wb") as sink:
            proc = sp.run([RECS, *GREP], input=sample, stdout=sink, stderr=sp.PIPE,
                          timeout=5, env=ENV, check=True)
        assert cat.communicate(timeout=5)[0] == expected
        assert b"stdout=socket" not in proc.stderr
    for setting in ("RECS_JSON_BACKEND=PP", "RECS_NO_HANDOFF=1"):
        rc, out, logs = run([[RECS, *GREP], ["env", setting, RECS, *GREP]], sample)
        assert rc == [0, 0] and out == expected and all(b"=socket" not in s for s in logs)
    # A socket squatter has the same uid and holds the actual read end.
    rd, wr = os.pipe()
    st = os.fstat(rd)
    with socket.socket(socket.AF_UNIX) as fake:
        fake.bind(f"\0recs-v1-{os.getuid()}-{st.st_dev}-{st.st_ino}-0")
        fake.listen()
        p = sp.Popen([RECS, *GREP], stdin=sp.PIPE, stdout=wr, stderr=sp.PIPE, env=ENV)
        os.close(wr)
        _, log = p.communicate(sample, timeout=5)
        assert p.returncode == 0 and b"stdout=socket" not in log
        assert os.read(rd, 4096) == expected
        os.close(rd)
        fake.settimeout(2)
        with fake.accept()[0] as connection:
            assert connection.recv(1) == b""


def live():
    r, w = os.pipe()
    consumer = sp.Popen([RECS, *GREP], stdin=r, stdout=sp.PIPE, stderr=sp.PIPE, env=ENV)
    listening(r)
    producer = sp.Popen([RECS, *GREP], stdin=sp.PIPE, stdout=w, stderr=sp.PIPE, env=ENV)
    os.close(w)
    try:
        producer.stdin.write(b'{"v":1}\n')
        producer.stdin.flush()
        assert select.select([consumer.stdout], [], [], 5)[0]
        assert consumer.stdout.readline() == b'{"v":1}\n'
        consumer.kill()
        _, log = consumer.communicate(timeout=5)
        assert b"stdin=socket" in log, log
        # Keep the original pipe for the next reader after a committed peer dies.
        _, log = producer.communicate(b'{"v":2}\n{"v":3}\n', timeout=5)
        assert producer.returncode == 0 and b"reason=unacknowledged" in log, log
        assert os.read(r, 4096) == b'{"v":2}\n{"v":3}\n'
    finally:
        os.close(r)
        for proc in (producer, consumer):
            if proc.poll() is None:
                proc.kill()
                proc.wait()


def shared_input():
    # Both writers stay open. A live committed peer cannot starve another
    # writer on the same pipe, and must return to JSON without losing a row.
    rd, wr = os.pipe()
    receiver = sp.Popen([RECS, *GREP], stdin=rd, stdout=sp.PIPE, stderr=sp.PIPE, env=ENV)
    listening(rd)
    os.close(rd)
    producer = sp.Popen([RECS, *GREP], stdin=sp.PIPE, stdout=wr, stderr=sp.PIPE, env=ENV)
    try:
        for i in (1, 2, 3):
            line = ('{"v":%d}\n' % i).encode()
            if i == 2:
                other = sp.run([RECS, *GREP], input=line, stdout=wr, stderr=sp.PIPE,
                               timeout=5, env=ENV, check=True)
                assert b"stdout=socket" not in other.stderr
            else:
                producer.stdin.write(line)
                producer.stdin.flush()
            assert select.select([receiver.stdout], [], [], 5)[0], i
            assert receiver.stdout.readline() == line
        _, log = producer.communicate(timeout=5)
        assert producer.returncode == 0 and b"stdout=socket" in log, log
        os.close(wr)
        wr = -1
        out, log = receiver.communicate(timeout=5)
        assert receiver.returncode == 0 and not out and b"reason=pipe-data" in log, (out, log)
    finally:
        if wr >= 0:
            os.close(wr)
        for p in (receiver, producer):
            if p.poll() is None:
                p.kill()
                p.wait()


def pipe_capacity():
    rd, wr = os.pipe()
    size = fcntl.fcntl(wr, fcntl.F_GETPIPE_SZ)
    os.close(rd)
    os.close(wr)
    return size


def short_head():
    # Fit one public write in a pipe even on hosts with low pipe quotas.
    size = pipe_capacity()
    data = b"".join(f"{i},a\n".encode() for i in range(1, min(1500, size // 24) + 1))
    commands = [[RECS, "fromcsv", "-k", "v,k"], [RECS, "grep", "{{v}} > 0"], ["head", "-n", "1"]]
    base = run(commands, data, OFF)
    rc, out, logs = run(commands, data, ready=True)
    assert (rc, out) == base[:2] and rc == [0, 0, 0], (base[0], rc, logs)
    assert b"stdout=socket" in logs[0] and b"stdin=socket" in logs[1]
    compare([commands[0][1:], ["xform", "{{n}} = 1 / ({{v}} - 1)"]], data, 1)


def full_pipe_error():
    # Keep the failing row and the unconsumed suffix within one public write.
    # Splitting the replay into separate flushes can waste the last pipe page.
    size = min(65536, pipe_capacity())
    data = b"".join(b'{"v":%d}\n' % i for i in range(10000, 10000 + size // 12 - 3))
    last = b'{"k":"","v":1}\n'
    data += last.replace(b'""', b'"' + b'z' * (size - len(data) - len(last)) + b'"')
    assert len(data) == size
    rc, _, _ = compare([GREP, ["xform", "{{w}} = 1 / ({{v}} - 10005)"]], data, 1)
    assert rc == [0, 255]


def sparse(tmp):
    # Twenty matches in one serial input buffer or across multiple
    # positional reads. Both readers send all matches in one public write.
    path = tmp / "sparse.json"
    for threads, count in ((1, 4000), (2, 80000)):
        env = dict(ENV, RECS_THREADS=str(threads))
        sample = b"".join(b'{"k":"xxxxxxxxxx","v":%d}\n' % i for i in range(count))
        path.write_bytes(sample)
        for args, data in (([], sample), ([str(path)], b"")):
            first = ["grep", "{{v}} % " + str(count // 20) + " == 0", *args]
            commands = [[RECS, *first], [RECS, "xform", "{{w}} = 1"], ["head", "-n", "1"]]
            base = run(commands, data, dict(env, RECS_NO_HANDOFF="1"))
            rc, out, logs = run(commands, data, env, ready=True)
            assert (rc, out) == base[:2] and rc == [0, 0, 0], (base[0], rc, logs)
            assert b"stdout=socket" in logs[0] and b"stdin=socket" in logs[1]
            compare([first, ["xform", "{{w}} = 1/{{v}}"]], data, 1, env)


def sparse_refills():
    # On a longer serial input the first matches must reach the consumer
    # before EOF. Expand each one beyond the output pipe capacity. The
    # blocked consumer then cannot acknowledge another frame until we
    # drain it, so the file position is observable without racing head.
    env = dict(ENV, RECS_THREADS="1")
    sample = b"".join(b'{"k":"xxxxxxxxxx","v":%d}\n' % i for i in range(40000))
    pad = "x" * os.sysconf("SC_PAGE_SIZE")
    with tempfile.TemporaryFile() as src:
        src.write(sample)
        src.seek(0)
        rd, wr = os.pipe()
        consumer = sp.Popen([RECS, "xform", '{{w}} = "' + pad + '"'], stdin=rd,
                            stdout=sp.PIPE, pipesize=4096, stderr=sp.PIPE, env=env)
        listening(rd, env)
        os.close(rd)
        producer = sp.Popen([RECS, "grep", "{{v}} % 2000 == 0"], stdin=src,
                            stdout=wr, stderr=sp.PIPE, env=env)
        os.close(wr)
        try:
            assert select.select([consumer.stdout], [], [], 5)[0]
            assert src.tell() < len(sample), "sparse matches held until EOF"
            out, clog = consumer.communicate(timeout=10)
            _, plog = producer.communicate(timeout=10)
            assert producer.returncode == consumer.returncode == 0, (plog, clog)
            assert b"stdout=socket" in plog and b"stdin=socket" in clog
            expected = b'{"k":"xxxxxxxxxx","v":%d,"w":"' + pad.encode() + b'"}\n'
            assert out == b"".join(expected % i for i in range(0, 40000, 2000))
        finally:
            for proc in (producer, consumer):
                if proc.poll() is None:
                    proc.kill()
                    proc.wait()


def short_integers():
    # On a 64 KiB pipe this is 62 KB of public JSON, but over 128 KiB
    # if measured by the private integer slot width and omitted key names.
    line = b'{"a":1,"b":1,"c":1,"d":1,"e":1,"f":1,"g":1,"h":1,"i":1,"j":1}\n'
    data = line * min(1000, pipe_capacity() // len(line))
    commands = [[RECS, *GREP], [RECS, "grep", "{{a}} > 0"], ["head", "-n", "1"]]
    base = run(commands, data, OFF)
    rc, out, logs = run(commands, data, ready=True)
    assert (rc, out) == base[:2], (base[0], rc, logs)
    assert b"stdout=socket" in logs[0] and b"stdin=socket" in logs[1]


def dense():
    # The producer fills its ordinary stdout buffer many times before a
    # second match. head must receive the first one without waiting for EOF.
    data = b"".join(b"%d,xxxxxxxxxxxxxxxxxxxx\n" % i for i in range(50000)) * 10
    commands = [[RECS, "fromcsv", "-k", "v,k"], [RECS, "grep", "{{v}} == 7"],
                ["head", "-n", "1"]]
    base = run(commands, data, OFF)
    rc, out, logs = run(commands, data, ready=True, check_unread=True)
    assert (rc, out) == base[:2] and rc == [-signal.SIGPIPE, -signal.SIGPIPE, 0], (base[0], rc, logs)
    assert b"stdout=socket" in logs[0] and b"stdin=socket" in logs[1]


def suffix():
    # The receiver fails partway through a single frame. A subsequent cat
    # must see exactly the records after the failing one, in public spelling.
    prefix = b'{"v":1}\n{"v":0}\n'
    rest = DATA * 3
    expected = run([[OLD, *GREP]], rest, OFF)[1]
    rd, wr = os.pipe()
    consumer = sp.Popen([RECS, "xform", "{{n}} = 1 / {{v}}"], stdin=rd,
                        stdout=sp.PIPE, stderr=sp.PIPE, env=ENV)
    listening(rd)
    producer = sp.Popen([RECS, *GREP], stdin=sp.PIPE, stdout=wr, stderr=sp.PIPE, env=ENV)
    os.close(wr)
    try:
        _, sender_log = producer.communicate(prefix + rest, timeout=5)
        first, log = consumer.communicate(timeout=5)
        assert b"stdin=socket" in log and b"stdout=socket" in sender_log, (log, sender_log)
        assert consumer.returncode == 255 and first.count(b"\n") == 1, (first, log)
        assert producer.returncode == 0 and os.read(rd, 65536) == expected, sender_log
    finally:
        os.close(rd)
        for proc in (producer, consumer):
            if proc.poll() is None:
                proc.kill()
                proc.wait()


def snippet_stdin():
    # More than one frame, but small enough for one pipe write. The
    # interpreter or its child can read to EOF while processing row one.
    data = b''.join(b'{"v":%d}\n' % i for i in range(1, 401))
    for code in ('my $l=<STDIN>; {{v}}', 'system("cat >/dev/null") if {{v}}==1; {{v}}'):
        stages = [[RECS, *GREP], [RECS, "collate", "-A", f"x=sum(<<{code}>>)"]]
        base = run(stages, data, OFF)
        rc, out, logs = run(stages, data)
        assert (rc, out) == base[:2] == ([0, 0], b'{"x":80200}\n'), (base, rc, out, logs)
        # An ordinary connection miss would also give correct output. Check
        # that this plan actually bypassed listener creation.
        assert b"stdin=json reason=shared-stdin" in logs[1], logs
        assert b"stdout=json" in logs[0] and b"=socket" not in logs[1], logs


def late():
    data = b'{"v":1}\n{"v":2}\n{"v":3}\n'
    for script in ('head -n 1; exec "$1" grep 1', '"$1" grep 1 </dev/null; cat',
                   'sleep .05; exec "$1" grep 1'):
        rc, out, logs = run([[RECS, *GREP], ["sh", "-c", script, "sh", RECS]], data)
        baseline = run([[OLD, *GREP], ["sh", "-c", script, "sh", OLD]], data, OFF)
        assert (rc, out) == baseline[:2] and b"stdout=socket" not in logs[0], (script, rc, out, logs)


def terminal_consumers(env):
    # These commands never write frames. Compare both the output and
    # diagnostics with a real JSON pipe, including a switch back to stdin.
    large = b'{"v":2,"text":"' + b"x" * 100_000 + b'"}\n'
    ordered = b'{"v":3,"k":"a"}\n{"v":3}\n{"v":1,"k":"b"}\n'
    cases = [
        (["eval", "{{v}} * 2"], DATA * 128),
        (["eval", "{{v}}"], DATA + large + DATA),
        (["eval", "1 / {{v}}"], b'{"v":2}\n{"v":0}\n'),
        (["sort", "-k", "v=n"], DATA * 128),
        (["sort", "-k", "v=n"], DATA + large + DATA),
        (["sort", "-r", "-k", "v=n,k"], ordered),
        (["sort", "-k", "missing"], b'{"v":1}\n'),
        (["sort", "-k", "v=bad"], ordered),
    ]
    for consumer, data in cases:
        stages = [[RECS, *GREP], [RECS, *consumer]]
        base = run([[OLD, *args[1:]] for args in stages], data, dict(env, RECS_NO_HANDOFF="1"))
        rc, out, logs = run(stages, data, env, ready=True)
        assert b"stdout=socket" in logs[0] and b"stdin=socket" in logs[1], logs
        assert b"stdout=socket" not in logs[1], logs
        errors = [b"".join(line for line in log.splitlines(True)
                           if not line.startswith(b"recs-handoff ")) for log in logs]
        assert (rc, out, errors) == base, (consumer, rc, base[0], out[:80], base[1][:80],
                                           errors, base[2])


def file_error(env):
    # A file argument and redirected stdin have distinct error statuses.
    # Check the prefix, diagnostics and exit codes across the negotiated pipe.
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "input.jsonl"
        data = b'{"v":1}\n' * 4 + b'{"v":0}\n'
        path.write_bytes(data)
        for args in ([], [str(path)]):
            stages = [["xform", "{{x}} = 1 / {{v}}", *args], GREP]
            rc, out, logs = compare(stages, data, 1, env)
            errors = [line for log in logs for line in log.splitlines()
                      if not line.startswith(b"recs-handoff ")]
            assert rc == [25 if args else 255, 0] and out and errors == [b"Illegal division by zero"]


def layout_turnover(env):
    # Force layout backoff with unread records still inside the producer's
    # BufReader. Each edge has its own dictionary and may retire separately.
    lines = [b'{"k%d":true,"v":%d}\n' % (i, 42 if i == 0 else i % 8) for i in range(400)]
    prefix = b"\xef\xbb\xbf" + b"".join(lines[:33])
    stream = prefix + b"".join(lines[33:]).rstrip(b"\n")
    marker = b"stdout=json reason=layout-turnover"
    for last in (GREP, GROUP, ["sort", "-k", "v=n"], ["eval", "{{next}} * 2"]):
        _, _, logs = compare([GREP, XFORM, last], stream, 2, env)
        assert all(log.count(marker) == 1 for log in logs[:2]), logs
    # Preserve an early grep match even when the suffix has none.
    for limit in (9, 99):
        _, _, logs = compare([["grep", f"{{{{v}}}} > {limit}"], GREP], stream, 1, env)
        assert logs[0].count(marker) == 1, logs
    # A second BOM is not the beginning of a fresh input. Preserve the
    # selected backend's rules and the prefix before a bad line.
    for suffix in (b'\xef\xbb\xbf{"v":1}\n', b'{"v":\n', b'{"v":"\xff"}\n'):
        stages = [GREP, GREP]
        data = prefix + suffix
        base = run([[OLD, *cmd] for cmd in stages], data, dict(env, RECS_NO_HANDOFF="1"))
        rc, out, logs = compare(stages, data, 1, env)
        assert marker in logs[0], logs
        errors = [b"".join(line for line in log.splitlines(True)
                           if not line.startswith(b"recs-handoff ")) for log in logs]
        assert (rc, out, errors) == base, (rc, base[0], errors, base[2])


def delimited_resume(env):
    # A quoted field can switch the reader in the middle of an input
    # block, or straddle the 128 KiB refill itself. Count the physical
    # lines before the switch in later diagnostics and keep field data.
    args = ["fromcsv", "-k", "v,k"]
    first = b'1,start\n'
    for count in (1, 257, 16383):
        data = first * count + b'2,"x\ny"\n3,b\n4,"end'
        rc, out, logs = compare([args, ["eval", "{{v}}"]], data, 1, env)
        assert b"stdout=json reason=delimited-input" in logs[0], logs
        errors = [line for log in logs for line in log.splitlines()
                  if not line.startswith(b"recs-handoff ")]
        if env["RECS_JSON_BACKEND"] == "Cpanel":
            assert rc == [255, 0] and out == b"1\n" * count + b"2\n3\n", (rc, logs)
            assert len(errors) == 1 and errors[0].endswith(
                b"at position 6, line %d, file NONE" % (count + 4)), errors
        else:
            assert rc == [0, 0] and not errors, (rc, errors)
    data = first + b'\xef\xbb\xbf2,"x"\n3,b\n'
    _, out, _ = compare([args, GREP], data, 1, env)
    assert b'"v":"\xef\xbb\xbf2"' in out
    # The marker starts the second serial buffer. With positional reads
    # it is inside the piece handed back for the following quoted field.
    row = b'1,' + b'a' * 253 + b'\n'
    data = row * 512 + b'\xef\xbb\xbf2,b\n3,"x\ny"\n4,a\n'
    for jobs, marker in ((dict(RECS_THREADS="1"), b"2"),
                         (dict(RECS_THREADS="2", RECS_JOBS_GRAIN="8192"), b"\xef\xbb\xbf2")):
        rc, out, _ = compare([args, ["eval", "{{v}}"]], data, 1, dict(env, **jobs))
        assert rc == [0, 0] and out.splitlines()[512] == marker, (rc, out[-32:])


def live_csv():
    # Wait for the prefix before sending more data. A quoted field can
    # stay open indefinitely, even after several complete physical lines.
    # Also force a new block starting with a BOM. The ordinary importer
    # strips it only when a later row needs the stateful scanner.
    bom = b"\xef\xbb\xbf"
    for first, prefix, second, suffix in (
        (b'1,a\n2,b\n3,"x\n', b'1\n2\n', b'y"\n', b'3\n'),
        (b'1,a\n' * 300 + b'2,"x\ny\nz\n', b'1\n' * 300, b'w"\n', b'2\n'),
        (b'1,a\n', b'1\n', bom + b'2,b\n3,"x\ny"\n', b'2\n3\n'),
        (b'1,a\n', b'1\n', bom + b'2,b\n3,c\n', bom + b'2\n3\n'),
    ):
        r, w = os.pipe()
        consumer = sp.Popen([RECS, "eval", "{{v}}"], stdin=r, stdout=sp.PIPE,
                            stderr=sp.PIPE, env=ENV)
        listening(r)
        os.close(r)
        producer = sp.Popen([RECS, "fromcsv", "-k", "v,k"], stdin=sp.PIPE,
                            stdout=w, stderr=sp.PIPE, env=ENV)
        os.close(w)
        try:
            producer.stdin.write(first)
            producer.stdin.flush()
            seen = b""
            while len(seen) < len(prefix):
                assert select.select([consumer.stdout], [], [], 5)[0], (first[:30], seen)
                more = os.read(consumer.stdout.fileno(), 4096)
                assert more
                seen += more
            assert seen == prefix, seen
            _, sent = producer.communicate(second, timeout=5)
            rest, received = consumer.communicate(timeout=5)
            assert producer.returncode == consumer.returncode == 0, (sent, received)
            assert b"stdout=socket" in sent and b"stdin=socket" in received, (sent, received)
            assert rest == suffix, (rest, suffix)
        finally:
            for proc in (producer, consumer):
                if proc.poll() is None:
                    proc.kill()
                    proc.wait()


def single_write(first, last, data, threads, reason):
    # Linux packet mode preserves each short write. Require a single
    # packet so a premature flush cannot hide behind the scheduling
    # race between a consumer's next write and head closing its input.
    one = [sys.executable, "-c",
           "import os\nos.write(1, os.read(0, 4096))\nassert not os.read(0, 4096)"]
    env = dict(ENV, RECS_THREADS=str(threads))
    commands = [[RECS, *first], [RECS, *last], one]
    base = run([[OLD, *first], [OLD, *last], one], data, dict(env, RECS_NO_HANDOFF="1"),
               packets=True)
    rc, out, logs = run(commands, data, env, ready=True, packets=True)
    assert 0 < len(out) <= 4096
    assert (rc, out) == base[:2] and rc == [0, 0, 0], (base[0], rc, logs)
    assert b"stdout=json reason=" + reason in logs[0], logs
    assert b"stdin=socket" in logs[1], logs


def turnover_writes():
    rows = [b'{"k%d":"abcdefghijklmno","v":%d}\n' % (i, i) for i in range(600)]
    cases = [
        # Unsent records at the transition.
        (1, ["grep", "{{v}} % 10 == 0"], b"".join(rows)),
        # A full 256-row frame already reached the next process.
        (1, GREP, b'{"v":1}\n' * 256 + b"".join(rows[:45])),
        # Sparse output must survive the switch on a positional input.
        (2, ["grep", "{{v}} == 0"], b"".join(rows) * 105),
    ]
    for threads, first, data in cases:
        for last in (GREP, ["eval", "{{v}}"]):
            single_write(first, last, data, threads, b"layout-turnover")

    # A prefix over 1 MiB counts toward starting the pool. The suffix
    # alone is too short. This input fits below the positional threshold.
    data = (b'{"v":0,"s":"' + b'x' * 200 + b'"}\n') * 6000 + b"".join(rows)
    env = dict(ENV, RECS_THREADS="2", RECS_TRACE_JOBS="1")
    rc, out, logs = compare([["grep", "{{v}} == 1"], GREP], data, 1, env)
    assert rc == [0, 0] and out == rows[1]
    assert b"reason=layout-turnover" in logs[0] and b"recs-jobs threads=2" in logs[0], logs


def oversized_writes():
    # A sequence of small integers exceeds the frame limit even when its
    # public JSON representation fits in the pipe with all prior rows.
    # Exercise an unsent row and an already acknowledged frame.
    for prefix in (1, 265):
        data = b'{"v":1}\n' * prefix + b'{"v":2,"x":[' + b'1,' * 8500 + b'0]}\n{"v":3}\n'
        if len(data) <= pipe_capacity():
            for last in (["grep", "{{v}} != 2"], ["eval", "{{v}}"]):
                single_write(GREP, last, data, 1, b"record-limit")


def main():
    for backend in ("Cpanel", "PP", "JSONXS"):
        env = dict(ENV, RECS_JSON_BACKEND=backend)
        file_error(env)
        delimited_resume(env)
        layout_turnover(env)
        terminal_consumers(env)
        compare([GREP, XFORM, GREP], DATA * 256, 2, env)
        special = (b'{"v":23,"\\u0000":0,"a\\tb":{"u":"\\u001b"},"q\\"uote":true}\n'
                   b'{"v":9.876543210101234,"\\\\slash":"\\n","":[true,null,3.0]}\n')
        compare([GREP, XFORM, GREP], special * 512, 2, env)
        compare([GREP, ["xform", "{{v}}={{v}}+1"], XFORM], special * 512, 2, env)
        compare([GREP, XFORM, GROUP], DATA * 256, 2, env)
        compare([GREP, GREP], DATA + b'{"bad":\n', 1, env)
        compare([GREP, GREP], DATA + b'{"bad":"\xff"}\n', 1, env)
        compare([GREP, GREP], DATA + b'{"big":"' + b"a"*100000 + b'"}\n' + DATA, 1, env)
    compare([["fromcsv", "-k", "v,k"], XFORM, GREP], b'1,a\n2,"a\nb"\n3,c\n', 2)
    # Alternate the direct named-column codec and the general map path
    # within one frame. A changed shape must invalidate the prior slots.
    compare([["fromcsv", "-k", "v,k"], GREP],
            ('1,東京\n2,🌙\n3\n4,z\n5,k,extra\n6,x\n7,\n' * 100).encode(), 1)
    compare([["fromsplit", "-k", "v,k"], GREP, ["totable", "-k", "k,v"]], b"1,a\n2,b\n", 2)
    compare([GREP, ["grep", "0"]], DATA, 1)
    compare([GREP, ["xform", "{{b}}=1/{{v}}"]], b'{"v":2}\n{"v":0}\n', 1)
    # A rejected first row must not turn a successful short upstream
    # write into SIGPIPE when the unread suffix fits in the original pipe.
    for size in (1, 255, 500):
        compare([GREP, ["xform", "{{b}}=1/{{v}}"]],
                b'{"v":0}\n' + b'{"v":1}\n' * size, 1)
    compare([GREP, GREP], b"", 1)
    compare([["chain", "recs-grep", "1", "|", "recs-xform", XFORM[1], "|", "recs-collate", *GROUP[1:]]], DATA, 0)
    for source in ("recs-fromcsv", "recs-fromsplit"):
        cmd = [[RECS, "chain", source, "-k", "#0", "|", "recs-grep", "1"]]
        for env in (OFF, ENV):
            rc, out, logs = run(cmd, b"abc\n", env)
            assert rc == [255] and not out and b"Not an ARRAY reference" in logs[0], logs
    with tempfile.TemporaryDirectory() as name:
        adversaries(Path(name))
        sparse(Path(name))
    sparse_refills()
    turnover_writes()
    oversized_writes()
    single_write(["fromcsv", "-k", "v,k"], ["eval", "{{v}}"],
                 b'1,a\n' * 265 + b'2,"x\ny"\n3,b\n', 1, b"delimited-input")
    live_csv()
    live()
    shared_input()
    short_head()
    full_pipe_error()
    short_integers()
    dense()
    suffix()
    snippet_stdin()
    late()
    commands = [[RECS, *GREP], [RECS, *GREP], ["head", "-n", "1"]]
    for env in (OFF, ENV):
        rc, out, logs = run(commands, b'{"v":1}\n'*300000, env)
        assert rc == [-signal.SIGPIPE, -signal.SIGPIPE, 0] and out == b'{"v":1}\n', (rc, out, logs)
    print("Native handoff checks passed")


if __name__ == "__main__":
    main()
