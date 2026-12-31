"""Use PyArrow's independent writers for third-party schemas and IPC streams."""
from pathlib import Path
from decimal import Decimal
import os
import sys
import tempfile

import pyarrow as pa
import pyarrow.ipc as ipc
import pyarrow.parquet as pq

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "bench"))
from collapse import measure

binary = str(Path(os.getenv("RECS_NATIVE", "native/target/release/recs")).resolve())


def compare(first, src, more=None):
    ops = [first] + (more or [["grep", "1"]])
    measure(binary, ops, [], "plain", src, dst)
    expected = dst.read_bytes()
    for _ in range(6):
        _, _, trace = measure(binary, ops, [], "auto", src, dst)
        assert expected and dst.read_bytes() == expected, (ops, expected[:500], dst.read_bytes()[:500])
        if trace == (len(ops), 1):
            return
    raise AssertionError((ops, trace))


with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    dst, src, file = [root / name for name in ("out", "stream", "file")]
    data = {
        "u": pa.array([2**64-1, None, 0], type=pa.uint64()),
        "id": pa.array([3, 4, 5], type=pa.int32()),
        "time": pa.array([0, None, 12], type=pa.timestamp("us", tz="America/New_York")),
        "city": pa.array(["Brno", None, "Zürich"]).dictionary_encode(),
        "nested": [{"a": [1, None]}, {"a": []}, None],
        "pair": pa.array([[1, None], [2, 3], None], type=pa.list_(pa.int16(), 2)),
        "float": pa.array([float("inf"), 2.31, float("nan")], type=pa.float32()),
        "binary": [b"\x00\xff", b"\x10", None],
        "obj": pa.array([[("x", 1), ("y", None)], [], None], type=pa.map_(pa.string(), pa.int64())),
        "decimal": [Decimal("30.009"), None, Decimal("-0.010")],
    }
    table = pa.table(data)
    for path, method in [(src, ipc.new_stream), (file, ipc.new_file)]:
        with method(str(path), table.schema) as writer:
            writer.write_table(table, max_chunksize=2)
    compare(["fromarrow", "--stream"], src)
    compare(["fromarrow", "--stream", str(src)], src)
    compare(["fromarrow", str(file)], src)
    compare(["fromarrow", "-k", "id,nested,city", str(file)], src, [["sort", "-k", "id"]])
    pq.write_table(table.drop(["pair"]), file)
    compare(["fromparquet", str(file)], src)
    compare(["fromparquet", "-k", "id,nested,city", str(file)], src,
            [["xform", "{{x}}={{id}}/3"], ["grep", "1"]])
    print("column types and projections passed")


def live():
    import io
    import select
    import subprocess

    batch = pa.table({"value": [1, 3, 6]})
    sink = io.BytesIO()
    with ipc.new_stream(sink, batch.schema) as writer:
        writer.write_table(batch)
        packet = sink.getvalue()  # No end marker, just one complete IPC batch.
    command = ["/bin/bash", "-o", "pipefail", "-c",
               '"$1" fromarrow --stream | "$1" delta -k value', "bash", binary]
    env = dict(os.environ, HARNESS_ACTIVE="1", RECS_PIPE_HANDOFF="0")
    expected = subprocess.check_output(command, input=sink.getvalue(), env=env, timeout=6)
    env.update(RECS_PIPE_HANDOFF="1", RECS_TRACE_HANDOFF="1")
    for _ in range(6):
        with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              stderr=subprocess.PIPE, env=env) as proc:
            proc.stdin.write(packet)
            proc.stdin.flush()
            ready = bool(select.select([proc.stdout], [], [], 2)[0])
            prefix = os.read(proc.stdout.fileno(), 4096) if ready else b""
            rest, trace = proc.communicate(timeout=6)
            assert proc.returncode == 0 and prefix + rest == expected, (prefix, rest, trace)
            if trace.count(b"recs-collapse pid=") == 2:
                assert prefix, "ordered output buffered until EOF"
                return
    raise AssertionError("no live Arrow handoff")


live()
