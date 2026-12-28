#!/usr/bin/env python3
"""Cross-check the two source inventories and emit one row per replay or native assertion."""
import argparse
import csv
import json
import subprocess
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).parent
HARNESSES = {
    "standalone": "standalone.py", "legacy": "legacy.py", "perl-api": "perl_api.py",
    "ts-replay": "ts.py", "ts-cli": "cli.py", "explorer": "explorer.py",
    "terminal": "terminal.py", "wiring": "wiring.py", "js-api": "js_api.ts", "servers": "servers.py"
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="CI JSON report directory")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    rows = []
    counts = Counter()
    def append(suite, row, method, reference, note=""):
        assert not row.get("error"), (suite, row["source"], row["case"])
        assert row.get("outcome", "pass") in ("unit-pass", "pass")
        assert row.get("native_status", 0) == 0
        counts[suite] += 1
        rows.append(dict(source=row["source"], case=row["case"].strip(), harness=HARNESSES[suite],
                         run=counts[suite], method=method, command=row.get("command", "fromdb"),
                         expected=reference, result="pass", note=note))

    for suite in HARNESSES:
        data = json.loads((args.directory / (suite + ".json")).read_text())
        for row in data:
            if suite == "servers":
                if "source" in row:
                    append(suite,row,"container","TS",row["driver"])
            elif suite == "ts-replay":
                append(suite,row,"Rust unit" if row["outcome"] == "unit-pass" else "CLI",row["reference"],row["detail"])
            elif suite == "wiring":
                append(suite,row,"source inspection","TS and Rust",row["check"])
            elif suite == "legacy":
                append(suite,row,"Rust unit" if row.get("unit") else "CLI","Perl",row.get("unit",""))
            elif suite == "standalone":
                append(suite,row,"invalid cast" if row["case"].startswith("reject ") else "CLI","Perl")
            elif suite == "perl-api":
                append(suite,row,"Test::More","Perl")
            elif suite == "js-api":
                append(suite,row,"snippet SDK","TS")
            else:
                method = {"terminal":"tmux","ts-cli":"CLI or adapter","explorer":"editor adapter"}[suite]
                append(suite,row,method,"Perl" if row.get("exception") else "TS",row.get("exception",""))

    files = {str(p.relative_to(ROOT)) for base in ["perl/tests","tests"] for p in (ROOT/base).rglob("*.t")}
    covered = {r["source"] for r in rows if r["source"].endswith(".t")}
    assert files == covered, ("Perl file mismatch", files ^ covered)
    # Verify one result per original keeper invocation, including failed casts.
    expected = Counter((r["source"], r["case"].strip()) for name in ["perl.jsonl","aggregates.jsonl"]
                       for r in map(json.loads,(HERE/name).read_text().splitlines()))
    actual = Counter((r["source"], r["case"]) for r in rows if r["harness"]=="standalone.py")
    assert expected == actual, ("Perl fixtures", expected-actual, actual-expected)

    # Multiple init() calls in one TS test give multiple replays. Keep them in
    # the CSV but count only one test declaration. The packet adapter rechecks
    # all three fromtcpdump CLI cases and supplies the 28 parser-only cases.
    replays = json.loads((args.directory/"ts-replay.json").read_text())
    originals = defaultdict(list)
    for item in map(json.loads,(HERE/"ts.jsonl").read_text().splitlines()):
        source = item["source"]
        if not source.endswith("/fromtcpdump.test.ts"):
            assert item["runs"], (source, item["name"])
            originals[source].append(item["name"])
        for index, run in enumerate(item["runs"]):
            check = replays.pop(0)
            assert (check["source"],check["case"],check["index"],check["command"]) == (
                source,item["name"],index,run["args"][0])
    assert not replays
    for row in rows:
        if row["source"].endswith(".test.ts") and row["harness"]!="ts.py":
            originals[row["source"]].append(row["case"])
    declared = subprocess.check_output(["bun", "native/tests/inventory.ts"],cwd=ROOT,text=True)
    declarations = list(map(json.loads,declared.splitlines()))
    nfiles = len(originals)
    for test in declarations:
        pool = originals[test["source"]]
        match = next((c for c in pool if (c==test["name"] or c.endswith(" > "+test["name"]))
                      and test.get("group","") in c),None)
        assert match is not None, ("Unmapped TS case",test)
        pool.remove(match)
    assert not any(originals.values()), [(s,v) for s,v in originals.items() if v]

    rows.sort(key=lambda r:(r["source"],r["case"],r["harness"],r["run"]))
    with args.output.open("w",newline="") as f:
        writer = csv.DictWriter(f,fieldnames=rows[0],lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
    print(f"{len(files)} Perl files, {sum(r['source'].endswith('.t') for r in rows)} mapped checks")
    print(f"{nfiles} TS files, {len(declarations)} declarations including generated tests")
    print(f"{len(rows)} passing checks. Per harness {dict(counts)}")


if __name__ == "__main__":
    main()
