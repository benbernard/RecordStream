"""The Markdown tables of docs/native/comparison.md, from the result files of
compare.py. Run as `python3 native/bench/compare.py --tables`."""
import csv
import json
from pathlib import Path

NAMES = {"sort-number": "sort, number", "sort-text": "sort, text", "collate-2-keys": "collate, 2 keys"}
SHORT = {
    "identical bytes": "same bytes",
    "same values": "same values",
    "same values, other order": "same values, other order",
    "same values, 15 digits": "same to 15 digits",
    "same values, 15 digits, other order": "same to 15 digits, other order",
    "same values, 15 digits, numeric strings": "same with strings as numbers",
    "same values, 15 digits, numeric strings, other order": "same with strings as numbers, other order",
    "same values within 1e-12": "same within 1e-12",
    "same values within 1e-12, other order": "same within 1e-12, other order",
    "not compared, same line count": "same line count",
    "differs": "**differs**",
}


def seconds(x):
    return f"{x:.0f}" if x >= 100 else f"{x:.1f}" if x >= 10 else f"{x:.2f}" if x >= 1 else f"{x:.3f}"


def times(a, b):
    """How many times faster B is than A."""
    r = a / b
    return f"{r:.0f}x" if r >= 10 else f"{r:.1f}x"


def mib(kib):
    return f"{kib / 1024:.0f}"


def table(head, rows):
    out = ["| " + " | ".join(head) + " |", "| " + " | ".join("---" for _ in head) + " |"]
    out += ["| " + " | ".join(map(str, r)) + " |" for r in rows]
    return "\n".join(out) + "\n"


class Results:
    def __init__(self, directory):
        self.rows = {}
        for r in csv.DictReader((directory / "comparison.csv").open()):
            label = r["impl"] if r["impl"] in ("perl", "ts") else (f"{r['impl']} -j {r['jobs']}" if r["jobs"] != "0" else f"{r['impl']} all")
            for k in ("wall_s", "wall_min_s", "wall_max_s", "cpu_s", "others_during", "load1_before", "busy_before"):
                r[k] = float(r[k])
            r["peak_KiB"] = int(r["peak_KiB"])
            self.rows[r["block"], r["shape"], r["case"], r["mode"], label] = r
        self.checks = {}
        for r in csv.DictReader((directory / "comparison-outputs.csv").open()):
            self.checks[r["block"], r["shape"], r["case"], r["mode"], r["right"]] = r
        self.cells = []
        seen = set()
        for block, shape, case, mode, _ in self.rows:
            if (block, shape, case, mode) not in seen:
                seen.add((block, shape, case, mode))
                self.cells.append((block, shape, case, mode))

    def get(self, cell, label):
        return self.rows.get((*cell, label))

    def void(self, cell, label):
        """Why a timing is not a timing of the command, or an empty string."""
        row, check = self.get(cell, label), self.checks.get((*cell, label))
        if row is None:
            return "not run"
        if check and check["lines_right"] == "0" and check["lines_left"] != "0":
            return "no output"
        native = self.get(cell, "native all")
        if row["exit"] != (native["exit"] if native else "0"):
            return "exit " + row["exit"]
        return ""

    def wall(self, cell, label):
        return self.void(cell, label) or seconds(self.get(cell, label)["wall_s"])

    def ratio(self, cell, slow, fast):
        if self.void(cell, slow) or self.void(cell, fast):
            return "–"
        return times(self.get(cell, slow)["wall_s"], self.get(cell, fast)["wall_s"])

    def spread(self, cell, labels):
        """The widest run-to-run range of the row, as a share of its median."""
        worst = 0
        for label in labels:
            r = self.get(cell, label)
            if r and not self.void(cell, label):
                worst = max(worst, (r["wall_max_s"] - r["wall_min_s"]) / r["wall_s"])
        return f"{worst * 100:.0f}%"

    def quiet(self, cell, labels):
        rows = [self.get(cell, label) for label in labels if self.get(cell, label)]
        return f"{max(r['others_during'] for r in rows):.1f}"

    def size(self, cell):
        """The actual size of a small input: the corpus repeats in whole blocks."""
        size = int(self.get(cell, "native -j 1")["bytes"])
        return ("empty" if not size else f"1 record, {size} bytes" if cell[1] == "1 record" else
                f"{size / 1024:.0f} KiB" if size < 1 << 20 else f"{size / (1 << 20):.1f} MiB")

    def same(self, cell, label):
        check = self.checks.get((*cell, label))
        if check and check["lines_right"] == "0" and check["lines_left"] != "0":
            return "**no output**"
        return SHORT.get(check["verdict"], check["verdict"]) if check else "not compared"


