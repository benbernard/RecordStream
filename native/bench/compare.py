#!/usr/bin/env python3
"""Native recs against Perl recs and TypeScript recs: time, memory and output.

Linux only. Run at the repository root:

    python3 native/bench/compare.py

The first run downloads the released native and TypeScript binaries and
installs App::RecordStream from CPAN under --dir. Every cell waits for an
idle machine, times each implementation on the same bytes with its output
discarded, then runs each once more to keep the output and compares the
outputs. `--tables` prints the Markdown tables of docs/native/comparison.md
from the two result files. See that document for what the columns mean.
"""
import argparse
import csv
import hashlib
import io
import itertools
import json
import os
from pathlib import Path
import re
import shutil
import statistics
import subprocess as sp
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
import run  # noqa: E402  (the checked-in corpus and command lines)

REPO = "benbernard/RecordStream"
CPANM = "https://raw.githubusercontent.com/miyagawa/cpanminus/master/cpanm"
FIELDS = run.FIELDS
# The command lines of docs/native/multicore.md. KIND is how the output is
# read when two implementations are compared.
CASES = {
    "grep": (run.FILTER, "json"),
    "xform": (run.CHANGE, "json"),
    "eval": (run.CASES["eval"], "text"),
    "tocsv": (run.CASES["tocsv"], "csv"),
    "fromcsv": (run.CASES["fromcsv"], "json"),
    "fromsplit": (run.CASES["fromsplit"], "json"),
    "join": (run.CASES["join"], "json"),
    "sort-number": (run.CASES["sort"], "json"),
    "sort-text": (["sort", "-k", "team,text"], "json"),
    "collate": (run.CASES["collate"], "json"),
    "collate-2-keys": (["collate", "-k", "host,team", "-a", "count", "-a", "avg,value",
                        "-a", "max,value"], "json"),
    "multiplex": (run.CASES["multiplex"], "json"),
    "totable": (run.CASES["totable"], "table"),
    "chain": (run.CASES["chain"], "json"),
}
CSV_INPUT = {"fromcsv", "fromsplit"}
SHAPES = ("flat", "wide", "deep", "strings", "numbers", "long", "log", "mixed", "unique")
SMALL = {"empty": 0, "1 record": 1, "64 KiB": 1 << 16, "1 MiB": 1 << 20, "16 MiB": 1 << 24}
TIMES = ("block shape case mode bytes impl jobs runs wall_s wall_min_s wall_max_s cpu_s "
         "peak_KiB busy_before others_during load1_before retries exit stderr_lines stderr_first "
         "wall_samples_s").split()
CHECKS = ("block shape case mode bytes left right verdict lines_left lines_right differing sample "
          "unequal example").split()
NUMBER = re.compile(r"-?(\d+\.?\d*|\.\d+)([eE][-+]?\d+)?\Z")


def fetch(url, path):
    sp.run(["curl", "-fsSL", "--retry", "3", url, "-o", str(path)], check=True)


def native(root, name, tag):
    """The native binary of release TAG in ROOT/NAME, checksum verified."""
    if (root / name / "recs").exists():
        return
    (root / name).mkdir(exist_ok=True)
    base = f"https://github.com/{REPO}/releases/download/{tag}"
    archive, sums = root / name / "recs-native-linux-x64.tar.gz", root / name / "recs-native-SHA256SUMS"
    fetch(f"{base}/{archive.name}", archive)
    fetch(f"{base}/{sums.name}", sums)
    want = next(line.split()[0] for line in sums.read_text().splitlines()
                if line.endswith(archive.name))
    if hashlib.sha256(archive.read_bytes()).hexdigest() != want:
        raise SystemExit(f"{archive}: checksum mismatch")
    sp.run(["tar", "-xzf", str(archive), "-C", str(root / name)], check=True)


