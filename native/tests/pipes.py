"""Linux stream contracts including a writer that cannot seek or be reopened."""

import errno
import hashlib
import json
import os
from pathlib import Path
import select
import shutil
import signal
import subprocess as sp
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
DATA = b'{"g":"a","v":1.5}\r\n{"g":"b","v":2.5}\n{"g":"a","v":3}'
TRACE = b"recs-backend=rust\n"


def fifo(cmd, env, path, data, stdin):
    os.mkfifo(path)
    try:
        with sp.Popen(
            cmd, stdin=sp.PIPE, stdout=sp.PIPE, stderr=sp.PIPE, env=env, cwd=path.parent
        ) as p:
            try:
                deadline = time.monotonic() + 8
                while p.poll() is None:
                    if time.monotonic() > deadline:
                        raise TimeoutError(cmd)
                    try:
                        fd = os.open(path, os.O_WRONLY | os.O_NONBLOCK)
                    except OSError as e:
                        if e.errno != errno.ENXIO:
                            raise
                        time.sleep(0.01)
                        continue
                    with os.fdopen(fd, "wb") as writer:
                        writer.write(data)
                    break
                out, err = p.communicate(stdin, timeout=8)
                return p.returncode, out, err
            finally:
                if p.poll() is None:
                    p.kill()
                    p.wait()
    finally:
        path.unlink()