def three_way(res, block, mode, first="Command", key=2):
    labels = ["perl", "ts", "native -j 1", "native all"]
    rows = []
    for cell in res.cells:
        if cell[0] != block or cell[3] != mode:
            continue
        name = NAMES.get(cell[key], cell[key])
        rows.append([f"`{name}`", *(res.wall(cell, x) for x in labels),
                     res.ratio(cell, "perl", "native -j 1"), res.ratio(cell, "perl", "native all"),
                     res.ratio(cell, "ts", "native -j 1"), res.ratio(cell, "ts", "native all"),
                     res.ratio(cell, "native -j 1", "native all"), res.spread(cell, labels),
                     res.quiet(cell, labels)])
    return table([first, "Perl", "TS", "Native `-j 1`", "Native, all", "`-j 1` vs Perl", "All vs Perl",
                  "`-j 1` vs TS", "All vs TS", "All vs `-j 1`", "Spread", "Others"], rows)


def cost(res, block, mode, first="Command", key=2):
    labels = ["perl", "ts", "native -j 1", "native all"]
    rows = []
    for cell in res.cells:
        if cell[0] != block or cell[3] != mode:
            continue
        name = NAMES.get(cell[key], cell[key])
        cpu = [res.void(cell, x) or seconds(res.get(cell, x)["cpu_s"]) for x in labels]
        mem = [res.void(cell, x) or mib(res.get(cell, x)["peak_KiB"]) for x in labels]
        rows.append([f"`{name}`", *cpu, *mem])
    return table([first, "CPU s, Perl", "TS", "Native `-j 1`", "Native, all",
                  "Peak MiB, Perl", "TS", "Native `-j 1`", "Native, all"], rows)


def levels(res, block, mode, first="Command", key=2):
    labels = ["native -j 1", "native -j 2", "native -j 4", "native all"]
    rows = []
    for cell in res.cells:
        if cell[0] != block or cell[3] != mode:
            continue
        name = NAMES.get(cell[key], cell[key])
        one, every = res.get(cell, labels[0]), res.get(cell, labels[3])
        found = [res.checks.get((*cell, x), {}).get("verdict") for x in labels[1:]]
        same = "not compared" if None in found else "yes" if set(found) == {"identical bytes"} else "**no**"
        rows.append([f"`{name}`", *(res.wall(cell, x) for x in labels),
                     res.ratio(cell, labels[0], labels[3]),
                     f"{seconds(one['cpu_s'])} to {seconds(every['cpu_s'])}",
                     f"{mib(one['peak_KiB'])} to {mib(every['peak_KiB'])}",
                     res.spread(cell, labels), res.quiet(cell, labels), same])
    return table([first, "`-j 1`", "`-j 2`", "`-j 4`", "All 6", "Gain", "CPU s, 1 to all",
                  "MiB, 1 to all", "Spread", "Others", "Same bytes"], rows)


def anchor(res):
    rows = []
    for cell in res.cells:
        if cell[0] != "anchor":
            continue
        labels = ["perl", "ts", "native all"]
        name = NAMES.get(cell[2], cell[2])
        mem = [res.void(cell, x) or mib(res.get(cell, x)["peak_KiB"]) for x in labels]
        rows.append([f"`{name}`", cell[3], *(res.wall(cell, x) for x in labels),
                     res.ratio(cell, "perl", "native all"), res.ratio(cell, "ts", "native all"), *mem,
                     res.spread(cell, labels), res.quiet(cell, labels)])
    return table(["Command", "Input", "Perl", "TS", "Native, all", "All vs Perl", "All vs TS",
                  "Peak MiB, Perl", "TS", "Native, all", "Spread", "Others"], rows)


