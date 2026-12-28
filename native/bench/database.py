#!/usr/bin/env python3
"""Compare identical source builds with and without the optional server drivers."""
import argparse
import csv
import os
from pathlib import Path
import random
import statistics
import sys
import tempfile
from run import BINS, measure

parser = argparse.ArgumentParser()
parser.add_argument('without',type=Path)
parser.add_argument('with_drivers',type=Path)
parser.add_argument('--cpu',type=int)
parser.add_argument('--runs',type=int,default=51)
args=parser.parse_args()
os.sched_setaffinity(0,{args.cpu if args.cpu is not None else min(os.sched_getaffinity(0))})
writer=csv.writer(sys.stdout,lineterminator='\n')
writer.writerow('profile bytes case engine runs median_ms stdev_ms median_cpu_ms peak_KiB'.split())
builds={'sqlite+mongo':args.without,'all':args.with_drivers}
rng=random.Random(142)
with tempfile.TemporaryDirectory() as d:
    data=Path(d)/'sample'
    for case,blob in [('empty',b''),('one',b'{"value":1.25,"name":"test"}\n')]:
        data.write_bytes(blob)
        stats={k:[] for k in builds}
        for i in range(args.runs+1):
            order=list(builds)
            rng.shuffle(order)
            for profile in order:
                BINS['rust']=[str(builds[profile].resolve())]
                sample=measure([[*BINS['rust'],'grep','1']],data,not blob)
                assert sample[3]=='rust'
                if i:
                    stats[profile].append(sample)
        for profile,samples in stats.items():
            wall,cpu,rss,engine=zip(*samples)
            writer.writerow([profile,builds[profile].stat().st_size,case,engine[0],args.runs,
                             round(statistics.median(wall)*1000,3),round(statistics.pstdev(wall)*1000,3),
                             round(statistics.median(cpu)*1000,3),max(rss)])
