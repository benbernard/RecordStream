#!/usr/bin/env python3
"""Format run.py, storage.py and snippets.py CSV output as Markdown tables."""
from pathlib import Path
import csv
import shlex
from statistics import median
import sys

from run import CASES, command

root = Path(sys.argv[1])


def load(name):
    with (root / name).open() as f:
        return list(csv.DictReader(f))


engines = ("perl","ts","rust")
rows = {(r["size"],r["case"],r["engine"]): r for r in load("measurements.csv")}


def triple(size, name):
    return [float(rows[size,name,k]["wall_ms"]) if (size,name,k) in rows else None for k in engines]


def display(x):
    return f"{x:,.3f}" if x is not None else "—"


def table(headers):
    print("| " + " | ".join(headers) + " |")
    print("|---|" + "---:|"*(len(headers)-1))


def output(*cells):
    print("| " + " | ".join(map(str,cells)) + " |")


print("# End-to-end benchmark tables\n")
print("Medians in milliseconds. The [measurement CSV](measurements.csv) also gives wall-clock "
      "standard deviation, CPU time, peak KiB, record counts, rates and trial counts. "
      "See the [method and limitations](../performance.md).\n")
print("## CLI dispatch\n")
print("Median launch times including output to temporary files. Bare Perl and Rust return usage "
      "on stderr and status 2. Bare TS prints its command list and returns 0. "
      "[Raw trials summary](dispatch.csv).\n")
table(["Invocation","Perl ms","TS ms","Rust ms"])
dispatch = load("dispatch.csv")
for flag in dict.fromkeys(r["flag"] for r in dispatch):
    output("`recs`" if flag == "(bare)" else f"`recs {flag}`",
           *(r["median_ms"] for r in dispatch if r["flag"] == flag))
print("\n## Startup\n")
print("Every cell lists Perl / TS / native. Includes process launch and exit.\n")
table(["Operation","Empty","One record","Ten records"])
for case in CASES:
    output(case, *(" / ".join(map(display,triple(size,case))) for size in ("empty","one","ten")))
for size, title in [("short","100,000 short records"),("array","64 MB JSON array"),
                    ("1GB","1 GB streams"),("10GB","10 GB streams")]:
    print("\n## "+title+"\n")
    table(["Operation","Perl ms","TS ms","Native ms","Native records/s","vs Perl","vs TS"])
    for case in CASES:
        p,t,r = triple(size,case)
        if r is None:
            continue
        rate = int(rows[size,case,"rust"]["records_s"])
        output(case, display(p),display(t),display(r),f"{rate:,}",
               *(f"{x/r:.2f}×" if x else "—" for x in (p,t)))
print("\n## Snippet overhead\n")
print("Same predicate and checked output. [Raw results](snippets.csv).\n")
table(["Executor","One record ms","1,000 records ms","1,000 records/s"])
snippets = load("snippets.csv")
for one, many in zip(snippets[:len(snippets)//2],snippets[len(snippets)//2:]):
    assert one["mode"] == many["mode"]
    output(one["mode"],one["median_ms"],many["median_ms"],many["records_s"])
print("\n## 10 GB grep under different storage conditions\n")
print("Times in seconds. The cache column records the median fraction resident **before** timing. "
      "A warmup read does not guarantee residency. File results include a separate time through "
      "fsync. [All trials](storage.csv).\n")
storage = load("storage.csv")
table(["Engine","Request","Sink","Cache","Wall s","Through fsync s","CPU s","Peak KiB"])
for key in dict.fromkeys((r["engine"],r["cache"],r["sink"]) for r in storage):
    group = [r for r in storage if (r["engine"],r["cache"],r["sink"]) == key]
    def med(col):
        return median(float(r[col]) for r in group)
    output(*key,f"{med('resident_fraction'):.1%}",med("wall_s"),
           med("durable_s") if key[2]=="file" else "—",med("cpu_s"),max(int(r["peak_KiB"]) for r in group))
print("\n## Command lines\n")
print("The harness feeds stdin from the generated file and discards stdout. DB is a generated "
      "16-row lookup file. The pipe connects two processes. TS uses bare subcommand names "
      "for chain and multiplex, with an extra option terminator before the multiplex subcommand.\n")
for name in CASES:
    cmds = command(name, "rust", "DB")
    rendered = " | ".join(shlex.join(["recs", *c[1:]]) for c in cmds)
    print(f"* **{name}** `{rendered}`")