def setup(root, tag, later=None):
    """The three implementations under ROOT. Nothing is installed elsewhere."""
    root = root.absolute()  # cpanm changes directory
    root.mkdir(parents=True, exist_ok=True)
    native(root, "native", tag)
    if later:
        native(root, "next", later)
    if not (root / "ts/recs").exists():
        (root / "ts").mkdir(exist_ok=True)
        fetch(f"https://github.com/{REPO}/releases/download/{tag}/recs-linux-x64", root / "ts/recs")
        (root / "ts/recs").chmod(0o755)
    if not (root / "perl5/bin/recs").exists():
        (root / "cpanm").mkdir(exist_ok=True)
        fetch(CPANM, root / "cpanm/cpanm")
        sp.run(["perl", str(root / "cpanm/cpanm"), "--notest", "--with-recommends", "-L",
                str(root / "perl5"), "App::RecordStream"], check=True,
               env=dict(os.environ, PERL_CPANM_HOME=str(root / "cpanm/home")),
               stdout=(root / "cpanm/install.log").open("w"), stderr=sp.STDOUT)


def versions(root):
    env = environment(root)
    perl = sp.run(["perl", "-MApp::RecordStream", "-MJSON::MaybeXS", "-MText::CSV_XS", "-e",
                   'print "App::RecordStream $App::RecordStream::VERSION, perl $^V, ",'
                   ' JSON::MaybeXS::JSON(), " ", JSON::MaybeXS::JSON()->VERSION,'
                   ' ", Text::CSV_XS $Text::CSV_XS::VERSION"'],
                  env=env["perl"], capture_output=True, text=True).stdout
    rust = sp.run([str(root / "native/recs"), "--version"], capture_output=True, text=True).stdout
    ts = sp.run([str(root / "ts/recs"), "--version"], env=env["ts"], capture_output=True, text=True).stdout
    blob = (root / "ts/recs").read_bytes()
    bun = re.search(rb"Bun v\d+\.\d+\.\d+\+[0-9a-f]+", blob)
    found = {"native": rust.strip(), "perl": perl.strip(),
             "ts": f"{ts.strip()}, compiled with {bun.group().decode() if bun else 'Bun'}"}
    if (root / "next/recs").exists():
        found["next"] = sp.run([str(root / "next/recs"), "--version"], capture_output=True,
                               text=True).stdout.strip()
    return found


def environment(root):
    base = {k: v for k, v in os.environ.items()
            if k not in ("RECS_THREADS", "RAYON_NUM_THREADS", "RECS_JOBS_FORCE", "RECS_JOBS_GRAIN",
                         "RECS_PIPE_HANDOFF", "RECS_CHAIN_HANDOFF", "PERL5LIB", "PERL5OPT")}
    base.update(LC_ALL="C", COLUMNS="100", LINES="30")
    return {"native": base, "next": dict(base),
            "perl": dict(base, PERL5LIB=str(root / "perl5/lib/perl5")),
            # The released TypeScript binary looks for a newer release in a
            # child process unless told not to.
            "ts": dict(base, RECS_NO_UPDATE_CHECK="1")}


def stages(root, impl, jobs, case, db):
    """The process or processes of one implementation for one case."""
    args = [str(db) if a == "DB" else a for a in CASES[case][0]]
    if impl in ("native", "next"):
        flag = ["-j", str(jobs)] if jobs else []
        return [[str(root / impl / "recs"), args[0], *flag, *args[1:]]]
    if impl == "perl":
        return [[str(root / "perl5/bin/recs"), *args]]
    if case in ("chain", "multiplex"):
        # The TypeScript commands name inner commands without the prefix and
        # want -- before the inner command of multiplex.
        args = [a.removeprefix("recs-") for a in args]
        if case == "multiplex":
            args.insert(3, "--")
    return [[str(root / "ts/recs"), *args]]


