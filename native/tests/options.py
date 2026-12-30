#!/usr/bin/env python3
"""Build the option ledger from both command inventories, probing the public CLI."""

import argparse
import csv
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import zlib
from isolated import ROOT, mongo, prepare, samples

# The note native help pages end with, from the one place that defines it.
JOBS_HELP = re.search(
    r'pub const HELP: &str = "(.*?)";', (ROOT / "native/src/jobs.rs").read_text(), re.S
)[1].encode()


# One option at a time. Reference invocations use only disposable files, the
# loopback fixture and shell builtins, never a configured database or plotter.
def perl_cases():
    for line in (ROOT / "native/options.tsv").read_text().splitlines():
        command, *specs = line.split("\t")
        for spec in specs:
            aliases = re.split("[=!:]", spec)[0].split("|")
            canonical = aliases[0].lstrip("-")
            for a in aliases:
                a = a.lstrip("-")
                yield command, canonical, ("-" if len(a) == 1 else "--") + a
            if spec.endswith("!"):
                yield command, canonical, "--no" + canonical


def ts_cases():
    already = {(cmd, flag) for cmd, _, flag in perl_cases()}
    docs = json.loads(zlib.decompress((ROOT / "native/ts-docs.json.z").read_bytes()))
    for item in docs:
        for option in item["options"]:
            for flag in option["flags"]:
                if (item["name"], flag) not in already:
                    yield item["name"], option["flags"][0].lstrip("-"), flag


