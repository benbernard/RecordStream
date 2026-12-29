# Original test suites

The [case map](results/test-map.csv) contains **2,564 passing checks**.
Each row names the original file and case, the native harness and run
number, the command, the source of the expected result and any adaptation.
Run numbers are positions in the corresponding CI report, starting at 1.
A test that exercises multiple commands can have several rows.

## What the counts mean

All 75 Perl test files have a native counterpart. The 640 checks group
related TAP assertions on one operation, for example the return status,
message and partial record of a failing assertion. They include additional
checks of domain cast failures that the Perl tests handle inside `eval`.
They do not count each Perl module load, constructor or TAP assertion as
a separate CLI test.

| Perl harness | Checks | What runs |
|---|---:|---|
| [standalone](../../native/tests/standalone.py) | 455 | Original keeper inputs, results, supplied filenames and aggregator combine sequences, including 109 rejected casts |
| [legacy](../../native/tests/legacy.py) | 38 | Stream, assignment, DB, chain, script and site scenarios plus a Rust test of a mock process table |
| [perl_api](../../native/tests/perl_api.py) | 147 | Original Test::More bodies executed as user code with the bundled record SDK |

The [declaration inventory](../../native/tests/inventory.ts) parses all
100 TypeScript test files without executing them. After expanding the
three-language template and Explorer wiring loops, it finds **1,898 tests**.
Each name must match a native report in the same file, once per occurrence.
The 1,924 TypeScript checks include 23 extra operation calls and three
packet cases repeated by the binary packet adapter.

| TypeScript harness | Checks | What runs |
|---|---:|---|
| [ts](../../native/tests/ts.py) | 560 | 526 CLI checks plus 34 constructor, plan, duration and mock-table checks backed by Rust tests |
| [cli](../../native/tests/cli.py) | 433 | End-to-end CLI, aliases, helper and SDK assertions, binary packet fixtures and API adapters |
| [js_api](../../native/tests/js_api.ts) | 202 | Record, key, executor, operation and aggregator tests in the JS snippet SDK |
| [explorer](../../native/tests/explorer.py) | 656 | Editor state, executor, persistence and layout through an adapter to Rust test functions |
| [terminal](../../native/tests/terminal.py) | 10 | Actual executable in a private tmux server |
| [wiring](../../native/tests/wiring.py) | 56 | Source inspection of both UI trees, separate from interactive checks |
| [servers](../../native/tests/servers.py) | 7 | Original PostgreSQL and MySQL assertions against disposable servers |

## Adaptations and limits

* These are behavioral ports. Neither Perl module loading nor React
  component import graphs have a Rust CLI equivalent. Successful execution
  checks construction. The upstream check that an **unpacked Perl** build
  lacks a fatpack marker applies only to that build. The native checks
  cover the packaged command, script arguments and module lookup.
  The original named Executor argument is supplied as a snippet variable.
  The Perl packet suite skips a blessed DNS object it cannot serialize.
  The replay checks CLI null and the packet adapter checks decoded DNS.
* The Perl keeper compares scalar strings. The separate
  [differential suite](coverage.md) checks raw bytes and status. The
  standalone fixture collectors are [collect.sh](../../native/tests/collect.sh)
  and [aggregate.sh](../../native/tests/aggregate.sh). Their inputs and
  expected outputs come from the Perl tests and reference modules.
  Two SQLite fixtures call the Perl operation directly with the query after
  `--dbfile`. The public Perl CLI rejects that order. The adapter first checks
  the literal invocation for an error, then moves the query before the
  connection options and checks the original result rows.
* [collect_ts.py](../../native/tests/collect_ts.py) records the original
  operation calls and assertions, with live DB discovery disabled.
  Tests of the TS `--perfect` grouping flag and late `--dbfile` queries use
  `--ts`. Perl treats the former as a filename and rejects the latter.
  The collector records a Perl reference for 47 calls where the TS expectations
  differ. One `parsedate` exception uses the TS CLI's error handling.
  The library CSV expectation of numeric `30` becomes the string `"30"`
  produced by both CLIs. Two test-only chain stages use equivalent public
  expressions. Rust's DB and process tests use plans and mock tables
  where the originals replace their drivers.
* An adapter check proves the tested method or behavior, not every
  implementation detail of a library. JS, Perl and Python SDK tests run
  user code in interpreters. The PATH used by isolated CLI tests excludes
  the legacy recs programs. Explicitly requested child programs such as
  Unix grep and interpreter paths are supplied separately. The native
  editor has its own renderer. Timers in adapter tests use the test clock.
  Comparisons of Rust source references cannot test screen rendering.
* These counts exclude the differential cases, mixed workload checks,
  extra database comparisons and benchmarks. Adding the totals would
  double-count substantial overlap.

## Reproduce

Run the checks in [the workflow](../../.github/workflows/native.yml).
The `native-checks` artifact holds the JSON reports and the generated CSV.
From the repository root with Bun and the locked dependencies installed,
run the following against a directory containing those reports.

```sh
python3 native/tests/mapping.py REPORT_DIRECTORY --output test-map.csv
```

The mapper fails on a missing file, missing TS case, missing replay,
missing Perl keeper case or a failed check. It does not infer how many
individual TAP assertions a grouped Perl operation invoked.

## Running without a legacy CLI

[isolated.py](../../native/tests/isolated.py) installs a single executable
in a temporary directory and points PATH at that directory. It does not
pass any interpreter overrides. Every command must produce a specified
output fragment or artifact and the expected exit code. Each stderr stream
must consist solely of the Rust trace. The [54 results](results/isolated.json)
cover every name in the Perl command inventory, four more TS data commands,
a second SQLite read, configuration, Explorer list, version and TS help.
The generator explicitly requests a shell builtin. The MongoDB endpoint is
a test fixture on loopback. No machine database is involved. This proves
one working invocation per command. It does not establish option parity.