def trial(commands, env, path, mode, operand, capture=None, prefix=()):
    """One run. Wall seconds, CPU seconds of the recs processes, the largest
    peak resident set among them in KiB, exit statuses, standard error, and
    the CPUs that everything else on the machine used meanwhile.

    Each process starts under GNU time. A process started straight from
    Python reports at least Python's own resident set as its peak."""
    commands = [list(c) for c in commands]
    feeder = None
    with tempfile.TemporaryFile() as err, tempfile.TemporaryDirectory() as notes:
        machine = ticks()[0]
        start = time.perf_counter()
        if mode == "file" and operand:
            commands[0].append(str(path))
            source = sp.DEVNULL
        elif mode == "file":
            # No file operand in any implementation: the file is standard input.
            source = path.open("rb")
        else:
            # cat is not charged to the implementation.
            feeder = sp.Popen(["cat", str(path)], stdout=sp.PIPE)
            source = feeder.stdout
        procs = []
        for i, cmd in enumerate(commands):
            last = i == len(commands) - 1
            sink = (capture.open("wb") if capture else sp.DEVNULL) if last else sp.PIPE
            proc = sp.Popen([*prefix, "/usr/bin/time", "-f", "%M", "-o", f"{notes}/{i}", *cmd],
                            stdin=source, stdout=sink, stderr=err, env=env)
            if source is not sp.DEVNULL:
                source.close()
            if last and capture:
                sink.close()
            source = proc.stdout
            procs.append(proc)
        cpu = rss = 0
        codes = []
        for i, proc in enumerate(procs):
            _, status, usage = os.wait4(proc.pid, 0)
            proc.returncode = os.waitstatus_to_exitcode(status)
            codes.append(proc.returncode)
            cpu += usage.ru_utime + usage.ru_stime
            if i == len(procs) - 1:
                wall = time.perf_counter() - start
            rss = max(rss, int(Path(f"{notes}/{i}").read_text().split()[-1]))
        ours = cpu
        if feeder:
            ours += sum(os.wait4(feeder.pid, 0)[2][:2])
        others = max(0.0, (ticks()[0] - machine) / os.sysconf("SC_CLK_TCK") - ours) / max(wall, 1e-9)
        err.seek(0)
        lines = err.read(1 << 20).decode(errors="replace").splitlines()
    return wall, cpu, rss, codes, lines, others


def ticks():
    """Busy and total clock ticks of all CPUs since boot."""
    f = list(map(int, Path("/proc/stat").read_text().split("\n", 1)[0].split()[1:9]))
    return sum(f) - f[3] - f[4], sum(f)


def busy(seconds=0.5):
    """CPUs in use by everything on the machine over the next SECONDS."""
    a, total = ticks()
    time.sleep(seconds)
    b, total2 = ticks()
    return (b - a) / max(total2 - total, 1) * os.cpu_count()


def wait_idle(limit, patience):
    """Wait until everything on the machine uses less than LIMIT CPUs in each
    of three half-second samples. Returns their median, or stops after
    PATIENCE seconds."""
    deadline = time.monotonic() + patience
    while True:
        samples = [busy() for _ in range(3)]
        if max(samples) < limit:
            return statistics.median(samples)
        if time.monotonic() > deadline:
            raise SystemExit(f"machine not idle after {patience} s: {samples} CPUs busy")
        print(f"  waiting for an idle machine: {max(samples):.1f} CPUs busy", flush=True)
        time.sleep(10)


# Output comparison --------------------------------------------------------

def canonical(value, level):
    """LEVEL 0 keeps JSON values. 1 rounds floating-point numbers to 15
    significant digits. 2 also reads a string that is a number as that number."""
    if isinstance(value, dict):
        return {k: canonical(v, level) for k, v in value.items()}
    if isinstance(value, list):
        return [canonical(v, level) for v in value]
    if isinstance(value, bool) or value is None:
        return value
    if isinstance(value, str):
        if level < 2 or not NUMBER.match(value):
            return value
        value = float(value)
    if isinstance(value, float):
        if level:
            value = float("%.15g" % value)
        if value.is_integer() and abs(value) < 2 ** 53:
            return int(value)
    return value