def probe(command, name, flag, rows, d, ts):
    args, data, *_ = rows.get(command, ([], ""))
    data = data.replace("é", "z").replace("東京", "tokyo")

    def change(previous, value=None, *, remove=1):
        i = args.index(previous)
        new = [flag] if value is None else [flag, value]
        return args[:i] + new + args[i + remove :]

    def replace(previous):
        return change(previous)

    # Universal options use the same fixture as the command-level probe.
    if (
        name.startswith(("help", "list", "show-"))
        and name != "show-chain"
        or command == "help"
    ):
        extra = {
            "show-aggregator": ["count"],
            "show-clumper": ["keylru"],
            "show-deaggregator": ["unarray"],
        }.get(name, [])
        return [flag, *extra], ""
    if name == "filename-key":
        return [flag, "_src", *args], data
    if command == "validate":
        if name == "schema":
            return [flag, "g:string"], data
        if name == "coerce":
            return [flag, "v", "--schema", "v:number"], data
        return [flag, "issues" if name == "errors-key" else "rejects.jsonl", *args], data
    if command == "asofjoin":
        if name in ("time", "field"):
            return replace("--" + name), data
        return [flag, "g" if name == "by" else "10", *args], data
    if command == "fromarchive":
        if name == "header":
            return [flag, "--format", "csv", "csv.zip"], ""
        value = {"match": "*.jsonl", "format": "jsonl", "max-bytes": "128"}.get(name, "meta")
        return [flag, value, *args], ""
    if command == "toindex":
        if name == "upsert":
            return [flag, *args], data
        return replace("-k"), data
    if command == "chain":
        return [flag, *args], data
    if command in ("grep", "xform", "eval", "assert", "generate", "annotate"):
        code = args[-1]
        prefix = args[:-1]
        if name in ("e", "expr"):
            return [*prefix, flag, code], data
        if name in ("E", "snippet-file"):
            (d / "code").write_text(code)
            return [*prefix, flag, "code"], data
        if name in ("m", "M"):
            return [flag, "List::Util", *args], data
        if name == "lang":
            return [flag, "perl", *args], data
        if name == "shell":
            return [flag, "echo '{\"v\":1.5}'"], '{"x":1}\n'
        if name == "keys":
            return replace("-k"), data
    if command in ("collate", "multiplex"):
        extra = {
            "key": ["g"],
            "size": ["1"],
            "clumper": ["keylru,g,2"],
            "dlkey": ["label=val('g')"],
            "dlclumper": ["window(2)"],
            "line-key": ["line"],
        }
        if name == "line-key":
            return [
                flag,
                "line",
                "recs-fromsplit",
                "-k",
                "a,b",
                "-d",
                ",",
            ], '{"line":"one,two"}\n'
        if name in ("output-file-key", "output-file-eval"):
            return [
                "-k",
                "g",
                flag,
                "g" if name.endswith("key") else "{{g}}.out",
                "--",
                "tocsv",
                "-k",
                "g,v",
            ], data
        if name == "aggregator":
            return replace("-a"), data
        if name == "dlaggregator":
            return [flag, "total=sum(v)"], data
        if name == "mr-agg":
            return [flag, "total", "{{v}}", "$a+$b", "$a"], data
        if name == "ii-agg":
            return [flag, "total", "0", "$a+{{v}}", "$a"], data
        base = (
            ["-a", "count"] if command == "collate" else ["recs-collate", "-a", "count"]
        )
        keys = [] if name in ("key", "clumper", "dlclumper", "dlkey") else ["-k", "g"]
        return [flag, *extra.get(name, []), *keys, *base], data
    if command == "decollate":
        if name == "deaggregator":
            return replace("-d"), data
        if name == "only":
            return [flag, *args], data
        return [flag, "unarray,a,k" if ts else "unarray('a','k')"], data
    if command == "flatten":
        if name in ("depth", "separator"):
            return [flag, "2" if name == "depth" else ".", "-k", "n"], data
        return [flag, "n"], data
    if command == "fromatomfeed":
        return (replace("--max") if name == "max" else [flag, *args]), data
    if command in ("fromcsv", "fromsplit"):
        if name in ("keys", "key"):
            return [flag, "g,v", "-d", ","], "ab,1.5\n"
        if name == "delim":
            return [flag, ";", "--header"], "g;v\nab;1.5\n"
        extra = {"quote": ["'"], "escape": ["\\"]}
        return [flag, *extra.get(name, []), "-d", ","], "g,v\nab,1.5\n"
    if command == "fromdb":
        if name == "table":
            return [flag, "recs", "--dbfile", "sample.db"], ""
        if name == "sql":
            return replace("--sql"), ""
    if command == "fromfixed":
        return (replace("-k") if name == "fields" else [flag, *args]), data
    if command == "fromjsonarray":
        return [flag, "v"], data
    if command == "fromkv":
        if name == "entry-delim":
            return [
                flag,
                ";",
                "--kv-delim",
                "=",
                "--record-delim",
                "%\n",
            ], "g=ab;v=1.5%\n"
        return replace("--" + name), data
    if command == "frommongo":
        return replace("--" + name), data
    if command == "frommultire":
        if "regex" in name:
            return replace("--re"), data
        return [flag, *(["x"] if name == "keep" else []), *args], data
    if name in ("key", "field") and command == "fromxls":
        return [flag, "name,age,city", *args], data
    if name == "key" and command == "expandjson":
        return replace("-k"), data
    if name == "key" or name == "keys":
        normal = {"fromps": "--key", "togdgraph": "--key", "tognuplot": "--key"}
        if command == "todb":
            return [flag, "g,v", *args], data
        if command == "toprettyprint":
            return [flag, "g,v"], data
        return replace(normal.get(command, "-k")), data
    if command == "fromps":
        return [flag, "--key", "pid"], data
    if command == "fromtcpdump":
        return replace("--data"), data
    if command == "fromxml" and name == "element":
        return replace("--element"), data
    if command == "join" and name == "operation":
        return [flag, "$d->{ex} = $r->{v};", *args], data
    if command == "normalizetime":
        return replace(
            {"epoch": "--epoch", "threshold": "-n"}[name]
        ) if name != "strict" else [flag, *args], data
    if command == "stream2table":
        return replace("--field"), data
    if command == "substream":
        return replace("-b"), data
    if command == "todb" and name == "debug":
        return [flag, "-k", "v", *args], data
    if command == "todb" and name == "table":
        return replace("--table"), data
    if command == "togdgraph":
        if name in ("png-file", "dump-use-spec"):
            return replace("--" + name), data
        value = {
            "type": "line",
            "width": "480",
            "height": "290",
            "graph-title": "plot",
            "label-x": "x",
            "label-y": "v",
            "option": "transparent=1",
        }[name]
        return [flag, value, *args], data
    if command == "tognuplot":
        if name == "dump-to-screen":
            return args, data
        val = {
            "title": "plot",
            "using": "1:2",
            "label": "v",
            "plot": "1:2",
            "file": "chart.png",
            "gnuplot-command": "gnuplot",
            "precommand": "set grid",
        }.get(name)
        return [flag, *([val] if val else []), *args], data
    if command == "tojsonl":
        value = {"rows": ["1"], "batch-id": ["trial"]}.get(name, [])
        return [flag, *value, *args], data
    if command == "tofiles":
        if name in ("by", "key", "k"):
            return [flag, "g", args[-1]], data
        return [flag, *(["1"] if name == "max-open" else []), *args], data
    if command == "topn" and name == "topn":
        return replace("-n"), data
    if command == "toptable" and name.endswith("-field"):
        return replace("-" + name[0]), data
    if command == "chain" and name == "dry-run":
        return [flag, *args], data
    if command in ("parsedate", "fromxls", "tochart", "expandjson"):
        if name == "dump-spec":
            return args, data
        if name == "output-epoch":
            return replace("-E"), data
        if name == "epoch":
            return [flag, "-k", "t", "-E"], '{"t":12345}\n'
        if name == "format":
            data = '{"t":"2000-01-02"}\n'
        if name == "output-format":
            args = args[:2]
        if name == "output-file":
            args = args[:2]
        value = {
            "type": "bar",
            "label-key": "g",
            "width": "40",
            "height": "10",
            "title": "test",
            "output-file": "chart.svg",
            "timezone": "UTC",
            "format": "%Y-%m-%d",
            "output-format": "%Y",
            "output": "parsed",
            "sheet": "Sheet1",
        }.get(name)
        return [flag, *([value] if value else []), *args], data
    fixed = {
        "diagnostic": "bad",
        "A": "1",
        "B": "1",
        "C": "1",
        "after-context": "1",
        "before-context": "1",
        "context": "1",
        "post-snippet": "1",
        "pre-snippet": "1",
        "cellattributes": 'class="cell"',
        "rowattributes": 'class="row"',
        "cell": "id",
        "row": "id",
        "pin": "g=ab",
        "sort": "g=lex",
        "delim": ";",
        "delimiter": "/",
        "n": "1",
        "keychain": "source",
    }
    return [flag, *([fixed[name]] if name in fixed else []), *args], data


