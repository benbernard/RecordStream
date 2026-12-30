# Choosing a parser for recs

Sources checked 2026-12-28. A recs command often needs only one key, yet it must
notice a broken value **after** that key. It may also have to unescape text,
mutate arbitrary keys, preserve numeric strings and print deterministic JSON.
That makes it important to separate three different measurements.

## Measurements on recs records

Run from the repository root on Linux with Rust, GCC, G++, curl and Python 3.

```sh
bash native/bench/parsers/build.sh
python3 native/bench/parsers/run.py --cpu 0 --output parsers.csv
```

The [raw CSV](results/parsers.csv) includes min, median and max decimal MB/s,
input size and checksums. These are **single-core, in-memory** rates on a
Ryzen 7 5800X, Linux x86-64, CPU 0. A separate file benchmark used CPUs 2–7
during collection, so shared cache and clock variation remain possible.
The driver generates about 2 MB per shape, runs one warmup and nine timed
passes, then deletes the data. JSON rates exclude the LF separator.
Each parse builds a dynamic document per line and reads the final `value`
integer. Each projection seeks that same key without materializing the whole
record. Both must reproduce the generator's sum. Writers serialize prebuilt
documents, counting output bytes for repeatability. Rates use input bytes
even when number spelling changes. These checks prevent dead-code elimination.
They do not establish identical output or rejection of malformed data.

The C++ driver reuses a parser and padded input for simdjson 5.6.0, uses
`minify` on its DOM to write, and allocates and frees a document per line for
yyjson 0.13.0. Rust simd-json gets a timed scratch copy for its destructive
parser. Other Rust readers borrow immutable input. The Rust lockfile pins
dependencies. The comparison includes these API costs, excludes disk and
process startup, and does not reorder keys. Full parse includes lookup, so
slow lookups can also affect the rankings. The microbenchmark deliberately
uses each library's own DOM. Deserializing into a sorted Rust map has a
different cost.

Shapes are short flat objects, 96 extra keys, 36 nested object/array pairs, a
32 KiB ASCII field, repeated escaped controls and quotes, 100 floating-point
values, and repeated CJK, emoji, combining, Indic and Arabic text. The common
keys are id, group and value. Medians below are in MB/s.

### Full parse

| Library | Flat | Wide | Nested | Long | Escapes | Numbers | UTF-8 |
|---|---:|---:|---:|---:|---:|---:|---:|
| serde_json | 197 | 129 | 134 | 6783 | 212 | 488 | 1190 |
| simd-json | 173 | 546 | 129 | 5874 | 424 | 632 | 2609 |
| sonic-rs | 312 | 1587 | 533 | 9976 | 1501 | 1190 | 4781 |
| jiter | 270 | 554 | 125 | 21401 | 331 | 727 | 1460 |
| simdjson | 861 | 1647 | 657 | 10597 | 3135 | 1501 | 6130 |
| yyjson | 1062 | 2753 | 759 | 5243 | 826 | 1377 | 3451 |

### Single-field projection

| Library | Flat | Wide | Nested | Long | Escapes | Numbers | UTF-8 |
|---|---:|---:|---:|---:|---:|---:|---:|
| sonic-rs | 240 | 903 | 493 | 8289 | 235 | 960 | 4032 |
| jiter | 748 | 1336 | 1143 | 28475 | 2195 | 1849 | 13375 |
| simdjson | 1535 | 4437 | 1419 | 14405 | 10437 | 6022 | 8043 |

### Serialization

| Library | Flat | Wide | Nested | Long | Escapes | Numbers | UTF-8 |
|---|---:|---:|---:|---:|---:|---:|---:|
| serde_json | 551 | 976 | 133 | 4232 | 1297 | 986 | 3438 |
| simd-json | 522 | 693 | 279 | 26856 | 416 | 671 | 9641 |
| sonic-rs | 614 | 1205 | 284 | 22036 | 2500 | 914 | 10007 |
| jiter | 937 | 2341 | 442 | 13789 | 2965 | 956 | 9356 |
| simdjson | 732 | 1929 | 779 | 12957 | 1011 | 1046 | 9576 |
| yyjson | 1354 | 2988 | 1093 | 39710 | 2136 | 1129 | 13810 |

## Reading the results

* yyjson leads on flat, wide and nested DOMs, simdjson leads on escaped,
  numeric and multilingual documents, and jiter excels at long strings.
  For a portable dynamic Rust DOM, sonic-rs has a large advantage over
  serde_json on six of seven shapes. For flat records, even a fast DOM pays
  for many allocations that a grep can avoid.
* simdjson On-Demand wins five projections. Skipping the conversion of
  irrelevant values is especially valuable for numeric arrays. jiter leads
  on long strings and UTF-8. A projected value alone cannot certify every
  token, duplicate name and trailing byte. These results motivate borrowing
  untouched slices **after checking them**, with a general decoder for
  escapes and complex types.
* yyjson leads on six write workloads. The cost of emitting into Rust-owned
  buffers and sorting every object was outside that test. Binding C would
  also require managing document lifetimes through mutation, preserving
  Perl scalar types and ordering, and distributing that code for all five
  targets. The current implementation borrows validated flat fields and
  emits sorted keys directly. It uses Rust and sonic-rs for general records.
  A full end-to-end yyjson binding remains an untested optimization. There
  is no evidence here that Rust dominates C or C++ across document shapes.
