#!/usr/bin/env python3
"""Check collate against exact moments, independently of any Perl version."""
import argparse
from fractions import Fraction
import json
import math
import os
from pathlib import Path
import subprocess

BASES = (0, 10**5, 10**6, 5*10**6, 10**7, 3*10**7, 6*10**7, 9*10**7, 10**8,
         2*10**8, 5*10**8, 9*10**8, 999999999, 10**9, 17*10**8, 10**10, 10**12, 10**15)
X = [0, 1, 3, 7, 7, 20, 50]
Y = [13, 30, 2, 18, 7, 26, 21]
PAIR = ["v=var,t", "s=stddev,t", "c=cov,t,u"]
ALL = PAIR + ["r=corr,t,u", "fit=linreg,t,u"]


def groups():
    for base in BASES:
        for sx, sy in [(1, 1), (-1, -1), (1, -1), (-1, 1)]:
            yield [(sx * (base + x/8), sy * (base + y/4)) for x, y in zip(X, Y)]
        yield [(base + x, y) for x, y in zip(X, Y)]
        yield [(base + x, base + y) for x, y in zip(X, Y)]
        yield [(-base - x/8, str(base + y)) for x, y in zip(X, Y)]
    # Preserve adjacent integer coordinates even when their absolute
    # values no longer fit in the significand of a double.
    for base in [2**53, 10**18, -(10**18)]:
        yield [(base + x, -base + y) for x, y in zip(X, Y)]
        # A one-ulp error in the slope must not create an intercept or
        # standard error hundreds of units away on perfectly linear data.
        yield [(base + x, 3*(base + x) + 7) for x in X]
        yield [(3*(base + x), base + x + 7) for x in X]
    yield [(x - 7, y - 18) for x, y in zip(X, Y)]
    yield [(1, 1), (1, 3), (1, 2), (2, 5), (3, 6), (4, 7), (5, 1)]


def expected(points, fit):
    n = len(points)
    x, y = zip(*[(Fraction(a), Fraction(b)) for a, b in points])
    mx, my = sum(x)/n, sum(y)/n
    xx = sum((a-mx)**2 for a in x)
    yy = sum((b-my)**2 for b in y)
    xy = sum((a-mx)*(b-my) for a, b in zip(x, y))
    result = dict(v=xx/n, s=math.sqrt(xx/n), c=xy/n)
    if fit:
        slope = xy/xx
        error = (yy-slope*xy)/(n-2)
        result.update(r=float(xy)/math.sqrt(xx*yy), alpha=my-slope*mx, beta=slope,
                      alpha_se=math.sqrt(error*(Fraction(1, n)+mx*mx/xx)),
                      beta_se=math.sqrt(error/xx))
    return result


def generated_statistic(case, output):
    """Only these two generated cases differ in the last printed digit."""
    if case.name not in ("generated collate -a corr,v,w", "generated collate -a linreg,v,w"):
        return False
    points = [(r["v"], r["w"]) for r in map(json.loads, case.data.splitlines())]
    values = expected(points, True)
    assert len(output.splitlines()) == 1 and output.endswith(b"\n")
    actual = json.loads(output)
    if case.args[-1] == "corr,v,w":
        check_numbers(actual, {"corr_v_w": values["r"]}, points, tolerance=5e-15)
    else:
        assert list(actual) == ["linreg_v_w"]
        check_numbers(actual["linreg_v_w"], {k: values[k] for k in
                       ("alpha", "beta", "alpha_se", "beta_se")}, points, tolerance=5e-15)
    return True


def captured_statistic(case, result):
    """Recompute three historical Perl fixtures with rounded intermediate products."""
    if case["case"] == "linearregression('x','y') (1)":
        points = [(r["x"], r["y"]) for r in map(json.loads, case["input"].splitlines())]
        values = expected(points, True)
        for k in ("alpha_se", "beta_se"):
            result[0]["result"][k] = format(values[k], ".15g")
    if case["case"] in ("for_field(qr/^x/, qr/^y/, 'covar($f1, $f2)') (1)",
                        "for_field(qr/^x/, qr/^y/, <<covar($f1, $f2)>>) (1)"):
        points = [(r["x1"], r["y2"]) for r in map(json.loads, case["input"].splitlines())
                  if "x1" in r and "y2" in r]
        result[0]["result"]["x1,y2"] = format(float(expected(points, False)["c"]), ".15g")


def invoke(exe, records, flags, specs, error=False):
    args = [str(exe), "collate", *flags]
    for spec in specs:
        args.extend(["-a", spec])
    data = "".join(json.dumps(row)+"\n" for row in records)
    run = subprocess.run(args, input=data, capture_output=True, text=True, timeout=20,
                         env=dict(os.environ, RECS_TRACE_BACKEND="1"))
    if error:
        assert run.returncode == 255 and not run.stdout and "division by zero" in run.stderr, run
        return []
    assert run.returncode == 0 and run.stderr == "recs-backend=rust\n", run.stderr
    return [json.loads(line) for line in run.stdout.splitlines()]


def check(row, points, fit=True):
    if fit:
        row.update(row.pop("fit"))
    check_numbers(row, expected(points, fit), points)


def check_numbers(row, want, points, tolerance=2e-13):
    assert row.keys() == want.keys(), (row, want)
    for name, value in want.items():
        assert type(row[name]) in (int, float), (name, row)
        assert math.isclose(row[name], value, rel_tol=tolerance, abs_tol=tolerance if value == 0 else 0), (
            name, row[name], float(value), points)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", type=Path, default=Path("native/target/release/recs"))
    exe = parser.parse_args().binary
    sets = list(groups())
    checked = 0
    for reverse in (False, True):
        if reverse:
            sets = [points[::-1] for points in sets]
        # Interleave groups to exercise state isolation, including each prefix
        # and the final flush emitted by --incremental.
        data = [dict(g=g, t=x, u=y) for pairs in zip(*sets) for g, (x, y) in enumerate(pairs)]
        rows = invoke(exe, data, ["-k", "g"], ALL)
        assert len(rows) == len(sets)
        for g, row in enumerate(rows):
            assert row.pop("g") == g
            check(row, sets[g])
            checked += 1
        rows = invoke(exe, data, ["-k", "g", "--incremental"], PAIR)
        assert len(rows) == len(data) + len(sets)
        for i, row in enumerate(rows):
            count, g = divmod(i, len(sets))
            assert row.pop("g") == g
            check(row, sets[g][:count+1], fit=False)
            checked += 1
    # A singleton has no correlation or regression. Check the normal
    # error there and test valid fits in every complete sliding window.
    for spec in ALL[3:]:
        invoke(exe, data, ["--incremental"], [spec], error=True)
    for points in sets:
        data = [dict(t=x, u=y) for x, y in points]
        rows = invoke(exe, data, ["-c", "window,4"], ALL)
        assert len(rows) == len(points)-3
        for i, row in enumerate(rows):
            check(row, points[i:i+4])
            checked += 1
    print(f"{checked} exact moment comparisons across {len(sets)} groups and 2 undefined fits passed")


if __name__ == "__main__":
    main()
