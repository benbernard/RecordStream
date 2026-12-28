# End-to-end benchmark tables

The [measurements](measurements.csv) include the requested implementation, observed
engine, input bytes and records, trial count, median wall and CPU time, population
standard deviation, peak resident memory and records per second. Each measured
Rust process must report `recs-backend=rust` with no snippet worker.
See [method, workload definitions and limitations](../performance.md).


## CLI dispatch

Medians in milliseconds, including output and exit. [Measurements](dispatch.csv).

| Invocation | Engine | Exit | Runs | Wall ms | SD ms | CPU ms | Peak KiB |
|---|---:|---:|---:|---:|---:|---:|---:|
| `recs` | perl | 2 | 21 | 44.957 | 2.149 | 44.79 | 22960 |
| `recs` | ts | 0 | 21 | 100.885 | 3.359 | 105.602 | 54496 |
| `recs` | rust | 2 | 21 | 1.976 | 0.124 | 1.908 | 17796 |
| `recs --help` | perl | 0 | 21 | 44.42 | 1.672 | 44.249 | 23076 |
| `recs --help` | ts | 0 | 21 | 101.559 | 5.259 | 106.207 | 54496 |
| `recs --help` | rust | 0 | 21 | 1.936 | 0.093 | 1.858 | 17924 |
| `recs --version` | perl | 0 | 21 | 45.08 | 3.713 | 44.897 | 23088 |
| `recs --version` | ts | 0 | 21 | 99.264 | 2.478 | 103.785 | 54004 |
| `recs --version` | rust | 0 | 21 | 2.074 | 0.127 | 2.0 | 18180 |
| `recs -l` | perl | 0 | 21 | 47.443 | 2.751 | 47.28 | 22980 |
| `recs -l` | ts | 0 | 21 | 103.35 | 3.644 | 107.916 | 54560 |
| `recs -l` | rust | 0 | 21 | 2.009 | 0.113 | 1.936 | 18180 |

## Mixed startup

Median wall time in milliseconds. Every measurement includes a fresh process.

| Operation | Engine | Empty | One record | Ten records |
|---|---:|---:|---:|---:|
| identity | perl | 44.459 | 52.445 | 47.089 |
| identity | ts | 101.895 | 112.831 | 112.112 |
| identity | rust | 2.102 | 2.085 | 3.564 |
| grep | perl | 45.344 | 47.58 | 51.871 |
| grep | ts | 107.624 | 109.868 | 112.621 |
| grep | rust | 2.207 | 2.228 | 2.144 |
| xform | perl | 44.826 | 55.438 | 49.742 |
| xform | ts | 101.798 | 112.261 | 108.267 |
| xform | rust | 2.132 | 2.163 | 2.139 |
| eval | perl | 47.621 | 46.465 | 46.297 |
| eval | ts | 100.462 | 109.641 | 103.367 |
| eval | rust | 2.133 | 2.178 | 2.292 |
| sort | perl | 43.443 | 45.87 | 46.034 |
| sort | ts | 101.945 | 104.05 | 101.62 |
| sort | rust | 2.109 | 2.272 | 2.201 |
| collate | perl | 55.389 | 60.645 | 55.946 |
| collate | ts | 100.896 | 107.147 | 108.815 |
| collate | rust | 2.22 | 2.371 | 2.148 |
| join | perl | 47.552 | 48.21 | 44.267 |
| join | ts | 101.429 | 117.442 | 101.315 |
| join | rust | 2.129 | 2.319 | 2.253 |
| totable | perl | 45.342 | 58.286 | 49.149 |
| totable | ts | 100.846 | 122.678 | 102.143 |
| totable | rust | 2.149 | 2.71 | 2.203 |
| tocsv | perl | 49.039 | 55.05 | 50.931 |
| tocsv | ts | 101.814 | 109.697 | 105.92 |
| tocsv | rust | 2.188 | 2.44 | 2.226 |
| multiplex | perl | 56.407 | 64.367 | 56.629 |
| multiplex | ts | 101.197 | 116.23 | 105.138 |
| multiplex | rust | 2.237 | 2.938 | 2.217 |
| chain | perl | 46.807 | 52.474 | 46.731 |
| chain | ts | 101.937 | 119.669 | 102.542 |
| chain | rust | 2.175 | 2.111 | 2.19 |
| pipe | perl | 51.374 | 52.719 | 51.542 |
| pipe | ts | 112.304 | 116.695 | 106.84 |
| pipe | rust | 2.31 | 2.36 | 2.448 |
| fromcsv | perl | 50.246 | 54.361 | 50.076 |
| fromcsv | ts | 106.667 | 106.094 | 102.123 |
| fromcsv | rust | 2.028 | 2.209 | 2.188 |
| fromsplit | perl | 46.881 | 45.888 | 46.341 |
| fromsplit | ts | 105.05 | 100.338 | 108.182 |
| fromsplit | rust | 2.183 | 2.181 | 2.107 |
| fromjsonarray | perl | 45.065 | 49.739 | 44.196 |
| fromjsonarray | ts | 101.672 | 101.714 | 101.249 |
| fromjsonarray | rust | 2.098 | 2.136 | 2.186 |

