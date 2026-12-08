# RecordStream TypeScript Port — Architecture Plan

## Overview

Port of [RecordStream](https://github.com/benbernard/record-stream) from Perl to TypeScript, targeting Bun as the runtime. RecordStream is a command-line data analysis toolkit that processes streams of JSON records (one JSON object per line / NDJSON) through composable Unix-style commands.

**Version being ported:** 4.0.25
**Target runtime:** Bun
**Language:** TypeScript (strict mode)

---

## 1. Project Layout

```
recs-ts/
├── package.json
├── tsconfig.json
├── bunfig.toml
├── README.md
├── bin/
│   └── recs.ts                    # Single entry point: `recs <command> [args]`
├── src/
│   ├── index.ts                   # Public API exports
│   ├── Record.ts                  # Record class (blessed hashref equivalent)
│   ├── KeySpec.ts                 # KeySpec parser and resolver
│   ├── KeyGroups.ts               # KeyGroups regex-based field matching
│   ├── InputStream.ts             # NDJSON input parsing
│   ├── OutputStream.ts            # NDJSON output serialization
│   ├── Operation.ts               # Base Operation class + CLI arg parsing
│   ├── Accumulator.ts             # Accumulator mixin (buffers all records)
│   ├── Executor.ts                # JS expression evaluator (replaces Perl eval)
│   ├── Stream/
│   │   ├── Base.ts                # StreamHandler interface + base impl
│   │   ├── Printer.ts             # STDOUT printer stream
│   │   └── Sub.ts                 # Callback-based stream
│   ├── Aggregator/
│   │   ├── index.ts               # Aggregator registry + base classes
│   │   ├── Aggregation.ts         # Aggregation interface (initial/combine/squish)
│   │   ├── MapReduce.ts           # MapReduce base (map/reduce/squish)
│   │   ├── InjectInto.ts          # InjectInto base (initial/combine/squish)
│   │   ├── MapReduceField.ts      # MapReduce with field valuation
│   │   ├── InjectIntoField.ts     # InjectInto with field valuation
│   │   ├── Ord2Univariate.ts      # 2nd-order univariate stats base
│   │   ├── Ord2Bivariate.ts       # 2nd-order bivariate stats base
│   │   ├── Count.ts
│   │   ├── Sum.ts
│   │   ├── Average.ts
│   │   ├── Min.ts
│   │   ├── Max.ts
│   │   ├── First.ts
│   │   ├── Last.ts
│   │   ├── FirstRecord.ts
│   │   ├── Concat.ts
│   │   ├── UniqConcat.ts
│   │   ├── DistinctCount.ts
│   │   ├── CountBy.ts
│   │   ├── Percentile.ts
│   │   ├── Mode.ts
│   │   ├── Variance.ts
│   │   ├── StandardDeviation.ts
│   │   ├── Correlation.ts
│   │   ├── Covariance.ts
│   │   ├── LinearRegression.ts
│   │   ├── Array.ts
│   │   ├── UniqArray.ts
│   │   └── Records.ts
│   ├── Deaggregator/
│   │   ├── index.ts               # Deaggregator registry
│   │   ├── Field.ts
│   │   ├── Split.ts
│   │   ├── Unarray.ts
│   │   └── Unhash.ts
│   ├── Clumper/
│   │   ├── index.ts               # Clumper registry
│   │   ├── Options.ts             # Clumper CLI options handler
│   │   ├── Key.ts                 # Base key clumper
│   │   ├── KeyPerfect.ts          # Perfect grouping (buffers all)
│   │   ├── KeyLRU.ts              # LRU-based streaming grouping
│   │   ├── CubeKeyPerfect.ts      # CUBE operation
│   │   └── Window.ts              # Sliding window
│   ├── DomainLanguage/
│   │   ├── index.ts               # DSL usage/help text
│   │   ├── Snippet.ts             # Snippet compilation + type resolution
│   │   ├── Valuation.ts           # Valuation (record → value)
│   │   ├── Registry.ts            # Function registry for DSL
│   │   └── Library.ts             # Built-in DSL functions
│   └── Operation/
│       ├── grep.ts
│       ├── sort.ts
│       ├── xform.ts
│       ├── eval.ts
│       ├── collate.ts
│       ├── decollate.ts
│       ├── join.ts
│       ├── chain.ts
│       ├── fromcsv.ts
│       ├── fromre.ts
│       ├── frommultire.ts
│       ├── fromsplit.ts
│       ├── fromjsonarray.ts
│       ├── fromkv.ts
│       ├── tocsv.ts
│       ├── totable.ts
│       ├── toprettyprint.ts
│       ├── toptable.ts
│       ├── tohtml.ts
│       ├── tojsonarray.ts
│       ├── topn.ts
│       ├── delta.ts
│       ├── flatten.ts
│       ├── annotate.ts
│       ├── assert.ts
│       ├── generate.ts
│       ├── stream2table.ts
│       ├── substream.ts
│       └── multiplex.ts
├── tests/
│   ├── helpers/
│   │   └── OperationHelper.ts     # Test helper (port of Perl's)
│   ├── files/                      # Copy test fixtures from Perl repo
│   ├── Record.test.ts
│   ├── KeySpec.test.ts
│   ├── KeyGroups.test.ts
│   ├── Executor.test.ts
│   ├── InputStream.test.ts
│   ├── OutputStream.test.ts
│   ├── Aggregator.test.ts
│   ├── DomainLanguage.test.ts
│   ├── Aggregator/
│   │   ├── Count.test.ts
│   │   ├── Sum.test.ts
│   │   └── ... (one per aggregator)
│   └── Operation/
│       ├── grep.test.ts
│       ├── sort.test.ts
│       └── ... (one per operation)
```

---

## 2. Core Type Definitions

### Record

```typescript
// src/Record.ts
type RecordData = { [key: string]: any };

// A "key spec ref" — returned by guessKeyFromSpec.
// Allows reading and writing back through the same resolved path.
interface KeySpecRef {
  get(): any;
  set(value: any): void;
}

class Record {
  // Internally just a plain object (like Perl's blessed hashref)
  [key: string]: any;

  constructor(data?: RecordData);

  // Accessors
  get(key: string): any;
  set(key: string, value: any): any;  // returns old value
  exists(key: string): boolean;
  remove(key: string): any;           // returns removed value
  rename(oldKey: string, newKey: string): void;
  pruneTo(...keys: string[]): void;
  keys(): string[];
  asHash(): RecordData;

  // KeySpec resolution — the core of record field access
  guessKeyFromSpec(spec: string, vivify?: boolean, throwOnMissing?: boolean): KeySpecRef;
  hasKeySpec(spec: string): boolean;
  getKeyListForSpec(spec: string): string[];

  // KeyGroup resolution
  getKeysForGroup(group: string, rerun?: boolean): string[];
  getGroupValues(group: string, rerun?: boolean): any[];

  // Comparison & sorting
  cmp(other: Record, ...sortSpecs: string[]): number;
  static sort(records: Record[], ...sortSpecs: string[]): Record[];
  static getComparator(...sortSpecs: string[]): (a: Record, b: Record) => number;

  // Serialization
  toJSON(): RecordData;
  static fromJSON(json: string): Record;
}
```

### Stream

```typescript
// src/Stream/Base.ts
interface StreamHandler {
  acceptRecord(record: Record): boolean;  // return false to stop
  acceptLine(line: string): boolean;       // return false to stop
  finish(): void;
}

abstract class StreamBase implements StreamHandler {
  // Default: acceptLine parses JSON → acceptRecord
  // Default: acceptRecord serializes → acceptLine
  // Subclasses override one or the other (or both)
  acceptRecord(record: Record): boolean;
  acceptLine(line: string): boolean;
  finish(): void;
}
```

### Operation

```typescript
// src/Operation.ts
abstract class Operation extends StreamBase {
  protected nextStream: StreamHandler;
  private exitValue: number = 0;
  private currentFilename: string = 'NONE';

  constructor(args: string[], nextStream: StreamHandler);

  // Subclasses implement this to parse args and set up state
  abstract init(args: string[]): void;

  // Record/line processing — subclasses override acceptRecord
  acceptRecord(record: Record): boolean;  // default: push through
  acceptLine(line: string): boolean;       // default: JSON.parse → acceptRecord

  // Output
  pushRecord(record: Record): void;   // sends to nextStream
  pushLine(line: string): void;        // sends raw line to nextStream
  finish(): void;                       // calls streamDone() then nextStream.finish()

  // Lifecycle
  streamDone(): void;                  // override for end-of-stream processing

  // Input control
  wantsInput(): boolean;               // default true; "from" ops return false

  // CLI option parsing
  protected parseOptions(args: string[], spec: OptionSpec, config?: string[]): void;
  protected optionsString(options: OptionDef[]): string;

  // Help system
  abstract usage(): string;
  addHelpTypes(): void;
  useHelpType(type: string): void;
  addHelpType(name: string, fn: () => void, desc: string): void;

  // Exit/error
  protected setExitValue(value: number): void;
  getExitValue(): number;

  // File tracking
  static setCurrentFilename(filename: string): void;
  static getCurrentFilename(): string;
  updateCurrentFilename(filename: string): void;
}
```

### Aggregation

```typescript
// src/Aggregator/Aggregation.ts
interface Aggregation<Cookie = any> {
  initial(): Cookie;
  combine(cookie: Cookie, record: Record): Cookie;
  squish(cookie: Cookie): any;
}

// src/Aggregator/MapReduce.ts
abstract class MapReduceAggregator<Cookie = any> implements Aggregation<Cookie> {
  initial(): Cookie;                                    // returns undefined
  abstract map(record: Record): Cookie;
  abstract reduce(a: Cookie, b: Cookie): Cookie;
  combine(cookie: Cookie, record: Record): Cookie;      // map + reduce
  squish(cookie: Cookie): any;                          // identity
}

// src/Aggregator/InjectInto.ts
abstract class InjectIntoAggregator<Cookie = any> implements Aggregation<Cookie> {
  initial(): Cookie;                                    // returns undefined
  abstract combine(cookie: Cookie, record: Record): Cookie;
  squish(cookie: Cookie): any;                          // identity
}
```

---

## 3. Perl → TypeScript Module Mapping

| Perl Module | TypeScript Module | Strategy |
|---|---|---|
| `App::RecordStream::Record` | `src/Record.ts` | Direct port. Use plain object internally. |
| `App::RecordStream::KeySpec` | `src/KeySpec.ts` | Port spec parser. Replace Perl code-gen with closures. Cache resolved specs. |
| `App::RecordStream::KeyGroups` | `src/KeyGroups.ts` | Direct port. `!regex!options` syntax. |
| `App::RecordStream::InputStream` | `src/InputStream.ts` | Port to readline/Bun streams. Support FILE, STRING, FH modes. |
| `App::RecordStream::OutputStream` | `src/OutputStream.ts` | `JSON.stringify` with sorted keys for canonical output. |
| `App::RecordStream::Operation` | `src/Operation.ts` | Base class. Port Getopt::Long arg parsing. |
| `App::RecordStream::Executor` | `src/Executor.ts` | **`new Function()`** for JS expressions. See section 8. |
| `App::RecordStream::Executor::Getopt` | Part of `src/Executor.ts` | Handle `-e`, `-E`, `-M`, `-m` flags. |
| `App::RecordStream::Accumulator` | `src/Accumulator.ts` | Mixin: adds `getRecords()` buffer to operations. |
| `App::RecordStream::Aggregator` | `src/Aggregator/index.ts` | Registry with `register()` / `make()`. |
| `App::RecordStream::BaseRegistry` | Folded into Aggregator/Clumper/Deaggregator | Static registry maps (no Module::Pluggable). |
| `App::RecordStream::Clumper` | `src/Clumper/index.ts` | Registry + base. |
| `App::RecordStream::Clumper::Options` | `src/Clumper/Options.ts` | CLI option handler for collate clumping. |
| `App::RecordStream::Deaggregator` | `src/Deaggregator/index.ts` | Registry + base. |
| `App::RecordStream::DomainLanguage` | `src/DomainLanguage/index.ts` | Port DSL with JS syntax instead of Perl syntax. |
| `App::RecordStream::DomainLanguage::Snippet` | `src/DomainLanguage/Snippet.ts` | Compile + type-check snippets (AGGREGATOR/VALUATION/SCALAR). |
| `App::RecordStream::DomainLanguage::Library` | `src/DomainLanguage/Library.ts` | Built-in functions: `sum()`, `avg()`, `for_field()`, etc. |
| `App::RecordStream::DomainLanguage::Registry` | `src/DomainLanguage/Registry.ts` | Function registration for DSL. |
| `App::RecordStream::DomainLanguage::Valuation` | `src/DomainLanguage/Valuation.ts` | Record → value evaluator. |
| `App::RecordStream::Stream::Base` | `src/Stream/Base.ts` | Direct port. |
| `App::RecordStream::Stream::Printer` | `src/Stream/Printer.ts` | `console.log` / `process.stdout.write`. |
| `App::RecordStream::Stream::Sub` | `src/Stream/Sub.ts` | Callback wrapper. |
| `App::RecordStream::Site` | **SKIP for v1** | Plugin system deferred. |
| `App::RecordStream::OptionalRequire` | **Not needed** | Use dynamic `import()` or try/catch. |
| Each `Operation::*` | `src/Operation/*.ts` | 1:1 mapping. See phase plan. |
| Each `Aggregator::*` | `src/Aggregator/*.ts` | 1:1 mapping. |
| Each `Clumper::*` | `src/Clumper/*.ts` | 1:1 mapping. |
| Each `Deaggregator::*` | `src/Deaggregator/*.ts` | 1:1 mapping. |

---

## 4. CLI Entry Point

### Single `recs` binary with subcommand dispatch

```typescript
#!/usr/bin/env bun
// bin/recs.ts

import { Printer } from '../src/Stream/Printer';

const scriptName = process.argv[1];
let command: string;
let args: string[];

// Support both `recs <command>` and `recs-<command>` symlink style
const basename = scriptName.split('/').pop() || '';
if (basename.startsWith('recs-')) {
  command = basename.slice(5);  // "recs-grep" → "grep"
  args = process.argv.slice(2);
} else {
  command = process.argv[2];
  args = process.argv.slice(3);
}

if (!command) {
  console.error('Usage: recs <command> [args...]');
  process.exit(1);
}

// Dynamic import of the operation module
const mod = await import(`../src/Operation/${command}`);
const OpClass = mod.default;
const printer = new Printer();
const op = new OpClass([...args], printer);

if (op.wantsInput()) {
  // Read lines from stdin (or files specified in remaining args)
  const text = await Bun.stdin.text();
  for (const line of text.split('\n')) {
    if (line === '' && text.endsWith('\n')) continue; // skip trailing empty
    if (!op.acceptLine(line)) break;
  }
}

op.finish();
process.exit(op.getExitValue());
```

### Option Parsing

Port Perl's `Getopt::Long` behavior using a custom lightweight parser or `minimist`. Key requirements:
- Long options: `--key`, `--aggregator`
- Short options: `-k`, `-a`, `-v`
- `=s` (string), `=i` (integer), `=s{4}` (4 strings)
- Bundling support (for grep's `-vC`)
- `require_order` mode (for chain)
- Callback-style options: `"key=s" => sub { push @keys, split(/,/, $_[1]) }`

---

## 5. Aggregator / Clumper / Deaggregator Architecture

### Registry Pattern

Each subsystem uses a static map for registration (replacing Perl's `Module::Pluggable`):

```typescript
// src/Aggregator/index.ts
const registry = new Map<string, AggregatorClass>();

export function register(name: string, cls: AggregatorClass): void {
  registry.set(name, cls);
}

export function loadImplementations(): void {
  // Import all aggregator modules to trigger their self-registration
  // Each module calls register() at module scope
}

export function makeAggregators(...specs: string[]): Record<string, Aggregation> {
  // Parse "count", "sum,x", "fieldname=sum,y" specs
}
```

### Aggregator Hierarchy

```
Aggregation (interface)
├── MapReduceAggregator (abstract)
│   ├── Count
│   └── MapReduceFieldAggregator (abstract, adds field valuation)
│       ├── Sum
│       ├── Min
│       ├── Max
│       ├── First
│       ├── Last
│       ├── Concat
│       ├── UniqConcat
│       ├── Array
│       └── UniqArray
├── InjectIntoAggregator (abstract)
│   └── InjectIntoFieldAggregator (abstract)
│       └── (ad-hoc aggregators from domain language)
├── Ord2UnivariateAggregator (abstract, tracks sum1/sumx/sumx2)
│   ├── Average
│   ├── Variance
│   └── StandardDeviation
├── Ord2BivariateAggregator (abstract)
│   ├── Correlation
│   ├── Covariance
│   └── LinearRegression
├── Percentile
├── Mode
├── DistinctCount
├── CountBy
├── FirstRecord
└── Records
```

### Clumper Hierarchy

```
Clumper (abstract base)
├── Key (groups by exact key match)
│   ├── KeyPerfect (buffers all records, perfect grouping)
│   └── KeyLRU (LRU eviction for streaming)
├── CubeKeyPerfect (CUBE: all key combinations)
└── Window (sliding window of N records)
```

### Deaggregator Hierarchy

```
Deaggregator (abstract base)
├── Split (split string field into records)
├── Unarray (explode array field)
├── Unhash (explode hash field into key/value records)
└── Field (extract field)
```

---

## 6. The Executor: Perl Snippets → JavaScript Expressions

This is the most critical design decision. The Perl version uses `eval` to run arbitrary Perl on each record. The TS version uses `new Function()` for JavaScript expressions.

### Expression Syntax Translation

| Perl (original) | JavaScript (TS port) |
|---|---|
| `$r->{foo}` | `r.foo` |
| `$r->{foo} > 2` | `r.foo > 2` |
| `$r->{foo} = "bar"` | `r.foo = "bar"` |
| `{{keyspec}}` | `{{keyspec}}` (preprocessed) |
| `{{foo/bar}}` | `{{foo/bar}}` → `record.getSpec("foo/bar")` |
| `$line` | `line` |
| `$filename` | `filename` |
| `push_input(...)` | `pushInput(...)` |
| `push_output(...)` | `pushOutput(...)` |

### Implementation

```typescript
// src/Executor.ts
export class Executor {
  private compiledFn: Function;

  constructor(expression: string) {
    // Step 1: Transform {{keyspec}} into accessor calls
    const transformed = expression.replace(
      /\{\{(.+?)\}\}/g,
      (_, spec) => `__record.getSpec("${spec}")`
    );

    // Step 2: Compile into a reusable function
    this.compiledFn = new Function(
      'r', '__record', 'line', 'filename',
      'pushInput', 'pushOutput',
      `"use strict"; return (function() { ${transformed} }).call(r);`
    );
  }

  executeCode(record: Record, line?: number, filename?: string,
              pushInput?: Function, pushOutput?: Function): any {
    return this.compiledFn(
      record.asHash(),  // r (plain object for r.foo access)
      record,           // __record (for {{keyspec}} resolution)
      line ?? 0,
      filename ?? '',
      pushInput,
      pushOutput
    );
  }
}
```

### Executor::Getopt Flags

| Flag | Behavior |
|---|---|
| `-e CODE` | Append inline code snippet |
| `-E FILE` | Read code snippet from file |
| `-M module` | Not applicable in TS — could import npm modules in future |
| `-m module` | Same as above |

For v1, `-M`/`-m` are not supported. If needed later, could use dynamic `import()`.

---

## 7. Stream / Pipe Architecture

### Synchronous Record Flow

```
Input (stdin/file) → [line] → acceptLine() → JSON.parse → acceptRecord()
                                                              ↓
                                                         [process]
                                                              ↓
                                                        pushRecord(r)
                                                              ↓
                                                    nextStream.acceptRecord(r)
                                                              ↓
                                                          ... → Printer → stdout
```

### In-memory chaining (`recs-chain`)

Operations chain directly via method calls — no serialization:

```typescript
// grep.pushRecord(r) → sort.acceptRecord(r) → ...
```

For shell commands in the chain, use `Bun.spawn()` with piped I/O.

### Stdin Reading Strategy

```typescript
// Read all stdin as text, split by newlines, process synchronously
const text = await Bun.stdin.text();
const lines = text.split('\n');
for (const line of lines) {
  if (!line && lines.indexOf(line) === lines.length - 1) continue;
  if (!op.acceptLine(line)) break;
}
op.finish();
```

For operations that don't want input (`wantsInput() === false`, i.e., all `from*` operations), the operation reads from files/stdin in its `streamDone()` method.

---

## 8. Testing Strategy

### Framework: `bun test`

Bun's built-in test runner provides Jest-compatible API: `describe()`, `test()`, `expect()`, `beforeEach()`, etc.

### Test Helper: `OperationHelper`

Direct port of Perl's `App::RecordStream::Test::OperationHelper`:

```typescript
// tests/helpers/OperationHelper.ts
import { expect } from "bun:test";
import { Record } from "../../src/Record";
import { StreamBase } from "../../src/Stream/Base";

class Keeper extends StreamBase {
  records: Record[] = [];
  lines: string[] = [];
  calledFinish = false;

  acceptRecord(record: Record): boolean {
    this.records.push(record);
    return true;
  }
  acceptLine(line: string): boolean {
    this.lines.push(line);
    return true;
  }
  finish(): void {
    this.calledFinish = true;
  }
}

export function doMatch(
  operationName: string,
  args: string[],
  input: string | null,
  expectedOutput: string
): void {
  const keeper = new Keeper();
  const OpClass = require(`../../src/Operation/${operationName}`).default;
  const op = new OpClass([...args], keeper);

  if (op.wantsInput() && input) {
    const inputLines = input.trimEnd().split('\n');
    for (const line of inputLines) {
      if (!op.acceptLine(line)) break;
    }
  }
  op.finish();

  const expectedRecords = expectedOutput.trimEnd().split('\n')
    .filter(l => l.trim())
    .map(l => new Record(JSON.parse(l)));

  expect(keeper.records).toEqual(expectedRecords);
  expect(keeper.calledFinish).toBe(true);
}

export function testOutput(
  operationName: string,
  args: string[],
  input: string | null,
  expectedOutput: string
): void {
  const keeper = new Keeper();
  const OpClass = require(`../../src/Operation/${operationName}`).default;
  const op = new OpClass([...args], keeper);

  if (op.wantsInput() && input) {
    const inputLines = input.trimEnd().split('\n');
    for (const line of inputLines) {
      if (!op.acceptLine(line)) break;
    }
  }
  op.finish();

  const actualOutput = keeper.lines.map(l => l + '\n').join('');
  expect(actualOutput).toBe(expectedOutput);
}
```

### Test File Mapping

Each Perl `.t` file maps 1:1 to a `.test.ts` file:

| Perl Test | TypeScript Test |
|---|---|
| `tests/RecordStream/Record.t` | `tests/Record.test.ts` |
| `tests/RecordStream/KeySpec.t` | `tests/KeySpec.test.ts` |
| `tests/RecordStream/Operation/grep.t` | `tests/Operation/grep.test.ts` |
| `tests/RecordStream/Aggregator/Count.t` | `tests/Aggregator/Count.test.ts` |
| ... | ... |

### Test Fixture Files

Copy `tests/files/*` from the Perl repo directly — these are data files (JSON, CSV, etc.) that don't need translation.

### Key Mappings

| Perl `Test::More` | Bun `expect` |
|---|---|
| `is($a, $b, $msg)` | `expect(a).toBe(b)` |
| `is_deeply($a, $b, $msg)` | `expect(a).toEqual(b)` |
| `ok($val, $msg)` | `expect(val).toBeTruthy()` |
| `like($str, qr/pat/, $msg)` | `expect(str).toMatch(/pat/)` |
| `plan skip_all => ...` | `test.skip(...)` |
| `SKIP: { skip ... }` | `test.skip(...)` or `test.skipIf(...)` |

---

## 9. Build Configuration

### package.json

```json
{
  "name": "recs-ts",
  "version": "1.0.0",
  "type": "module",
  "bin": {
    "recs": "./bin/recs.ts"
  },
  "scripts": {
    "test": "bun test",
    "typecheck": "tsc --noEmit",
    "build": "bun build ./bin/recs.ts --outdir=dist --target=bun",
    "lint": "tsc --noEmit"
  },
  "devDependencies": {
    "typescript": "^5.x",
    "@types/bun": "latest"
  },
  "dependencies": {
    "csv-parse": "^5.x",
    "csv-stringify": "^6.x"
  }
}
```

### tsconfig.json

```json
{
  "compilerOptions": {
    "target": "ESNext",
    "module": "ESNext",
    "moduleResolution": "bundler",
    "strict": true,
    "noEmit": true,
    "outDir": "dist",
    "rootDir": ".",
    "declaration": true,
    "types": ["bun-types"],
    "esModuleInterop": true,
    "skipLibCheck": true
  },
  "include": ["src/**/*", "bin/**/*", "tests/**/*"]
}
```

### bunfig.toml

```toml
[test]
root = "tests"
preload = []
```

---

## 10. Phased Implementation Plan

### Phase 1 — Core Infrastructure (Foundation)

Everything else depends on these. Must be built first.

| # | Module | Key Classes/Functions | Depends On | Tests |
|---|---|---|---|---|
| 1 | `src/Record.ts` | `Record` class with full keyspec resolution, sorting, comparison | — | `Record.test.ts` |
| 2 | `src/KeySpec.ts` | `KeySpec` parser, `findKey()`, spec caching | Record | `KeySpec.test.ts` |
| 3 | `src/InputStream.ts` | NDJSON parser (FILE, STRING, FH modes) | Record | `InputStream.test.ts` |
| 4 | `src/OutputStream.ts` | `hashrefString()` canonical JSON serialization | Record | `OutputStream.test.ts` |
| 5 | `src/Stream/Base.ts` | `StreamHandler` interface, `StreamBase` class | Record, InputStream, OutputStream | — |
| 6 | `src/Stream/Printer.ts` | STDOUT printer | StreamBase | — |
| 7 | `src/Operation.ts` | Base `Operation` class, arg parsing, help system | StreamBase, Printer | `Operation.test.ts` |
| 8 | `src/Executor.ts` | JS expression compiler, `{{keyspec}}` preprocessor | Record | `Executor.test.ts` |
| 9 | `src/Accumulator.ts` | `getRecords()` buffer mixin | — | — |
| 10 | `bin/recs.ts` | CLI entry point with subcommand dispatch | Operation | — |
| 11 | `tests/helpers/OperationHelper.ts` | Test helper | All above | — |

### Phase 2 — Essential Operations (Core Pipeline)

The bread and butter of RecordStream usage.

| # | Module | Perl Equivalent | Depends On | Tests |
|---|---|---|---|---|
| 12 | `src/Operation/fromcsv.ts` | `fromcsv` | Operation, csv-parse | `Operation/fromcsv.test.ts` |
| 13 | `src/Operation/fromre.ts` | `fromre` | Operation | `Operation/fromre.test.ts` |
| 14 | `src/Operation/fromsplit.ts` | `fromsplit` | Operation | `Operation/fromsplit.test.ts` |
| 15 | `src/Operation/fromkv.ts` | `fromkv` | Operation | `Operation/fromkv.test.ts` |
| 16 | `src/Operation/fromjsonarray.ts` | `fromjsonarray` | Operation | `Operation/fromjsonarray.test.ts` |
| 17 | `src/Operation/frommultire.ts` | `frommultire` | Operation | `Operation/frommultire.test.ts` |
| 18 | `src/Operation/grep.ts` | `grep` | Operation, Executor | `Operation/grep.test.ts` |
| 19 | `src/Operation/sort.ts` | `sort` | Operation, Accumulator | `Operation/sort.test.ts` |
| 20 | `src/Operation/xform.ts` | `xform` | Operation, Executor | `Operation/xform.test.ts` |
| 21 | `src/Operation/eval.ts` | `eval` | Operation, Executor | `Operation/eval.test.ts` |
| 22 | `src/Operation/totable.ts` | `totable` | Operation, Accumulator, KeyGroups | `Operation/totable.test.ts` |
| 23 | `src/Operation/toprettyprint.ts` | `toprettyprint` | Operation, KeyGroups | `Operation/toprettyprint.test.ts` |
| 24 | `src/Operation/tocsv.ts` | `tocsv` | Operation, csv-stringify | `Operation/tocsv.test.ts` |
| 25 | `src/Operation/tohtml.ts` | `tohtml` | Operation, Accumulator | `Operation/tohtml.test.ts` |
| 26 | `src/Operation/tojsonarray.ts` | `tojsonarray` | Operation, Accumulator | `Operation/tojsonarray.test.ts` |
| 27 | `src/KeyGroups.ts` | `KeyGroups` | Record | `KeyGroups.test.ts` |

### Phase 3 — Aggregation System

Required for `collate` and `decollate` — the most powerful commands.

| # | Module | Depends On | Tests |
|---|---|---|---|
| 28 | `src/Aggregator/index.ts` + all base classes | Record | `Aggregator.test.ts` |
| 29 | All 21 concrete aggregators | Aggregator base | `Aggregator/*.test.ts` |
| 30 | `src/Clumper/*` | Aggregator | — |
| 31 | `src/Operation/collate.ts` | Aggregator, Clumper, DomainLanguage | `Operation/collate.test.ts` |
| 32 | `src/Deaggregator/*` | Record | — |
| 33 | `src/Operation/decollate.ts` | Deaggregator, DomainLanguage | `Operation/decollate.test.ts` |
| 34 | `src/DomainLanguage/*` | Aggregator, Deaggregator | `DomainLanguage.test.ts` |

### Phase 4 — Advanced Operations

| # | Module | Tests |
|---|---|---|
| 35 | `src/Operation/join.ts` | `Operation/join.test.ts` |
| 36 | `src/Operation/topn.ts` | `Operation/topn.test.ts` |
| 37 | `src/Operation/delta.ts` | `Operation/delta.test.ts` |
| 38 | `src/Operation/flatten.ts` | `Operation/flatten.test.ts` |
| 39 | `src/Operation/annotate.ts` | `Operation/annotate.test.ts` |
| 40 | `src/Operation/assert.ts` | `Operation/assert.test.ts` |
| 41 | `src/Operation/generate.ts` | `Operation/generate.test.ts` |
| 42 | `src/Operation/stream2table.ts` | `Operation/stream2table.test.ts` |
| 43 | `src/Operation/substream.ts` | `Operation/substream.test.ts` |
| 44 | `src/Operation/multiplex.ts` | `Operation/multiplex.test.ts` |
| 45 | `src/Operation/toptable.ts` | `Operation/toptable.test.ts` |
| 46 | `src/Operation/chain.ts` | `Operation/chain.test.ts` |

### Phase 5 — External Integrations (Future)

These depend on external libraries/services and are deferred:

| Operation | External Dep | Priority |
|---|---|---|
| `fromdb` / `todb` | `better-sqlite3` or `sql.js` | Medium |
| `fromxml` | `fast-xml-parser` | Low |
| `fromapache` | Custom parser | Low |
| `fromatomfeed` | `rss-parser` | Low |
| `frommongo` | `mongodb` | Low |
| `fromps` | `ps-list` | Low |
| `fromtcpdump` | `pcap-parser` | Very Low |
| `fromxferlog` | Custom parser | Very Low |
| `togdgraph` | Canvas/SVG lib | Low |
| `tognuplot` | gnuplot child process | Low |
| `normalizetime` | `date-fns` or `dayjs` | Medium |

---

## 11. Parallel Work Strategy

These groups can be worked on **in parallel** by different coding agents:

### Agent A: Core Infrastructure
- Record, KeySpec, InputStream, OutputStream, StreamBase, Printer, Operation base, Executor, Accumulator, bin/recs.ts, OperationHelper

### Agent B: Input Operations (after Phase 1)
- fromcsv, fromre, fromsplit, fromkv, fromjsonarray, frommultire

### Agent C: Core Manipulation Operations (after Phase 1)
- grep, sort, xform, eval

### Agent D: Output Operations (after Phase 1)
- totable, toprettyprint, tocsv, tohtml, tojsonarray, KeyGroups

### Agent E: Aggregation System (after Phase 1)
- Aggregator framework, all 21 aggregators, Clumper system, collate, Deaggregator, decollate, DomainLanguage

### Agent F: Advanced Operations (after Phases 1-3)
- join, topn, delta, flatten, annotate, assert, generate, stream2table, substream, multiplex, toptable, chain

---

## 12. Acceptance Criteria

The port is considered complete for a given module when:

1. **All corresponding Perl tests pass** in the TypeScript version
2. **Wire format is identical**: same NDJSON input/output, canonical JSON key ordering
3. **CLI flags are identical**: same `--key`, `--aggregator`, `-v`, etc.
4. **Exit codes match**: e.g., `grep` returns 1 when no records match
5. **Error messages are comparable** (don't need to be identical, but same semantics)
6. **Table formatting matches**: exact whitespace alignment for `totable`, `toprettyprint`
7. **Edge cases handled**: empty streams, Unicode, null values, multi-file input

---

## 13. Key Differences from Perl Version

| Aspect | Perl | TypeScript |
|---|---|---|
| Expression language | Perl (`$r->{foo}`) | JavaScript (`r.foo`) |
| Module loading (`-M`) | Perl `use` | Not in v1 |
| Plugin system (Site) | File-based | Not in v1 |
| Domain language | Perl-based | JS-based |
| Record type | Blessed hashref | Class with plain object backing |
| Sorting | Perl `sort` with custom `cmp` | `Array.prototype.sort()` with comparator |
| Regex | Perl regex | JS regex (minor syntax diffs) |
| I/O | Blocking Perl I/O | Bun.stdin + async/await |
| Fatpacking | App::FatPacker | Bun compile (single binary) |
