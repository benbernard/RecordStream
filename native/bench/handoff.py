"""Run from the checkout root on Linux. See docs/native/pipe-handoff.md."""
import argparse
import csv
import hashlib
import os
from pathlib import Path
import resource
import subprocess as sp
import sys
import tempfile
import time

from run import generate, SIZES, FIELDS

CHANGE = ["xform", "{{adjusted}} = {{value}} + 1"]
FILTER = ["grep", "{{value}} > 9"]
GROUP = ["collate", "-k", "team", "-a", "count", "-a", "sum,adjusted"]
CASES = {
    "mixed": [FILTER, CHANGE, GROUP],
    "csv": [["fromcsv", "-k", FIELDS], CHANGE, FILTER, GROUP,
            ["sort", "-k", "team"], ["totable", "-k", "team,count,sum_adjusted"]],
}


def cpu():
    usage = resource.getrusage(resource.RUSAGE_CHILDREN)
    return usage.ru_utime + usage.ru_stime


def trial(commands, data, size, env):
    with data.open("rb") as inp, tempfile.TemporaryFile() as output:
        procs = []
        source = inp
        start_cpu = cpu()
        start = time.perf_counter()
        for i, cmd in enumerate(commands):
            sink = output if i == len(commands) - 1 else sp.PIPE
            p = sp.Popen(cmd, stdin=source, stdout=sink, env=env, pipesize=size)
            procs.append(p)
            if source != inp:
                source.close()
            source = p.stdout
        codes = []
        usage = []
        for p in procs:
            _, status, stats = os.wait4(p.pid, 0)
            p.returncode = os.waitstatus_to_exitcode(status)
            codes.append(p.returncode)
            usage.append(round(stats.ru_utime + stats.ru_stime, 6))
        wall = time.perf_counter() - start
        used = cpu() - start_cpu
        if any(codes):
            raise RuntimeError((commands, codes))
        output.seek(0)
        return round(wall, 6), round(used, 6), " ".join(map(str, usage)), hashlib.sha256(output.read()).hexdigest()


def main():
    cli = argparse.ArgumentParser()
    cli.add_argument("--binary", default="native/target/release/recs")
    cli.add_argument("--rows", type=int, default=500000)
    cli.add_argument("--runs", type=int, default=5)
    cli.add_argument("--modes", default="pipe,socket,large,chain,off")
    args = cli.parse_args()
    SIZES["sample"] = args.rows
    writer = csv.writer(sys.stdout)
    writer.writerow(["case", "mode", "run", "rows", "bytes", "wall", "cpu", "stage_cpu", "sha256"])
    with tempfile.TemporaryDirectory() as tmp:
        for name, stages in CASES.items():
            data = Path(tmp) / name
            generate(data, "sample", name)
            hashes = {}
            for rep in range(args.runs):
                modes = args.modes.split(",")
                for mode in modes[::(-1 if rep % 2 else 1)]:
                    env = dict(os.environ, HARNESS_ACTIVE="1", RAYON_NUM_THREADS="1")
                    env.pop("RECS_NO_HANDOFF", None)
                    env.pop("RECS_PIPE_HANDOFF", None)
                    env.pop("RECS_CHAIN_HANDOFF", None)
                    if mode == "socket":
                        env["RECS_PIPE_HANDOFF"] = "1"
                        env["RECS_TRACE_HANDOFF"] = "1"
                    if mode == "chain":
                        env["RECS_CHAIN_HANDOFF"] = "1"
                    if mode == "off":
                        env["RECS_NO_HANDOFF"] = "1"
                    if mode in ("chain", "off"):
                        cmd = [args.binary, "chain"]
                        for i, (op, *opts) in enumerate(stages):
                            if i:
                                cmd.append("|")
                            cmd.extend(["recs-" + op, *opts])
                        commands = [cmd]
                    elif mode in ("pipe", "large", "socket", "perl"):
                        commands = []
                        for stage in stages:
                            prefix = [args.binary]
                            if mode == "perl":
                                prefix = ["perl"] + (["-COE"] if stage[0] == "fromcsv" else []) + ["perl/recs"]
                            commands.append(prefix + stage)
                    else:
                        raise ValueError(mode)
                    result = trial(commands, data, 1048576 if mode == "large" else -1, env)
                    kind = {"off": "chain", "large": "pipe", "socket": "pipe"}.get(mode, mode)
                    if hashes.setdefault(kind, result[-1]) != result[-1]:
                        raise ValueError(f"output changed for {name} {mode}")
                    writer.writerow([name, mode, rep, args.rows, data.stat().st_size, *result])
                    sys.stdout.flush()


if __name__ == "__main__":
    main()
