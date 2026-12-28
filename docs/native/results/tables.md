# End-to-end benchmark tables

Medians in milliseconds. The [measurement CSV](measurements.csv) also gives wall-clock standard deviation, CPU time, peak KiB, record counts, rates and trial counts. See the [method and limitations](../performance.md).

## CLI dispatch

Median launch times including output to temporary files. Bare Perl and Rust return usage on stderr and status 2. Bare TS prints its command list and returns 0. [Raw trials summary](dispatch.csv).

| Invocation | Perl ms | TS ms | Rust ms |
|---|---:|---:|---:|
| `recs` | 44.273 | 100.764 | 0.962 |
| `recs --help` | 44.639 | 100.433 | 0.957 |
| `recs --version` | 45.067 | 104.253 | 1.043 |
| `recs -l` | 61.033 | 120.578 | 1.047 |

## Startup

Every cell lists Perl / TS / native. Includes process launch and exit.

| Operation | Empty | One record | Ten records |
|---|---:|---:|---:|
| identity | 49.223 / 99.384 / 1.025 | 46.473 / 99.870 / 0.981 | 45.213 / 102.406 / 0.969 |
| grep | 44.325 / 100.281 / 1.000 | 43.201 / 105.218 / 0.963 | 45.673 / 102.011 / 1.033 |
| xform | 43.686 / 99.697 / 1.020 | 45.201 / 101.040 / 1.050 | 44.865 / 100.331 / 0.979 |
| eval | 44.336 / 99.725 / 0.969 | 45.219 / 100.590 / 0.987 | 45.019 / 101.526 / 1.038 |
| sort | 44.427 / 99.480 / 1.013 | 42.622 / 104.169 / 0.975 | 46.073 / 101.828 / 0.982 |
| collate | 53.247 / 102.457 / 1.049 | 55.178 / 101.314 / 1.007 | 55.148 / 100.204 / 1.012 |
| join | 44.535 / 101.891 / 1.040 | 46.923 / 100.286 / 1.028 | 46.737 / 101.397 / 1.084 |
| totable | 46.563 / 99.351 / 1.005 | 44.055 / 100.423 / 1.092 | 45.696 / 102.282 / 1.113 |
| tocsv | 49.077 / 104.844 / 1.032 | 48.289 / 102.707 / 1.045 | 50.934 / 101.792 / 0.999 |
| multiplex | 55.760 / 102.710 / 0.988 | 54.370 / 101.442 / 1.022 | 57.657 / 102.689 / 1.022 |
| chain | 45.925 / 102.127 / 1.010 | 49.350 / 100.501 / 0.954 | 46.607 / 101.133 / 1.026 |
| pipe | 49.943 / 104.672 / 1.182 | 48.752 / 104.395 / 1.197 | 48.854 / 106.813 / 1.187 |
| fromcsv | 50.097 / 101.646 / 1.028 | 47.640 / 101.857 / 1.020 | 49.595 / 100.017 / 1.025 |
| fromsplit | 43.205 / 101.262 / 1.014 | 46.360 / 98.667 / 0.973 | 45.342 / 99.042 / 0.946 |
| fromjsonarray | 42.359 / 100.032 / 1.057 | 47.387 / 100.250 / 1.038 | 42.660 / 101.972 / 1.061 |

## 100,000 short records

| Operation | Perl ms | TS ms | Native ms | Native records/s | vs Perl | vs TS |
|---|---:|---:|---:|---:|---:|---:|
| identity | 529.882 | 205.547 | 7.577 | 13,197,032 | 69.93× | 27.13× |
| grep | 514.331 | 211.959 | 6.731 | 14,856,039 | 76.41× | 31.49× |
| xform | 742.813 | 250.072 | 8.183 | 12,219,896 | 90.78× | 30.56× |
| eval | 460.642 | 235.700 | 6.278 | 15,927,765 | 73.37× | 37.54× |
| sort | 6,163.396 | 229.626 | 35.366 | 2,827,610 | 174.27× | 6.49× |
| collate | 1,141.379 | 176.391 | 48.869 | 2,046,306 | 23.36× | 3.61× |
| join | 712.462 | 231.341 | 21.155 | 4,727,085 | 33.68× | 10.94× |
| totable | 2,288.710 | 323.919 | 62.660 | 1,595,903 | 36.53× | 5.17× |
| tocsv | 863.709 | 221.919 | 16.937 | 5,904,360 | 51.00× | 13.10× |
| multiplex | 431.125 | 131.166 | 14.389 | 6,949,742 | 29.96× | 9.12× |
| chain | 749.311 | 206.545 | 14.521 | 6,886,747 | 51.60× | 14.22× |
| pipe | 538.303 | 226.248 | 21.542 | 4,642,042 | 24.99× | 10.50× |
| fromcsv | 898.407 | 225.304 | 7.550 | 13,244,649 | 118.99× | 29.84× |
| fromsplit | 976.077 | 218.706 | 7.063 | 14,159,050 | 138.20× | 30.97× |
| fromjsonarray | 405.546 | 202.397 | 32.092 | 3,116,058 | 12.64× | 6.31× |

