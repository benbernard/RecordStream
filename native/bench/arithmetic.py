#!/usr/bin/env python3
"""Interleave two builds on the same decimal corpus to isolate arithmetic changes."""
import argparse
import csv
import os
from pathlib import Path
import random
import statistics
import sys
import tempfile
from run import BINS, measure, generate, CASES

def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("before",type=Path)
    parser.add_argument("after",type=Path)
    parser.add_argument("--cpus",default="0,1,2,3,4,5,6,7")
    parser.add_argument("--runs",type=int,default=7)
    parser.add_argument("--size",choices=["short","1GB"],default="1GB")
    args=parser.parse_args()
    os.sched_setaffinity(0,set(map(int,args.cpus.split(","))))
    rng=random.Random(763)
    writer=csv.writer(sys.stdout,lineterminator="\n")
    writer.writerow("build case engine size records runs seconds sd_seconds cpu_seconds peak_KiB records_s".split())
    with tempfile.TemporaryDirectory() as d:
        path=Path(d)/"input"
        records=generate(path,args.size,"json")
        for case in ["grep","xform","eval"]:
            trials={"before":[],"after":[]}
            for i in range(args.runs+1):
                names=list(trials)
                rng.shuffle(names)
                for name in names:
                    BINS["rust"]=[str(getattr(args,name).resolve())]
                    sample=measure([[*BINS["rust"],*CASES[case]]],path,False)
                    assert sample[-1]=="rust"
                    if i:trials[name].append(sample)
            for name,trial in trials.items():
                wall,cpu,rss,engine=zip(*trial)
                median=statistics.median(wall)
                writer.writerow([name,case,engine[0],args.size,records,args.runs,round(median,6),
                                 round(statistics.pstdev(wall),6),round(statistics.median(cpu),6),
                                 max(rss),round(records/median)])
                sys.stdout.flush()
if __name__=="__main__":
    main()