def units(path, kind):
    """The comparable units of an output: records, CSV rows, table rows."""
    with path.open("rb") as f:
        if kind == "csv":
            yield from csv.reader(io.TextIOWrapper(f, encoding="utf-8", errors="surrogateescape",
                                                   newline=""))
            return
        for line in f:
            line = line.rstrip(b"\n")
            if kind == "json":
                try:
                    yield json.loads(line)
                except ValueError:  # includes invalid UTF-8
                    yield {"<not JSON>": line.decode("latin-1")}
            elif kind == "table":
                cells = line.decode(errors="surrogateescape").split()
                if not cells or set("".join(cells)) != {"-"}:
                    yield cells  # the width of the rule follows the cells
            else:
                yield [line.decode(errors="surrogateescape")]


def level_text(unit, kind, level):
    if kind == "json":
        return json.dumps(canonical(unit, level), sort_keys=True, ensure_ascii=False)
    if level:
        # Text has no types: a cell that is a number is compared as one.
        unit = [("%.15g" % float(c)) if NUMBER.match(c) else c for c in unit]
    return json.dumps(unit, ensure_ascii=False)


def summary(path, kind):
    """Per level, a hash of the units in order and one that ignores order."""
    ordered = [hashlib.sha256() for _ in range(3)]
    bag = [0, 0, 0]
    count = 0
    for unit in units(path, kind):
        count += 1
        for level in range(3):
            text = level_text(unit, kind, level).encode("utf-8", "surrogateescape")
            ordered[level].update(text + b"\n")
            bag[level] = (bag[level] + int.from_bytes(hashlib.blake2b(text, digest_size=16).digest(),
                                                      "big")) % (1 << 128)
    raw = hashlib.sha256()
    with path.open("rb") as f:
        while chunk := f.read(1 << 20):
            raw.update(chunk)
    return {"raw": raw.hexdigest(), "ordered": [h.hexdigest() for h in ordered], "bag": bag,
            "count": count}


VERDICTS = ["same values", "same values, 15 digits", "same values, 15 digits, numeric strings"]


def verdict(a, b):
    if a["raw"] == b["raw"]:
        return "identical bytes"
    for level in range(3):
        if a["ordered"][level] == b["ordered"][level]:
            return VERDICTS[level]
        if a["bag"][level] == b["bag"][level] and a["count"] == b["count"]:
            return VERDICTS[level] + ", other order"
    return "differs"


def close(a, b):
    """Equal, with numbers and numeric strings within one part in 10**12."""
    if isinstance(a, dict) and isinstance(b, dict):
        return a.keys() == b.keys() and all(close(v, b[k]) for k, v in a.items())
    if isinstance(a, list) and isinstance(b, list):
        return len(a) == len(b) and all(map(close, a, b))
    if a == b:
        return True
    try:
        if isinstance(a, bool) or isinstance(b, bool) or a is None or b is None:
            return False
        if any(isinstance(v, str) and not NUMBER.match(v) for v in (a, b)):
            return False
        x, y = float(a), float(b)
    except (TypeError, ValueError):
        return False
    return abs(x - y) <= 1e-12 * max(abs(x), abs(y))


def coarse(unit, kind):
    """A sort key that puts the same record at the same place in two outputs."""
    def walk(v):
        if isinstance(v, dict):
            return {k: walk(x) for k, x in v.items()}
        if isinstance(v, list):
            return [walk(x) for x in v]
        if isinstance(v, bool) or v is None or (isinstance(v, str) and not NUMBER.match(v)):
            return v
        f = float(v)
        return str(int(f)) if f.is_integer() and abs(f) < 2 ** 53 else "%.6g" % f
    return json.dumps(walk(unit), sort_keys=True, ensure_ascii=False)


