# Native recs against Perl recs and TypeScript recs

Measured on 30 December 2026 on **daro**: Intel Core i5-9500 at 3.00 GHz,
6 cores without hyper-threading, 30 GB of memory, Linux 7.0.0-56, with the
machine idle. The [multicore tables](multicore.md) were taken on
enterprise, the same processor, at load 6 to 20. Enterprise was busy
again, so this measurement moved to daro.

| Implementation | Version measured |
| --- | --- |
| Native (Rust) | release v0.1.15, `recs/4.0.25 (native, commit 00df497c94db)`, at `-j 1`, `-j 2`, `-j 4` and all six cores |
| Perl | App::RecordStream 4.0.25 from CPAN, perl 5.40.1, with Cpanel::JSON::XS 4.86 and Text::CSV_XS 1.65 |
| TypeScript | `recs 0.1.15`, the `recs-linux-x64` binary of release v0.1.15, which carries its runtime, Bun 1.5.0 |

## Summary

All three ran the same command lines on the same bytes, except that
TypeScript needs another spelling for the inner commands of `chain` and
`multiplex`. Times are the median of three runs.

| Ratio of wall time | Median | Range |
| --- | --- | --- |
| Native on one thread against Perl, 100 MB | **18x** | 3.7x to 102x |
| Native on six cores against Perl, 100 MB | **74x** | 17x to 392x |
| Native on one thread against TypeScript, 100 MB | **3.8x** | 0.8x to 13x |
| Native on six cores against TypeScript, 100 MB | **8.6x** | 3.1x to 48x |
| Native on six cores against `-j 1`, 1 GB | **5.1x** | 1.8x to 5.4x |

* **Against Perl.** `grep` over 100 MB takes Perl 4.26 s, native 0.247 s
  on one thread and 0.056 s on six cores. The smallest ratio on one
  thread is 3.7x (`multiplex`), the largest 102x (`fromcsv`, where Perl
  also writes a warning for 57% of the rows; `fromsplit`, same input and
  no warnings, is 90x). At 1 GB, four commands: native on six cores is 85
  to 98 times as fast, 434 for `fromcsv` with the same warnings, and
  Perl's `grep` takes 42.6 s against 0.50 s.
* **Against TypeScript.** The same `grep` takes TypeScript 1.06 s. Native
  on one thread wins every row but `multiplex` (0.8x), on six cores every
  row. At 1 GB native on six cores is 8.6 to 61 times as fast.
* **Six cores against one, 1 GB.** 4.5x to 5.4x for the commands that
  parse and encode, 1.8x to 1.9x for `sort`, 2.7x to 3.3x for `collate`,
  for 1.1 times the CPU seconds. The parser table of the multicore page,
  taken at load 6 to 20 on another build, showed 1.3x to 4.1x for nine of
  these commands.
* **Memory.** Native on one thread holds 10 to 13 MiB for every streaming
  command at any size, and at most 97 MiB on six cores at 1 GB. Perl holds
  13 to 23 MiB where it streams and 880 MiB to sort 100 MB. TypeScript
  reads a named file whole: 609 to 936 MiB for the 100 MB file, 4.3 to
  6.5 GiB for the 1 GB file. From a pipe at 1 GB it holds about 100 MiB
  for `grep`, `xform` and `collate`, and 7.0 GiB for `fromcsv`.
* **Outputs.** Native prints the same bytes at every thread count, in
  every row. Of 28 rows against Perl, 8 are the same bytes, 10 the same
  values, 2 the same within 1e-12, 6 differ only where Perl turned a
  string into a number, and 2 differ (`fromcsv`: Perl writes invalid
  UTF-8). Of 28 against TypeScript, 2 are the same bytes, 4 the same
  values, 15 the same to 15 digits or within 1e-12, and 7 differ: 3 print
  nothing (`tocsv`, `totable` and `join` ignore a file operand) and 4 are
  wrong (`xform` and `chain`: `"36.569" + 1` gives `"36.5691"`).