## 1 GB mixed streams

| Operation | Engine | Seconds | SD s | Records/s | CPU s | Peak MiB | Time / Rust |
|---|---:|---:|---:|---:|---:|---:|---:|
| identity | perl | 34.581 | 0.368 | 114,537 | 34.575 | 22.4 | 29.98× |
| identity | ts | 9.888 | 0.176 | 400,562 | 10.234 | 129.6 | 8.57× |
| identity | rust | 1.153 | 0.146 | 3,433,862 | 7.299 | 32.4 | 1× |
| grep | perl | 32.435 | 0.195 | 122,116 | 32.423 | 22.5 | 34.17× |
| grep | ts | 8.317 | 0.121 | 476,237 | 8.728 | 141.0 | 8.76× |
| grep | rust | 0.949 | 0.112 | 4,172,969 | 6.642 | 27.8 | 1× |
| xform | perl | 49.242 | 0.865 | 80,436 | 49.236 | 22.4 | 35.74× |
| xform | ts | 12.616 | 0.188 | 313,954 | 13.141 | 133.9 | 9.16× |
| xform | rust | 1.378 | 0.044 | 2,875,164 | 9.200 | 34.0 | 1× |
| eval | perl | 25.769 | 0.209 | 153,705 | 25.762 | 22.2 | 25.71× |
| eval | ts | 8.420 | 0.120 | 470,427 | 8.823 | 136.7 | 8.40× |
| eval | rust | 1.002 | 0.029 | 3,951,485 | 6.332 | 27.8 | 1× |
| sort | perl | 409.693 | 0.798 | 9,668 | 409.576 | 8761.9 | 45.35× |
| sort | ts | 15.781 | 0.276 | 250,989 | 17.619 | 5352.0 | 1.75× |
| sort | rust | 9.034 | 0.097 | 438,444 | 9.289 | 81.5 | 1× |
| collate | perl | 59.312 | 1.036 | 66,780 | 59.309 | 27.5 | 15.57× |
| collate | ts | 6.100 | 0.086 | 649,299 | 6.572 | 143.1 | 1.60× |
| collate | rust | 3.809 | 0.173 | 1,039,856 | 8.981 | 52.1 | 1× |
| join | perl | 49.963 | 1.826 | 79,276 | 49.960 | 22.5 | 25.53× |
| join | ts | 11.688 | 0.093 | 338,877 | 12.111 | 130.1 | 5.97× |
| join | rust | 1.957 | 0.030 | 2,023,969 | 12.063 | 27.8 | 1× |
| totable | perl | 115.746 | 1.190 | 34,220 | 115.737 | 5481.8 | 26.43× |
| totable | ts | 14.069 | 0.119 | 281,525 | 17.600 | 7179.8 | 3.21× |
| totable | rust | 4.380 | 0.046 | 904,303 | 8.124 | 62.2 | 1× |
| tocsv | perl | 47.502 | 1.276 | 83,383 | 47.498 | 22.6 | 41.70× |
| tocsv | ts | 10.029 | 0.046 | 394,932 | 10.394 | 131.1 | 8.80× |
| tocsv | rust | 1.139 | 0.060 | 3,476,983 | 6.764 | 27.8 | 1× |
| multiplex | perl | 21.809 | 0.151 | 181,612 | 21.808 | 22.4 | 7.78× |
| multiplex | ts | 3.903 | 0.058 | 1,014,884 | 4.222 | 138.4 | 1.39× |
| multiplex | rust | 2.803 | 0.136 | 1,412,825 | 7.941 | 50.4 | 1× |
| chain | perl | 45.067 | 0.585 | 87,888 | 45.063 | 22.6 | 36.59× |
| chain | ts | 9.741 | 0.093 | 406,617 | 10.255 | 141.1 | 7.91× |
| chain | rust | 1.232 | 0.122 | 3,215,486 | 7.427 | 27.8 | 1× |
| pipe | perl | 32.604 | 0.368 | 121,483 | 61.630 | 22.6 | 5.76× |
| pipe | ts | 9.156 | 0.063 | 432,574 | 18.245 | 143.3 | 1.62× |
| pipe | rust | 5.659 | 0.052 | 699,881 | 11.681 | 27.8 | 1× |
| fromcsv | perl | 131.008 | 2.306 | 92,357 | 128.854 | 22.6 | 464.86× |
| fromcsv | ts | 20.480 | 0.037 | 590,791 | 23.700 | 13023.3 | 72.67× |
| fromcsv | rust | 0.282 | 0.006 | 42,933,016 | 1.887 | 40.4 | 1× |
| fromsplit | perl | 130.536 | 4.001 | 92,692 | 130.519 | 22.4 | 419.94× |
| fromsplit | ts | 19.523 | 0.097 | 619,762 | 20.006 | 139.3 | 62.81× |
| fromsplit | rust | 0.311 | 0.059 | 38,924,756 | 1.748 | 45.1 | 1× |

