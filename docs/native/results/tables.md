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
| `recs` | perl | 2 | 21 | 44.573 | 2.548 | 44.415 | 23084 |
| `recs` | ts | 0 | 21 | 101.231 | 2.617 | 105.956 | 54384 |
| `recs` | rust | 2 | 21 | 2.017 | 0.142 | 1.939 | 17916 |
| `recs --help` | perl | 0 | 21 | 42.797 | 1.446 | 42.637 | 23080 |
| `recs --help` | ts | 0 | 21 | 102.054 | 4.003 | 106.517 | 54336 |
| `recs --help` | rust | 0 | 21 | 2.098 | 0.14 | 2.019 | 17916 |
| `recs --version` | perl | 0 | 21 | 45.333 | 2.423 | 45.165 | 23064 |
| `recs --version` | ts | 0 | 21 | 103.859 | 6.575 | 108.676 | 53992 |
| `recs --version` | rust | 0 | 21 | 2.019 | 0.101 | 1.944 | 18044 |
| `recs -l` | perl | 0 | 21 | 46.941 | 1.35 | 46.767 | 23036 |
| `recs -l` | ts | 0 | 21 | 101.415 | 4.124 | 106.112 | 54368 |
| `recs -l` | rust | 0 | 21 | 2.193 | 0.141 | 2.096 | 18044 |

## Mixed startup

Median wall time in milliseconds. Every measurement includes a fresh process.

| Operation | Engine | Empty | One record | Ten records |
|---|---:|---:|---:|---:|
| identity | perl | 45.73 | 45.293 | 47.944 |
| identity | ts | 105.882 | 101.38 | 101.042 |
| identity | rust | 2.188 | 2.336 | 2.324 |
| grep | perl | 44.784 | 44.757 | 44.73 |
| grep | ts | 104.415 | 102.916 | 104.779 |
| grep | rust | 2.159 | 2.288 | 2.277 |
| xform | perl | 47.945 | 47.561 | 44.481 |
| xform | ts | 107.128 | 104.339 | 103.669 |
| xform | rust | 2.091 | 2.334 | 2.419 |
| eval | perl | 45.445 | 45.854 | 45.734 |
| eval | ts | 102.995 | 102.229 | 103.68 |
| eval | rust | 2.108 | 2.272 | 2.447 |
| sort | perl | 44.389 | 43.625 | 45.912 |
| sort | ts | 104.243 | 106.733 | 102.874 |
| sort | rust | 2.151 | 2.331 | 2.335 |
| collate | perl | 58.551 | 55.969 | 55.319 |
| collate | ts | 101.911 | 101.661 | 105.141 |
| collate | rust | 2.273 | 2.339 | 2.321 |
| join | perl | 48.81 | 49.315 | 45.478 |
| join | ts | 102.754 | 102.169 | 103.653 |
| join | rust | 2.291 | 2.356 | 2.371 |
| totable | perl | 44.552 | 48.38 | 46.738 |
| totable | ts | 103.288 | 100.823 | 102.437 |
| totable | rust | 2.201 | 2.294 | 2.431 |
| tocsv | perl | 48.851 | 49.556 | 51.978 |
| tocsv | ts | 102.522 | 103.133 | 102.451 |
| tocsv | rust | 2.102 | 2.334 | 2.264 |
| multiplex | perl | 56.544 | 54.598 | 55.539 |
| multiplex | ts | 101.56 | 107.441 | 103.698 |
| multiplex | rust | 2.706 | 2.272 | 2.377 |
| chain | perl | 47.123 | 45.384 | 44.268 |
| chain | ts | 102.847 | 102.788 | 104.387 |
| chain | rust | 2.143 | 2.289 | 2.281 |
| pipe | perl | 51.188 | 51.707 | 51.54 |
| pipe | ts | 108.189 | 105.861 | 107.601 |
| pipe | rust | 2.457 | 2.469 | 2.551 |
| fromcsv | perl | 49.385 | 49.705 | 52.408 |
| fromcsv | ts | 102.139 | 102.584 | 102.151 |
| fromcsv | rust | 2.335 | 2.249 | 2.171 |
| fromsplit | perl | 44.999 | 45.15 | 46.259 |
| fromsplit | ts | 100.911 | 102.536 | 103.289 |
| fromsplit | rust | 2.466 | 2.236 | 2.25 |
| fromjsonarray | perl | 45.127 | 46.295 | 46.051 |
| fromjsonarray | ts | 101.004 | 101.346 | 103.261 |
| fromjsonarray | rust | 2.175 | 2.316 | 2.239 |

