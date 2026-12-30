"""Exercise all launchers and independently verify bytes in both directions."""
import json
import os
from pathlib import Path
import subprocess
import tempfile

import pyarrow as pa
import pyarrow.ipc as ipc

native = str(Path(os.getenv("RECS_NATIVE", "native/target/release/recs")).resolve())
engines = [["perl", "perl/recs"], ["perl", "-Iperl/lib", "-Iperl/fatlib", "perl/bin/recs"],
           ["bin/recs"], [native], [native, "--ts"]]


def check(engine, root):
    env = dict(os.environ, RECS_RUNTIME=str(Path.cwd()), RECS_NATIVE=native, HARNESS_ACTIVE="1")
    if engine[0] == native:
        env["PATH"] = ""

    def run(*args, data=b"", fail=False):
        p = subprocess.run([*engine, *args], input=data, capture_output=True, env=env, timeout=45)
        assert bool(p.returncode) == fail, (engine, args, p.returncode, p.stderr[:500])
        return p.stderr if fail else p.stdout

    for command in ("toarrow", "fromarrow"):
        help_text = run(command, "--help")
        assert b"Usage: recs " in help_text and run("help", command) == help_text

    rows = [{"x": 1, "ok": True, "s": "Zoë"}, {"x": 2, "ok": None, "s": "東京"},
            {"x": 3, "ok": False, "s": None}]
    data = b"".join((json.dumps(row) + "\n").encode() for row in rows)
    stream = run("toarrow", "--stream", "--batch-rows", "2", data=data)
    assert [b.num_rows for b in ipc.open_stream(stream)] == [2, 1]
    assert ipc.open_stream(stream).read_all().to_pylist() == rows
    # A numeral beyond the double range has no Arrow value. A wide integer is a double.
    run("toarrow", "--stream", data=b'{"x":1e400}\n', fail=True)
    run("toarrow", "--stream", "--schema", "x:f64", data=b'{"x":1e400}\n', fail=True)
    wide = run("toarrow", "--stream", data=b'{"x":123456789012345678901234567890}\n')
    assert ipc.open_stream(wide).read_all().to_pylist() == [{"x": 1.2345678901234568e29}]
    assert list(map(json.loads, run("fromarrow", "--stream", data=stream).splitlines())) == rows
    file = root / "snapshot.arrow"
    run("toarrow", file, data=data)
    assert ipc.open_file(str(file)).read_all().to_pylist() == rows
    original = file.read_bytes()
    run("toarrow", file, data=data, fail=True)
    for bad in [b'{"x":"oops"}', b'{"other":4}', b'[]', b'{"x":1.5}', b'{"x":true}', b'']:
        err = run("toarrow", "--replace", file, "--batch-rows=1",
                  data=b'{"x":1}\n' + bad + b'\n', fail=True)
        assert b"row 2" in err and file.read_bytes() == original, err
        assert list(root.iterdir()) == [file]
    file.chmod(0o644)
    run("toarrow", "--replace", file, "--schema", "x:i64")
    assert file.stat().st_mode & 0o777 == 0o644
    link = root / "link"
    link.symlink_to(file)
    run("toarrow", "--replace", link, data=data, fail=True)
    assert link.is_symlink()
    assert ipc.open_file(str(file)).read_all().num_rows == 0
    table = pa.table({"id": [8, 9, 10], "city": pa.array(["Lima", "Rome", None]).dictionary_encode(),
                      "nested": [{"a": [1, None]}, {"a": []}, None]})
    with ipc.new_file(str(file), table.schema) as writer:
        writer.write_table(table)
    actual = run("fromarrow", "-k", "city", "--key=id", file)
    assert actual.startswith(b'{"city":"Lima","id":8}')
    assert list(map(json.loads, run("fromarrow", file).splitlines())) == table.to_pylist()
    for codec in ["zstd", "lz4"]:
        temporal = pa.table({"t": pa.array([0], type=pa.timestamp("s", tz="America/New_York"))})
        with ipc.new_file(str(file), temporal.schema, options=ipc.IpcWriteOptions(compression=codec)) as writer:
            writer.write_table(temporal)
        assert json.loads(run("fromarrow", file))["t"].startswith("1969-12-31T19:00:00")
    run("fromarrow", "-k", "absent", file, fail=True)
    run("fromarrow", "-k", "id,id", file, fail=True)
    run("fromarrow", "--stream", data=b'bad header', fail=True)
    run("toarrow", "--stream", file, data=data, fail=True)
    run("toarrow", "--stream", "--batch-rows", "0", data=data, fail=True)
    run("toarrow", "--stream", data=b'{"x":null}\n', fail=True)
    run("toarrow", "--batch-rows", "1", "--batch-rows", "2", root / "bad", data=data, fail=True)
    if engine == ["bin/recs"] or "--ts" in engine:
        env["XDG_CONFIG_HOME"] = str(root / "config")
        run("alias", "savecols", "toarrow", "--schema", "id:i64")
        run("alias", "readcols", "fromarrow", "-k", "id")
        assert run("readcols", "--help") == run("fromarrow", "--help")
        target = root / "aliased"
        run("savecols", target, data=b'{"id":7}\n')
        assert json.loads(run("readcols", target)) == {"id": 7}
    print("Passed", *engine)


for engine in engines:
    with tempfile.TemporaryDirectory() as tmp:
        check(engine, Path(tmp))