## 10 GB mixed streams

| Operation | Engine | Seconds | SD s | Records/s | CPU s | Peak MiB | Time / Rust |
|---|---:|---:|---:|---:|---:|---:|---:|
| identity | perl | 350.909 | 14.533 | 112,768 | 350.848 | 22.4 | 23.79× |
| identity | ts | 102.842 | 0.741 | 384,779 | 104.561 | 133.1 | 6.97× |
| identity | rust | 14.750 | 0.553 | 2,682,856 | 81.781 | 32.3 | 1× |
| grep | perl | 317.267 | 5.888 | 124,726 | 316.717 | 22.5 | 31.56× |
| grep | ts | 85.177 | 2.757 | 464,580 | 88.241 | 143.0 | 8.47× |
| grep | rust | 10.054 | 0.845 | 3,936,036 | 67.009 | 28.3 | 1× |
| xform | perl | 475.611 | 7.601 | 83,201 | 474.635 | 27.7 | 34.28× |
| xform | ts | 123.631 | 2.686 | 320,078 | 127.776 | 146.7 | 8.91× |
| xform | rust | 13.873 | 0.318 | 2,852,338 | 92.877 | 33.9 | 1× |
| eval | perl | 253.939 | 18.144 | 155,830 | 253.926 | 22.4 | 26.69× |
| eval | ts | 85.581 | 2.299 | 462,384 | 89.074 | 136.8 | 9.00× |
| eval | rust | 9.513 | 0.086 | 4,159,725 | 63.868 | 28.3 | 1× |
| collate | perl | 584.318 | 26.451 | 67,722 | 584.294 | 27.5 | 15.58× |
| collate | ts | 54.599 | 0.246 | 724,759 | 59.047 | 143.4 | 1.46× |
| collate | rust | 37.499 | 0.870 | 1,055,275 | 87.201 | 53.6 | 1× |
| fromcsv | perl | 1346.238 | 78.586 | 89,856 | 1340.993 | 22.5 | 558.19× |
| fromcsv | ts | No result | — | — | — | — | — |
| fromcsv | rust | 2.412 | 0.073 | 50,156,876 | 16.240 | 48.0 | 1× |
| fromsplit | perl | 1361.618 | 35.086 | 88,841 | 1359.284 | 22.4 | 524.35× |
| fromsplit | ts | 182.642 | 1.036 | 662,318 | 187.324 | 146.8 | 70.33× |
| fromsplit | rust | 2.597 | 0.098 | 46,583,843 | 16.324 | 49.2 | 1× |

