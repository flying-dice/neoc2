#!/usr/bin/env python3
"""Compares neoc with other runtimes. Run setup.sh first.

run.py [OPERATION...] [--rounds N] [--out DIR]  adds N rounds to DIR/raw.jsonl and writes DIR/tables.md
run.py --table [--out DIR]                      only rewrites the tables
"""
import datetime, sys
from pathlib import Path

from harness import BUILD, HERE, KEY, OPERATIONS, RUNTIMES, TOOLS, command_line, load, median_with_interval, modes_of, neoc_hash
from harness import ratio, rounds_of, run


def record_versions(out):
    """Writes out/versions.txt for the neoc about to be measured. setup.sh knows the source and compiler of the one it
    built, and of no other. Refuses to add the rounds of one neoc to those of another."""
    measured, record = f"neoc: {neoc_hash()} ", out / "versions.txt"
    if (out / "raw.jsonl").exists() and record.exists() and not record.read_text(encoding="utf-8").startswith(measured):
        sys.exit(f"{out} holds rounds of another neoc. Give another --out.")
    lines = (TOOLS / "versions.txt").read_text(encoding="utf-8").splitlines()
    if not lines[0].startswith(measured):
        others = [line for line in lines if not line.startswith(("neoc:", "neoc source:"))]
        lines = [measured + "(sha256 prefix of the binary), not the one setup.sh built", "neoc source and compiler: not known", *others]
    record.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")


def section(mine, operation, names, summary, noisy):
    """One operation's table, as lines. Notes what the summaries need in summary and noisy."""
    results = {r["result"] for r in mine}
    if len(results) != 1:
        return [f"## {operation}: REFUSED, the runtimes print different results: {results}\n"]
    modes = modes_of(operation)
    noise = []
    for mode in modes:
        m, lo, hi = ratio(mine, operation, "neoc-again", "neoc", mode, KEY[mode])
        if abs(m - 1) > 0.03:
            noisy.add((mode, operation))
        noise.append(f"{mode} neoc-again/neoc {m:.3f} [{lo:.3f}, {hi:.3f}] {'NOT RELIABLE' if (mode, operation) in noisy else 'reliable'}")
    rounds = len(rounds_of(mine, operation, "neoc", "whole", "wall_ns"))
    lines = [f"## {operation} ({rounds} rounds, all print `{results.pop()}`)\n\nNoise: {'; '.join(noise)}\n",
             "| runtime | whole ms [95%] | whole × neoc [95%] | CPU ms | peak MB | warm ms [95%] | warm × neoc [95%] |",
             "|---|---|---|---|---|---|---|"]
    for name in names:
        column = lambda mode, key: median_with_interval(list(rounds_of(mine, operation, name, mode, key).values()))
        cells, cpu, peak = [name], column("whole", "cpu_us")[0] / 1e3, column("whole", "peak_kb")[0] / 1024
        for mode in modes:
            time, times = column(mode, KEY[mode]), ratio(mine, operation, name, "neoc", mode, KEY[mode])
            digits = 1 if mode == "whole" else 2
            cells.append("{:.{d}f} [{:.{d}f}, {:.{d}f}]".format(*(v / 1e6 for v in time), d=digits))
            cells.append("{:.2f} [{:.2f}, {:.2f}]".format(*times))
            if mode == "whole":
                cells += [f"{cpu:.1f}", f"{peak:.1f}"]
            unclear = "≈" if name != "neoc" and times[1] <= 1 <= times[2] else ""
            summary[mode].setdefault(name, {})[operation] = (f"{time[0] / 1e6:.1f}" if mode == "whole" else f"{times[0]:.2f}") + unclear
        summary["peak"].setdefault(name, {})[operation] = f"{peak:.1f}"
        lines.append("| " + " | ".join(cells + ["n/a"] * (2 if operation == "start" else 0)) + " |")
    return lines + [""]


def tables(out):
    rows, text, summary, noisy = load(out / "raw.jsonl"), [], {"warm": {}, "whole": {}, "peak": {}}, set()
    names = [n for n in RUNTIMES if any(r["runtime"] == n for r in rows)]
    for operation in OPERATIONS:
        mine = [r for r in rows if r["operation"] == operation]
        if mine:
            text += section(mine, operation, names, summary, noisy)
    text.append("Below, ≈: no difference from neoc can be claimed; †: neoc against itself differs by over 3%, not reliable.\n")
    for title, key, columns in [("Warm time, as a multiple of neoc's (under 1 is faster)", "warm", OPERATIONS[1:]),
                                ("Whole run, ms", "whole", OPERATIONS), ("Peak memory of the whole run, MB", "peak", ["start", "objects"])]:
        columns = [c for c in columns if any(c in v for v in summary[key].values())]
        heads = [c + ("†" if (key, c) in noisy else "") for c in columns]
        text += [f"## {title}\n", "| runtime | " + " | ".join(heads) + " |", "|---" * (len(columns) + 1) + "|"]
        text += ["| " + " | ".join([n] + [v.get(c, "") for c in columns]) + " |" for n, v in summary[key].items()]
        text.append("")
    (out / "tables.md").write_text("\n".join(text), encoding="utf-8", newline="\n")
    print("\n".join(text))


if __name__ == "__main__":
    parser = command_line(__doc__)
    parser.add_argument("--out", type=Path, default=HERE / "results" / str(datetime.date.today()))
    one_of = parser.add_mutually_exclusive_group()
    one_of.add_argument("--rounds", type=int, help="10 if not given")
    one_of.add_argument("--table", action="store_true")
    args = parser.parse_args()
    if args.table and args.operations:
        parser.error("--table rewrites the tables of all operations, so it takes none")
    args.out.mkdir(parents=True, exist_ok=True)
    if not args.table:
        BUILD.mkdir(parents=True, exist_ok=True)
        record_versions(args.out)
        rounds = 10 if args.rounds is None else args.rounds
        for operation in args.operations or OPERATIONS:
            run(operation, list(RUNTIMES), modes_of(operation), rounds, args.out / "raw.jsonl")
    tables(args.out)