def first_difference(left, right, kind, limit=600_000):
    """A second look at two outputs that differ after rounding. Returns a
    verdict, how many units differ in place, and the first of them."""
    differing, sample, total = 0, "", 0
    for i, (a, b) in enumerate(itertools.zip_longest(units(left, kind), units(right, kind))):
        total += 1
        if a is None or b is None:
            differing += 1
            sample = sample or f"unit {i + 1}: only in {'right' if a is None else 'left'}"
            continue
        if close(a, b):
            continue
        differing += 1
        if sample:
            continue
        if kind == "json" and isinstance(a, dict) and isinstance(b, dict):
            ca, cb = canonical(a, 2), canonical(b, 2)
            keys = sorted(k for k in set(ca) | set(cb) if ca.get(k, "<absent>") != cb.get(k, "<absent>"))
            show = lambda r, k: json.dumps(r[k], ensure_ascii=False) if k in r else "<absent>"  # noqa: E731
            sample = f"unit {i + 1}: " + "; ".join(f"{k}: {show(a, k)} | {show(b, k)}" for k in keys[:3])
        else:
            sample = f"unit {i + 1}: {json.dumps(a, ensure_ascii=False)} | {json.dumps(b, ensure_ascii=False)}"
    if not differing:
        return "same values within 1e-12", 0, ""
    if total <= limit and "only in" not in sample:
        a, b = (sorted(units(p, kind), key=lambda u: coarse(u, kind)) for p in (left, right))
        if all(map(close, a, b)):
            return "same values within 1e-12, other order", 0, ""
    return "differs", differing, sample[:400]


def detail(left, right, kind):
    """What two outputs with different bytes differ in: how many units are
    not exactly equal in place, and the first of them. Where every unit is
    equal, the first line whose bytes differ."""
    unequal, example = 0, ""
    for i, (a, b) in enumerate(itertools.zip_longest(units(left, kind), units(right, kind))):
        if a == b:
            continue
        unequal += 1
        if example:
            continue
        if isinstance(a, dict) and isinstance(b, dict):
            keys = sorted(k for k in set(a) | set(b) if k not in a or k not in b or a[k] != b[k])
            show = lambda r, k: json.dumps(r[k], ensure_ascii=False) if k in r else "<absent>"  # noqa: E731
            example = f"unit {i + 1}: " + "; ".join(f"{k}: {show(a, k)} | {show(b, k)}" for k in keys[:3])
        else:
            show = lambda u: "<absent>" if u is None else json.dumps(u, ensure_ascii=False)  # noqa: E731
            example = f"unit {i + 1}: {show(a)[:150]} | {show(b)[:150]}"
    if not unequal:
        with left.open("rb") as f, right.open("rb") as g:
            for i, (a, b) in enumerate(itertools.zip_longest(f, g)):
                if a != b:
                    show = lambda x: "<absent>" if x is None else x.decode(errors="replace").rstrip("\n")[:150]  # noqa: E731
                    example = f"line {i + 1}: {show(a)} | {show(b)}"
                    break
    return unequal, example[:400]


# Fixtures -----------------------------------------------------------------