The TS whole-file CSV read ran separately under a resident memory guard. See the [guarded trial](ts-csv.txt).

## 64 MB JSON array

| Operation | Engine | Seconds | SD s | Records/s | CPU s | Peak MiB | Time / Rust |
|---|---:|---:|---:|---:|---:|---:|---:|
| fromjsonarray | perl | 2.230 | 0.020 | 113,874 | 2.230 | 572.4 | 4.52× |
| fromjsonarray | ts | 0.757 | 0.029 | 335,276 | 0.861 | 564.5 | 1.54× |
| fromjsonarray | rust | 0.493 | 0.005 | 515,099 | 0.493 | 30.9 | 1× |

## 1 GB wide integer control

| Operation | Engine | Seconds | SD s | Records/s | CPU s | Peak MiB | Time / Rust |
|---|---:|---:|---:|---:|---:|---:|---:|
| identity | perl | 4.135 | 0.016 | 115,602 | 4.129 | 23.8 | 63.43× |
| identity | ts | 1.253 | 0.052 | 381,625 | 1.450 | 123.4 | 19.22× |
| identity | rust | 0.065 | 0.002 | 7,333,056 | 0.440 | 34.6 | 1× |
| grep | perl | 3.577 | 0.021 | 133,641 | 3.576 | 23.8 | 61.90× |
| grep | ts | 0.979 | 0.067 | 488,225 | 1.178 | 131.9 | 16.94× |
| grep | rust | 0.058 | 0.003 | 8,271,926 | 0.411 | 25.1 | 1× |
| xform | perl | 5.385 | 0.057 | 88,773 | 5.381 | 23.8 | 70.40× |
| xform | ts | 1.396 | 0.016 | 342,339 | 1.657 | 130.1 | 18.26× |
| xform | rust | 0.076 | 0.001 | 6,249,627 | 0.518 | 33.0 | 1× |
| eval | perl | 2.711 | 0.037 | 176,336 | 2.710 | 23.8 | 49.10× |
| eval | ts | 1.102 | 0.023 | 433,741 | 1.295 | 139.1 | 19.96× |
| eval | rust | 0.055 | 0.001 | 8,658,628 | 0.404 | 24.0 | 1× |

## 10 GB wide integer control

| Operation | Engine | Seconds | SD s | Records/s | CPU s | Peak MiB | Time / Rust |
|---|---:|---:|---:|---:|---:|---:|---:|
| identity | perl | 41.609 | 1.480 | 114,880 | 41.594 | 24.0 | 57.41× |
| identity | ts | 10.718 | 0.540 | 445,998 | 12.352 | 126.5 | 14.79× |
| identity | rust | 0.725 | 1.979 | 6,595,803 | 4.991 | 36.8 | 1× |
| grep | perl | 35.464 | 0.765 | 134,786 | 35.449 | 24.0 | 63.96× |
| grep | ts | 8.894 | 0.143 | 537,449 | 10.516 | 134.5 | 16.04× |
| grep | rust | 0.554 | 0.031 | 8,621,514 | 4.203 | 26.1 | 1× |
| xform | perl | 54.664 | 0.183 | 87,444 | 54.638 | 24.0 | 77.66× |
| xform | ts | 12.528 | 0.052 | 381,551 | 14.378 | 136.9 | 17.80× |
| xform | rust | 0.704 | 0.158 | 6,790,693 | 5.125 | 36.6 | 1× |
| eval | perl | 26.951 | 0.313 | 177,359 | 26.939 | 24.0 | 40.54× |
| eval | ts | 9.408 | 0.072 | 508,095 | 10.834 | 136.9 | 14.15× |
| eval | rust | 0.665 | 0.064 | 7,189,715 | 4.262 | 24.1 | 1× |

## Snippet overhead

