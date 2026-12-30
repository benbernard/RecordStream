"""Collect complete measurements while rejecting duplicate or mislabeled rows."""
import csv
from pathlib import Path
import sys
from run import CASES,STREAM

def main():
    folder=Path(sys.argv[1])
    rows={}
    sources=[*folder.glob("perl-*.csv"),*(folder/f"{name}.csv" for name in ("native","startup","typescript","control"))]
    for path in sources:
        with path.open() as file:
            for row in csv.DictReader(file):
                key=tuple(row[k] for k in ("corpus","size","case","requested"))
                if key in rows:raise ValueError(f"duplicate {key}")
                if row["requested"]!=row["engine"]:raise ValueError(f"handoff in {key}")
                if row["wall_ms"] and int(row["runs"])<3:raise ValueError(f"insufficient repeats {key}")
                rows[key]=row
    expected=set()
    for size in ["empty","one","ten","array","1GB","10GB"]:
        for case in CASES:
            if size=="10GB" and case not in STREAM:continue
            if size=="1GB" and case=="fromjsonarray":continue
            if size=="array" and case!="fromjsonarray":continue
            for impl in ["perl","ts","rust"]:
                if size=="10GB" and case=="fromcsv" and impl=="ts":continue # csv_limit.py
                expected.add(("mixed",size,case,impl))
                if size in ("1GB","10GB") and case in ("identity","grep","xform","eval"):
                    expected.add(("integer",size,case,impl))
    if set(rows)!=expected:raise ValueError((expected-rows.keys(),rows.keys()-expected))
    writer=csv.DictWriter(sys.stdout,fieldnames=next(iter(rows.values())).keys(),lineterminator="\n")
    writer.writeheader()
    for key in sorted(rows):writer.writerow(rows[key])
if __name__=="__main__":main()
