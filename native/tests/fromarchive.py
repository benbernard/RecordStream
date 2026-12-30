"""Read archives in place with bounded decompression and member-local metadata."""
import io
import json
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile
import zipfile
import warnings

native = os.getenv("RECS_NATIVE", "native/target/release/recs")
engines = [["perl", "perl/recs"], ["bin/recs"], [native], [native, "--ts"]]


def archive(path, kind, entries):
    if kind == "tar":
        with tarfile.open(path, "w", format=tarfile.USTAR_FORMAT) as out:
            for name, data in entries:
                info = tarfile.TarInfo(name)
                info.size = len(data)
                out.addfile(info, io.BytesIO(data))
    else:
        with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED) as out:
            for name, data in entries:
                out.writestr(name, data)


def exercise(engine, kind, directory):
    path = directory / ("data." + kind)

    def run(entries, *options, fail=False):
        archive(path, kind, entries)
        env = dict(os.environ, HARNESS_ACTIVE="1", RECS_RUNTIME=str(Path.cwd()))
        if engine[0] == native:
            env["PATH"] = ""
        p = subprocess.run([*engine, "fromarchive", *options, path], input="", text=True,
                           capture_output=True, env=env, timeout=60)
        assert bool(p.returncode) == fail, (engine, kind, options, p.returncode, p.stderr[:400])
        assert list(directory.iterdir()) == [path]
        return [] if fail else [json.loads(line) for line in p.stdout.splitlines()]

    rows = [("d/a.jsonl", b'{"v":1}\r\n{"v":2}'), ("README", b"notes"),
            ("../b.jsonl", '{"v":"é"}\n'.encode())]
    assert run(rows, "--match", "*.jsonl", "--name-key", "file", "--row-key", "n") == [
        {"v": 1, "file": "d/a.jsonl", "n": 1}, {"v": 2, "file": "d/a.jsonl", "n": 2},
        {"v": "é", "file": "../b.jsonl", "n": 1}]
    assert run(rows, "--match", "unused*") == []
    assert run([("--x=y", b'{"v":1}')], "--match", "--x=y") == [{"v": 1}]
    prefix = "" if engine[0] == "bin/recs" or "--ts" in engine else "recs-"
    command = [*engine, "chain", prefix + "fromarchive", path, "|", prefix + "grep", "1"]
    result = subprocess.run(command, input=b"", capture_output=True, timeout=60,
                            env=dict(os.environ, RECS_RUNTIME=str(Path.cwd())))
    assert result.returncode == 0 and json.loads(result.stdout) == {"v": 1}, result
    if prefix:
        # The archive knows its own path. The stage after it reads the
        # stage before, as a command in a pipe reads standard input: its
        # file name is "-". In Perl's chain it had none.
        command = [*engine, "chain", "recs-fromarchive", "--fk", "archive", path, "|",
                   "recs-sort", "--fk", "source", "-k", "v"]
        result = subprocess.run(command, input=b"", capture_output=True, timeout=60,
                                env=dict(os.environ, RECS_RUNTIME=str(Path.cwd())))
        assert result.returncode == 0 and json.loads(result.stdout) == {
            "v": 1, "archive": str(path), "source": "NONE" if engine[0] == "perl" else "-"}, result
    child = ["recs-fromarchive"] if prefix else ["--", "fromarchive"]
    for args in [["fromarchive", path, "--name-key", "f"],
                 ["multiplex", "-k", "q", *child, path],
                 ["chain", prefix + "grep", "1", "|", prefix + "fromarchive", path]]:
        result = subprocess.run([*engine, *args], input=b'{"q":1}\n', capture_output=True, timeout=30,
                                env=dict(os.environ, RECS_RUNTIME=str(Path.cwd())))
        assert result.returncode and (not result.stdout or result.stdout.startswith(b"Usage:")), result
    if os.name == "posix":
        # Invalid options must not start a shell filter with empty input.
        target = directory / "sentinel"
        target.write_bytes(b"existing data")
        for flag in ["--max-bytes", "--unknown-option"]:
            command = [*engine, "chain", prefix + "fromarchive", flag, "0", path, "|", "tee", target]
            result = subprocess.run(command, input=b"", capture_output=True, timeout=30,
                                    env=dict(os.environ, RECS_RUNTIME=str(Path.cwd())))
            assert result.returncode and target.read_bytes() == b"existing data", result
        target.unlink()
    csv = ["--format", "csv", "--header"]
    assert run([("a.csv", b'id,name\n7,"a,b"\n'), ("b.csv", b"id\n8\n")], *csv, "--name-key", "file") == [
        {"id": "7", "name": "a,b", "file": "a.csv"}, {"id": "8", "file": "b.csv"}]
    assert run([("a.csv", "id\n\ufeff1\n\n".encode())], *csv) == [{"id": "\ufeff1"}, {"id": ""}]
    with warnings.catch_warnings():
        warnings.filterwarnings("ignore", message="Duplicate name")
        dup = [("a", b'{"v":1}'), ("a", b'{"v":2}')]
        assert run(dup) == [{"v": 1}, {"v": 2}]
        run(dup, "--max-bytes", "7", fail=True)
    for bad in [b"a\n1\r\r\n", b"a\r\r\n1\n", b"a\n1\r", b'a,b\n1,x"y\n', b'a,b\n1, "x"\n', b'a,b\n"1"\t,2\n', b"id,id\n1,2\n", b"a,b\n1\n", b'a\n"unfinished\n']:
        run([("a.csv", bad)], *csv, fail=True)
    assert run([("a", b"{}\n")], "--max-bytes", "3") == [{}]
    run([("a", b"{}\n"), ("b", b"x" * 5000)], "--max-bytes", "10", "--match", "a", fail=True)
    run([("a", b"{}\n")], "--max-bytes", "0", fail=True)
    run([("a", b'{"f":null}')], "--name-key", "f", fail=True)
    run([("a", b"{}")], "--name-key", "x", "--row-key", "x", fail=True)
    for payload in [b'[]\n', b'{"v":', b'PK\x03\x04\0', b'{"a":"\xff"}']:
        run([("a", payload)], fail=True)
    if kind == "zip":
        for count in (0, 1, 65535):
            archive(path, kind, [("x", b"{}"), ("y", b"{}")])
            data = bytearray(path.read_bytes())
            data[-14:-10] = count.to_bytes(2, "little") * 2
            path.write_bytes(data)
            result = subprocess.run([*engine, "fromarchive", path], capture_output=True, timeout=30,
                                    env=dict(os.environ, RECS_RUNTIME=str(Path.cwd())))
            assert result.returncode, (engine, count)
        for offset in (20, 24, 42):
            archive(path, kind, [("x", b"{}")])
            data = bytearray(path.read_bytes())
            index = data.index(b"PK\x01\x02") + offset
            data[index:index+4] = b"\xff" * 4
            path.write_bytes(data)
            result = subprocess.run([*engine, "fromarchive", path], capture_output=True, timeout=30,
                                    env=dict(os.environ, RECS_RUNTIME=str(Path.cwd())))
            assert result.returncode, (engine, offset)
        if hasattr(os, "mkfifo"):
            path.unlink()
            os.mkfifo(path)
            result = subprocess.run([*engine, "fromarchive", path], capture_output=True, timeout=10,
                                    env=dict(os.environ, RECS_RUNTIME=str(Path.cwd())))
            assert result.returncode, engine
            path.unlink()
        with zipfile.ZipFile(path, "w") as z:
            info = zipfile.ZipInfo("link")
            info.create_system = 3
            info.external_attr = 0o120777 << 16
            z.writestr(info, "{}")
        link = subprocess.run([*engine, "fromarchive", path], input="", text=True,
                              env=dict(os.environ, RECS_RUNTIME=str(Path.cwd())), capture_output=True, timeout=60)
        assert link.returncode and not link.stdout, (engine, link)
    path.unlink()


for engine in engines:
    with tempfile.TemporaryDirectory() as temp:
        for kind in ["tar", "zip"]:
            exercise(engine, kind, Path(temp))
    print("Passed", *engine)
