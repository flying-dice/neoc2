#!/usr/bin/env python3
"""Fails when neoc has become slower than guard.json allows, against a pinned Lute and Go. Run setup.sh --guard first.

guard.py [OPERATION...]             checks the guarded operations
guard.py [OPERATION...] --baseline  adds one pass to guard.json; three make a baseline
"""
import datetime, json, math, statistics, sys

from harness import BUILD, HERE, KEY, OPERATIONS, PINS, command_line, load, modes_of, neoc_hash, ratio, run

REFERENCES = ["lute", "go"]
GUARD = ["neoc", *REFERENCES]
BASELINE = HERE / "guard.json"
# The guard's limit for an operation is twice its noise, at least FLOOR. Its noise is the worst, over the passes of the
# baseline, of: neoc against itself (the far end of the 95% interval from 1), and each pass's ratio to Lute and to Go
# against the median of the passes. An operation that would need more than CEILING is not guarded.
FLOOR, CEILING = 0.05, 0.10
# Rounds of the guard per operation, 12 if not named: more where a round is short or the operation noisy.
ROUNDS = {"start": 600, "map": 30, "objects": 24}


def measure_ratios(operation, names, raw):
    """Runs one operation for the guard, and gives neoc's time over each reference's."""
    mode = modes_of(operation)[-1]  # the operation alone, where it has that time
    raw.unlink(missing_ok=True)
    run(operation, names, [mode], ROUNDS.get(operation, 12), raw)
    rows = load(raw)
    if len({r["result"] for r in rows}) != 1:
        sys.exit(f"FAIL: {operation}: neoc, Lute and Go print different results")
    others = [n for n in names if n != "neoc"]
    return {name: ratio(rows, operation, "neoc", name, mode, KEY[mode]) for name in others}


def add_pass(operation, before):
    """One more pass of the baseline for an operation, from those measured before with the same neoc."""
    now = measure_ratios(operation, GUARD, BUILD / "guard.jsonl")
    # The noise needs neoc twice, in a run of its own: beside itself neoc starts faster, which would skew the ratios.
    _, low, high = measure_ratios(operation, GUARD + ["neoc-again"], BUILD / "noise.jsonl")["neoc-again"]
    binary = neoc_hash()
    passes = before["passes"] if before.get("neoc") == binary else []
    figures = {"lute": now["lute"][0], "go": now["go"][0], "noise": max(high - 1, 1 / low - 1)}
    passes.append({key: round(value, 4) for key, value in figures.items()})
    lute, go = (statistics.median(p[ref] for p in passes) for ref in REFERENCES)
    worst = max(max(p["noise"], abs(p["lute"] / lute - 1), abs(p["go"] / go - 1)) for p in passes)
    limit = max(FLOOR, math.ceil(200 * worst) / 100)
    print(f"{operation}: pass {len(passes)}, noise {worst:.1%}, needs {limit:.0%}, neoc/lute {lute:.4f}, neoc/go {go:.4f}")
    return {"limit": limit if limit <= CEILING else None, "lute": lute, "go": go, "neoc": binary, "passes": passes}


def check(operation, base):
    """Prints how one operation stands against its baseline. neoc is too slow only if both references say so: one that
    says it alone is more likely to have moved itself, or to have been moved by the machine."""
    limit, slower = base["limit"], []
    for ref, (m, lo, hi) in measure_ratios(operation, GUARD, BUILD / "guard.jsonl").items():
        change, low, high = (v / base[ref] for v in (m, lo, hi))
        verdict = "ok"
        if low > 1 + limit:
            verdict = "SLOWER"
            slower.append(ref)
        elif high < 1 - limit:
            verdict = "ok (faster: consider renewing guard.json)"
        print(f"{operation:8} neoc/{ref:4} {m:7.3f} was {base[ref]:7.3f}: {change - 1:+.1%} [{low - 1:+.1%}, {high - 1:+.1%}], limit +{limit:.0%}: {verdict}")
    if len(slower) == len(REFERENCES):
        print(f"FAIL {operation}: slower against both Lute and Go")
        return True
    if slower:
        print(f"WARNING {operation}: only neoc/{slower[0]} is over the limit. {slower[0]} or the machine may have moved, or neoc is just past the limit. It passes.")
    return False


def read_baseline():
    return json.loads(BASELINE.read_text()) if BASELINE.exists() else None


def machine():
    """What a baseline holds for: the processor, and the Lute and Go it was measured against."""
    cpu = next(line.split(":")[1].strip() for line in open("/proc/cpuinfo") if line.startswith("model name"))
    return {"cpu": cpu, "pins": {name: PINS[name][:2] for name in REFERENCES}}


def add_to_baseline(operations):
    old, current = read_baseline(), machine()
    # Passes measured before are kept, unless against another Lute or Go or on another processor.
    baselines = old["operations"] if old and all(old[key] == current[key] for key in current) else {}
    for operation in operations:
        baselines[operation] = add_pass(operation, baselines.get(operation, {}))
    data = {"date": str(datetime.date.today()), **current, "operations": baselines}
    BASELINE.write_text(json.dumps(data, indent=2) + "\n", newline="\n")
    return 0


def check_all(operations):
    old, current = read_baseline(), machine()
    if not old or old["pins"] != current["pins"] or not set(operations) <= set(old["operations"]):
        sys.exit("FAIL: guard.json lacks a baseline for these operations with the Lute and Go of pins.txt. See --baseline.")
    if old["cpu"] != current["cpu"]:
        print(f"Note: guard.json was measured on {old['cpu']}, this is {current['cpu']}. If it fails unchanged code, renew it here.")
    unguarded = [o for o in operations if old["operations"][o]["limit"] is None]
    if unguarded:
        print(f"Not guarded, too noisy, so not measured: {' '.join(unguarded)}")
    failed = [check(o, old["operations"][o]) for o in operations if o not in unguarded]
    if any(failed):
        return 1
    print("PASS")
    return 0


if __name__ == "__main__":
    parser = command_line(__doc__)
    parser.add_argument("--baseline", action="store_true")
    args = parser.parse_args()
    BUILD.mkdir(parents=True, exist_ok=True)
    act = add_to_baseline if args.baseline else check_all
    sys.exit(act(args.operations or OPERATIONS))