def later(res):
    """A later release beside the measured one."""
    rows = []
    labels = ["native -j 1", "next -j 1", "native all", "next all"]
    for cell in res.cells:
        if cell[0] != "next":
            continue
        little = ("next-small", *cell[1:])
        change = lambda a, b: f"{(res.get(cell, b)['wall_s'] / res.get(cell, a)['wall_s'] - 1) * 100:+.0f}%"  # noqa: E731
        rows.append([f"`{NAMES.get(cell[2], cell[2])}`", res.wall(cell, labels[0]), res.wall(cell, labels[1]),
                     change(labels[0], labels[1]), res.wall(cell, labels[2]), res.wall(cell, labels[3]),
                     change(labels[2], labels[3]), res.spread(cell, labels), res.same(little, "native all"),
                     res.same(little, "perl"), res.same(little, "ts")])
    return table(["Command", "Measured `-j 1`", "Later `-j 1`", "Change", "Measured, all", "Later, all",
                  "Change", "Spread", "Output: measured vs later", "Perl vs later", "TS vs later"], rows)


def small(res):
    labels = ["perl", "ts", "native -j 1", "native all"]
    rows = []
    for cell in res.cells:
        if cell[0] != "small":
            continue
        ms = [res.void(cell, x) or f"{res.get(cell, x)['wall_s'] * 1000:.1f}" for x in labels]
        rows.append([res.size(cell), f"`{NAMES.get(cell[2], cell[2])}`", *ms,
                     res.ratio(cell, "perl", "native all"), res.ratio(cell, "ts", "native all")])
    return table(["Input", "Command", "Perl ms", "TS ms", "Native `-j 1` ms", "Native, all ms",
                  "Native vs Perl", "Native vs TS"], rows)


def outputs(res, blocks=("three",)):
    rows = []
    for cell in res.cells:
        if cell[0] not in blocks:
            continue
        name = NAMES.get(cell[2], cell[2])
        label = (f"`{name}`" if cell[0] == "three" else
                 f"`{name}`, {res.size(cell) if cell[0] == 'small' else cell[1]}")
        rows.append([label, cell[3], res.same(cell, "native all"), res.same(cell, "perl"),
                     res.same(cell, "ts")])
    return table(["Command", "Input", "Native all vs `-j 1`", "Perl vs native", "TS vs native"], rows)


def code(text, width=150):
    text = text.replace("|", "¦").replace("`", "'")
    return "`" + (text[:width] + (" …" if len(text) > width else "")) + "`" if text else ""


def differences(res, blocks, names={"perl": "Perl", "ts": "TS"}, against="native"):
    """One row for each pair of outputs whose bytes differ: what differs.
    A pipe row is printed only where it differs from the file row."""
    rows, said = [], {}
    for key, check in res.checks.items():
        if key[0] not in blocks or check["verdict"] == "identical bytes":
            continue
        verdict = SHORT.get(check["verdict"], check["verdict"])
        if check["lines_right"] == "0" and check["lines_left"] != "0":
            verdict, count, first = "**no output**", f"all {check['lines_left']}", ""
        elif check["verdict"] == "differs":
            # Beyond rounding: the units that differ by more than 1e-12.
            count = f"{check['differing']} of {check['lines_left']}"
            first = code(check["sample"])
        else:
            count = (f"{check['unequal']} of {check['lines_left']}" if check.get("unequal")
                     else "not counted")
            first = code(check.get("example") or "")
        row = [verdict, count, first]
        same = (key[0], key[1], key[2], key[4])
        if key[3] == "pipe" and said.get(same) == row[:2]:
            continue
        said.setdefault(same, row[:2])
        name = NAMES.get(key[2], key[2])
        rows.append([f"`{name}`" if key[1] == "mixed-run" else f"`{name}`, {key[1]}", key[3],
                     names.get(key[4], key[4]), *row])
    return table(["Command", "Input", "Output of", f"Against {against}", "Units that differ",
                  "First difference"], rows)