## 64 MB JSON array

| Operation | Perl ms | TS ms | Native ms | Native records/s | vs Perl | vs TS |
|---|---:|---:|---:|---:|---:|---:|
| fromjsonarray | 413.843 | 301.132 | 55.142 | 562,184 | 7.51× | 5.46× |

## 1 GB streams

| Operation | Perl ms | TS ms | Native ms | Native records/s | vs Perl | vs TS |
|---|---:|---:|---:|---:|---:|---:|
| identity | 4,186.806 | 1,157.108 | 72.408 | 6,601,444 | 57.82× | 15.98× |
| grep | 3,558.592 | 954.776 | 60.458 | 7,906,295 | 58.86× | 15.79× |
| xform | 5,314.845 | 1,366.392 | 70.247 | 6,804,515 | 75.66× | 19.45× |
| eval | 2,680.949 | 995.136 | 52.774 | 9,057,420 | 50.80× | 18.86× |
| sort | 32,032.343 | 2,633.690 | 1,021.203 | 468,075 | 31.37× | 2.58× |
| collate | 6,100.534 | 805.928 | 206.587 | 2,313,798 | 29.53× | 3.90× |
| join | 5,096.863 | 1,267.247 | 539.669 | 885,728 | 9.44× | 2.35× |
| totable | 12,161.338 | 2,450.846 | 279.983 | 1,707,249 | 43.44× | 8.75× |
| tocsv | 6,615.530 | 1,257.545 | 587.760 | 813,257 | 11.26× | 2.14× |
| multiplex | 2,484.800 | 562.231 | 111.515 | 4,286,435 | 22.28× | 5.04× |
| chain | 4,844.353 | 1,077.537 | 115.881 | 4,124,925 | 41.80× | 9.30× |
| pipe | 3,800.369 | 1,332.854 | 391.449 | 1,221,103 | 9.71× | 3.40× |
| fromcsv | 9,321.515 | 2,650.770 | 66.615 | 7,295,638 | 139.93× | 39.79× |
| fromsplit | 6,481.319 | 1,107.925 | 61.130 | 7,950,302 | 106.03× | 18.12× |

## 10 GB streams

| Operation | Perl ms | TS ms | Native ms | Native records/s | vs Perl | vs TS |
|---|---:|---:|---:|---:|---:|---:|
| identity | 41,961.148 | 10,200.497 | 621.238 | 7,694,312 | 67.54× | 16.42× |
| grep | 35,186.086 | 8,582.889 | 605.913 | 7,888,917 | 58.07× | 14.17× |
| xform | 53,838.695 | 11,936.620 | 667.702 | 7,158,878 | 80.63× | 17.88× |
| eval | 26,900.549 | 9,052.967 | 625.971 | 7,636,141 | 42.97× | 14.46× |
| collate | 59,871.932 | 6,690.158 | 2,034.096 | 2,349,938 | 29.43× | 3.29× |
| fromcsv | 93,924.374 | — | 725.354 | 6,696,042 | 129.49× | — |
| fromsplit | 64,802.583 | 10,292.891 | 518.139 | 9,373,933 | 125.07× | 19.87× |

## Snippet overhead

Same predicate and checked output. [Raw results](snippets.csv).

| Executor | One record ms | 1,000 records ms | 1,000 records/s |
|---|---:|---:|---:|
| fast | 0.986 | 1.176 | 850462 |
| automatic | 0.97 | 1.182 | 845871 |
| legacy Perl | 51.039 | 51.921 | 19260 |
| JS | 104.436 | 105.519 | 9477 |
| Python SDK | 132.769 | 149.895 | 6671 |
| Perl SDK | 119.932 | 171.817 | 5820 |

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