The predicates select the same records. [Measurements](snippets.csv).

| Predicate | Engine | Input records | Runs | Wall ms | SD ms | Records/s |
|---|---:|---:|---:|---:|---:|---:|
| fast | rust | 1 | 9 | 2.163 | 0.101 | 462 |
| automatic | rust | 1 | 9 | 2.034 | 0.107 | 492 |
| Perl expression | rust+snippet-perl | 1 | 9 | 18.275 | 0.595 | 55 |
| JS | rust+snippet-node | 1 | 9 | 29.368 | 1.85 | 34 |
| Python SDK | rust+snippet-python3 | 1 | 9 | 23.594 | 1.275 | 42 |
| Perl SDK | rust+snippet-perl | 1 | 9 | 20.244 | 1.936 | 49 |
| fast | rust | 1000 | 9 | 2.544 | 0.069 | 393066 |
| automatic | rust | 1000 | 9 | 2.377 | 0.035 | 420673 |
| Perl expression | rust+snippet-perl | 1000 | 9 | 96.197 | 1.791 | 10395 |
| JS | rust+snippet-node | 1000 | 9 | 60.064 | 3.319 | 16649 |
| Python SDK | rust+snippet-python3 | 1000 | 9 | 41.328 | 1.408 | 24197 |
| Perl SDK | rust+snippet-perl | 1000 | 9 | 98.972 | 8.66 | 10104 |
| fast | rust | 100000 | 9 | 5.866 | 0.35 | 17048449 |
| automatic | rust | 100000 | 9 | 6.121 | 0.661 | 16337087 |
| Perl expression | rust+snippet-perl | 100000 | 9 | 7753.305 | 69.368 | 12898 |
| JS | rust+snippet-node | 100000 | 9 | 1512.788 | 31.78 | 66103 |
| Python SDK | rust+snippet-python3 | 100000 | 9 | 1670.168 | 42.164 | 59874 |
| Perl SDK | rust+snippet-perl | 100000 | 9 | 7728.524 | 62.572 | 12939 |

## Effect of removing history-dependent arithmetic

Interleaved builds on the same mixed input. [Measurements](arithmetic.csv).

| Build | Case | Engine | Runs | Wall s | SD s | Records/s |
|---|---:|---:|---:|---:|---:|---:|
| before | grep | rust | 7 | 1.162775 | 0.081701 | 3406361 |
| after | grep | rust | 7 | 1.077462 | 0.097393 | 3676075 |
| before | xform | rust | 7 | 1.601385 | 0.073174 | 2473379 |
| after | xform | rust | 7 | 1.528262 | 0.072274 | 2591724 |
| before | eval | rust | 7 | 1.190388 | 0.120918 | 3327345 |
| after | eval | rust | 7 | 0.940049 | 0.087232 | 4213433 |

## Command lines

The harness redirects generated input to stdin and stdout to the null device.
DB is a generated 16-row lookup file. The pipe connects two processes.
TS uses bare subcommand names for chain and multiplex, with an extra option
terminator before the multiplex subcommand. Perl fromcsv uses `perl -COE`
for UTF-8 on standard output and error.

* **identity** `recs grep 1`
* **grep** `recs grep '{{value}} > 49'`
* **xform** `recs xform '{{adjusted}} = {{value}} + 1'`
* **eval** `recs eval '{{value}} * 2'`
* **sort** `recs sort -k value=n`
* **collate** `recs collate -k team -a count -a sum,value -a max,value`
* **join** `recs join team team DB`
* **totable** `recs totable -k id,team,value`
* **tocsv** `recs tocsv -k id,team,value,text`
* **multiplex** `recs multiplex -n 1000 recs-collate -a count`
* **chain** `recs chain recs-grep '{{value}} > 49' '|' recs-xform '{{adjusted}} = {{value}} + 1'`
* **pipe** `recs grep '{{value}} > 49' | recs xform '{{adjusted}} = {{value}} + 1'`
* **fromcsv** `recs fromcsv -k id,team,value,text`
* **fromsplit** `recs fromsplit -k id,team,value,text`
* **fromjsonarray** `recs fromjsonarray`