## 1 GB mixed streams

| Operation | Engine | Seconds | SD s | Records/s | CPU s | Peak MiB | Time / Rust |
|---|---:|---:|---:|---:|---:|---:|---:|
| identity | perl | 34.581 | 0.368 | 114,537 | 34.575 | 22.4 | 30.00× |
| identity | ts | 9.888 | 0.176 | 400,562 | 10.234 | 129.6 | 8.58× |
| identity | rust | 1.153 | 0.089 | 3,435,653 | 7.449 | 32.7 | 1× |
| grep | perl | 32.435 | 0.195 | 122,116 | 32.423 | 22.5 | 33.08× |
| grep | ts | 8.317 | 0.121 | 476,237 | 8.728 | 141.0 | 8.48× |
| grep | rust | 0.980 | 0.057 | 4,040,209 | 6.859 | 27.4 | 1× |
| xform | perl | 49.242 | 0.865 | 80,436 | 49.236 | 22.4 | 32.75× |
| xform | ts | 12.616 | 0.188 | 313,954 | 13.141 | 133.9 | 8.39× |
| xform | rust | 1.503 | 0.149 | 2,634,624 | 9.939 | 34.5 | 1× |
| eval | perl | 25.769 | 0.209 | 153,705 | 25.762 | 22.2 | 24.90× |
| eval | ts | 8.420 | 0.120 | 470,427 | 8.823 | 136.7 | 8.14× |
| eval | rust | 1.035 | 0.074 | 3,827,153 | 6.728 | 27.4 | 1× |
| sort | perl | 409.693 | 0.798 | 9,668 | 409.576 | 8761.9 | 43.17× |
| sort | ts | 15.781 | 0.276 | 250,989 | 17.619 | 5352.0 | 1.66× |
| sort | rust | 9.491 | 0.152 | 417,333 | 9.748 | 82.5 | 1× |
| collate | perl | 59.312 | 1.036 | 66,780 | 59.309 | 27.5 | 15.05× |
| collate | ts | 6.100 | 0.086 | 649,299 | 6.572 | 143.1 | 1.55× |
| collate | rust | 3.941 | 0.120 | 1,005,018 | 9.436 | 51.1 | 1× |
| join | perl | 49.963 | 1.826 | 79,276 | 49.960 | 22.5 | 24.82× |
| join | ts | 11.688 | 0.093 | 338,877 | 12.111 | 130.1 | 5.81× |
| join | rust | 2.013 | 0.051 | 1,967,391 | 12.680 | 27.4 | 1× |
| totable | perl | 115.746 | 1.190 | 34,220 | 115.737 | 5481.8 | 25.76× |
| totable | ts | 14.069 | 0.119 | 281,525 | 17.600 | 7179.8 | 3.13× |
| totable | rust | 4.493 | 0.018 | 881,645 | 8.547 | 60.9 | 1× |
| tocsv | perl | 47.502 | 1.276 | 83,383 | 47.498 | 22.6 | 37.55× |
| tocsv | ts | 10.029 | 0.046 | 394,932 | 10.394 | 131.1 | 7.93× |
| tocsv | rust | 1.265 | 0.050 | 3,131,071 | 7.259 | 27.4 | 1× |
| multiplex | perl | 21.809 | 0.151 | 181,612 | 21.808 | 22.4 | 7.31× |
| multiplex | ts | 3.903 | 0.058 | 1,014,884 | 4.222 | 138.4 | 1.31× |
| multiplex | rust | 2.982 | 0.156 | 1,328,240 | 8.293 | 53.6 | 1× |
| chain | perl | 45.067 | 0.585 | 87,888 | 45.063 | 22.6 | 42.60× |
| chain | ts | 9.741 | 0.093 | 406,617 | 10.255 | 141.1 | 9.21× |
| chain | rust | 1.058 | 0.069 | 3,743,786 | 7.496 | 27.4 | 1× |
| pipe | perl | 32.604 | 0.368 | 121,483 | 61.630 | 22.6 | 5.52× |
| pipe | ts | 9.156 | 0.063 | 432,574 | 18.245 | 143.3 | 1.55× |
| pipe | rust | 5.911 | 0.070 | 670,125 | 12.217 | 27.4 | 1× |
| fromcsv | perl | 131.008 | 2.306 | 92,357 | 128.854 | 22.6 | 524.18× |
| fromcsv | ts | 20.480 | 0.037 | 590,791 | 23.700 | 13023.3 | 81.94× |
| fromcsv | rust | 0.250 | 0.031 | 48,412,048 | 1.606 | 41.6 | 1× |
| fromsplit | perl | 130.536 | 4.001 | 92,692 | 130.519 | 22.4 | 434.41× |
| fromsplit | ts | 19.523 | 0.097 | 619,762 | 20.006 | 139.3 | 64.97× |
| fromsplit | rust | 0.300 | 0.008 | 40,266,664 | 1.714 | 46.3 | 1× |

