"""Read a saved exploratory case. This tool never executes the stored programs."""

import argparse
import csv
import gzip
import json
import sys
from collections import Counter
from pathlib import Path

RESULTS = Path(__file__).resolve().parents[2] / "docs/native/results"


def read_cases():
    with gzip.open(RESULTS / "exploratory.jsonl.gz", "rt", encoding="ascii") as archive:
        for line in archive:
            yield json.loads(line)


def check_typescript():
    """Check the reference-only index separately from native replay status."""
    ids = set()
    with gzip.open(RESULTS / "exploratory-ts.csv.gz", "rt", encoding="ascii") as data:
        for row in csv.DictReader(data):
            key = row["id"]
            argv = json.loads(row["argv"])
            if not key or key in ids:
                raise ValueError(f"invalid TypeScript comparison identifier {key}")
            if (argv or ["(no command)"])[0] != row["command"]:
                raise ValueError(f"command mismatch for {key}")
            if not row["ts_vs_perl"] or not row["native_vs_perl_at_review"]:
                raise ValueError(f"missing comparison for {key}")
            ids.add(key)
    print(f"TypeScript versus Perl differences {len(ids)}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("id", nargs="?", help="case identifier from exploratory.csv")
    parser.add_argument(
        "--stdin", action="store_true", help="only write the original input bytes"
    )
    parser.add_argument(
        "--file", help="only write the bytes of this named input fixture"
    )
    args = parser.parse_args()
    if args.id is None and (args.stdin or args.file):
        parser.error("supply a case identifier")
    if args.id is not None:
        for case in read_cases():
            if case["id"] != args.id:
                continue
            stream = case.get("stream")
            if stream == "services" and (args.stdin or args.file):
                from exploratory_streams import review_thirteen

                if args.file and args.file != "in":
                    parser.error("input file is absent from this case")
                sys.stdout.buffer.write(review_thirteen(case["seed"], case["rows"]))
                return
            if stream in ("hosts", "servers") and (args.stdin or args.file):
                from exploratory_streams import review_eleven, review_twelve

                generate = review_eleven if stream == "hosts" else review_twelve

                if args.file:
                    parser.error("input file is absent from this case")
                sys.stdout.buffer.write(
                    generate(case["seed"], case["rows"], case["kind"])
                )
                return
            if stream == "multiplex" and (args.stdin or args.file):
                from exploratory_streams import review_ten

                if args.file and args.file != "in.j":
                    parser.error("input file is absent from this case")
                sys.stdout.buffer.write(review_ten(case["seed"], case["rows"]))
                return
            if stream == "messages" and (args.stdin or args.file):
                from exploratory_streams import review_nine

                if args.file and args.file != "f":
                    parser.error("input file is absent from this case")
                sys.stdout.buffer.write(
                    review_nine(case["seed"], case["rows"], case["kind"])
                )
                return
            if stream == "late" and (args.stdin or args.file):
                from exploratory_streams import review_eight

                if args.file and args.file != "in":
                    parser.error("input file is absent from this case")
                sys.stdout.buffer.write(
                    review_eight(case["seed"], case["rows"], case["kind"])
                )
                return
            if stream in ("requests", "sparse") and (args.stdin or args.file):
                from exploratory_streams import review_six, review_seven

                generate = review_six if stream == "requests" else review_seven
                if args.file and args.file != case["kind"] + ".jsonl":
                    parser.error("input file is absent from this case")
                sys.stdout.buffer.write(
                    generate(case["seed"], case["rows"], case["kind"])
                )
                return
            if stream == "nested" and (args.stdin or args.file):
                from exploratory_streams import review_five

                if args.file and args.file != "s.json":
                    parser.error("input file is absent from this case")
                sys.stdout.buffer.write(
                    review_five(case["seed"], case["rows"], case["kind"])
                )
                return
            if stream == "latencies" and (args.stdin or args.file):
                from exploratory_streams import review_four

                if args.file and args.file != "latencies":
                    parser.error("input file is absent from this case")
                sys.stdout.buffer.write(
                    review_four(case["seed"], case["rows"], case["tail"])
                )
                return
            if stream and case["id"].startswith("3/") and (args.stdin or args.file):
                from exploratory_streams import review_three

                if args.file and args.file not in case["fixtures"]:
                    parser.error("input file is absent from this case")
                sys.stdout.buffer.write(
                    review_three(args.file or stream, case["mixed_escapes"])
                )
                return
            if stream and (args.stdin or args.file == "small"):
                from exploratory_streams import generate

                if stream == "header":
                    if args.file:
                        parser.error("header tests have no lookup file")
                    sys.stdout.buffer.write(
                        b'{"a":1,"s":"x"}\n' * case["valid_rows"] + b'{"a":\n'
                    )
                else:
                    sys.stdout.buffer.write(generate(args.file or stream))
                return
            if args.file is not None:
                if args.file not in case["files"]:
                    parser.error("input file is absent from this case")
                data = case["files"][args.file]
            elif args.stdin:
                data = case["stdin"]
            else:
                print(json.dumps(case, indent=2))
                return
            sys.stdout.buffer.write(data.encode("utf-8", "surrogateescape"))
            return
        parser.error("no fixture with this identifier")

    counts = Counter()
    expected = set()
    with (RESULTS / "exploratory.csv").open(encoding="utf-8", newline="") as ledger:
        for row in csv.DictReader(ledger):
            key = row["id"]
            status = row["classification"]
            if status not in ("fixed", "intended", "open bug") or not row["reason"]:
                raise ValueError(f"missing classification for {key}")
            if (status == "fixed") != (row["replay"] == "match"):
                raise ValueError(f"incorrect replay result for {key}")
            if key in expected:
                raise ValueError(f"duplicate identifier {key}")
            expected.add(key)
            counts[key.split("/")[0], status] += 1
    for case in read_cases():
        expected.remove(case["id"])
    missing = list(expected)
    if missing:
        raise ValueError(f"missing input for {missing[0]}")
    check_typescript()
    for (review, status), n in sorted(counts.items()):
        print(f"Review {review} {status:9} {n:5}")


if __name__ == "__main__":
    main()