def fixture(path, shape, size):
    """At least SIZE bytes of a shape. The mixed corpus and its CSV form are
    a block of about 1 MB repeated whole, so a size rounds up to the next
    block; below one block it is cut at a line, and size 1 is one record."""
    if shape in ("mixed-run", "csv"):
        rows = run.sample_rows("1GB", "csv" if shape == "csv" else "json", "mixed")
        block = ("\n".join(rows) + "\n").encode()
        with path.open("wb") as f:
            if size >= len(block):
                for _ in range((size + len(block) - 1) // len(block)):
                    f.write(block)
            elif size:
                f.write(block[:block.index(b"\n", size - 1) + 1])
        return
    with path.open("wb") as out:
        sp.run([sys.executable, str(Path(__file__).with_name("json_stream.py")), "--generate",
                "--shapes", shape, "--bytes", str(size)], stdout=out, check=True,
               cwd=Path(__file__).resolve().parents[2])


class Bench:
    def __init__(self, opts, work, times, checks):
        self.opts, self.work = opts, work
        self.root = opts.dir.absolute()
        self.env = environment(self.root)
        self.times, self.checks = times, checks
        self.db = work / "db"
        self.db.write_text("".join('{"team":"t%d","label":%d}\n' % (i, i) for i in range(16)))
        self.made = {}

    def data(self, shape, size):
        key = (shape, size)
        if key not in self.made:
            self.made[key] = self.work / f"{shape}-{size}.data"
            fixture(self.made[key], shape, size)
        return self.made[key]

    def drop(self, shape, size):
        path = self.made.pop((shape, size), None)
        if path:
            path.unlink()

    def cell(self, block, shape, case, mode, size, variants, runs, compare=True, corpus=None,
             cap=None):
        """Time VARIANTS, a list of (implementation, jobs), on one input.
        SHAPE names the row. CORPUS is the generator when that differs. CAP
        runs every process in a systemd scope with that memory limit, so an
        implementation that holds its input in memory cannot take the machine."""
        prefix = (["systemd-run", "--user", "--scope", "-q", "-p", f"MemoryMax={cap}",
                   "-p", "MemorySwapMax=0"] if cap else [])
        kind = CASES[case][1]
        path = self.data("csv" if case in CSV_INPUT else corpus or shape, size)
        actual = path.stat().st_size
        # chain and multiplex take no file operand in any of the three: in
        # "file" mode the regular file is their standard input.
        operand = case not in ("multiplex", "chain")
        kept = {}
        for impl, jobs in variants:
            commands = stages(self.root, impl, jobs, case, self.db)
            before = wait_idle(self.opts.idle, self.opts.patience)
            load = os.getloadavg()[0]
            samples, retries = [], 0
            while len(samples) < runs:
                sample = trial(commands, self.env[impl], path, mode, operand, prefix=prefix)
                # A run during which other work took a CPU is taken again.
                # Clock ticks are too coarse to judge a run under 0.25 s.
                if sample[0] >= 0.25 and sample[5] > self.opts.disturbed and retries < 3 * runs:
                    retries += 1
                    wait_idle(self.opts.idle, self.opts.patience)
                    continue
                samples.append(sample)
            out = self.work / f"out-{impl}-{jobs}"
            kept_run = trial(commands, self.env[impl], path, mode, operand, out, prefix)
            codes, lines = kept_run[3], kept_run[4]
            # With no timed runs the run that kept its output is the sample.
            timed = len(samples)
            samples = samples or [kept_run]
            walls = [s[0] for s in samples]
            label = impl if impl in ("perl", "ts") else f"{impl} -j {jobs}" if jobs else f"{impl} all"
            kept[label] = out
            row = [block, shape, case, mode, actual, impl, jobs if impl in ("native", "next") else "",
                   timed, f"{statistics.median(walls):.4f}", f"{min(walls):.4f}", f"{max(walls):.4f}",
                   f"{statistics.median(s[1] for s in samples):.3f}", max(s[2] for s in samples),
                   f"{before:.2f}", f"{max(s[5] for s in samples):.2f}", f"{load:.2f}", retries,
                   "+".join(map(str, codes)), len(lines),
                   (lines[0] if lines else "")[:200], " ".join(f"{w:.4f}" for w in walls)]
            self.times.writerow(row)
            print(*row[:17], flush=True)
        if compare:
            self.compare(block, shape, case, mode, actual, kind, kept)
        for out in kept.values():
            out.unlink()

    def compare(self, block, shape, case, mode, size, kind, kept):
        """Everything against the first variant, which is native."""
        labels = list(kept)
        cache = {}

        def describe(label):
            # Outputs with the same bytes are read once.
            raw = hashlib.sha256()
            with kept[label].open("rb") as f:
                while chunk := f.read(1 << 20):
                    raw.update(chunk)
            if raw.hexdigest() not in cache:
                cache[raw.hexdigest()] = summary(kept[label], kind)
            return cache[raw.hexdigest()]

        if max(p.stat().st_size for p in kept.values()) > self.opts.compare_limit:
            # Too large to read record by record in reasonable time: compare
            # the bytes, and failing that the number of lines.
            def describe(label):  # noqa: F811
                raw, count = hashlib.sha256(), 0
                with kept[label].open("rb") as f:
                    while chunk := f.read(1 << 20):
                        raw.update(chunk)
                        count += chunk.count(b"\n")
                return {"raw": raw.hexdigest(), "count": count}
        left = describe(labels[0])
        for label in labels[1:]:
            right = describe(label)
            differing, sample, unequal, example = 0, "", "", ""
            if "ordered" not in left:
                result = ("identical bytes" if left["raw"] == right["raw"] else
                          "not compared, same line count" if left["count"] == right["count"]
                          else "differs")
            else:
                result = verdict(left, right)
            if result == "differs" and "ordered" in left:
                result, differing, sample = first_difference(kept[labels[0]], kept[label], kind)
            if result != "identical bytes" and "ordered" in left:
                unequal, example = detail(kept[labels[0]], kept[label], kind)
            row = [block, shape, case, mode, size, labels[0], label, result, left["count"],
                   right["count"], differing, sample, unequal, example]
            self.checks.writerow(row)
            print("   ", labels[0], "|", label, "|", result, unequal, example[:160], flush=True)


def measure(opts):
    setup(opts.dir, opts.release, opts.next)
    found = versions(opts.dir)
    print(json.dumps(found, indent=1), flush=True)
    opts.output.mkdir(parents=True, exist_ok=True)
    (opts.output / "comparison-versions.json").write_text(json.dumps(dict(
        found, release=opts.release, cpus=os.cpu_count(),
        cpu=next((line.split(":", 1)[1].strip() for line in Path("/proc/cpuinfo").read_text().splitlines()
                  if line.startswith("model name")), ""),
        kernel=os.uname().release), indent=1) + "\n")
    blocks = opts.blocks.split(",")
    mode = "a" if opts.append else "w"
    if opts.append:
        # Results written before a column was added get that column, empty.
        for name, columns in (("comparison.csv", TIMES), ("comparison-outputs.csv", CHECKS)):
            rows = list(csv.reader((opts.output / name).open(newline="")))
            if rows[0] != columns:
                with (opts.output / name).open("w", newline="") as f:
                    csv.writer(f, lineterminator="\n").writerows(
                        [columns] + [r + [""] * (len(columns) - len(r)) for r in rows[1:]])
    with tempfile.TemporaryDirectory(dir=opts.scratch) as tmp, \
            (opts.output / "comparison.csv").open(mode, newline="") as tf, \
            (opts.output / "comparison-outputs.csv").open(mode, newline="") as cf:
        times, checks = csv.writer(tf, lineterminator="\n"), csv.writer(cf, lineterminator="\n")
        if not opts.append:
            times.writerow(TIMES)
            checks.writerow(CHECKS)

        class Flushing:
            def __init__(self, writer, handle):
                self.writer, self.handle = writer, handle

            def writerow(self, row):
                self.writer.writerow(row)
                self.handle.flush()

        bench = Bench(opts, Path(tmp).absolute(), Flushing(times, tf), Flushing(checks, cf))
        os.environ["TMPDIR"] = tmp  # sort spills to disk here, not to a memory file system
        for impl in bench.env.values():
            impl["TMPDIR"] = tmp
        cases = opts.cases.split(",") if opts.cases else list(CASES)
        three = [("native", 1), ("native", 0), ("perl", 0), ("ts", 0)]
        levels = [("native", 1), ("native", 2), ("native", 4), ("native", 0)]
        if "three" in blocks:
            # All three on the same bytes, at a size the slow ones finish.
            for case in cases:
                for m in opts.modes.split(","):
                    bench.cell("three", "mixed-run", case, m, opts.small_bytes, three, opts.runs)
        if "shapes" in blocks:
            for shape in SHAPES:
                bench.cell("shapes", shape, "grep", "file", opts.small_bytes, three, opts.runs)
                bench.drop(shape, opts.small_bytes)
                bench.cell("shapes-big", shape, "grep", "file", opts.bytes, levels, opts.runs)
                bench.drop(shape, opts.bytes)
        if "small" in blocks:
            for name, size in SMALL.items():
                for case in ("grep", "sort-number", "collate", "tocsv"):
                    bench.cell("small", name, case, "file", size, three, opts.small_runs,
                               corpus="mixed-run")
        if "main" in blocks:
            # Native at each thread limit on the full size.
            for case in cases:
                for m in opts.modes.split(","):
                    bench.cell("main", "mixed-run", case, m, opts.bytes, levels, opts.runs)
        if "detail" in blocks:
            # Outputs only, no timing: what each difference is, on the input
            # of the block `three`.
            for case in cases:
                for m in opts.modes.split(","):
                    bench.cell("detail", "mixed-run", case, m, opts.small_bytes, three, 0)
        if "next" in blocks:
            # A later native release against the measured one: time on the
            # full size, outputs record by record on the small one.
            both = [("native", 1), ("next", 1), ("native", 0), ("next", 0)]
            every = [("next", 1), ("next", 0), ("native", 0), ("perl", 0), ("ts", 0)]
            for case in cases:
                bench.cell("next", "mixed-run", case, "file", opts.bytes, both, opts.runs)
                bench.cell("next-small", "mixed-run", case, "file", opts.small_bytes, every, 0)
        if "anchor" in blocks:
            # The slow implementations on the full size, where memory allows.
            for case in opts.anchor.split(","):
                bench.cell("anchor", "mixed-run", case, "file", opts.bytes,
                           [("native", 0), ("perl", 0), ("ts", 0)], opts.anchor_runs, cap=opts.cap)
                bench.cell("anchor", "mixed-run", case, "pipe", opts.bytes,
                           [("native", 0), ("ts", 0)], opts.anchor_runs, cap=opts.cap)


def main():
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    cli.add_argument("--dir", type=Path, default=Path(".cache/compare"),
                     help="where the three implementations are installed")
    cli.add_argument("--release", default="v0.1.15")
    cli.add_argument("--next", help="a later release tag for the block `next`")
    cli.add_argument("--blocks", default="three,main,shapes,small,anchor",
                     help="also `detail` and, with --next, `next`")
    cli.add_argument("--cases", help="comma-separated subset of the fourteen cases")
    cli.add_argument("--modes", default="file,pipe")
    cli.add_argument("--bytes", type=int, default=10**9)
    cli.add_argument("--small-bytes", type=int, default=10**8,
                     help="size of the input all three implementations read")
    cli.add_argument("--anchor", default="grep,xform,collate,fromcsv",
                     help="cases Perl and TypeScript also run at --bytes")
    cli.add_argument("--cap", default="8G", help="memory limit of each process in that block")
    cli.add_argument("--runs", type=int, default=3)
    cli.add_argument("--small-runs", type=int, default=9)
    cli.add_argument("--anchor-runs", type=int, default=3)
    cli.add_argument("--idle", type=float, default=1.0,
                     help="start a timing only when other work uses fewer CPUs than this")
    cli.add_argument("--disturbed", type=float, default=1.0,
                     help="repeat a run during which other work used more CPUs than this")
    cli.add_argument("--compare-limit", type=int, default=300 * 10**6,
                     help="largest output in bytes that is compared record by record")
    cli.add_argument("--patience", type=int, default=3600, help="seconds to wait for that")
    cli.add_argument("--scratch", default=".", help="directory on disk for fixtures and outputs")
    cli.add_argument("--output", type=Path, default=Path("docs/native/results"))
    cli.add_argument("--append", action="store_true", help="add rows to existing result files")
    cli.add_argument("--tables", action="store_true", help="print the tables from the result files")
    opts = cli.parse_args()
    if opts.tables:
        import compare_tables
        compare_tables.main(opts.output)
        return
    measure(opts)


if __name__ == "__main__":
    main()