## 10 GB mixed streams

| Operation | Engine | Seconds | SD s | Records/s | CPU s | Peak MiB | Time / Rust |
|---|---:|---:|---:|---:|---:|---:|---:|
| identity | perl | 350.909 | 14.533 | 112,768 | 350.848 | 22.4 | 32.01× |
| identity | ts | 102.842 | 0.741 | 384,779 | 104.561 | 133.1 | 9.38× |
| identity | rust | 10.963 | 0.404 | 3,609,661 | 74.918 | 32.3 | 1× |
| grep | perl | 317.267 | 5.888 | 124,726 | 316.717 | 22.5 | 30.88× |
| grep | ts | 85.177 | 2.757 | 464,580 | 88.241 | 143.0 | 8.29× |
| grep | rust | 10.274 | 0.330 | 3,851,605 | 69.047 | 28.1 | 1× |
| xform | perl | 475.611 | 7.601 | 83,201 | 474.635 | 27.7 | 32.96× |
| xform | ts | 123.631 | 2.686 | 320,078 | 127.776 | 146.7 | 8.57× |
| xform | rust | 14.431 | 0.022 | 2,742,141 | 97.549 | 33.9 | 1× |
| eval | perl | 253.939 | 18.144 | 155,830 | 253.926 | 22.4 | 25.91× |
| eval | ts | 85.581 | 2.299 | 462,384 | 89.074 | 136.8 | 8.73× |
| eval | rust | 9.800 | 0.094 | 4,037,903 | 66.178 | 28.1 | 1× |
| collate | perl | 584.318 | 26.451 | 67,722 | 584.294 | 27.5 | 16.48× |
| collate | ts | 54.599 | 0.246 | 724,759 | 59.047 | 143.4 | 1.54× |
| collate | rust | 35.466 | 0.314 | 1,115,761 | 81.318 | 54.2 | 1× |
| fromcsv | perl | 1346.238 | 78.586 | 89,856 | 1340.993 | 22.5 | 544.93× |
| fromcsv | ts | No result | — | — | — | — | — |
| fromcsv | rust | 2.470 | 0.074 | 48,964,653 | 16.111 | 48.1 | 1× |
| fromsplit | perl | 1361.618 | 35.086 | 88,841 | 1359.284 | 22.4 | 576.01× |
| fromsplit | ts | 182.642 | 1.036 | 662,318 | 187.324 | 146.8 | 77.26× |
| fromsplit | rust | 2.364 | 0.096 | 51,172,980 | 15.823 | 48.4 | 1× |

The TS whole-file CSV read ran separately under a resident memory guard. See the [guarded trial](ts-csv.txt).

## 64 MB JSON array

