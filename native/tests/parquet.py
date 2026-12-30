"""Cross-read snapshots and row groups with PyArrow and check partition transactions."""
import json
import os
from decimal import Decimal
from pathlib import Path
import subprocess
import tempfile

import pyarrow as pa
import pyarrow.parquet as pq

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

    def read(path, *args):
        return list(map(json.loads, run("fromparquet", *args, path).splitlines()))

    for command in ("toparquet", "fromparquet"):
        assert b"Usage: recs " in run(command, "--help") == run("help", command)
    path = root / "times.parquet"
    data = b'{"id":7,"ms":1.5}\n{"id":8,"ms":12.5}\n{"id":9}\n'
    run("toparquet", "--batch-rows=1", "--schema", "id:i64,ms:f64", path, data=data)
    file = pq.ParquetFile(path)
    assert file.num_row_groups == 3 and file.metadata.row_group(0).column(0).compression == "SNAPPY"
    # A numeral beyond the double range has no Parquet value.
    for schema in ([], ["--schema", "x:f64"]):
        run("toparquet", *schema, root / "range.parquet", data=b'{"x":1e400}\n', fail=True)
    assert file.read().to_pylist() == [{"id": 7, "ms": 1.5}, {"id": 8, "ms": 12.5}, {"id": 9, "ms": None}]
    assert read(path, "--where", "ms > 10", "-k", "id") == [{"id": 8}]
    assert read(path, "--where", "ms != 1.5", "-k", "id") == [{"id": 8}]
    saved = path.read_bytes()
    run("toparquet", path, data=data, fail=True)
    for bad in [b'{"ms":"x"}', b'{"other":1}', b'[]', b'{"id":false}', b'']:
        err = run("toparquet", "--replace", "--batch-rows", "1", path, data=data + bad + b'\n', fail=True)
        assert b"row 4" in err and path.read_bytes() == saved, err
        assert list(root.iterdir()) == [path]
    run("fromparquet", "--where", "id > 7", "--where", "ms < 10", path, fail=True)
    run("fromparquet", "-k", "absent", path, fail=True)
    run("fromparquet", "--where", "id > 1.2", path, fail=True)
    run("toparquet", "--replace", "--schema", "id:i64", path)
    assert pq.ParquetFile(path).read().num_rows == 0
    table = pa.table({"nested": [{"a": [1, None]}, {"a": []}, None],
                      "id": [9007199254740992, 9007199254740993, None],
                      "value": pa.array([Decimal("1.23"), None, Decimal("-1.50")], type=pa.decimal128(8, 2)),
                      "time": pa.array([0, 1, None], type=pa.timestamp("us"))})
    for stats in [True, False]:
        pq.write_table(table, path, row_group_size=2, write_statistics=stats)
        assert read(path, "-k", "nested", "--where", "id > 9007199254740992") == [{"nested": {"a": []}}]
        assert read(path, "--where", "id < 0") == []
        records = read(path)
        assert records[0]["time"].startswith("1970-01-01T00:00:00") and records[0]["value"] == 1.23
        assert records[0]["nested"] == {"a": [1, None]} and records[2]["nested"] is None
    directory = root / "dataset"
    update = ["toparquet", "--partition", "day", "--replace-partitions", "--batch-rows", "1", directory]
    run(*update, data=b'{"day":"Mon","id":1}\n{"day":"Tue","id":2}\n')
    run(*update, data=b'{"day":"Mon","id":8}\n{"day":"Mon","id":9}\n')
    assert read(directory, "-k", "id") == [{"id": 8}, {"id": 9}, {"id": 2}]
    manifest = directory / "manifest.json"
    saved = manifest.read_bytes()
    files = set(directory.iterdir())
    run(*update, data=b'{"day":"Mon","id":1}\n{"day":null,"id":2}\n', fail=True)
    assert saved == manifest.read_bytes() and files == set(directory.iterdir())
    run(*update, data=b'{"day":"../escape","id":5}\n')
    assert not (root / "escape").exists()
    assert read(directory, "-k", "id", "--where", "id >= 8") == [{"id": 8}, {"id": 9}]
    spec = json.loads(manifest.read_bytes())
    spec["parts"]["s:Mon"] = ["../times.parquet"]
    manifest.write_text(json.dumps(spec))
    run("fromparquet", directory, fail=True)
    run("toparquet", "--batch-rows", "1", "--batch-rows", "2", root / "bad", data=data, fail=True)
    if engine == ["bin/recs"] or "--ts" in engine:
        env["XDG_CONFIG_HOME"] = str(root / "config")
        run("alias", "savecols", "toparquet", "--schema", "id:i64")
        run("alias", "readcols", "fromparquet", "-k", "id")
        assert run("readcols", "--help") == run("fromparquet", "--help")
        target = root / "aliased"
        run("savecols", target, data=b'{"id":7}\n')
        assert json.loads(run("readcols", target)) == {"id": 7}
    print("Passed", *engine)


for engine in engines:
    with tempfile.TemporaryDirectory() as tmp:
        check(engine, Path(tmp))