* Simple four-field CSV parsed at 859 MB/s with csv and 1,247 with simd-csv.
  Quoted multiline UTF-8 rows parsed at 792 and 782 respectively. Writers
  achieved 622/947 and 598/783 MB/s. CSV measures the whole stream and counts
  fields, with a reused byte record. [csv-core](https://docs.rs/csv-core/)
  provides a state machine. [simd-csv](https://github.com/medialab/simd-csv)
  accelerates delimiter scans. Preserve a separate simple-row path and use
  quote-aware parsing when fields span lines. Text::CSV's whitespace,
  escaping and quote policy also matters on output.

## What transfers from current work

[Langdale and Lemire](https://arxiv.org/abs/1902.08318) classify bytes in
parallel, combine masks for escaped quotes and string regions, validate UTF-8
and build an index of structural positions. Stage two consumes that index.
[On-Demand](https://arxiv.org/abs/2312.17149) delays conversion until field
access. [simdjson's release notes](https://github.com/simdjson/simdjson/releases)
also cover key selection and serialization. Its
[many-document interface](https://github.com/simdjson/simdjson/blob/master/doc/parse_many.md)
can overlap indexing and consumption.
[Champagne Gareau and Lemire](https://www.jaelgareau.com/en/publication/gareau_lemire-vldb26/)
report over 100 GB/s on many-core hardware for streams. That number is
workload and machine specific. With JSONL, a literal LF is forbidden inside
a JSON string. Adjacent recs workers can independently advance to the same
line boundary, parse disjoint ranges, then emit in order. Overlap is bounded.
If a boundary is uncertain the batch returns to buffered reading. Applying
the same split blindly to CSV would corrupt quoted multiline fields.

[Mison](https://www.microsoft.com/en-us/research/publication/mison-fast-json-parser-data-analytics/)
uses structural information and predicted field locations for analytics.
[Pison](https://github.com/AutomataLab/Pison) parallelizes construction of
structural indexes. [JSONSki](https://github.com/AutomataLab/JSONSki) skips
irrelevant subtrees with bit-parallel operations while streaming JSONPath.
Speculative chunk starts need reconciliation for string and nesting state
in arbitrary JSON. For line-delimited objects use the framing guarantee.
For field predictions always check the key, bounds and complete syntax.
Building a reusable index pays off more for repeated queries than a
one-pass command.

### Libraries and trade-offs

* [yyjson](https://github.com/ibireme/yyjson/releases) offers compact C
  documents and separate mutable APIs. [Glaze](https://github.com/stephenberry/glaze)
  specializes C++ reads and writes for known types.
  [RapidJSON SAX](https://github.com/Tencent/rapidjson/blob/master/doc/sax.md)
  emits events to handlers. Typed benchmark wins such as the
  [Glaze comparison](https://github.com/stephenberry/json_performance)
  need a schema. Most recs commands discover keys at runtime.
* [serde_json](https://github.com/serde-rs/json-benchmark) is a useful
  general baseline. [simd-json](https://github.com/simd-lite/simd-json)
  can unescape in mutable storage. [sonic-rs](https://github.com/cloudwego/sonic-rs)
  combines SIMD with a dynamic value, lazy getters and Serde.
  [jiter](https://github.com/pydantic/jiter) supports iterative consumption
  and skipping, also used in Python. [orjson's build](https://github.com/ijl/orjson/blob/master/build.rs)
  illustrates combining a Rust Python extension with yyjson. Converting a
  document to Python objects adds costs outside a C parser microbenchmark.
* Go [Sonic](https://github.com/bytedance/sonic) uses JIT specialization
  and SIMD assembly. Compilation and warm caches matter for a short-lived
  process. [jsoniter](https://github.com/json-iterator/go) illustrates a
  streaming API and cached type-specific encoders. The Go repository is
  archived. [Zig comparisons](https://github.com/KercyDing/json-bench)
  and [simdjson-zig](https://github.com/rs-spyy/simdjson-zig) show the
  same choice between typed parsing, dynamic allocation and SIMD scanning.
  These projects inform the design. Only libraries in the tables were timed.
* [fast_float](https://github.com/fastfloat/fast_float) accelerates correctly
  rounded decimal input. [Ryū](https://github.com/ulfjack/ryu),
  [Dragonbox](https://github.com/jk-jeon/dragonbox) and
  [zmij](https://github.com/vitaut/zmij) address shortest round-tripping
  decimal output. Perl's chosen precision, zeroes, exponent padding and
  integer overflow policy remain observable. A shortest representation of
  a binary float cannot restore an integer already rounded during input.
  Keep integer and string types distinct and defer backend-sensitive numbers
  to the selected Perl JSON implementation for compatibility.

### JavaScript source

Arbitrary JS and TS snippets use the existing Bun engine and helpers. A
fast JSON reader does not accelerate JS compilation. A native expression
can avoid engine startup when its grammar and scalar semantics are known.
Dynamic property access, coercion, side effects and arbitrary helper calls
require the language runtime. The parser table measures data, excluding
snippet compilation and execution.