| Operation | Engine | Seconds | SD s | Records/s | CPU s | Peak MiB | Time / Rust |
|---|---:|---:|---:|---:|---:|---:|---:|
| fromjsonarray | perl | 2.230 | 0.020 | 113,874 | 2.230 | 572.4 | 4.23× |
| fromjsonarray | ts | 0.757 | 0.029 | 335,276 | 0.861 | 564.5 | 1.44× |
| fromjsonarray | rust | 0.527 | 0.004 | 481,559 | 0.527 | 30.5 | 1× |

## 1 GB wide integer control

| Operation | Engine | Seconds | SD s | Records/s | CPU s | Peak MiB | Time / Rust |
|---|---:|---:|---:|---:|---:|---:|---:|
| identity | perl | 4.135 | 0.016 | 115,602 | 4.129 | 23.8 | 56.42× |
| identity | ts | 1.253 | 0.052 | 381,625 | 1.450 | 123.4 | 17.09× |
| identity | rust | 0.073 | 0.001 | 6,522,419 | 0.447 | 37.3 | 1× |
| grep | perl | 3.577 | 0.021 | 133,641 | 3.576 | 23.8 | 57.87× |
| grep | ts | 0.979 | 0.067 | 488,225 | 1.178 | 131.9 | 15.84× |
| grep | rust | 0.062 | 0.002 | 7,734,062 | 0.418 | 27.1 | 1× |
| xform | perl | 5.385 | 0.057 | 88,773 | 5.381 | 23.8 | 57.85× |
| xform | ts | 1.396 | 0.016 | 342,339 | 1.657 | 130.1 | 15.00× |
| xform | rust | 0.093 | 0.006 | 5,135,268 | 0.552 | 33.1 | 1× |
| eval | perl | 2.711 | 0.037 | 176,336 | 2.710 | 23.8 | 37.50× |
| eval | ts | 1.102 | 0.023 | 433,741 | 1.295 | 139.1 | 15.25× |
| eval | rust | 0.072 | 0.001 | 6,612,859 | 0.445 | 23.8 | 1× |

## 10 GB wide integer control

| Operation | Engine | Seconds | SD s | Records/s | CPU s | Peak MiB | Time / Rust |
|---|---:|---:|---:|---:|---:|---:|---:|
| identity | perl | 41.609 | 1.480 | 114,880 | 41.594 | 24.0 | 57.06× |
| identity | ts | 10.718 | 0.540 | 445,998 | 12.352 | 126.5 | 14.70× |
| identity | rust | 0.729 | 2.065 | 6,555,416 | 4.876 | 36.4 | 1× |
| grep | perl | 35.464 | 0.765 | 134,786 | 35.449 | 24.0 | 58.18× |
| grep | ts | 8.894 | 0.143 | 537,449 | 10.516 | 134.5 | 14.59× |
| grep | rust | 0.610 | 0.056 | 7,842,138 | 4.313 | 26.5 | 1× |
| xform | perl | 54.664 | 0.183 | 87,444 | 54.638 | 24.0 | 68.57× |
| xform | ts | 12.528 | 0.052 | 381,551 | 14.378 | 136.9 | 15.72× |
| xform | rust | 0.797 | 0.079 | 5,996,125 | 5.437 | 35.8 | 1× |
| eval | perl | 26.951 | 0.313 | 177,359 | 26.939 | 24.0 | 39.01× |
| eval | ts | 9.408 | 0.072 | 508,095 | 10.834 | 136.9 | 13.62× |
| eval | rust | 0.691 | 0.087 | 6,919,325 | 4.229 | 23.9 | 1× |

## Snippet overhead

Successful validations select the same records. ENOBUFS means the TS interpreter response exceeded the spawnSync buffer during validation. No timing was recorded for those cells. [Measurements](snippets.csv).