def headline(res):
    """Median and range of each ratio over the rows of a block."""
    import statistics

    def over(block, slow, fast, column="wall_s"):
        found = []
        for cell in res.cells:
            if cell[0] == block and not res.void(cell, slow) and not res.void(cell, fast):
                found.append(res.get(cell, slow)[column] / res.get(cell, fast)[column])
        if not found:
            return "not measured"
        show = lambda r: f"{r:.0f}x" if r >= 10 else f"{r:.1f}x"  # noqa: E731
        return f"{show(statistics.median(found))} ({show(min(found))} to {show(max(found))}, {len(found)} rows)"

    rows = [["Native `-j 1` against Perl, 100 MB", over("three", "perl", "native -j 1")],
            ["Native, all cores, against Perl, 100 MB", over("three", "perl", "native all")],
            ["Native `-j 1` against TypeScript, 100 MB", over("three", "ts", "native -j 1")],
            ["Native, all cores, against TypeScript, 100 MB", over("three", "ts", "native all")],
            ["Native, all cores, against `-j 1`, 100 MB", over("three", "native -j 1", "native all")],
            ["Native, all cores, against `-j 1`, 1 GB", over("main", "native -j 1", "native all")],
            ["Native `-j 4` against `-j 1`, 1 GB", over("main", "native -j 1", "native -j 4")],
            ["Native `-j 2` against `-j 1`, 1 GB", over("main", "native -j 1", "native -j 2")],
            ["Native, all cores, against Perl, 1 GB", over("anchor", "perl", "native all")],
            ["Native, all cores, against TypeScript, 1 GB", over("anchor", "ts", "native all")],
            ["Peak memory, Perl against native `-j 1`, 100 MB", over("three", "perl", "native -j 1", "peak_KiB")],
            ["Peak memory, TypeScript against native `-j 1`, 100 MB", over("three", "ts", "native -j 1", "peak_KiB")],
            ["Peak memory, native all cores against `-j 1`, 1 GB", over("main", "native all", "native -j 1", "peak_KiB")],
            ["CPU seconds, native all cores against `-j 1`, 1 GB", over("main", "native all", "native -j 1", "cpu_s")],
            ["Later release against measured, `-j 1`, 1 GB", over("next", "next -j 1", "native -j 1")],
            ["Later release against measured, all cores, 1 GB", over("next", "next all", "native all")]]
    return table(["Ratio", "Median (range, rows)"], rows)


def main(directory):
    res = Results(directory)
    found = json.loads((directory / "comparison-versions.json").read_text())
    print("<!-- Generated by `python3 native/bench/compare.py --tables`. -->\n")
    print("Versions:", "; ".join(f"{k}: {v}" for k, v in found.items()), "\n")
    sections = [
        ("### Ratios", lambda: headline(res)),
        ("### All three on 100 MB of mixed JSON lines, regular file", lambda: three_way(res, "three", "file")),
        ("### All three on the same 100 MB through a pipe", lambda: three_way(res, "three", "pipe")),
        ("### CPU seconds and peak memory, 100 MB, regular file", lambda: cost(res, "three", "file")),
        ("### CPU seconds and peak memory, 100 MB, pipe", lambda: cost(res, "three", "pipe")),
        ("### Native on 1 GB, regular file", lambda: levels(res, "main", "file")),
        ("### Native on 1 GB, pipe", lambda: levels(res, "main", "pipe")),
        ("### Perl and TypeScript on the full 1 GB", lambda: anchor(res)),
        ("### Nine shapes, `grep`, 100 MB, regular file, all three", lambda: three_way(res, "shapes", "file", "Shape", 1)),
        ("### Nine shapes, memory and CPU, 100 MB", lambda: cost(res, "shapes", "file", "Shape", 1)),
        ("### Nine shapes, `grep`, 1 GB, native", lambda: levels(res, "shapes-big", "file", "Shape", 1)),
        ("### Small inputs, regular file, milliseconds", lambda: small(res)),
        ("### The later release, 1 GB, regular file", lambda: later(res)),
        ("### Output comparison", lambda: outputs(res)),
        ("### Output comparison, shapes and small inputs", lambda: outputs(res, ("shapes", "small"))),
        ("### What differs, by command", lambda: differences(
            res, ("detail",) if any(k[0] == "detail" for k in res.checks) else ("three",))),
        ("### What differs from the later release", lambda: differences(
            res, ("next-small",), {"perl": "Perl", "ts": "TS", "native all": "measured release",
                                   "next all": "later, all cores"}, "the later release")),
    ]
    for title, make in sections:
        try:
            body = make()
        except Exception as error:  # a block that was not measured
            body = f"Not measured ({type(error).__name__}).\n"
        print(title + "\n\n" + body)
