#!/usr/bin/env python3
"""Write engine-labelled median timings from a completed matrix."""
from pathlib import Path
import csv
import shlex
import sys
from run import CASES, command

root=Path(sys.argv[1])

def load(name):
    with (root/name).open() as file:return list(csv.DictReader(file))

def table(*columns):
    print("| " + " | ".join(columns) + " |")
    print("|---|"+"---:|"*(len(columns)-1))

def row(*values):
    print("| " + " | ".join(str(x).replace("|",r"\|") for x in values) + " |")

def title(label):
    print(f"\n## {label}\n")

rows=load("measurements.csv")
engines=("perl","ts","rust")
print("""# End-to-end benchmark tables

The [measurements](measurements.csv) include the requested implementation, observed
engine, input bytes and records, trial count, median wall and CPU time, population
standard deviation, peak resident memory and records per second. Each measured
Rust process must report `recs-backend=rust` with no snippet worker.
See [method, workload definitions and limitations](../performance.md).
""")
title("CLI dispatch")
print("Medians in milliseconds, including output and exit. [Measurements](dispatch.csv).\n")
table("Invocation","Engine","Exit","Runs","Wall ms","SD ms","CPU ms","Peak KiB")
for r in load("dispatch.csv"):
    row("`recs"+("" if r["flag"]=="(bare)" else " "+r["flag"])+"`",
        *(r[k] for k in ("engine","exit","runs","median_ms","stdev_ms","cpu_ms","peak_KiB")))
title("Mixed startup")
print("Median wall time in milliseconds. Every measurement includes a fresh process.\n")
table("Operation","Engine","Empty","One record","Ten records")
for name in CASES:
    for engine in engines:
        tests={r["size"]:r for r in rows if r["case"]==name and r["requested"]==engine and r["corpus"]=="mixed"}
        assert all(tests[s]["engine"]==engine for s in ["empty","one","ten"])
        row(name,engine,*(tests[s]["wall_ms"] for s in ["empty","one","ten"]))

for corpus,size,label in [("mixed","1GB","1 GB mixed streams"),("mixed","10GB","10 GB mixed streams"),
                          ("mixed","array","64 MB JSON array"),("integer","1GB","1 GB wide integer control"),
                          ("integer","10GB","10 GB wide integer control")]:
    title(label)
    group=[r for r in rows if r["size"]==size and r["corpus"]==corpus]
    table("Operation","Engine","Seconds","SD s","Records/s","CPU s","Peak MiB","Time / Rust")
    for name in CASES:
        data={r["requested"]:r for r in group if r["case"]==name}
        if not data:continue
        for engine in engines:
            r=data.get(engine)
            if not r or not r["wall_ms"]:
                row(name,engine,"No result","—","—","—","—","—")
                continue
            ratio=float(r["wall_ms"])/float(data["rust"]["wall_ms"])
            row(name,r["engine"],f'{float(r["wall_ms"])/1000:.3f}',f'{float(r["stdev_ms"])/1000:.3f}',
                f'{int(r["records_s"]):,}',f'{float(r["cpu_ms"])/1000:.3f}',f'{float(r["peak_KiB"])/1024:.1f}',
                f"{ratio:.2f}×" if engine!="rust" else "1×")
    if size=="10GB" and corpus=="mixed":
        print("\nThe TS whole-file CSV read ran separately under a resident memory guard. "
              "See the [guarded trial](ts-csv.txt).")

title("Snippet overhead")
print("Successful validations select the same records. ENOBUFS means the TS interpreter "
      "response exceeded the spawnSync buffer during validation. No timing was recorded "
      "for those cells. [Measurements](snippets.csv).\n")
table("Predicate","Engine","Input records","Runs","Wall ms","SD ms","CPU ms","Peak KiB","Records/s","Status")
for r in load("snippets.csv"):
    row(*(r[k] for k in ("mode","engine","records","runs","median_ms","sd_ms","cpu_ms","peak_KiB","records_s","status")))
if (root/"arithmetic.csv").exists():
    title("Effect of removing history-dependent arithmetic")
    print("Interleaved builds on the same mixed input. [Measurements](arithmetic.csv).\n")
    table("Build","Case","Engine","Runs","Wall s","SD s","Records/s")
    for r in load("arithmetic.csv"):
        row(*(r[k] for k in ("build","case","engine","runs","seconds","sd_seconds","records_s")))
title("Command lines")
print("""The harness redirects generated input to stdin and stdout to the null device.
DB is a generated 16-row lookup file. The pipe connects two processes.
TS uses bare subcommand names for chain and multiplex, with an extra option
terminator before the multiplex subcommand. Perl fromcsv uses `perl -COE`
for UTF-8 on standard output and error.
""")
for name in CASES:
    cmds=command(name,"rust","DB")
    rendered=" | ".join(shlex.join(["recs",*c[1:]]) for c in cmds)
    print(f"* **{name}** `{rendered}`")