| Predicate | Engine | Input records | Runs | Wall ms | SD ms | CPU ms | Peak KiB | Records/s | Status |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| fast | rust | 1 | 9 | 2.236 | 0.105 | 2.132 | 17600 | 447 | ok |
| automatic | rust | 1 | 9 | 2.152 | 0.102 | 2.083 | 17756 | 465 | ok |
| automatic | perl | 1 | 9 | 45.054 | 2.029 | 44.905 | 23392 | 22 | ok |
| automatic | ts | 1 | 9 | 106.009 | 3.2 | 111.098 | 54372 | 9 | ok |
| Perl expression | rust+snippet-perl | 1 | 9 | 18.732 | 0.996 | 18.986 | 17756 | 53 | ok |
| Perl expression | perl | 1 | 9 | 44.017 | 1.558 | 43.877 | 23288 | 23 | ok |
| JS | rust+snippet-node | 1 | 9 | 29.168 | 0.874 | 31.769 | 55112 | 34 | ok |
| JS | ts | 1 | 9 | 103.707 | 4.884 | 108.305 | 54500 | 10 | ok |
| Python SDK | rust+snippet-python3 | 1 | 9 | 23.6 | 0.951 | 23.794 | 17756 | 42 | ok |
| Python SDK | ts | 1 | 9 | 132.825 | 3.613 | 138.046 | 54800 | 8 | ok |
| Perl SDK | rust+snippet-perl | 1 | 9 | 19.873 | 1.58 | 20.08 | 17756 | 50 | ok |
| Perl SDK | ts | 1 | 9 | 129.249 | 9.017 | 135.005 | 54676 | 8 | ok |
| fast | rust | 1000 | 9 | 2.389 | 0.053 | 2.316 | 17884 | 418627 | ok |
| automatic | rust | 1000 | 9 | 2.24 | 0.083 | 2.165 | 17884 | 446525 | ok |
| automatic | perl | 1000 | 9 | 49.248 | 1.479 | 49.086 | 23332 | 20305 | ok |
| automatic | ts | 1000 | 9 | 106.112 | 3.418 | 116.724 | 57216 | 9424 | ok |
| Perl expression | rust+snippet-perl | 1000 | 9 | 29.584 | 1.308 | 33.75 | 18012 | 33802 | ok |
| Perl expression | perl | 1000 | 9 | 49.627 | 2.166 | 49.445 | 23320 | 20150 | ok |
| JS | rust+snippet-node | 1000 | 9 | 39.644 | 1.173 | 51.248 | 58964 | 25224 | ok |
| JS | ts | 1000 | 9 | 104.586 | 3.404 | 117.308 | 57344 | 9562 | ok |
| Python SDK | rust+snippet-python3 | 1000 | 9 | 32.431 | 1.096 | 36.845 | 18012 | 30835 | ok |
| Python SDK | ts | 1000 | 9 | 147.633 | 4.539 | 167.071 | 56348 | 6774 | ok |
| Perl SDK | rust+snippet-perl | 1000 | 9 | 26.492 | 0.892 | 30.103 | 18012 | 37747 | ok |
| Perl SDK | ts | 1000 | 9 | 176.775 | 6.528 | 201.266 | 56392 | 5657 | ok |
| fast | rust | 100000 | 9 | 5.806 | 0.284 | 17.78 | 54048 | 17223784 | ok |
| automatic | rust | 100000 | 9 | 5.808 | 0.296 | 17.028 | 54932 | 17217008 | ok |
| automatic | perl | 100000 | 9 | 440.319 | 3.424 | 439.872 | 58392 | 227108 | ok |
| automatic | ts | 100000 | 9 | 188.258 | 11.918 | 244.892 | 86904 | 531185 | ok |
| Perl expression | rust+snippet-perl | 100000 | 9 | 705.122 | 14.731 | 1022.236 | 60552 | 141819 | ok |
| Perl expression | perl | 100000 | 9 | 441.805 | 5.384 | 441.566 | 60792 | 226344 | ok |
| JS | rust+snippet-node | 100000 | 9 | 440.276 | 17.055 | 727.941 | 77184 | 227130 | ok |
| JS | ts | 100000 | 9 | 186.422 | 4.981 | 242.878 | 88132 | 536416 | ok |
| Python SDK | rust+snippet-python3 | 100000 | 9 | 808.277 | 14.451 | 1171.266 | 60792 | 123720 | ok |
| Python SDK | ts | 100000 | 0 |  |  |  |  |  | ENOBUFS |
| Perl SDK | rust+snippet-perl | 100000 | 9 | 662.741 | 17.034 | 988.972 | 60792 | 150889 | ok |
| Perl SDK | ts | 100000 | 0 |  |  |  |  |  | ENOBUFS |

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