def main():
    with tempfile.TemporaryDirectory() as name:
        d = Path(name)
        binary = d / "recs"
        shutil.copy2(ROOT / "native/target/release/recs", binary)
        env = dict(
            PATH=name, HOME=name, TZ="UTC", RECS_TRACE_BACKEND="1", XDG_CONFIG_HOME=name
        )
        old = dict(
            os.environ,
            HOME=name,
            TZ="UTC",
            RECS_RUNTIME=str(ROOT),
            HARNESS_ACTIVE="1",
            PERL_HASH_SEED="0",
            PERL_PERTURB_KEYS="0",
        )
        (d / "good.csv").write_bytes(b"1,2\n")
        (d / "broken.csv").write_bytes(b'3,4\n"x"y,5\n')
        bad_csv = sp.run([binary, "fromcsv", "good.csv", "broken.csv"], cwd=d, env=env,
                         capture_output=True, timeout=5)
        assert bad_csv.returncode == 255 and b"line 2, file broken.csv" in bad_csv.stderr, bad_csv
        bad_script = d / "invalid.pl"
        bad_script.write_bytes(b'{{x}}="\xe9"')
        for opt in (["-E", str(bad_script)], ["--snippet-file=" + str(bad_script)]):
            bad = sp.run([binary, "xform", *opt], input=DATA, env=env,
                         capture_output=True, timeout=5)
            assert bad.returncode == 2 and not bad.stdout and b"UTF-8" in bad.stderr, bad
        # Perl may mangle a Unicode filename before opening it. Check
        # the filesystem and byte-oriented imports independently.
        for filename, content, encoded in [
            ("é.txt", "café crème", "Y2Fmw6kgY3LDqG1l"),
            ("日本.txt", "日本", "5pel5pys"),
        ]:
            (d / filename).write_text(content + "\n", encoding="utf-8")
            record = {"f": filename, "s": content}
            result = sp.run(
                [binary, "xform", "-MMIME::Base64",
                 """open(my $h,'<',{{f}}) or die $!; {{l}}=<$h>; {{m}}=encode_base64({{s}},'')"""],
                cwd=d, env=old, input=json.dumps(record).encode() + b"\n",
                capture_output=True, timeout=5,
            )
            assert result.returncode == 0 and not result.stderr, result
            assert json.loads(result.stdout) == dict(record, l=content + "\n", m=encoded), result
        # Opening a binary handle must preserve both valid UTF-8 and
        # arbitrary octets. Check the on-disk file independently of JSON.
        payload = b"\x89P\xff\0\xc3\xa9\n"
        (d / "binary-in").write_bytes(payload)
        binary_result = sp.run(
            [binary, "xform",
             r"""open my $i,'<','binary-in' or die $!;
                 my $n=sysread($i,my $bytes,64); {{size}}=$n;
                 open my $o,'>','binary-out' or die $!;
                 print $o $bytes,pack('C*',128,255); close $o or die $!;"""],
            cwd=d, env=old, input=b"{}\n", capture_output=True, timeout=5,
        )
        assert binary_result.returncode == 0 and not binary_result.stderr, binary_result
        assert json.loads(binary_result.stdout) == {"size": len(payload)}, binary_result
        assert (d / "binary-out").read_bytes() == payload + b"\x80\xff"
        # Imported, fully qualified and object methods take the same bytes.
        # Read them through a raw handle and through IO::File as well.
        content = "café 東京"
        record = {"f": "mixed.txt", "s": content}
        (d / record["f"]).write_text(content + "\n", encoding="utf-8")
        byte_result = sp.run(
            [binary, "xform", "-MDigest::SHA=sha256_hex", "-MIO::File",
             r"""my $f=IO::File->new({{f}}, "r") or die $!;
                 {{text}}=$f->getline;
                 {{a}}=sha256_hex({{s}});
                 {{b}}=Digest::SHA::sha256_hex({{s}});
                 {{c}}=Digest::SHA->new(256)->add({{s}})->hexdigest;"""],
            cwd=d, env=old, input=json.dumps(record).encode() + b"\n",
            capture_output=True, timeout=5,
        )
        assert byte_result.returncode == 0 and not byte_result.stderr, byte_result
        expected = hashlib.sha256(content.encode()).hexdigest()
        assert json.loads(byte_result.stdout) == dict(
            record, text=content + "\n", a=expected, b=expected, c=expected
        ), byte_result
        # A byte decoder and a character encoder in the same program
        # must see the same text. Compare nested JSON independently so
        # doubled UTF-8 or a truncated row cannot pass unnoticed.
        mixed = [{"s": name} for name in ("José", "Łódź", "日本", "last")]
        codec = sp.run(
            [binary, "xform", "-MJSON::PP",
             r'''my $j=JSON::PP->new->utf8; {{d}}=$j->decode("[\"{{s}}\"]")->[0];
                {{e}}=encode_json([{{s}}]);'''],
            cwd=d, env=old, input=b"".join(json.dumps(r).encode() + b"\n" for r in mixed),
            capture_output=True, timeout=5,
        )
        assert codec.returncode == 0 and not codec.stderr, codec
        decoded = [json.loads(line) for line in codec.stdout.splitlines()]
        assert len(decoded) == len(mixed), codec
        for item, original in zip(decoded, mixed):
            assert item["s"] == item["d"] == original["s"], item
            assert json.loads(item["e"]) == [original["s"]], item

        # Exercise each byte decoder independently. A literal decode()
        # in another operation must not change dynamic method dispatch.
        for program in [
            r'''my $j=JSON::PP->new; $j->utf8(1); my $m="decode";
                {{d}}=$j->$m("[\"{{s}}\"]")->[0];''',
            r'''my $j=JSON::PP->new->utf8; $j->incr_parse("[");
                $j->incr_parse("\"{{s}}\"]"); {{d}}=$j->incr_parse->[0];''',
            r'''my ($d,$len)=JSON::PP->new->utf8->decode_prefix("[\"{{s}}\"]tail");
                {{d}}=$d->[0]; {{len}}=$len;''',
            r'''my $copy={{s}}; utf8::decode($copy) or die; {{d}}=$copy;''',
        ]:
            result = sp.run(
                [binary, "xform", "-MJSON::PP", program],
                cwd=d, env=old, input=b"".join(json.dumps(r).encode()+b"\n" for r in mixed),
                capture_output=True, timeout=5,
            )
            assert result.returncode == 0 and not result.stderr, result
            rows = [json.loads(line) for line in result.stdout.splitlines()]
            assert [r["d"] for r in rows] == [r["s"] for r in mixed], result
            if "decode_prefix" in program:
                assert all(r["len"] == len(r["s"].encode()) + 4 for r in rows), result

        # Raw file descriptor writes can look like protocol messages.
        # Keep all three rows, including the ones after a JSON-looking line.
        for language, runtime, code in [
            ("python", "python3", r'import os; os.write(1, b"{}\nx"); emit(r)'),
            ("js", "node", r'process.getBuiltinModule("fs").writeSync(1,"{}\nx")'),
        ]:
            exe = shutil.which(runtime)
            if not exe:
                continue
            result = sp.run(
                [binary, "xform", "--lang", language, code], cwd=d,
                env=dict(env, **{"RECS_SNIPPET_"+runtime.upper():exe}),
                input=b'{"i":1}\n{"i":2}\n{"i":3}\n', capture_output=True, timeout=10,
            )
            assert result.returncode == 0 and result.stdout == (
                b'{}\nx{"i":1}\n{}\nx{"i":2}\n{}\nx{"i":3}\n'
            ), (language, result)
        if node := shutil.which("node"):
            for code in ["invalid(((", 'throw new Error("example")']:
                failure = sp.run(
                    [binary,"--ts","grep",code], cwd=d,
                    env=dict(env, RECS_SNIPPET_NODE=node),
                    input=b'{"i":1}\n', capture_output=True,timeout=5,
                )
                assert failure.returncode != 0 and failure.stderr, failure
        # A seekable redirect shares its remaining bytes with children.
        # A file argument leaves the real standard input available too.
        data = b'{"k":1}\n{"k":2}\n{"k":3}\n'
        (d / "input").write_bytes(data)
        for args, expected in [
            (["xform", '{{n}}=`/usr/bin/wc -l`+0'], b'{"k":1,"n":2}\n'),
            (["xform", '{{n}}=`/usr/bin/wc -l`+0', "input"],
             b'{"k":1,"n":3}\n{"k":2,"n":0}\n{"k":3,"n":0}\n'),
            (["chain", "recs-xform", '{{n}}=`/usr/bin/wc -l`+0', "|", "recs-sort", "-k", "k"],
             b'{"k":1,"n":2}\n'),
            (["generate", '"/bin/cat"'],
             b'{"_chain":{"k":1},"k":2}\n{"_chain":{"k":1},"k":3}\n'),
        ]:
            for cmd in ([binary], ["perl", ROOT / "perl/recs"]):
                with (d / "input").open("rb") as source:
                    check = sp.run([*cmd, *args], cwd=d, env=old, stdin=source,
                                   capture_output=True, timeout=10)
                assert check.returncode == 0 and check.stdout == expected, (cmd, args, check)
        perl = ["perl", ROOT / "perl/recs"]
        ts = [ROOT / "bin/recs"]
        path = d / "pipe"
        # A consumer must get complete output before the producer closes
        # stdin, even when a fragment of the next record is already buffered.
        stream_env = dict(env, RECS_SNIPPET_PERL=shutil.which("perl"))
        live = [
            ["xform", "{{z}}=1"],
            ["xform", "my $x=1; {{z}}=$x"],
            ["grep", "{{a}}"],
            ["tocsv", "-k", "a"],
            ["chain", "recs-xform", "{{z}}=1", "|", "recs-grep", "1"],
            ["fromcsv"],
            ["delta", "-k", "a"],
            ["eval", "{{a}}"],
            ["fromsplit", "-d", ","],
        ]
        for args in live:
            sample = b'{"a":1}\n{"a":2}\n'
            if args[0] in ("fromcsv", "fromsplit"):
                sample = b"a,b\nc,d\n"
            with sp.Popen(
                [binary, *args],
                stdin=sp.PIPE,
                stdout=sp.PIPE,
                stderr=sp.PIPE,
                cwd=d,
                env=stream_env,
            ) as child:
                try:
                    partial = b"e" if args[0].startswith("from") else b"{"
                    child.stdin.write(sample + partial)
                    child.stdin.flush()
                    assert select.select([child.stdout], [], [], 15)[0], args
                    prefix = os.read(child.stdout.fileno(), 4096)
                    assert b"\n" in prefix and child.poll() is None, (args, prefix)
                    child.stdin.write(b",f\n" if partial == b"e" else b'"a":3}\n')
                    child.stdin.close()
                    assert child.wait(timeout=15) == 0, args
                finally:
                    if child.poll() is None:
                        child.kill()
                        child.wait()
        commands = [
            ["grep", "{{v}} > 1"],
            ["xform", "{{x}} = {{v}} + 1"],
            ["eval", "{{v}}"],
            ["sort", "-k", "v=n"],
            ["collate", "-k", "g", "-a", "count"],
            ["tocsv", "-k", "g,v"],
            ["totable", "-k", "g,v"],
            ["fromcsv", "-k", "g,v"],
            ["join", "g", "g"],
        ]
        for args in commands:
            data, stdin = DATA, b""
            if args[0] == "fromcsv":
                data = b"a,1.5\nb,2.5\n"
            if args[0] == "join":
                data, stdin = b'{"g":"a","extra":2}\n', DATA
            ref = fifo([*perl, *args, path], old, path, data, stdin)
            result = fifo([binary, *args, path], env, path, data, stdin)
            assert ref[0] == 0 and ref[1] and not ref[2], (args, ref)
            assert result == (0, ref[1], TRACE), (args, ref, result)
        # Close the read end *before* launch so neither the kernel pipe size
        # nor scheduling determines whether the first write succeeds.
        for args in [
            ["grep", "1"],
            ["xform", "{{x}} = {{v}} + 1"],
            ["eval", "{{v}}"],
            ["collate", "-i", "-a", "count"],
            ["--help"],
            ["help", "--fast"],
            ["help", "--sqlite"],
            ["--ts", "alias"],
            ["explorer", "--list"],
            ["explorer", "--clean"],
        ]:
            statuses = []
            for cmd, environment in [(perl, old), (ts, old), ([binary], env)]:
                if args[0] in ("help", "--ts", "explorer") and cmd != [binary]:
                    continue
                read, write = os.pipe()
                os.close(read)
                with os.fdopen(write, "wb") as out:
                    result = sp.run(
                        [*cmd, *args],
                        input=b'{"v":1.5}\n' * 500,
                        cwd=d,
                        env=environment,
                        stdout=out,
                        stderr=sp.PIPE,
                        timeout=12,
                    )
                assert result.stderr == (TRACE if cmd == [binary] else b""), (
                    args,
                    result.stderr[:120],
                )
                statuses.append(result.returncode)
            assert statuses in (
                [-signal.SIGPIPE],
                [-signal.SIGPIPE, 0, -signal.SIGPIPE],
            ), (args, statuses)
        # Reject the entire lookup before any unmatched rows are emitted.
        (d / "join.json").write_bytes(b'{"id":1}\n{"id":2,"name":"\xe9"}\n')
        for flags in ([], ["--outer"]):
            r = sp.run(
                [binary, "join", *flags, "id", "id", "join.json"],
                input=b'{"id":1}\n{"id":2}\n',
                cwd=d, env=env, capture_output=True, timeout=15,
            )
            assert (r.returncode, r.stdout, r.stderr) == (
                2, b"", TRACE + b"recs: input is not valid UTF-8\n"
            ), r
        # Only complete arrays can be committed. An invalid record in
        # the next array must fail without losing the earlier array.
        for suffix in [b'{"a":"\xff"}]', b'{"a":"\xf0\x9f']:
            r = sp.run(
                [binary, "fromjsonarray"],
                input=b'[{"a":1}][{"a":2},' + suffix,
                cwd=d, env=env, capture_output=True, timeout=15,
            )
            assert (r.returncode, r.stdout, r.stderr) == (
                2, b'{"a":1}\n', TRACE + b"recs: input is not valid UTF-8\n"
            ), r
        # A failed upstream stage still closes the pipe on its valid prefix.
        cat = shutil.which("cat")
        assert cat is not None
        # A generator reads another record stream. Reject invalid bytes
        # from its child just as we do on the main input.
        (d / "generated.json").write_bytes(b'{"a":1}\n{"s":"\xff"}\n{"a":2}\n')
        r = sp.run(
            [binary, "generate", "{{cmd}}"],
            input=('{"cmd":"' + cat + ' generated.json"}\n').encode(),
            cwd=d, env=env, capture_output=True, timeout=15,
        )
        assert r.returncode == 2 and r.stderr == TRACE + b"recs: input is not valid UTF-8\n", r
        assert r.stdout == ('{"_chain":{"cmd":"' + cat + ' generated.json"},"a":1}\n').encode(), r
        for tail, expected in [
            ([], b'{"a":1}\n{"a":2}\n'),
            (["|", "recs-collate", "-a", "ct"], b'{"ct":2}\n'),
        ]:
            r = sp.run(
                [binary, "chain", "recs-grep", "1", "|", cat, *tail],
                input=b'{"a":1}\n{"a":2}\n{"a":"\xff"}\n{}\n',
                cwd=d, env=env, capture_output=True, timeout=15,
            )
            assert (r.returncode, r.stdout, r.stderr) == (
                2, expected, TRACE + b"recs: input is not valid UTF-8\n"
            ), r
        # Place invalid UTF-8 late in a full, multiworker block. The exact
        # prefix is independent of how the OS splits reads and file cuts.
        valid = b'{"v":1.5}\n' * 600_000
        source = d / "late"
        source.write_bytes(valid + b'{"v":"\xff"}\n{}\n')
        for method in ["file", "redirect", "pipe"]:
            with source.open("rb") as f:
                r = sp.run(
                    [binary, "grep", "1", *([source] if method == "file" else [])],
                    input=source.read_bytes() if method == "pipe" else None,
                    stdin=f if method == "redirect" else None,
                    cwd=d,
                    env=env,
                    capture_output=True,
                    timeout=15,
                )
            assert (
                r.returncode == 2
                and r.stdout == valid
                and r.stderr == TRACE + b"recs: input is not valid UTF-8\n"
            ), (method, r.returncode, len(r.stdout), r.stderr[:100])
        # The short key is not read until after the first parallel block.
        # Eager binding on row one would silently substitute error_count.
        padding = b'{"error_count":7,"note":"' + b'x' * 4096 + b'"}\n'
        target = b'{"id":2,"error_count":0,"error":9}\n{"id":4,"error_count":1,"error":8}\n'
        data = padding * 1089 + target + padding * 1024 + target
        source.write_bytes(data)
        for args in (
            ["grep", "{{error_count}}>5 || {{error}}>5"],
            ["grep", "-v", "{{error_count}}>5 || {{error}}>5"],
            ["grep", "{{error_count}}<5 && {{error}}>5"],
        ):
            reference = sp.run([*perl, *args], input=data, capture_output=True, env=old, timeout=60)
            assert not reference.stderr and reference.returncode in (0, 1)
            for method in ["file", "redirect", "pipe"]:
                with source.open("rb") as f:
                    result = sp.run(
                        [binary, *args, *([source] if method == "file" else [])],
                        input=data if method == "pipe" else None,
                        stdin=f if method == "redirect" else None,
                        cwd=d, env=dict(env, RAYON_NUM_THREADS="4"),
                        capture_output=True, timeout=30,
                    )
                assert (
                    result.returncode == reference.returncode
                    and result.stdout == reference.stdout
                    and result.stderr == TRACE
                ), (args, method, result.returncode, len(result.stdout), result.stderr[:100])
    print(
        "9 open writers, 9 FIFO comparisons, 10 closed pipes, 9 late UTF-8 and 9 late key checks passed"
    )


if __name__ == "__main__":
    main()
