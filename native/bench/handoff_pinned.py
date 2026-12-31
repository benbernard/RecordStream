"""Measure pinned shell stages and one-process controls on Linux."""
import argparse
import csv
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time


def fixture(path, width, count):
    with path.open("wb") as f:
        for i in range(4096):
            record = {"id": i, "value": i % 128, "team": f"team-{i % 32}"}
            record.update({f"field{j:02}": f"value-{j}-{i % 128:03}" for j in range(width)})
            f.write(json.dumps(record, separators=(",", ":"), sort_keys=True).encode() + b"\n")
    block = path.read_bytes()
    with path.open("wb") as f:
        for _ in range(count // 4096):
            f.write(block)
        f.write(b"".join(block.splitlines(keepends=True)[: count % 4096]))


def trial(binary, mode, stages, src, cores, jobs, profile, instrument, socket_edges):
    env = {k: v for k, v in os.environ.items() if not k.startswith("RECS_")}
    env.update(HARNESS_ACTIVE="1", RECS_TRACE_HANDOFF="1")
    if not jobs:
        env["RAYON_NUM_THREADS"] = "1"
    ring_mode = mode in ("shared", "fused")
    if ring_mode and any(stage not in (["xform", '{{team}} = "checked"'],
                                       ["grep", "{{value}} > 0"]) for stage in stages):
        raise ValueError("ring benchmark requires the generated fixture and default operations")
    if ring_mode or mode == "auto":
        env["RECS_BENCH_RING"] = mode
    if mode in ("socket", "auto") or ring_mode:
        env["RECS_PIPE_HANDOFF"] = "1"
    if mode in ("chain", "borrowed-chain", "fused"):
        if mode == "borrowed-chain":
            env["RECS_CHAIN_HANDOFF"] = "1"
        command = ["chain"]
        for stage in stages:
            if len(command) > 1:
                command.append("|")
            command.extend(["recs-" + stage[0], *stage[1:]])
        stages = [command]
    with src.open("rb") as inp, tempfile.TemporaryFile() as out, tempfile.TemporaryDirectory() as tmp:
        edges = [os.pipe() for _ in stages[1:]]
        procs = [None] * len(stages)
        logs = [None] * len(stages)
        begin = time.perf_counter()
        # Give receivers a head start without stretching the protocol timeout.
        for i in reversed(range(len(stages))):
            stage = stages[i]
            cmd = ["taskset", "-c", cores[i], str(binary), stage[0], *(["-j", str(jobs)] if jobs else []), *stage[1:]]
            if profile:
                # perf needs CAP_PERFMON on hosts with perf_event_paranoid=4.
                # Run recs with the benchmark user's original credentials.
                stem = f"{profile}.{mode}.{i}"
                run = ["setpriv", f"--reuid={os.getuid()}", f"--regid={os.getgid()}",
                       "--init-groups", "env", *(f"{k}={v}" for k, v in env.items()
                                                if k.startswith("RECS_") or k == "HARNESS_ACTIVE"), *cmd]
                if instrument == "record":
                    cmd = ["sudo", "-n", "perf", "record", "-q", "-e", "cycles", "-F", "997",
                           "-g", "--call-graph", "dwarf,4096", "-o", stem + ".perf", "--", *run]
                else:
                    events = ("cycles,instructions,cache-references,cache-misses,context-switches,"
                              "syscalls:sys_enter_read,syscalls:sys_enter_write,"
                              "syscalls:sys_enter_recvfrom,syscalls:sys_enter_sendto,syscalls:sys_enter_poll")
                    cmd = ["sudo", "-n", "perf", "stat", "-x,", "-e", events,
                           "-o", stem + ".stat", "--", *run]
            log = Path(tmp, str(i))
            with log.open("wb") as err:
                procs[i] = subprocess.Popen(
                    cmd, stdin=edges[i - 1][0] if i else inp, stderr=err, env=env,
                    stdout=edges[i][1] if i < len(edges) else out)
            logs[i] = log
            if (mode in ("shared", "auto") or (profile and mode == "socket")) and i <= socket_edges and i:
                pipe = os.fstat(edges[i - 1][0])
                name = f"@recs-v1-{os.getuid()}-{pipe.st_dev}-{pipe.st_ino}-0"
                if ring_mode:
                    name = f"@recs-ring-{os.getuid()}-{pipe.st_dev}-{pipe.st_ino}"
                if mode == "auto":
                    name = f"@recs-auto-{os.getuid()}-{pipe.st_dev}-{pipe.st_ino}"
                deadline = time.monotonic() + 2
                while name not in Path("/proc/net/unix").read_text(errors="replace"):
                    if time.monotonic() >= deadline:
                        break
                    time.sleep(0.001)
        for edge in edges:
            for fd in edge:
                os.close(fd)
        usages = []
        for p in procs:
            _, status, usage = os.wait4(p.pid, 0)
            p.returncode = os.waitstatus_to_exitcode(status)
            usages.append([usage.ru_utime, usage.ru_stime, usage.ru_nvcsw, usage.ru_nivcsw])
        wall = time.perf_counter() - begin
        trace = "\n".join(log.read_text() for log in logs)
        if "parse_ns=" in trace or "alloc_calls=" in trace:
            print(trace, file=os.sys.stderr)
        if any(p.returncode for p in procs):
            raise RuntimeError(trace)
        if mode == "auto" and (trace.count("chain=waiting") != socket_edges or
                               trace.count("chain=leader") != 1):
            raise RuntimeError(f"partial chain: {trace}")
        if mode == "fused" and "ring=fused" not in trace:
            raise RuntimeError(f"missing fused control: {trace}")
        if mode == "shared" and trace.count("stdin=shared") != socket_edges:
            raise RuntimeError(f"shared fallback during negotiation: {trace}")
        if mode == "socket" and (trace.count("stdin=socket") != socket_edges or
                                 "reason=" in trace):
            raise RuntimeError(f"socket fallback during negotiation: {trace}")
        out.seek(0)
        return wall, *(sum(u[j] for u in usages) for j in range(4)), json.dumps(usages), hashlib.file_digest(out, "sha256").hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--rows", default="500000,5000000")
    parser.add_argument("--widths", default="0,20")
    parser.add_argument("--stages", default="3,6")
    parser.add_argument("--modes", default="pipe,socket,borrowed-chain,shared,fused")
    parser.add_argument("--jobs", type=int, default=1, help="0 uses RAYON_NUM_THREADS=1 on pre-j builds")
    parser.add_argument("--cores", help="One taskset CPU list per stage, separated by semicolons")
    parser.add_argument("--legacy", choices=["mixed", "csv"])
    parser.add_argument("--transform", default='{{team}} = "checked"')
    parser.add_argument("--profile")
    parser.add_argument("--instrument", choices=["stat", "record"], default="stat")
    args = parser.parse_args()
    cores = args.cores.split(";") if args.cores else list(map(str, sorted(os.sched_getaffinity(0))))
    stages = [["xform", args.transform]]
    stages += [["grep", "{{value}} > 0"]] + [stages[0]] * 4
    if args.legacy:
        from handoff import CASES
        from run import generate, SIZES
        stages = CASES[args.legacy]
        args.widths = "-1"
        args.stages = str(len(stages))
    writer = csv.writer(os.sys.stdout)
    writer.writerow(["rows", "extra_fields", "stages", "jobs", "rep", "mode",
                     "wall", "user", "sys", "voluntary", "involuntary", "stage_usage", "sha256"])
    with tempfile.TemporaryDirectory() as tmp:
        src = Path(tmp, "fixture")
        for count in map(int, args.rows.split(",")):
            for width in map(int, args.widths.split(",")):
                if args.legacy:
                    SIZES["sample"] = count
                    generate(src, "sample", args.legacy)
                else:
                    fixture(src, width, count)
                for length in map(int, args.stages.split(",")):
                    expected = None
                    for rep in range(args.runs):
                        modes = args.modes.split(",")
                        for mode in modes[::(-1 if rep % 2 else 1)]:
                            result = trial(args.binary.resolve(), mode, stages[:length],
                                           src, cores, args.jobs,
                                           f"{args.profile}-{count}-{width}-{length}" if args.profile else None,
                                           args.instrument,
                                           3 if args.legacy == "csv" else length - 1)
                            expected = expected or result[-1]
                            if expected != result[-1]:
                                raise RuntimeError(f"hash mismatch for {count=} {width=} {length=} {mode=}")
                            writer.writerow([count, width, length, args.jobs, rep, mode, *result])
                            os.sys.stdout.flush()


if __name__ == "__main__":
    main()
