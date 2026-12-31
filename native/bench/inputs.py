"""Compare ordinary pipes and automatic handoff for file and columnar sources."""
import argparse
import statistics
import subprocess
from pathlib import Path

from collapse import measure


def prepare(root, binary, count):
    import pyarrow as pa
    import pyarrow.ipc as ipc
    import pyarrow.parquet as pq

    csv = root / "in.csv"
    with csv.open("w") as f:
        f.write("id,team,value\n")
        for i in range(count):
            f.write(f"{i},team{i%8},{i%128}\n")
    with (root / "in.jsonl").open("wb") as out:
        subprocess.run([binary, "fromcsv", "--header", csv], stdout=out, check=True)
    with (root / "in.jsonl").open("rb") as src:
        subprocess.run([binary, "toparquet", "--partition", "team", "--replace-partitions", root / "parts"],
                       stdin=src, check=True)
    ids = pa.array(range(count), type=pa.int32())
    text = pa.array((["red", "green", "blue", None] * ((count + 3) // 4))[:count])
    t = pa.table({"id": ids, "city": text.dictionary_encode(),
                  "nested": pa.array(([{"x":[None,1]}, None, {"x":[]}, {"x":[3]}] * ((count + 3) // 4))[:count]),
                  "time": pa.array(range(count), type=pa.timestamp("s", tz="UTC"))})
    for name, method in [("stream", ipc.new_stream), ("file", ipc.new_file)]:
        with method(str(root / name), t.schema) as writer:
            writer.write_table(t, max_chunksize=8192)
    pq.write_table(t, root / "rows.parquet")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("root", type=Path)
    parser.add_argument("--prepare", type=int)
    parser.add_argument("--trials", type=int, default=5)
    parser.add_argument("--only", nargs="+")
    args = parser.parse_args()
    binary, root = str(args.binary.resolve()), args.root.resolve()
    root.mkdir(exist_ok=True)
    if args.prepare:
        prepare(root, binary, args.prepare)
        return
    for name, first in [
        ("csv", ["fromcsv", "--header", str(root / "in.csv")]),
        ("regex", ["fromre", "--key", "id,team,value", "^([0-9]+),([^,]+),([0-9]+)$", str(root / "in.csv")]),
        ("multi", ["frommultire", "--re", "id,team,value=^([0-9]+),([^,]+),([0-9]+)$", str(root / "in.csv")]),
        ("split", ["fromsplit", "--header", "-d", ",", str(root / "in.csv")]),
        ("named", ["grep", "1", str(root / "in.jsonl")]),
        ("fast", ["grep", "--lang", "fast", "1"]),
        ("multiplex", ["multiplex", "-k", "team", "recs-grep", "1"]),
        ("muxsort", ["multiplex", "-k", "team", "recs-sort", "-k", "id=n"]),
        ("muxgroup", ["multiplex", "-k", "team", "recs-collate", "-a", "ct"]),
        ("chain", ["chain", "recs-sort", "-k", "id=n", "|", "recs-delta", "-k", "value"]),
        ("parts", ["fromparquet", str(root / "parts")]),
        ("stream", ["fromarrow", "--stream"]),
        ("file", ["fromarrow", str(root / "file")]),
        ("parquet", ["fromparquet", str(root / "rows.parquet")]),
    ]:
        if args.only and name not in args.only:
            continue
        samples = {"plain": [], "auto": []}
        hashes = set()
        hits = 0
        for i in range(args.trials):
            for mode in list(samples)[::1 if i % 2 == 0 else -1]:
                second=["grep","--lang","fast","{{id}}>10"] if name=="fast" else ["grep","{{id}}>10"]
                if name in ("muxgroup","chain"):
                    second=["grep","1"]
                digest, sample, trace = measure(binary, [first, second],
                                                [], mode, root / ("in.jsonl" if name in ("fast","multiplex","muxsort","muxgroup","chain") else "stream"), root / "out")
                hashes.add(digest)
                hits += trace == (2, 1)
                samples[mode].append(sample)
        assert (hits == 0) == (name == "muxgroup"), (name, hits)
        assert len(hashes) == 1, hashes
        print(name, hits, hashes.pop(), flush=True)
        for mode, results in samples.items():
            print(mode, *["%.4f (%.4f-%.4f)" % (statistics.median(v), min(v), max(v))
                          for v in zip(*results)], flush=True)


if __name__ == "__main__":
    main()