def extra_cases():
    for cmd, flags in (
        ("fromdb", ["--sqlite", "--port"]),
        ("todb", ["--sqlite", "--port"]),
    ):
        for flag in flags:
            if (cmd, flag) not in {(c, f) for c, _, f in ts_cases()}:
                yield cmd, flag[2:], flag


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--binary", type=Path, default=ROOT / "native/target/release/recs")
    p.add_argument("--report", type=Path, required=True)
    p.add_argument("--only", nargs="+")
    p.add_argument("--verbose", action="store_true")
    a = p.parse_args()
    results = []
    with tempfile.TemporaryDirectory() as tmp, mongo() as uri:
        d = Path(tmp)
        env = prepare(d, a.binary)
        for lang in ("perl", "python3", "node"):
            if exe := shutil.which(lang):
                env["RECS_SNIPPET_" + lang.upper()] = exe
        reference = dict(
            os.environ,
            HARNESS_ACTIVE="1",
            PERL_HASH_SEED="0",
            PERL_PERTURB_KEYS="0",
            LC_ALL="C",
            COLUMNS="100",
            LINES="30",
            TZ="UTC",
            RECS_RUNTIME=str(ROOT),
            HOME=tmp,
            XDG_CONFIG_HOME=tmp,
            PAGER="cat",
        )
        rows = samples(uri)
        shutil.copy2(ROOT / "perl/tests/files/sqliteDB", d / "sample.db")
        for family, inventory in [
            ("Perl", perl_cases()),
            ("TS", ts_cases()),
            ("native", extra_cases()),
        ]:
            for cmd, name, flag in inventory:
                if a.only and cmd not in a.only:
                    continue
                ts = family == "TS"
                item = dict(
                    family=family,
                    command=cmd,
                    flag=flag,
                    engine="rust",
                    reference_status="",
                    native_status="",
                    result="",
                    note="",
                )
                results.append(item)
                if cmd.startswith("DBHandle/") or (
                    cmd in ("fromdb", "todb")
                    and name
                    in (
                        "db",
                        "dbfile",
                        "dbname",
                        "host",
                        "password",
                        "port",
                        "type",
                        "user",
                        "sqlite",
                    )
                ):
                    if cmd == "DBHandle/oracle":
                        item.update(
                            result="plan", note="oracle_plan, no live Oracle connection"
                        )
                    else:
                        item.update(
                            result="driver suite", note="servers.py and sqlite.py"
                        )
                    continue
                if cmd == "frommongo" and name in ("user", "password"):
                    item.update(
                        result="plan",
                        note="Mongo credential parser, no live authentication",
                    )
                    continue
                args, data = probe(cmd, name, flag, rows, d, ts)

                def invoke(native):
                    for path in (
                        "table.db",
                        "rejects.jsonl",
                        "test.png",
                        "chart.svg",
                        "ab",
                        "bc",
                        "ab.out",
                        "bc.out",
                    ):
                        (d / path).unlink(missing_ok=True)
                    if cmd == "toindex":
                        (d / "sample.idx").unlink(missing_ok=True)
                        if name == "upsert":
                            subprocess.run([d / "bin/recs", "toindex", "-k", "g", "sample.idx"],
                                           cwd=d, env=env, input=b"", capture_output=True, check=True)
                    prefix = (
                        [d / "bin/recs", *(["--ts"] if ts else [])]
                        if native
                        else [ROOT / "bin/recs"]
                        if ts
                        else ["perl", ROOT / "perl/recs"]
                    )
                    r = subprocess.run(
                        [*prefix, cmd, *args],
                        cwd=d,
                        env=env if native else reference,
                        input=data.encode(),
                        capture_output=True,
                        timeout=12,
                    )
                    out, err = r.stdout, r.stderr
                    if native:
                        # Perl and TypeScript help has no -j note.
                        out = out.removesuffix(JOBS_HELP)
                        assert err.startswith(b"recs-backend=rust\n")
                        assert (
                            b"recs-backend=perl" not in err
                            and b"recs-backend=ts" not in err
                        )
                        err = err.removeprefix(b"recs-backend=rust\n")
                        languages = re.findall(rb"^recs-snippet=([^\n]+)", err, re.M)
                        if languages:
                            item["engine"] += "+snippet-" + languages[0].decode()
                        err = re.sub(rb"^recs-snippet=.*\n", b"", err, flags=re.M)
                    if cmd == "fromps" and b'"pid"' in out:
                        out = b"".join(
                            t
                            for t in out.splitlines(True)
                            if str(json.loads(t).get("pid")) == str(os.getpid())
                        )
                    if cmd == "multiplex" and name.startswith("output-file-"):
                        for path in ("ab", "bc", "ab.out", "bc.out"):
                            if (d / path).exists():
                                out += path.encode() + (d / path).read_bytes()
                    if (
                        cmd == "tochart"
                        and name == "output-file"
                        and (d / "chart.svg").exists()
                    ):
                        out += (d / "chart.svg").read_bytes()
                    return r.returncode, out, err

                old = invoke(False)
                new = invoke(True)
                item.update(reference_status=old[0], native_status=new[0])
                diffs = [
                    name
                    for name, x, y in zip(
                        ["status", "output", "diagnostic"],
                        (*old[:2], bool(old[2])),
                        (*new[:2], bool(new[2])),
                    )
                    if x != y
                ]
                if diffs == ["output"] and cmd == "fromps" and flag == "--help":
                    static = subprocess.run(
                        [
                            "perl",
                            ROOT / "perl/recs",
                            ROOT / "native/help.pl",
                            cmd,
                            flag,
                        ],
                        capture_output=True,
                        env=reference,
                        check=False,
                    )
                    assert static.stdout == new[1]
                    item.update(
                        result="static help",
                        note="bundled platform lists instead of host process fields",
                    )
                elif diffs == ["output"] and cmd == "fromtcpdump":
                    # Perl joins seconds and microseconds without padding,
                    # which turns .088858 into .88858. Native prints six
                    # digits, as tcpdump does.
                    padded = re.sub(
                        rb'"timestamp":"(\d+)\.(\d{1,5})"',
                        lambda m: b'"timestamp":"%s.%06d"' % (m[1], int(m[2])),
                        old[1],
                    )
                    assert padded.decode("latin1").encode() == new[1]
                    item.update(
                        result="UTF-8",
                        note="pad microseconds, encode packet bytes as Unicode code points",
                    )
                elif diffs == ["output"] and cmd == "join" and flag == "--accumulate-right":
                    # Perl accumulates onto the database record and then
                    # prints it only with --left.
                    assert old[1] == b"" and json.loads(new[1]) == {
                        **json.loads(data.splitlines()[0]),
                        "extra": 1,
                    }, (old, new)
                    item.update(
                        result="correction",
                        note="print the database records that matched",
                    )
                elif diffs == ["output"] and cmd == "frommultire" and not ts:
                    # Perl looks for the field before it flushes the record
                    # it has, and looking added the field as null.
                    assert old[1] == b'{"x":null}\n{"x":"ab"}\n' and new[1] == b'{}\n{"x":"ab"}\n', (old, new)
                    item.update(
                        result="correction",
                        note="looking for a field adds nothing to the record that is flushed",
                    )
                elif diffs == ["output"] and ts and cmd == "fromps":
                    assert json.loads(old[1]) == {"pid": str(os.getpid())}
                    assert json.loads(new[1]) == {"pid": os.getpid()}
                    item.update(result="Perl", note="numeric process ID")
                elif diffs == ["output"] and ts and cmd == "tohtml":
                    assert re.sub(rb"<(t[rdh]) >", rb"<\1>", new[1]) == old[1]
                    item.update(
                        result="Perl",
                        note="space before the end of a tag without attributes",
                    )
                elif diffs == ["output"] and ts:
                    assert list(map(json.loads, old[1].splitlines())) == list(
                        map(json.loads, new[1].splitlines())
                    ), (cmd, flag)
                    item.update(result="Perl", note="sorted record keys")
                elif diffs:
                    item.update(result="diff", note=" ".join(diffs))
                    print(cmd, flag, *diffs, old[0], new[0], flush=True)
                    if a.verbose:
                        pos = next(
                            (
                                i
                                for i, (u, v) in enumerate(zip(old[1], new[1]))
                                if u != v
                            ),
                            min(len(old[1]), len(new[1])),
                        )
                        for x in (old, new):
                            print(
                                x[1][max(0, pos - 10) : pos + 48], x[2][:80], flush=True
                            )
                elif old[0] and not (
                    flag.startswith(("--list", "--help", "--show")) or cmd == "help"
                ):
                    item.update(result="same error", note="both commands rejected")
                else:
                    item.update(result="match")
    with a.report.open("w", newline="") as f:
        writer = csv.DictWriter(f, fieldnames=results[0], lineterminator="\n")
        writer.writeheader()
        writer.writerows(results)
    from collections import Counter

    print(len(results), dict(Counter(x["result"] for x in results)))
    assert not any(x["result"] == "diff" for x in results)


if __name__ == "__main__":
    main()