* **Who is right.** [Eleven findings](#which-one-is-right). TypeScript is
  wrong in four (file operands, arithmetic on strings, `max` of strings,
  integers past 2^53). Perl is wrong in four (`fromcsv` encoding, strings
  turned into numbers, 15 digits of a number it did not change, `max` of
  some strings). Native v0.1.15 shares the last two with Perl, and v0.1.17
  fixed both. `collate` on empty input (finding 9) needs a decision.
* **Missing.** `-j` exists only in native. Perl lacks 15 commands that
  native has. TypeScript has no Arrow or Parquet of its own and does not
  run a Perl-recs `chain` or `multiplex` command line.
* **The release after.** PR 132 merged during the run and became v0.1.17.
  A [spot check](#the-release-after-v0-1-17) at 1 GB: `grep`, `xform`,
  `tocsv` and `sort` are 11% to 25% faster on one thread. The other nine
  commands are 3% to 16% slower on one thread, `collate` most, and on six
  cores `collate` is 32% slower and `collate` with two keys 13%.
* **Not measured.** 10 GB, a cold disk, ARM, macOS, more than six cores,
  and Perl and TypeScript at 1 GB for ten of the fourteen commands.

## Time

Seconds of wall time, median of three runs. **Spread** is the widest
range between the fastest and the slowest run of any implementation in the
row, as a share of its median. **Others** is the most CPUs that everything
else on the machine used during a timed run of the row. `no output` marks
a run that exited 0 and printed nothing where native printed records. Its
time is not a time of the command, so it is left out, with its ratios.

### All three, 100 MB of mixed JSON lines, regular file

100,405,670 bytes, 397,312 records. `fromcsv` and `fromsplit` read
100,229,448 bytes of CSV, 1,212,416 rows of four fields.

| Command | Perl | TS | Native `-j 1` | Native, all | `-j 1` vs Perl | All vs Perl | `-j 1` vs TS | All vs TS | All vs `-j 1` | Spread | Others |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `grep` | 4.26 | 1.06 | 0.247 | 0.056 | 17x | 76x | 4.3x | 19x | 4.4x | 11% | 0.1 |
| `xform` | 6.73 | 1.54 | 0.371 | 0.081 | 18x | 83x | 4.2x | 19x | 4.6x | 8% | 0.1 |
| `eval` | 3.39 | 1.01 | 0.200 | 0.048 | 17x | 71x | 5.1x | 21x | 4.2x | 13% | 0.1 |
| `tocsv` | 5.75 | no output | 0.187 | 0.045 | 31x | 128x | – | – | 4.2x | 10% | 0.2 |
| `fromcsv` | 17.8 | 2.15 | 0.175 | 0.045 | 102x | 392x | 12x | 47x | 3.9x | 14% | 0.2 |
| `fromsplit` | 16.1 | 2.22 | 0.179 | 0.047 | 90x | 345x | 12x | 47x | 3.8x | 14% | 1.1 |
| `join` | 6.39 | no output | 1.26 | 0.265 | 5.1x | 24x | – | – | 4.8x | 4% | 0.4 |
| `sort, number` | 45.7 | 1.68 | 0.619 | 0.353 | 74x | 129x | 2.7x | 4.8x | 1.8x | 7% | 1.0 |
| `sort, text` | 63.8 | 1.95 | 0.750 | 0.397 | 85x | 161x | 2.6x | 4.9x | 1.9x | 3% | 0.3 |
| `collate` | 7.43 | 0.841 | 0.220 | 0.087 | 34x | 85x | 3.8x | 9.6x | 2.5x | 7% | 0.2 |
| `collate, 2 keys` | 9.93 | 1.07 | 1.02 | 0.348 | 9.7x | 29x | 1.0x | 3.1x | 2.9x | 11% | 0.8 |
| `multiplex` | 2.90 | 0.592 | 0.789 | 0.168 | 3.7x | 17x | 0.8x | 3.5x | 4.7x | 4% | 0.1 |
| `totable` | 13.9 | no output | 0.949 | 0.377 | 15x | 37x | – | – | 2.5x | 4% | 0.1 |
| `chain` | 5.85 | 1.25 | 0.726 | 0.146 | 8.1x | 40x | 1.7x | 8.6x | 5.0x | 7% | 0.4 |

Perl's `fromcsv` time includes about 693,000 `Wide character` warnings,
one for 57% of the rows, which the harness sends to a temporary file.
`fromsplit` reads the same input without them. What the warnings cost was
not measured.

### All three, the same 100 MB through a pipe

`cat file | recs ...`. `cat` is not charged to the implementation.

| Command | Perl | TS | Native `-j 1` | Native, all | `-j 1` vs Perl | All vs Perl | `-j 1` vs TS | All vs TS | All vs `-j 1` | Spread | Others |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `grep` | 4.25 | 1.09 | 0.252 | 0.063 | 17x | 67x | 4.3x | 17x | 4.0x | 10% | 0.3 |
| `xform` | 6.72 | 1.60 | 0.378 | 0.087 | 18x | 78x | 4.2x | 18x | 4.4x | 17% | 0.1 |
| `eval` | 3.37 | 1.06 | 0.203 | 0.052 | 17x | 65x | 5.2x | 21x | 3.9x | 3% | 0.2 |
| `tocsv` | 5.72 | 1.21 | 0.187 | 0.047 | 31x | 123x | 6.5x | 26x | 4.0x | 17% | 0.1 |
| `fromcsv` | 17.5 | 2.22 | 0.180 | 0.047 | 97x | 375x | 12x | 48x | 3.9x | 21% | 0.1 |
| `fromsplit` | 15.6 | 2.23 | 0.178 | 0.052 | 88x | 302x | 13x | 43x | 3.4x | 20% | 0.2 |
| `join` | 6.36 | 1.44 | 1.27 | 0.262 | 5.0x | 24x | 1.1x | 5.5x | 4.9x | 8% | 0.3 |
| `sort, number` | 46.2 | 1.81 | 0.614 | 0.353 | 75x | 131x | 2.9x | 5.1x | 1.7x | 5% | 0.3 |
| `sort, text` | 64.1 | 2.04 | 0.746 | 0.400 | 86x | 161x | 2.7x | 5.1x | 1.9x | 5% | 0.7 |
| `collate` | 7.52 | 0.839 | 0.222 | 0.105 | 34x | 71x | 3.8x | 8.0x | 2.1x | 22% | 1.0 |
| `collate, 2 keys` | 9.91 | 1.14 | 1.03 | 0.340 | 9.7x | 29x | 1.1x | 3.3x | 3.0x | 5% | 0.1 |
| `multiplex` | 2.92 | 0.595 | 0.793 | 0.171 | 3.7x | 17x | 0.8x | 3.5x | 4.7x | 4% | 0.7 |
| `totable` | 14.0 | 1.74 | 0.927 | 0.371 | 15x | 38x | 1.9x | 4.7x | 2.5x | 4% | 0.1 |
| `chain` | 5.87 | 1.28 | 0.719 | 0.149 | 8.2x | 39x | 1.8x | 8.6x | 4.8x | 7% | 0.3 |

### Perl and TypeScript on the full 1 GB

Four commands, three runs each, every process under an 8 GiB memory limit.
Perl was not run through the pipe at this size, and the other ten commands
were not run at 1 GB for Perl or TypeScript.

| Command | Input | Perl | TS | Native, all | All vs Perl | All vs TS | Peak MiB, Perl | TS | Native, all | Spread | Others |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `grep` | file | 42.6 | 9.10 | 0.504 | 85x | 18x | 13 | 4641 | 33 | 15% | 0.6 |
| `grep` | pipe | not run | 9.76 | 0.479 | – | 20x | not run | 98 | 17 | 4% | 0.1 |
| `xform` | file | 67.4 | 13.5 | 0.690 | 98x | 20x | 13 | 4659 | 42 | 4% | 0.1 |
| `xform` | pipe | not run | 14.4 | 0.695 | – | 21x | not run | 105 | 20 | 5% | 0.1 |
| `collate` | file | 74.2 | 6.79 | 0.789 | 94x | 8.6x | 15 | 4368 | 19 | 2% | 0.1 |
| `collate` | pipe | not run | 7.29 | 0.811 | – | 9.0x | not run | 102 | 21 | 1% | 0.1 |
| `fromcsv` | file | 176 | 20.4 | 0.406 | 434x | 50x | 15 | 6707 | 54 | 19% | 0.6 |
| `fromcsv` | pipe | not run | 21.3 | 0.348 | – | 61x | not run | 7204 | 22 | 5% | 0.1 |

At 1 GB the ratios against Perl are those of 100 MB or a little larger
(`grep` 76x at 100 MB, 85x here). TypeScript keeps a named file in memory,
4.3 to 4.6 GiB for the 1 GB JSON file and 6.5 GiB for the CSV. From a
pipe it holds about 100 MiB, but `fromcsv` holds 7.0 GiB even then, close
to the limit. The limit is set by starting each process through
`systemd-run`, and that start is inside the times of this table: 10 to
14 ms, going by the pipe rows. Native's times here are therefore above
those of the next table (`grep` 0.504 s against 0.451 s, part of which is
the other work in that row), and the ratios of this table are a little
low for native. The outputs
at this size were too large to compare record by record: the line counts
match, and `collate` compared as at 100 MB.

### Native by thread count, 1 GB, regular file

1,000,951,370 bytes, 3,960,832 records. **Gain** is `-j 1` over all six
cores. **Same bytes** says whether `-j 2`, `-j 4` and all cores printed
exactly the bytes of `-j 1`.

| Command | `-j 1` | `-j 2` | `-j 4` | All 6 | Gain | CPU s, 1 to all | MiB, 1 to all | Spread | Others | Same bytes |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `grep` | 2.42 | 1.23 | 0.642 | 0.451 | 5.4x | 2.42 to 2.66 | 11 to 31 | 3% | 0.2 | yes |
| `xform` | 3.64 | 1.85 | 0.964 | 0.682 | 5.3x | 3.64 to 4.01 | 11 to 43 | 16% | 0.6 | yes |
| `eval` | 1.96 | 1.000 | 0.522 | 0.431 | 4.5x | 1.96 to 2.22 | 11 to 26 | 16% | 0.6 | yes |
| `tocsv` | 1.82 | 0.931 | 0.487 | 0.346 | 5.3x | 1.82 to 2.02 | 11 to 29 | 2% | 0.2 | yes |
| `fromcsv` | 1.70 | 0.879 | 0.477 | 0.343 | 5.0x | 1.70 to 1.98 | 10 to 42 | 2% | 0.2 | yes |
| `fromsplit` | 1.70 | 0.883 | 0.471 | 0.355 | 4.8x | 1.70 to 1.99 | 10 to 51 | 9% | 0.5 | yes |
| `join` | 12.6 | 6.69 | 3.47 | 2.42 | 5.2x | 12.6 to 14.2 | 11 to 40 | 4% | 0.2 | yes |
| `sort, number` | 6.00 | 4.31 | 3.33 | 3.34 | 1.8x | 6.00 to 7.17 | 78 to 89 | 3% | 0.1 | yes |
| `sort, text` | 7.46 | 5.56 | 4.33 | 3.99 | 1.9x | 7.46 to 8.15 | 80 to 97 | 3% | 0.2 | yes |
| `collate` | 2.14 | 1.16 | 0.770 | 0.770 | 2.8x | 2.14 to 2.49 | 12 to 19 | 2% | 0.4 | yes |
| `collate, 2 keys` | 10.1 | 5.47 | 3.17 | 3.12 | 3.3x | 10.1 to 11.6 | 17 to 63 | 2% | 0.2 | yes |
| `multiplex` | 7.83 | 3.86 | 2.10 | 1.51 | 5.2x | 7.83 to 8.89 | 12 to 49 | 2% | 0.1 | yes |
| `totable` | 9.20 | 5.88 | 3.94 | 3.44 | 2.7x | 9.19 to 12.0 | 20 to 58 | 1% | 0.1 | yes |
| `chain` | 7.10 | 3.70 | 1.89 | 1.33 | 5.3x | 7.10 to 7.81 | 11 to 33 | 7% | 0.3 | yes |

### Native by thread count, 1 GB, pipe

| Command | `-j 1` | `-j 2` | `-j 4` | All 6 | Gain | CPU s, 1 to all | MiB, 1 to all | Spread | Others | Same bytes |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `grep` | 2.46 | 1.26 | 0.654 | 0.465 | 5.3x | 2.46 to 2.68 | 11 to 18 | 17% | 0.2 | yes |
| `xform` | 3.70 | 1.91 | 0.976 | 0.682 | 5.4x | 3.70 to 3.96 | 11 to 19 | 10% | 0.4 | yes |
| `eval` | 1.99 | 1.01 | 0.522 | 0.366 | 5.4x | 1.99 to 2.13 | 11 to 15 | 3% | 0.4 | yes |
| `tocsv` | 1.81 | 0.941 | 0.490 | 0.345 | 5.2x | 1.80 to 2.00 | 11 to 17 | 2% | 0.4 | yes |
| `fromcsv` | 1.74 | 0.877 | 0.464 | 0.338 | 5.1x | 1.74 to 1.89 | 10 to 22 | 11% | 0.1 | yes |
| `fromsplit` | 1.72 | 0.875 | 0.462 | 0.327 | 5.2x | 1.72 to 1.87 | 10 to 21 | 5% | 0.0 | yes |
| `join` | 12.5 | 6.73 | 3.53 | 2.41 | 5.2x | 12.5 to 14.2 | 11 to 18 | 3% | 0.1 | yes |
| `sort, number` | 6.03 | 4.36 | 3.34 | 3.38 | 1.8x | 6.02 to 7.25 | 78 to 89 | 4% | 0.1 | yes |
| `sort, text` | 7.48 | 5.62 | 4.46 | 4.27 | 1.8x | 7.48 to 8.37 | 80 to 96 | 2% | 0.1 | yes |
| `collate` | 2.19 | 1.16 | 0.774 | 0.797 | 2.7x | 2.18 to 2.55 | 12 to 22 | 1% | 0.2 | yes |
| `collate, 2 keys` | 10.2 | 5.54 | 3.21 | 3.14 | 3.3x | 10.2 to 11.7 | 17 to 60 | 3% | 0.1 | yes |
| `multiplex` | 7.89 | 3.95 | 2.14 | 1.53 | 5.2x | 7.89 to 8.94 | 12 to 52 | 2% | 0.1 | yes |
| `totable` | 9.13 | 5.82 | 3.86 | 3.41 | 2.7x | 9.13 to 12.0 | 20 to 62 | 6% | 0.1 | yes |
| `chain` | 7.14 | 3.70 | 1.91 | 1.32 | 5.4x | 7.14 to 7.79 | 11 to 18 | 4% | 0.1 | yes |

On an idle machine the commands whose work is parsing and encoding
(`grep`, `xform`, `eval`, `tocsv`, `fromcsv`, `fromsplit`, `join`,
`multiplex`, `chain`) run 4.5 to 5.4 times as fast on six cores as on one,
1.9 to 2.0 times on two and 3.5 to 3.8 on four. `sort` gains 1.8 to 1.9
times and little past four threads, `collate` 2.7 to 3.3, `totable` 2.7:
ordering, grouping and table layout stay on one thread. Six cores cost 1.1
times the CPU seconds of one in the median, 1.3 at most (`totable`).

The multicore tables showed smaller gains for a trial merge of the same
two branches. The load there, 6 to 20, is the likely cause, but it was
not isolated: the build differs too, and those figures are the fastest of
two or three runs where these are medians. Gain of all cores over `-j 1`,
1 GB, regular file, there and here:

| Command | Under load | Idle |
| --- | --- | --- |
| `grep` | 4.1x | 5.4x |
| `xform` | 3.1x | 5.3x |
| `tocsv` | 3.3x | 5.3x |
| `fromcsv` | 2.8x | 5.0x |
| `sort, number` | 1.5x | 1.8x |
| `sort, text` | 1.3x | 1.9x |
| `collate` | 2.3x | 2.8x |
| `collate, 2 keys` | 2.6x | 3.3x |
| `totable` | 2.0x | 2.7x |

### Nine shapes, `grep '{{value}} > 49'`, 100 MB, all three

The shapes of the [streaming JSON measurements](json-stream.md), regular
file.

| Shape | Perl | TS | Native `-j 1` | Native, all | `-j 1` vs Perl | All vs Perl | `-j 1` vs TS | All vs TS | All vs `-j 1` | Spread | Others |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `flat` | 11.5 | 1.77 | 0.304 | 0.066 | 38x | 174x | 5.8x | 27x | 4.6x | 12% | 0.3 |
| `wide` | 1.97 | 0.603 | 0.108 | 0.032 | 18x | 62x | 5.6x | 19x | 3.4x | 13% | 0.9 |
| `deep` | 2.11 | 0.552 | 0.131 | 0.034 | 16x | 61x | 4.2x | 16x | 3.8x | 21% | 0.2 |
| `strings` | 0.840 | 0.588 | 0.071 | 0.025 | 12x | 34x | 8.3x | 24x | 2.9x | 19% | 0.3 |
| `numbers` | 3.84 | 0.687 | 0.292 | 0.063 | 13x | 61x | 2.3x | 11x | 4.6x | 11% | 0.2 |
| `long` | 0.294 | 0.252 | 0.027 | 0.023 | 11x | 13x | 9.4x | 11x | 1.2x | 26% | 0.7 |
| `log` | 2.88 | 0.809 | 0.114 | 0.031 | 25x | 92x | 7.1x | 26x | 3.7x | 24% | 0.2 |
| `mixed` | 12.1 | 1.81 | 0.332 | 0.071 | 36x | 170x | 5.5x | 26x | 4.7x | 14% | 0.2 |
| `unique` | 9.01 | 2.55 | 0.371 | 0.077 | 24x | 117x | 6.9x | 33x | 4.8x | 9% | 0.1 |

### Nine shapes, `grep`, 1 GB, native

| Shape | `-j 1` | `-j 2` | `-j 4` | All 6 | Gain | CPU s, 1 to all | MiB, 1 to all | Spread | Others | Same bytes |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `flat` | 3.01 | 1.52 | 0.791 | 0.555 | 5.4x | 3.00 to 3.26 | 11 to 31 | 1% | 0.2 | yes |
| `wide` | 1.03 | 0.529 | 0.289 | 0.213 | 4.8x | 1.03 to 1.22 | 11 to 32 | 5% | 0.4 | yes |
| `deep` | 1.27 | 0.648 | 0.351 | 0.253 | 5.0x | 1.27 to 1.47 | 11 to 34 | 3% | 0.5 | yes |
| `strings` | 0.665 | 0.344 | 0.200 | 0.160 | 4.1x | 0.664 to 0.919 | 11 to 32 | 3% | 0.1 | yes |
| `numbers` | 2.89 | 1.47 | 0.763 | 0.536 | 5.4x | 2.89 to 3.16 | 11 to 31 | 1% | 0.2 | yes |
| `long` | 0.193 | 0.168 | 0.184 | 0.195 | 1.0x | 0.192 to 0.393 | 13 to 55 | 12% | 1.0 | yes |
| `log` | 1.10 | 0.561 | 0.308 | 0.220 | 5.0x | 1.10 to 1.27 | 11 to 36 | 7% | 0.1 | yes |
| `mixed` | 3.25 | 1.66 | 0.857 | 0.606 | 5.4x | 3.25 to 3.55 | 11 to 32 | 13% | 0.4 | yes |
| `unique` | 3.65 | 1.84 | 0.961 | 0.678 | 5.4x | 3.65 to 3.96 | 11 to 32 | 2% | 0.1 | yes |

Across the shapes native on one thread is 11 to 38 times as fast as Perl
and 2.3 to 9.4 times as fast as TypeScript. Perl is slowest on records of
many small fields (`flat`, `mixed`, `unique`), TypeScript closest on
`numbers`. `long` has few, very long records: one thread reads 1 GB of it
in 0.19 s and more threads add nothing.

### Small inputs, regular file

Milliseconds, median of nine runs, from before the process starts to its
exit. The harness starts each process through GNU `time`, which adds about
a millisecond to every figure. The ratios use native on all cores, the
default.

| Input | Command | Perl ms | TS ms | Native `-j 1` ms | Native, all ms | Native vs Perl | Native vs TS |
| --- | --- | --- | --- | --- | --- | --- | --- |
| empty | `grep` | 43.2 | 130.7 | 3.5 | 3.8 | 11x | 34x |
| empty | `sort, number` | 42.9 | 129.3 | 3.5 | 3.5 | 12x | 37x |
| empty | `collate` | 59.7 | no output | 3.7 | 3.4 | 18x | – |
| empty | `tocsv` | 50.5 | 128.6 | 3.5 | 3.6 | 14x | 36x |
| 1 record, 209 bytes | `grep` | 43.4 | 129.4 | 3.8 | 3.7 | 12x | 35x |
| 1 record, 209 bytes | `sort, number` | 42.7 | 129.9 | 3.8 | 3.7 | 12x | 35x |
| 1 record, 209 bytes | `collate` | 60.8 | 129.1 | 3.6 | 3.6 | 17x | 36x |
| 1 record, 209 bytes | `tocsv` | 50.2 | no output | 3.6 | 3.7 | 14x | – |
| 64 KiB | `grep` | 46.2 | 131.7 | 4.0 | 4.7 | 9.8x | 28x |
| 64 KiB | `sort, number` | 57.6 | 131.8 | 4.9 | 4.5 | 13x | 29x |
| 64 KiB | `collate` | 64.6 | 133.9 | 4.1 | 3.6 | 18x | 37x |
| 64 KiB | `tocsv` | 54.3 | no output | 3.8 | 3.8 | 14x | – |
| 2.0 MiB | `grep` | 130.9 | 158.8 | 8.8 | 8.1 | 16x | 20x |
| 2.0 MiB | `sort, number` | 767.0 | 163.3 | 14.7 | 13.8 | 56x | 12x |
| 2.0 MiB | `collate` | 218.9 | 157.8 | 8.1 | 7.8 | 28x | 20x |
| 2.0 MiB | `tocsv` | 171.7 | no output | 7.8 | 6.8 | 25x | – |
| 16.8 MiB | `grep` | 798.7 | 316.0 | 46.8 | 18.8 | 42x | 17x |
| 16.8 MiB | `sort, number` | 7532.6 | 392.9 | 100.9 | 60.4 | 125x | 6.5x |
| 16.8 MiB | `collate` | 1384.5 | 279.4 | 42.0 | 21.9 | 63x | 13x |
| 16.8 MiB | `tocsv` | 1067.2 | no output | 36.3 | 15.8 | 68x | – |

Starting and stopping costs native 3.5 ms, Perl 43 to 60 ms by command
and TypeScript 130 ms in the median. Below 64 KiB that is all there is to
measure. Up to 64 KiB, all cores and `-j 1` differ by less than the runs
of one cell do. In most native cells of that size one run, usually the
first, takes 8 to 10 ms, and the others rise from about 3 ms to 5 ms or
more, 8 ms in some 64 KiB cells, as the cell proceeds. Why
they rise was not looked into. Perl's runs of a cell lie within 13% of
each other and TypeScript's within 8%. From 2 MiB up, all cores is the
faster in every row.

## CPU seconds and peak memory

User plus system CPU seconds of the recs processes, median of three runs,
and the largest resident set of any of them in any run, as GNU `time`
reports it.

### 100 MB, regular file

| Command | CPU s, Perl | TS | Native `-j 1` | Native, all | Peak MiB, Perl | TS | Native `-j 1` | Native, all |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `grep` | 4.25 | 1.24 | 0.247 | 0.291 | 13 | 685 | 11 | 31 |
| `xform` | 6.73 | 1.77 | 0.371 | 0.431 | 13 | 814 | 11 | 38 |
| `eval` | 3.39 | 1.18 | 0.200 | 0.242 | 13 | 618 | 11 | 25 |
| `tocsv` | 5.75 | no output | 0.187 | 0.224 | 15 | no output | 11 | 28 |
| `fromcsv` | 17.8 | 2.55 | 0.175 | 0.227 | 15 | 925 | 10 | 41 |
| `fromsplit` | 16.1 | 2.44 | 0.179 | 0.221 | 13 | 936 | 10 | 41 |
| `join` | 6.38 | no output | 1.26 | 1.46 | 14 | no output | 11 | 37 |
| `sort, number` | 45.6 | 1.79 | 0.618 | 0.736 | 886 | 609 | 78 | 87 |
| `sort, text` | 63.8 | 2.07 | 0.750 | 0.834 | 880 | 610 | 80 | 93 |
| `collate` | 7.42 | 1.05 | 0.219 | 0.264 | 15 | 753 | 12 | 19 |
| `collate, 2 keys` | 9.93 | 1.30 | 1.02 | 1.22 | 18 | 764 | 17 | 61 |
| `multiplex` | 2.90 | 0.657 | 0.789 | 0.917 | 15 | 128 | 12 | 48 |
| `totable` | 13.9 | no output | 0.949 | 1.26 | 561 | no output | 20 | 56 |
| `chain` | 5.85 | 1.40 | 0.725 | 0.805 | 14 | 131 | 11 | 32 |

### 100 MB, pipe

| Command | CPU s, Perl | TS | Native `-j 1` | Native, all | Peak MiB, Perl | TS | Native `-j 1` | Native, all |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `grep` | 4.25 | 1.18 | 0.252 | 0.280 | 13 | 135 | 11 | 17 |
| `xform` | 6.71 | 1.73 | 0.377 | 0.415 | 13 | 138 | 11 | 19 |
| `eval` | 3.37 | 1.15 | 0.203 | 0.229 | 13 | 135 | 11 | 15 |
| `tocsv` | 5.72 | 1.28 | 0.187 | 0.218 | 15 | 131 | 11 | 16 |
| `fromcsv` | 17.5 | 2.57 | 0.178 | 0.207 | 15 | 1162 | 10 | 20 |
| `fromsplit` | 15.6 | 2.33 | 0.177 | 0.210 | 13 | 131 | 10 | 21 |
| `join` | 6.36 | 1.51 | 1.27 | 1.44 | 14 | 127 | 11 | 18 |
| `sort, number` | 46.2 | 2.07 | 0.612 | 0.743 | 885 | 662 | 78 | 88 |
| `sort, text` | 64.1 | 2.28 | 0.745 | 0.852 | 879 | 650 | 80 | 92 |
| `collate` | 7.51 | 0.946 | 0.221 | 0.278 | 15 | 139 | 12 | 21 |
| `collate, 2 keys` | 9.91 | 1.29 | 1.02 | 1.21 | 18 | 141 | 16 | 61 |
| `multiplex` | 2.92 | 0.660 | 0.793 | 0.924 | 15 | 126 | 12 | 49 |
| `totable` | 14.0 | 2.13 | 0.924 | 1.25 | 561 | 818 | 20 | 60 |
| `chain` | 5.86 | 1.43 | 0.718 | 0.793 | 14 | 138 | 11 | 17 |

### Nine shapes, 100 MB, regular file

| Shape | CPU s, Perl | TS | Native `-j 1` | Native, all | Peak MiB, Perl | TS | Native `-j 1` | Native, all |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `flat` | 11.5 | 1.99 | 0.303 | 0.344 | 13 | 551 | 11 | 30 |
| `wide` | 1.97 | 0.707 | 0.108 | 0.147 | 13 | 398 | 11 | 31 |
| `deep` | 2.11 | 0.688 | 0.131 | 0.170 | 13 | 383 | 11 | 31 |
| `strings` | 0.840 | 0.684 | 0.071 | 0.112 | 13 | 450 | 11 | 31 |
| `numbers` | 3.84 | 0.821 | 0.292 | 0.337 | 13 | 384 | 11 | 30 |
| `long` | 0.294 | 0.300 | 0.027 | 0.094 | 23 | 315 | 13 | 41 |
| `log` | 2.88 | 0.961 | 0.114 | 0.150 | 14 | 738 | 11 | 34 |
| `mixed` | 12.1 | 2.04 | 0.332 | 0.377 | 13 | 555 | 11 | 30 |
| `unique` | 9.01 | 2.74 | 0.371 | 0.418 | 13 | 613 | 11 | 32 |

* **Native on one thread** holds 10 to 12 MiB for every command that
  streams, at 100 MB and at 1 GB alike (13 MiB on the `long` shape). `sort` holds 78 to 80 MiB and
  writes its runs to temporary files. On six cores the peak at 1 GB is
  15 to 96 MiB from a pipe and 19 to 97 MiB from a file, `sort` being
  the largest.
* **Perl** holds 13 to 18 MiB where it streams (23 MiB on the `long`
  shape), 879 to 886 MiB to sort 100 MB
  and 561 MiB for `totable`, both of which keep every record. Its CPU
  seconds equal its wall time: one thread, never waiting.
* **TypeScript** reads a named file whole: 609 to 936 MiB for the 100 MB
  file, six to ten times its size. From a pipe it holds 126 to 141 MiB
  for most commands, but 650 to 662 MiB for `sort`, 818 MiB for
  `totable` and 1,162 MiB for `fromcsv`. Its CPU seconds are 1.05 to 1.25 times its
  wall time.

## Outputs

After the timed runs every implementation ran once more with its output
kept, and each output was compared with that of native `-j 1`:

| Verdict | Meaning |
| --- | --- |
| same bytes | The two outputs are the same file. |
| same values | Every record holds the same values in the same order. The bytes differ in the order of the keys or in how a number is spelled (`1.0` and `1`). |
| same to 15 digits | The same once every float is rounded to 15 significant digits. In CSV, tables and `eval` lines every cell is text, so there a cell that reads as a number is compared as that number. |
| same with strings as numbers | The same once, after that rounding, a string that is a number is read as that number. |
| same within 1e-12 | Numbers agree to one part in 10^12. A string that is a number counts as that number here too, so this verdict can stand where one side prints a string and the other a number (finding 8). |
| other order | Added to a verdict when the records match but arrive in another order. |
| **differs** | None of the above. |

| Command | Input | Native all vs `-j 1` | Perl vs native | TS vs native |
| --- | --- | --- | --- | --- |
| `grep` | file | same bytes | same with strings as numbers | same to 15 digits |
| `grep` | pipe | same bytes | same with strings as numbers | same to 15 digits |
| `xform` | file | same bytes | same with strings as numbers | **differs** |
| `xform` | pipe | same bytes | same with strings as numbers | **differs** |
| `eval` | file | same bytes | same bytes | same to 15 digits |
| `eval` | pipe | same bytes | same bytes | same to 15 digits |
| `tocsv` | file | same bytes | same bytes | **no output** |
| `tocsv` | pipe | same bytes | same bytes | same to 15 digits |
| `fromcsv` | file | same bytes | **differs** | same values |
| `fromcsv` | pipe | same bytes | **differs** | same values |
| `fromsplit` | file | same bytes | same values | same values |
| `fromsplit` | pipe | same bytes | same values | same values |
| `join` | file | same bytes | same values | **no output** |
| `join` | pipe | same bytes | same values | same to 15 digits |
| `sort, number` | file | same bytes | same values | same to 15 digits |
| `sort, number` | pipe | same bytes | same values | same to 15 digits |
| `sort, text` | file | same bytes | same values | same to 15 digits |
| `sort, text` | pipe | same bytes | same values | same to 15 digits |
| `collate` | file | same bytes | same values | same to 15 digits |
| `collate` | pipe | same bytes | same values | same to 15 digits |
| `collate, 2 keys` | file | same bytes | same within 1e-12 | same within 1e-12, other order |
| `collate, 2 keys` | pipe | same bytes | same within 1e-12 | same within 1e-12, other order |
| `multiplex` | file | same bytes | same bytes | same bytes |
| `multiplex` | pipe | same bytes | same bytes | same bytes |
| `totable` | file | same bytes | same bytes | **no output** |
| `totable` | pipe | same bytes | same bytes | same to 15 digits |
| `chain` | file | same bytes | same with strings as numbers | **differs** |
| `chain` | pipe | same bytes | same with strings as numbers | **differs** |

Native on all cores printed the bytes of `-j 1` in every row of every
table in this report, at every thread count measured.

### What differs, by command

One row for each pair whose bytes differ, on the 100 MB input. **Units**
are records, CSV rows or table rows. For a row marked **differs** the
count is of units that differ by more than rounding, otherwise of units
that are not exactly equal in place. `a ¦ b` shows native on the left. A
pipe row is listed only where it differs from the file row. The examples
were taken in a second pass over the same inputs (block `detail`).

| Command | Input | Output of | Against native | Units that differ | First difference |
| --- | --- | --- | --- | --- | --- |
| `grep` | file | Perl | same with strings as numbers | 23571 of 198850 | `unit 8: value: "57.442" ¦ 57.442` |
| `grep` | file | TS | same to 15 digits | 172078 of 198850 | `unit 1: latency: 123.801961149646 ¦ 123.80196114964559; value: 82.6852124672038 ¦ 82.68521246720381` |
| `xform` | file | Perl | same with strings as numbers | 44717 of 397312 | `unit 4: value: "36.569" ¦ 36.569` |
| `xform` | file | TS | **differs** | 49664 of 397312 | `unit 4: adjusted: 37.569 ¦ "36.5691"` |
| `eval` | file | TS | same to 15 digits | 278390 of 397312 | `unit 1: ["64.7665529666325"] ¦ ["64.76655296663247"]` |
| `tocsv` | file | TS | **no output** | all 397313 |  |
| `tocsv` | pipe | TS | same to 15 digits | 271697 of 397313 | `unit 2: ["0", "t0", "32.3832764833162", "GET /api/v1/orders/0/items?origin=gamma&page=0 HTTP/1.1"] ¦ ["0", "t0", "32.38327648331624", "GET /api/v1/ord …` |
| `fromcsv` | file | Perl | **differs** | 173160 of 1212416 | `unit 2: <not JSON>: <absent> ¦ "{\"text\":\"GET /api/v2/orders/1/items?origin=délta&page=1 HTTP/1.1\",\"value\":\"15.084917392450192\",\"team\":\"t1\" …` |
| `fromcsv` | file | TS | same values | 0 of 1212416 | `line 1: {"id":"0","team":"t0","text":"GET /api/v1/orders/0/items?origin=gamma&page=0 HTTP/1.1","value":"32.38327648331624"} ¦ {"id":"0","team":"t0","v …` |
| `fromsplit` | file | Perl | same values | 0 of 1212416 | `line 1: {"id":"0","team":"t0","text":"GET /api/v1/orders/0/items?origin=gamma&page=0 HTTP/1.1","value":"32.38327648331624"} ¦ {"value":"32.38327648331 …` |
| `fromsplit` | file | TS | same values | 0 of 1212416 | `line 1: {"id":"0","team":"t0","text":"GET /api/v1/orders/0/items?origin=gamma&page=0 HTTP/1.1","value":"32.38327648331624"} ¦ {"id":"0","team":"t0","v …` |
| `join` | file | Perl | same values | 0 of 397312 | `line 1: {"host":"h0","id":0,"label":0,"name":"gamma","note":null,"ok":false,"tags":["api","orders","0"],"team":"t0","text":"GET /api/v1/orders/0/items …` |
| `join` | file | TS | **no output** | all 397312 |  |
| `join` | pipe | TS | same to 15 digits | 346678 of 397312 | `unit 1: value: 32.3832764833162 ¦ 32.38327648331624` |
| `sort, number` | file | Perl | same values | 0 of 397312 | `line 1: {"host":"h108","id":447,"name":"عربي","nested":{"x":43,"y":"zzzzzzzzzzzzzzz"},"ok":true,"tags":["api","orders","5"],"team":"t15","text":"GET / …` |
| `sort, number` | file | TS | same to 15 digits | 346678 of 397312 | `unit 195: latency: 607.538028148763 ¦ 607.5380281487631; value: 0.0157878956279944 ¦ 0.01578789562799443` |
| `sort, text` | file | Perl | same values | 0 of 397312 | `line 1: {"host":"h0","id":0,"name":"gamma","note":null,"ok":false,"tags":["api","orders","0"],"team":"t0","text":"GET /api/v1/orders/0/items?origin=ga …` |
| `sort, text` | file | TS | same to 15 digits | 346678 of 397312 | `unit 1: value: 32.3832764833162 ¦ 32.38327648331624` |
| `collate` | file | Perl | same values | 0 of 16 | `line 1: {"count":24832,"max_value":99.0641958188322,"sum_value":1218685.99924994,"team":"t0"} ¦ {"max_value":99.0641958188322,"count":24832,"sum_value …` |
| `collate` | file | TS | same to 15 digits | 14 of 16 | `unit 1: max_value: 99.0641958188322 ¦ 99.06419581883222; sum_value: 1218685.99924994 ¦ 1218685.9992499447` |
| `collate, 2 keys` | file | Perl | same within 1e-12 | 938 of 1808 | `unit 1: avg_value: 43.6455768032321 ¦ 43.6455768032322` |
| `collate, 2 keys` | file | TS | same within 1e-12, other order | 1807 of 1808 | `unit 1: avg_value: 43.6455768032321 ¦ 43.645576803232245; max_value: 97.1613068712553 ¦ 97.16130687125532` |
| `totable` | file | TS | **no output** | all 397313 |  |
| `totable` | pipe | TS | same to 15 digits | 271697 of 397313 | `unit 2: ["0", "t0", "32.3832764833162"] ¦ ["0", "t0", "32.38327648331624"]` |
| `chain` | file | Perl | same with strings as numbers | 23571 of 198850 | `unit 8: value: "57.442" ¦ 57.442` |
| `chain` | file | TS | **differs** | 25608 of 198850 | `unit 3: adjusted: 58.71 ¦ "57.7101"` |

### Shapes and small inputs

| Command | Input | Native all vs `-j 1` | Perl vs native | TS vs native |
| --- | --- | --- | --- | --- |
| `grep`, flat | file | same bytes | same values | same values |
| `grep`, wide | file | same bytes | same values | same values |
| `grep`, deep | file | same bytes | same values | same values |
| `grep`, strings | file | same bytes | same values | same values |
| `grep`, numbers | file | same bytes | same values | same values |
| `grep`, long | file | same bytes | same values | same values |
| `grep`, log | file | same bytes | same values | same values |
| `grep`, mixed | file | same bytes | same values | same values |
| `grep`, unique | file | same bytes | same values | same values |
| `grep`, empty | file | same bytes | same bytes | same bytes |
| `sort, number`, empty | file | same bytes | same bytes | same bytes |
| `collate`, empty | file | same bytes | same values | **no output** |
| `tocsv`, empty | file | same bytes | same bytes | same bytes |
| `grep`, 1 record, 209 bytes | file | same bytes | same bytes | same bytes |
| `sort, number`, 1 record, 209 bytes | file | same bytes | same values | same to 15 digits |
| `collate`, 1 record, 209 bytes | file | same bytes | same values | same to 15 digits |
| `tocsv`, 1 record, 209 bytes | file | same bytes | same bytes | **no output** |
| `grep`, 64 KiB | file | same bytes | same with strings as numbers | same to 15 digits |
| `sort, number`, 64 KiB | file | same bytes | same values | same to 15 digits |
| `collate`, 64 KiB | file | same bytes | same values | same to 15 digits |
| `tocsv`, 64 KiB | file | same bytes | same bytes | **no output** |
| `grep`, 2.0 MiB | file | same bytes | same with strings as numbers | same to 15 digits |
| `sort, number`, 2.0 MiB | file | same bytes | same values | same to 15 digits |
| `collate`, 2.0 MiB | file | same bytes | same values | same to 15 digits |
| `tocsv`, 2.0 MiB | file | same bytes | same bytes | **no output** |
| `grep`, 16.8 MiB | file | same bytes | same with strings as numbers | same to 15 digits |
| `sort, number`, 16.8 MiB | file | same bytes | same values | same to 15 digits |
| `collate`, 16.8 MiB | file | same bytes | same values | same to 15 digits |
| `tocsv`, 16.8 MiB | file | same bytes | same bytes | **no output** |

### Which one is right

Ben's rule is correctness over Perl quirks, with the same interface as
the goal. By that rule:

1. **TypeScript ignores the file operand of `tocsv`, `totable` and
   `join`.** It reads standard input instead, so with a file name and an
   empty standard input it prints nothing and exits 0, also when the file
   does not exist. Native and Perl read the file. The dispatcher hands
   file operands only to commands it marks as wanting input
   (`src/cli/dispatcher.ts`). **Native and Perl are right.** The binary of
   v0.1.17 does the same.
2. **TypeScript `xform '{{adjusted}} = {{value}} + 1'` appends instead
   of adding** when `value` is a string: `"36.569"` gives `"36.5691"`
   where native and Perl give `37.569`. That is 49,664 records of
   397,312 here, and the same in `chain`. TypeScript snippets are
   JavaScript, so the same command line means something else. `--lang perl`
   is the way to get Perl's meaning, and in the release binary it fails
   with `Can't open perl script "/$bunfs/root/perl/runner.pl"`. **Native
   and Perl are right** for a Perl-recs command line.
3. **Perl `fromcsv` writes invalid UTF-8.** A field whose non-ASCII
   characters all fit in Latin-1 comes out as single bytes (`délta` as
   `d\xe9lta`), which no JSON reader accepts, and other non-ASCII fields
   print a `Wide character in print` warning each. 173,160 of 1,212,416
   records are invalid here. Perl `fromsplit` on the same file is correct.
   **Native and TypeScript are right.**
4. **Perl turns a string into a number once a snippet has used it as
   one.** After `grep '{{value}} > 49'` the input `"value": "57.442"`
   leaves as `"value": 57.442`: 23,571 of the 198,850 records printed, and
   44,717 of 397,312 after `xform`. A string that its number does not
   spell back, such as `"57.710"`, stays a string (2,037 records). The
   encoder sees the numeric side the comparison left on the scalar.
   **Native and TypeScript are right**: a filter must not change the
   records it passes.
5. **Fifteen digits.** Native v0.1.15 and Perl print a float with 15
   significant digits, so the input `82.68521246720381` leaves as
   `82.6852124672038` from a command that never touched it. TypeScript
   prints the 17 digits. **TypeScript is right**, and native has been
   since v0.1.17, which prints an untouched number as the input wrote it
   (see below). The other way round, TypeScript prints the integer
   `12345678901234567890` as `12345678901234567000`, where native and
   Perl keep every digit.
6. **Averages.** `collate -a avg,value` over 1,808 groups: against the
   exact mean of the values, computed with rational arithmetic and printed
   with 15 digits, native is one unit off in the last digit in 29 groups,
   Perl and TypeScript in 937. Run `python3 native/bench/compare_mean.py`.
   **Native is closest**, none is exact.
7. **Order of groups.** With two keys TypeScript prints groups in the
   order they first appear. Native and Perl agree on another order.
   **Native matches Perl**, which is the interface. No order is documented.
8. **`max` of string values.** In 226 of the 1,808 groups of the two-key
   `collate` the largest value is one the input wrote as a string.
   TypeScript prints a number in all of them, `71.04` for `"71.040"`. Perl
   and native v0.1.15 print the string in 18 and a number in 208: the
   string survives only where its number does not spell it back (finding
   4). Native v0.1.17 prints the string in all 226. **Native v0.1.17 is
   right**: the largest value is one of the values. The Perl and
   TypeScript columns of the verdict tables do not show this difference:
   `same within 1e-12` reads a string that is a number as that number.
9. **`collate` on empty input.** Native and Perl print one record,
   `{"count":null,"max_value":null,"sum_value":null}`. TypeScript prints
   nothing. Native follows Perl here, and neither is clearly right: a
   count of nothing is 0, not null. This one needs a decision.
10. **Key order and spelling, never the same bytes as Perl.** Native
    prints keys sorted, TypeScript in input order, Perl in hash order,
    which changes from run to run, so no implementation can match Perl's
    bytes for a record of more than one key. TypeScript also leaves a CSV
    field with a space unquoted where native and Perl quote it. Both are
    valid CSV. These are the rows marked `same values`.
11. **`grep` that matches nothing** exits 1 in all three.

## What Perl or TypeScript lacks

Commands, from `recs -l` of native and Perl and `recs help` of
TypeScript, each then tried:

* **Perl lacks 15 commands that native has**: `asofjoin`, `expandjson`,
  `fromarchive`, `fromarrow`, `fromfixed`, `fromparquet`, `fromxls`,
  `parsedate`, `toarrow`, `tochart`, `tofiles`, `toindex`, `tojsonl`,
  `toparquet` and `validate`. Native has every Perl command.
* **TypeScript has no Arrow or Parquet of its own.** `fromarrow`,
  `fromparquet`, `toarrow` and `toparquet` hand over to a native binary
  named by `RECS_NATIVE` and fail without it. `toarrow` and `toparquet`
  are also missing from `recs help`. `recs examples` and `recs story`
  answer `documentation not found` in the release binary.
* **Native's own list is short by four**: `recs -l` leaves out
  `expandjson`, `fromxls`, `parsedate` and `tochart`, which it runs.

Flags and spellings met in this measurement:

* **`-j N`** exists only in native. TypeScript answers
  `Unknown option: -j` and exits 1. Perl takes the number for a file name
  (`Can't open 2: No such file or directory`) and fails.
* **Inner commands of `chain` and `multiplex`.** Perl and native write
  `chain recs-grep ... | recs-xform ...` and
  `multiplex -n 1000 recs-collate -a count`. TypeScript wants
  `chain grep ... | xform ...` and `multiplex -n 1000 -- collate -a count`.
  Given the Perl spelling, TypeScript `chain` prints nothing and exits 0,
  and `multiplex` fails with `Unknown option: -a`, or with `--` and the
  `recs-` prefix prints nothing and exits 0. Given the TypeScript
  spelling, Perl and native fail with a message. A Perl-recs command line
  with `chain` or `multiplex` does not run in TypeScript, and the silent
  empty output is the dangerous half of that.
* **`--lang perl`** in TypeScript `xform`, `grep` and `eval` fails in the
  release binary (finding 2).
* Every other flag in the fourteen command lines exists in all three.

## The release after: v0.1.17

PR 132 merged while this measurement ran and became release v0.1.17,
`recs/4.0.25 (native, commit d64754057cf3)`. A spot check followed on the
same machine: the fourteen commands at 1 GB from a regular file, three
runs of v0.1.15 and then three of v0.1.17 in each cell, and the outputs
at 100 MB. Perl and
TypeScript in these tables are the versions above. The TypeScript binary
of v0.1.17 was tried by hand for findings 1 and 2, which it keeps, and
was not timed. Release v0.1.18 followed the same evening. It changes the
Windows installer only and was not measured.

What moved:

* **Faster on one thread, 5 of 14 commands:** `tocsv` by 25%, `xform` by
  21%, `grep` by 14%, both sorts by 11%. On six cores `tocsv`, `xform`
  and `grep` keep 14% to 22% and the sorts are unchanged.
* **Slower on one thread, 9 of 14:** `collate` by 16%, `multiplex` by
  15%, `chain` by 9%, `collate` with two keys and `totable` by 6%,
  `fromcsv` by 5%, `fromsplit` and `join` by 4%, `eval` by 3%. The three
  runs of every one-thread cell lie within 3% of each other, so these are
  differences between the two binaries in this run.
* **On six cores:** `collate` is 32% slower (0.77 s to 1.02 s), `collate`
  with two keys 13%, `join` and `chain` 9%, `multiplex` 8%, `fromcsv` and
  `totable` 5%, `eval` 4%, and `fromsplit` is unchanged. The runs of a
  six-core cell spread up to 8% (22% in one `fromsplit` cell). The two
  `collate` changes are the clearest. The runs of `fromcsv` and of `join`
  do not overlap between the two releases either.
* Nothing here says why a command became slower.
* **Numbers as the input wrote them.** v0.1.17 prints a number that the
  command did not change with the digits of the input,
  `82.68521246720381` where v0.1.15 printed `82.6852124672038`. That is
  the whole difference from v0.1.15 in `grep`, `xform`, `tocsv`, `join`,
  both sorts, `totable` and `chain`, and it makes native equal to
  TypeScript value for value in `grep` and both sorts. Computed numbers
  (sums, averages, `value + 1`) still print 15 digits.
* **`max` keeps a string** (finding 8), which is why `collate` now
  compares as `same with strings as numbers` against v0.1.15 and Perl.
* **Same bytes as v0.1.15:** `eval`, `fromcsv`, `fromsplit`, `multiplex`.
  All six cores still print the bytes of `-j 1` in all fourteen rows.

**Change** is the time of v0.1.17 against v0.1.15, negative when faster.
**Spread** is the widest of the four cells. The three output columns
compare with v0.1.17 on one thread, at 100 MB.

| Command | Measured `-j 1` | Later `-j 1` | Change | Measured, all | Later, all | Change | Spread | Output: measured vs later | Perl vs later | TS vs later |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `grep` | 2.42 | 2.09 | -14% | 0.455 | 0.393 | -14% | 2% | same to 15 digits | same with strings as numbers | same values |
| `xform` | 3.66 | 2.89 | -21% | 0.680 | 0.539 | -21% | 2% | same to 15 digits | same with strings as numbers | **differs** |
| `eval` | 1.96 | 2.01 | +3% | 0.366 | 0.380 | +4% | 3% | same bytes | same bytes | same to 15 digits |
| `tocsv` | 1.82 | 1.36 | -25% | 0.342 | 0.267 | -22% | 3% | same to 15 digits | same to 15 digits | **no output** |
| `fromcsv` | 1.70 | 1.79 | +5% | 0.336 | 0.352 | +5% | 2% | same bytes | **differs** | same values |
| `fromsplit` | 1.70 | 1.78 | +4% | 0.349 | 0.350 | +0% | 22% | same bytes | same values | same values |
| `join` | 12.5 | 13.0 | +4% | 2.41 | 2.63 | +9% | 7% | same to 15 digits | same to 15 digits | **no output** |
| `sort, number` | 6.00 | 5.36 | -11% | 3.35 | 3.36 | +0% | 2% | same to 15 digits | same to 15 digits | same values |
| `sort, text` | 7.48 | 6.64 | -11% | 3.99 | 3.94 | -1% | 3% | same to 15 digits | same to 15 digits | same values |
| `collate` | 2.13 | 2.47 | +16% | 0.773 | 1.02 | +32% | 2% | same with strings as numbers | same with strings as numbers | same with strings as numbers |
| `collate, 2 keys` | 10.1 | 10.7 | +6% | 3.10 | 3.50 | +13% | 2% | same with strings as numbers | same within 1e-12 | same within 1e-12, other order |
| `multiplex` | 7.82 | 9.00 | +15% | 1.52 | 1.63 | +8% | 8% | same bytes | same bytes | same bytes |
| `totable` | 9.24 | 9.80 | +6% | 3.42 | 3.59 | +5% | 4% | same to 15 digits | same to 15 digits | **no output** |
| `chain` | 7.10 | 7.73 | +9% | 1.31 | 1.43 | +9% | 8% | same to 15 digits | same with strings as numbers | **differs** |

`a ¦ b` shows v0.1.17 on the left.

| Command | Input | Output of | Against the later release | Units that differ | First difference |
| --- | --- | --- | --- | --- | --- |
| `grep` | file | measured release | same to 15 digits | 172078 of 198850 | `unit 1: latency: 123.80196114964559 ¦ 123.801961149646; value: 82.68521246720381 ¦ 82.6852124672038` |
| `grep` | file | Perl | same with strings as numbers | 181778 of 198850 | `unit 1: latency: 123.80196114964559 ¦ 123.801961149646; value: 82.68521246720381 ¦ 82.6852124672038` |
| `grep` | file | TS | same values | 0 of 198850 | `line 1: {"host":"h8","id":8,"latency":123.80196114964559,"name":"délta","nested":{"x":8,"y":"zzzzzzzz"},"ok":true,"tags":["api","orders","8"],"team":" …` |
| `xform` | file | measured release | same to 15 digits | 346678 of 397312 | `unit 1: value: 32.38327648331624 ¦ 32.3832764833162` |
| `xform` | file | Perl | same with strings as numbers | 364720 of 397312 | `unit 1: value: 32.38327648331624 ¦ 32.3832764833162` |
| `xform` | file | TS | **differs** | 49664 of 397312 | `unit 4: adjusted: 37.569 ¦ "36.5691"` |
| `eval` | file | TS | same to 15 digits | 278390 of 397312 | `unit 1: ["64.7665529666325"] ¦ ["64.76655296663247"]` |
| `tocsv` | file | measured release | same to 15 digits | 271697 of 397313 | `unit 2: ["0", "t0", "32.38327648331624", "GET /api/v1/orders/0/items?origin=gamma&page=0 HTTP/1.1"] ¦ ["0", "t0", "32.3832764833162", "GET /api/v1/ord …` |
| `tocsv` | file | Perl | same to 15 digits | 271697 of 397313 | `unit 2: ["0", "t0", "32.38327648331624", "GET /api/v1/orders/0/items?origin=gamma&page=0 HTTP/1.1"] ¦ ["0", "t0", "32.3832764833162", "GET /api/v1/ord …` |
| `tocsv` | file | TS | **no output** | all 397313 |  |
| `fromcsv` | file | Perl | **differs** | 173160 of 1212416 | `unit 2: <not JSON>: <absent> ¦ "{\"id\":\"1\",\"text\":\"GET /api/v2/orders/1/items?origin=délta&page=1 HTTP/1.1\",\"team\":\"t1\",\"value\":\"15.0849 …` |
| `fromcsv` | file | TS | same values | 0 of 1212416 | `line 1: {"id":"0","team":"t0","text":"GET /api/v1/orders/0/items?origin=gamma&page=0 HTTP/1.1","value":"32.38327648331624"} ¦ {"id":"0","team":"t0","v …` |
| `fromsplit` | file | Perl | same values | 0 of 1212416 | `line 1: {"id":"0","team":"t0","text":"GET /api/v1/orders/0/items?origin=gamma&page=0 HTTP/1.1","value":"32.38327648331624"} ¦ {"id":"0","text":"GET /a …` |
| `fromsplit` | file | TS | same values | 0 of 1212416 | `line 1: {"id":"0","team":"t0","text":"GET /api/v1/orders/0/items?origin=gamma&page=0 HTTP/1.1","value":"32.38327648331624"} ¦ {"id":"0","team":"t0","v …` |
| `join` | file | measured release | same to 15 digits | 346678 of 397312 | `unit 1: value: 32.38327648331624 ¦ 32.3832764833162` |
| `join` | file | Perl | same to 15 digits | 346678 of 397312 | `unit 1: value: 32.38327648331624 ¦ 32.3832764833162` |
| `join` | file | TS | **no output** | all 397312 |  |
| `sort, number` | file | measured release | same to 15 digits | 346678 of 397312 | `unit 195: latency: 607.5380281487631 ¦ 607.538028148763; value: 0.01578789562799443 ¦ 0.0157878956279944` |
| `sort, number` | file | Perl | same to 15 digits | 346678 of 397312 | `unit 195: latency: 607.5380281487631 ¦ 607.538028148763; value: 0.01578789562799443 ¦ 0.0157878956279944` |
| `sort, number` | file | TS | same values | 0 of 397312 | `line 1: {"host":"h108","id":447,"name":"عربي","nested":{"x":43,"y":"zzzzzzzzzzzzzzz"},"ok":true,"tags":["api","orders","5"],"team":"t15","text":"GET / …` |
| `sort, text` | file | measured release | same to 15 digits | 346678 of 397312 | `unit 1: value: 32.38327648331624 ¦ 32.3832764833162` |
| `sort, text` | file | Perl | same to 15 digits | 346678 of 397312 | `unit 1: value: 32.38327648331624 ¦ 32.3832764833162` |
| `sort, text` | file | TS | same values | 0 of 397312 | `line 1: {"host":"h0","id":0,"name":"gamma","note":null,"ok":false,"tags":["api","orders","0"],"team":"t0","text":"GET /api/v1/orders/0/items?origin=ga …` |
| `collate` | file | measured release | same with strings as numbers | 12 of 16 | `unit 1: max_value: 99.06419581883222 ¦ 99.0641958188322` |
| `collate` | file | Perl | same with strings as numbers | 12 of 16 | `unit 1: max_value: 99.06419581883222 ¦ 99.0641958188322` |
| `collate` | file | TS | same with strings as numbers | 14 of 16 | `unit 1: sum_value: 1218685.99924994 ¦ 1218685.9992499447` |
| `collate, 2 keys` | file | measured release | same with strings as numbers | 1412 of 1808 | `unit 1: max_value: 97.16130687125532 ¦ 97.1613068712553` |
| `collate, 2 keys` | file | Perl | same within 1e-12 | 1523 of 1808 | `unit 1: avg_value: 43.6455768032321 ¦ 43.6455768032322; max_value: 97.16130687125532 ¦ 97.1613068712553` |
| `collate, 2 keys` | file | TS | same within 1e-12, other order | 1807 of 1808 | `unit 1: avg_value: 43.6455768032321 ¦ 43.645576803232245` |
| `totable` | file | measured release | same to 15 digits | 271697 of 397313 | `unit 2: ["0", "t0", "32.38327648331624"] ¦ ["0", "t0", "32.3832764833162"]` |
| `totable` | file | Perl | same to 15 digits | 271697 of 397313 | `unit 2: ["0", "t0", "32.38327648331624"] ¦ ["0", "t0", "32.3832764833162"]` |
| `totable` | file | TS | **no output** | all 397313 |  |
| `chain` | file | measured release | same to 15 digits | 172078 of 198850 | `unit 1: latency: 123.80196114964559 ¦ 123.801961149646; value: 82.68521246720381 ¦ 82.6852124672038` |
| `chain` | file | Perl | same with strings as numbers | 181778 of 198850 | `unit 1: latency: 123.80196114964559 ¦ 123.801961149646; value: 82.68521246720381 ¦ 82.6852124672038` |
| `chain` | file | TS | **differs** | 25608 of 198850 | `unit 3: adjusted: 58.71 ¦ "57.7101"` |

## Method

* **One command.** `python3 native/bench/compare.py` downloads the native
  and TypeScript binaries of the release, checks the native archive against
  the published SHA-256, installs App::RecordStream from CPAN with
  `cpanm --notest --with-recommends -L` under `.cache/compare`, measures,
  and writes
  [`results/comparison.csv`](results/comparison.csv) (one row per
  implementation and cell, with every run),
  [`results/comparison-outputs.csv`](results/comparison-outputs.csv) (one
  row per pair of outputs) and
  [`results/comparison-versions.json`](results/comparison-versions.json).
  `--tables` prints the tables of this page from those files.
* **Inputs.** The mixed corpus is the block of 4,096 records of
  `native/bench/run.py`, about 1 MB, repeated whole, so 100 MB is 97
  blocks and 1 GB is 967. Its CSV form has shorter rows, so the same
  bytes hold three times as many records. The nine shapes come from
  `json_stream.py --generate`. Files are written to disk just before they
  are read and stay in the page cache: every run is a warm run.
* **Commands.** Those of the multicore tables:
  `grep '{{value}} > 49'`, `xform '{{adjusted}} = {{value}} + 1'`,
  `eval '{{value}} * 2'`, `tocsv -k id,team,value,text`,
  `fromcsv -k id,team,value,text`, `fromsplit -k id,team,value,text`,
  `join team team db` against 16 records, `sort -k value=n`,
  `sort -k team,text`, `collate -k team -a count -a sum,value -a max,value`,
  `collate -k host,team -a count -a avg,value -a max,value`,
  `multiplex -n 1000 recs-collate -a count`, `totable -k id,team,value`
  and `chain recs-grep '{{value}} > 49' | recs-xform '{{adjusted}} = {{value}} + 1'`.
  TypeScript gets `multiplex -n 1000 -- collate -a count` and
  `chain grep ... | xform ...`, the only spelling it runs (see below).
  `chain` and `multiplex` take no file operand in any implementation, so
  in the file tables the file is their standard input.
* **Environment.** `LC_ALL=C`, `COLUMNS=100`, no `RECS_*` thread
  variables. TypeScript runs with `RECS_NO_UPDATE_CHECK=1`, or it starts a
  child that looks for a newer release.
* **A quiet machine.** Before each implementation of each cell the harness
  waits until everything on the machine uses less than one CPU in three
  half-second samples. A run of 0.25 s or more during which other work
  used more than one CPU is thrown away and repeated.
  Over the 452 timed rows one run was repeated. In the 326 rows whose
  runs took 0.25 s or more, other work used 0.07 CPUs in the median and
  0.99 at most. In shorter runs the figure is too coarse
  to act on: one clock tick is a large share of the run. The one-minute
  load average before each row is in the results file (0.3 to 2.8). It
  mostly counts the run that has just ended, which is why the gate reads
  CPU use and not the load average.
* **Time, CPU, memory.** Output goes to `/dev/null` in the timed runs.
  Wall time runs from before the first process starts to the exit of the
  last. CPU seconds come from `wait4`, peak memory from GNU `time`. A
  process started straight from Python reports at least Python's own
  resident set as its peak. That is part of the 14 to 19 MiB floor of
  the multicore tables: native on one thread holds 11 MiB. In the 1 GB
  table of Perl and TypeScript the start of `systemd-run`, which sets the
  memory limit, is inside the wall time.
* **Outputs.** JSON outputs are compared record by record, CSV by parsed
  row, tables by cells, `eval` by line. An output over 300 MB is compared
  by bytes, and failing that by line count only.

## Limits and what was not measured

* **One machine.** Six cores of one desktop processor, Linux x64. No ARM,
  no macOS, no machine with more cores, where the all-cores columns would
  differ most.
* **Warm files only.** Every input was in the page cache. Nothing here
  says what a cold disk costs.
* **Perl and TypeScript at 1 GB only for four commands**, `grep`, `xform`,
  `collate` and `fromcsv`, and Perl only from a file. The ratios against
  Perl and TypeScript for the other ten commands are 100 MB figures. They
  are not extrapolated. 
* **10 GB was not run** for any implementation.
* **Thread counts** `-j 2` and `-j 4` were measured for native at 1 GB
  only. Perl and TypeScript run on one thread and have no such switch.
  TypeScript's runtime has helper threads of its own: its CPU seconds
  exceed its wall time in most rows.
* **One corpus per command.** The fourteen commands ran on the mixed
  corpus only, the nine shapes with `grep` only. `sort` and `collate` on
  the shapes are in the multicore tables for native and were not repeated
  for Perl and TypeScript.
* **Small inputs** were measured from a regular file only, and each
  figure includes about a millisecond of the harness starting GNU `time`.
* **Perl at its fastest.** Cpanel::JSON::XS and Text::CSV_XS were
  installed, which a plain `cpanm App::RecordStream` does not guarantee.
  Perl with JSON::PP alone was not measured.
* **TypeScript as shipped.** Only the release binary with its bundled Bun
  was measured, not the same code under Node or a newer Bun.
* **Outputs were compared at 100 MB and below.** At 1 GB only the native
  thread counts were compared with each other, by bytes, and Perl and
  TypeScript against native by bytes or line count, except `collate`,
  whose output is small and was compared by value.
* **The v0.1.17 check** timed native only, at 1 GB from a regular file.
  The pipe, the nine shapes and the small inputs were not repeated on
  it, and the TypeScript binary of v0.1.17 was not timed.
* **Timed runs discard the output.** Writing to a terminal or a slow disk
  is not in any figure.
* **Spread.** Three runs give a median, not a distribution. In the
  100 MB and 1 GB tables, rows under 0.1 s spread 13% in the median and
  up to 26%. Read their ratios as one significant digit. Rows of a second
  or more spread 1.4% in the median. The small-input table has no spread
  column: its native rows spread far more, as the text under it says.
* **Exit codes and standard error** come from the extra run that kept the
  output, not from the timed runs. A timed run that failed would have
  been counted as a time. `stderr_lines` in the results file counts the
  first 1 MiB of standard error only.

## Run it again

```sh
python3 native/bench/compare.py                 # the main tables, about 2 h 20 min here
python3 native/bench/compare.py --blocks detail,next --next v0.1.17 --append   # about 70 min
python3 native/bench/compare.py --tables        # the tables of this page
python3 native/bench/compare_mean.py            # the exact-mean check
```

`--release` picks another release, `--bytes` and `--small-bytes` other
sizes, `--cases grep,sort-number` a subset. The run needs Linux, GNU
`time`, `curl`, `perl` with a C compiler for the CPAN modules, a user
systemd session for the memory limit, and about 10 GB of disk.
