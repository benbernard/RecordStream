# End-to-end benchmark tables

Medians in milliseconds. The [measurement CSV](measurements.csv) also gives wall-clock standard deviation, CPU time, peak KiB, record counts, rates and trial counts. See the [method and limitations](../performance.md).

## Startup

Every cell lists Perl / TS / native. Includes process launch and exit.

| Operation | Empty | One record | Ten records |
|---|---:|---:|---:|
| identity | 49.223 / 99.384 / 0.979 | 46.473 / 99.870 / 0.955 | 45.213 / 102.406 / 0.962 |
| grep | 44.325 / 100.281 / 0.985 | 43.201 / 105.218 / 0.971 | 45.673 / 102.011 / 0.952 |
| xform | 43.686 / 99.697 / 0.944 | 45.201 / 101.040 / 0.965 | 44.865 / 100.331 / 0.962 |
| eval | 44.336 / 99.725 / 0.971 | 45.219 / 100.590 / 0.989 | 45.019 / 101.526 / 0.967 |
| sort | 44.427 / 99.480 / 0.964 | 42.622 / 104.169 / 1.012 | 46.073 / 101.828 / 0.988 |
| collate | 53.247 / 102.457 / 0.965 | 55.178 / 101.314 / 1.090 | 55.148 / 100.204 / 1.045 |
| join | 44.535 / 101.891 / 1.062 | 46.923 / 100.286 / 0.990 | 46.737 / 101.397 / 1.080 |
| totable | 46.563 / 99.351 / 1.043 | 44.055 / 100.423 / 1.079 | 45.696 / 102.282 / 1.092 |
| tocsv | 49.077 / 104.844 / 0.926 | 48.289 / 102.707 / 0.969 | 50.934 / 101.792 / 0.988 |
| multiplex | 55.760 / 102.710 / 0.995 | 54.370 / 101.442 / 0.992 | 57.657 / 102.689 / 1.036 |
| chain | 45.925 / 102.127 / 0.919 | 49.350 / 100.501 / 0.952 | 46.607 / 101.133 / 0.952 |
| pipe | 49.943 / 104.672 / 1.061 | 48.752 / 104.395 / 1.141 | 48.854 / 106.813 / 1.139 |
| fromcsv | 50.097 / 101.646 / 0.906 | 47.640 / 101.857 / 0.992 | 49.595 / 100.017 / 0.990 |
| fromsplit | 43.205 / 101.262 / 0.905 | 46.360 / 98.667 / 0.972 | 45.342 / 99.042 / 0.977 |
| fromjsonarray | 42.359 / 100.032 / 0.977 | 47.387 / 100.250 / 1.002 | 42.660 / 101.972 / 1.020 |

## 100,000 short records

| Operation | Perl ms | TS ms | Native ms | Native records/s | vs Perl | vs TS |
|---|---:|---:|---:|---:|---:|---:|
| identity | 529.882 | 205.547 | 7.228 | 13,835,539 | 73.31× | 28.44× |
| grep | 514.331 | 211.959 | 6.705 | 14,914,074 | 76.71× | 31.61× |
| xform | 742.813 | 250.072 | 8.357 | 11,966,383 | 88.89× | 29.92× |
| eval | 460.642 | 235.700 | 9.964 | 10,036,599 | 46.23× | 23.66× |
| sort | 6,163.396 | 229.626 | 40.005 | 2,499,705 | 154.07× | 5.74× |
| collate | 1,141.379 | 176.391 | 52.325 | 1,911,136 | 21.81× | 3.37× |
| join | 712.462 | 231.341 | 23.264 | 4,298,402 | 30.63× | 9.94× |
| totable | 2,288.710 | 323.919 | 70.987 | 1,408,710 | 32.24× | 4.56× |
| tocsv | 863.709 | 221.919 | 18.024 | 5,548,083 | 47.92× | 12.31× |
| multiplex | 431.125 | 131.166 | 15.929 | 6,278,031 | 27.07× | 8.23× |
| chain | 749.311 | 206.545 | 13.773 | 7,260,665 | 54.40× | 15.00× |
| pipe | 538.303 | 226.248 | 20.067 | 4,983,377 | 26.83× | 11.27× |
| fromcsv | 898.407 | 225.304 | 11.097 | 9,011,335 | 80.96× | 20.30× |
| fromsplit | 976.077 | 218.706 | 10.408 | 9,607,539 | 93.78× | 21.01× |
| fromjsonarray | 405.546 | 202.397 | 27.741 | 3,604,747 | 14.62× | 7.30× |

## 64 MB JSON array

| Operation | Perl ms | TS ms | Native ms | Native records/s | vs Perl | vs TS |
|---|---:|---:|---:|---:|---:|---:|
| fromjsonarray | 413.843 | 301.132 | 54.789 | 565,805 | 7.55× | 5.50× |

## 1 GB streams

| Operation | Perl ms | TS ms | Native ms | Native records/s | vs Perl | vs TS |
|---|---:|---:|---:|---:|---:|---:|
| identity | 4,186.806 | 1,157.108 | 65.618 | 7,284,611 | 63.81× | 17.63× |
| grep | 3,558.592 | 954.776 | 57.522 | 8,309,813 | 61.86× | 16.60× |
| xform | 5,314.845 | 1,366.392 | 70.025 | 6,826,134 | 75.90× | 19.51× |
| eval | 2,680.949 | 995.136 | 52.163 | 9,163,530 | 51.40× | 19.08× |
| sort | 32,032.343 | 2,633.690 | 1,015.544 | 470,684 | 31.54× | 2.59× |
| collate | 6,100.534 | 805.928 | 204.062 | 2,342,423 | 29.90× | 3.95× |
| join | 5,096.863 | 1,267.247 | 537.361 | 889,533 | 9.48× | 2.36× |
| totable | 12,161.338 | 2,450.846 | 293.354 | 1,629,432 | 41.46× | 8.35× |
| tocsv | 6,615.530 | 1,257.545 | 610.334 | 783,178 | 10.84× | 2.06× |
| multiplex | 2,484.800 | 562.231 | 123.948 | 3,856,468 | 20.05× | 4.54× |
| chain | 4,844.353 | 1,077.537 | 145.559 | 3,283,884 | 33.28× | 7.40× |
| pipe | 3,800.369 | 1,332.854 | 389.498 | 1,227,221 | 9.76× | 3.42× |
| fromcsv | 9,321.515 | 2,650.770 | 630.792 | 770,460 | 14.78× | 4.20× |
| fromsplit | 6,481.319 | 1,107.925 | 586.085 | 829,232 | 11.06× | 1.89× |

## 10 GB streams

| Operation | Perl ms | TS ms | Native ms | Native records/s | vs Perl | vs TS |
|---|---:|---:|---:|---:|---:|---:|
| identity | 41,961.148 | 10,200.497 | 899.270 | 5,315,423 | 46.66× | 11.34× |
| grep | 35,186.086 | 8,582.889 | 721.769 | 6,622,614 | 48.75× | 11.89× |
| xform | 53,838.695 | 11,936.620 | 884.116 | 5,406,528 | 60.90× | 13.50× |
| eval | 26,900.549 | 9,052.967 | 565.242 | 8,456,551 | 47.59× | 16.02× |
| collate | 59,871.932 | 6,690.158 | 2,297.870 | 2,080,187 | 26.06× | 2.91× |
| fromcsv | 93,924.374 | — | 11,403.289 | 425,930 | 8.24× | — |
| fromsplit | 64,802.583 | 10,292.891 | 8,840.869 | 549,380 | 7.33× | 1.16× |

## Snippet overhead

Same predicate and checked output. [Raw results](snippets.csv).

| Executor | One record ms | 1,000 records ms | 1,000 records/s |
|---|---:|---:|---:|
| fast | 0.966 | 1.219 | 820416 |
| automatic | 0.913 | 1.132 | 883340 |
| legacy Perl | 53.058 | 54.876 | 18223 |
| JS | 101.276 | 107.634 | 9291 |
| Python SDK | 131.503 | 148.171 | 6749 |
| Perl SDK | 121.558 | 173.477 | 5764 |

## 10 GB grep under different storage conditions

Times in seconds. The cache column records the median fraction resident **before** timing. A warmup read does not guarantee residency. File results include a separate time through fsync. [All trials](storage.csv).

| Engine | Request | Sink | Cache | Wall s | Through fsync s | CPU s | Peak KiB |
|---|---:|---:|---:|---:|---:|---:|---:|
| read | warm | null | 43.6% | 2.9723 | — | 0.7384 | 24132 |
| read | cold | null | 0.0% | 2.902 | — | 0.6871 | 24132 |
| single | warm | null | 100.0% | 1.9012 | — | 1.9007 | 24132 |
| single | cold | null | 0.0% | 3.3214 | — | 2.4827 | 24132 |
| rust | warm | null | 100.0% | 0.7275 | — | 3.5293 | 24132 |
| rust | warm | file | 100.0% | 1.9306 | 5.1998 | 5.3553 | 24132 |
| rust | cold | null | 0.0% | 2.9392 | — | 6.5885 | 24132 |
| rust | cold | file | 0.0% | 4.9329 | 7.6329 | 8.1382 | 24132 |
| ts | warm | null | 100.0% | 8.7129 | — | 9.8134 | 135620 |
| ts | warm | file | 100.0% | 13.363 | 16.0509 | 14.513 | 135460 |
| ts | cold | null | 0.0% | 9.2094 | — | 10.2991 | 133520 |
| ts | cold | file | 0.0% | 14.5215 | 17.3329 | 15.2272 | 135872 |
| perl | warm | null | 100.0% | 36.786 | — | 36.771 | 24132 |
| perl | warm | file | 100.0% | 41.5255 | 41.9397 | 41.4023 | 24132 |
| perl | cold | null | 0.0% | 38.8416 | — | 38.624 | 24132 |
| perl | cold | file | 0.0% | 44.0591 | 44.9997 | 42.6096 | 24132 |

## Command lines

The harness feeds stdin from the generated file and discards stdout. DB is a generated 16-row lookup file. The pipe connects two processes. TS uses bare subcommand names for chain and multiplex, with an extra option terminator before the multiplex subcommand.

* **identity** `recs grep 1`
* **grep** `recs grep '{{value}} > 49'`
* **xform** `recs xform '{{n}} = {{value}} + 1'`
* **eval** `recs eval '{{value}} * 2'`
* **sort** `recs sort -k value=n`
* **collate** `recs collate -k team -a count -a sum,value -a max,value`
* **join** `recs join team team DB`
* **totable** `recs totable -k id,team,value`
* **tocsv** `recs tocsv -k id,team,value,text`
* **multiplex** `recs multiplex -n 1000 recs-collate -a count`
* **chain** `recs chain recs-grep '{{value}} > 49' '|' recs-xform '{{n}} = {{value}} + 1'`
* **pipe** `recs grep '{{value}} > 49' | recs xform '{{n}} = {{value}} + 1'`
* **fromcsv** `recs fromcsv -k id,team,value,text`
* **fromsplit** `recs fromsplit -k id,team,value,text`
* **fromjsonarray** `recs fromjsonarray`
