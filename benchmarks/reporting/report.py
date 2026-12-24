#!/usr/bin/env python3
"""report.py GROUP/NAME...: turns what run.sh measured into results/report.json and results/report.md, and prints the table to glance at.

Fails if neoc takes TOLERANCE times as long as before the change, or more.
"""
import json, os, statistics, sys
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent
RESULTS = Path(os.environ.get("BENCH_RESULTS", HERE / "results"))
NAMES = {"neoc": "neoc", "before": "before", "node": "Node.js", "bun": "Bun", "lute": "Lute", "python": "Python", "openresty": "OpenResty"}
NAMES["cpp"] = "C++"
TOLERANCE = 1.1  # two equal builds differ by up to 5%
START = "startup/empty"  # what a runtime needs to start
MUCH_MORE, MORE, LESS = 2, 1.1, 0.9  # what the report marks, in times as much as another runtime
COUNTERS = {"cpu_cycles": "cycles", "instructions": "instructions", "cache_misses": "cache misses", "branch_misses": "branch misses"}


def summary(runs):
    """Average, extremes and high percentiles of the times, and the medians of everything else that hyperfine measured."""
    ms = [run["time_wall_clock"]["value"] * 1000 for run in runs]
    cuts = statistics.quantiles(ms, n=100, method="inclusive")
    times = {"avg": statistics.fmean(ms), "min": min(ms), "med": statistics.median(ms), "max": max(ms)}
    times |= {f"p({p})": cuts[p - 1] for p in (90, 95, 99)}
    others = {key: statistics.median(run[key]["value"] for run in runs) for key in ["memory_peak_resident", *COUNTERS] if key in runs[0]}
    return {"runs": len(runs), "ms": times, **others}


def read(benchmark, folder):
    """One benchmark on one number of cores, from the files of all turns."""
    runs = {}
    for turn in sorted(folder.glob("turn-*.json")):
        for result in json.loads(turn.read_text())["results"]:
            runs.setdefault(result["name"], []).extend(result["measurements"])
    source = next(path for path in sorted((HERE / benchmark).iterdir()) if path.name.startswith(("benchmark.", "neoc.")))
    what = source.read_text().splitlines()[0].lstrip("/#- ")  # by convention, the first line of a benchmark says what it does
    runtimes = {name: summary(runs[name]) for name in NAMES if name in runs}
    skipped = "before" not in runtimes and (folder.parent / "before.out").exists()  # run.sh tried it, and it failed or printed something else
    return {"benchmark": benchmark, "what": what, "cores": int(folder.name.split("-")[0]), "before_skipped": skipped, "runtimes": runtimes}


def take_off_start(result, start):
    """Takes off what the runtimes need to start, so that the work is left. Not if a start is unknown, or if a RUNTIME.sh starts something else."""
    other_programs = any((HERE / result["benchmark"]).glob("*.sh"))
    known = start is not None and start["runtimes"].keys() >= result["runtimes"].keys()
    result["without_start"] = known and result is not start and not other_programs
    if result["without_start"]:
        for name, figures in result["runtimes"].items():
            own_start = start["runtimes"][name]
            figures["ms"] = {key: value - time(own_start) for key, value in figures["ms"].items()}
            figures |= {key: figures[key] - own_start[key] for key in COUNTERS if key in figures}
            figures["too_short"] = time(figures) < time(own_start) / 10  # the start varies too much to compare so little work


def factor(result, other, figure):
    """How many times as much neoc needs as another runtime."""
    runtimes = result["runtimes"]
    return figure(runtimes["neoc"]) / figure(runtimes[other]) if {"neoc", other} <= runtimes.keys() else None


def time(runtime):
    return runtime["ms"]["med"]


def fastest(runtime):
    return runtime["ms"]["min"]


def change(result):
    """How many times as long neoc takes as before the change. A busy server slows only the median, so the fastest run has to agree."""
    factors = [factor(result, "before", figure) for figure in (time, fastest)]
    # The smaller change of the two, or 1 if they point in different directions.
    return statistics.median([*factors, 1]) if None not in factors else None


def memory(runtime):
    return runtime["memory_peak_resident"]


def time_to(result, other):
    """The cell that compares neoc's time with another runtime's."""
    too_short = any(result["runtimes"].get(name, {}).get("too_short") for name in ("neoc", other))
    return "too short" if too_short else marked(factor(result, other, time))


def marked(value, much_more=MUCH_MORE):
    if value is None:
        return ""
    return f"{value:.2f}x" + (" 🔴" if value >= much_more else " 🟠" if value >= MORE else " 🟢" if value <= LESS else "")


def table(head, rows):
    return ["", *("| " + " | ".join(row) + " |" for row in (head, ["---"] * len(head), *rows)), ""]


def ms(value):
    return f"{value:.2f} ms" if value < 10 else f"{value:.1f} ms"


def glance(results):
    """One row per benchmark: neoc's time and memory, and how they compare."""
    rows = []
    for result in results:
        neoc = result["runtimes"].get("neoc")
        if not neoc:
            continue
        before = "🔴 not comparable" if result["before_skipped"] else marked(change(result), TOLERANCE)
        times = [before, *(time_to(result, other) for other in ("node", "lute", "cpp"))]
        memories = [f"{memory(neoc) / 2**20:.1f} MB", *(marked(factor(result, other, memory)) for other in ("node", "lute"))]
        rows.append([f"**{result['benchmark']}**", ms(time(neoc)), *times, *memories])
    return table(["Benchmark", "neoc", "to before", "to Node.js", "to Lute", "to C++", "memory", "memory to Node.js", "memory to Lute"], rows)


def details(result):
    """All figures of one benchmark, folded away."""
    runtimes = {NAMES[name]: figures for name, figures in result["runtimes"].items()}
    columns = list(next(iter(runtimes.values()))["ms"])
    counters = {key: label for key, label in COUNTERS.items() if all(key in figures for figures in runtimes.values())}
    title = f"{result['benchmark']}, {result['cores']} of 2 cores: {result['what']}"
    times = [[name, *(ms(r["ms"][c]) for c in columns), str(r["runs"])] for name, r in runtimes.items()]
    needs = [[name, f"{memory(r) / 2**20:.1f} MB", *(f"{r[key] / 1e6:,.2f} M" for key in counters)] for name, r in runtimes.items()]
    tables = [*table(["", *columns, "runs"], times), *table(["", "memory", *counters.values()], needs)]
    return [f"<details><summary>{title}</summary>", *tables, "</details>"]


def main(benchmarks):
    results = [read(benchmark, folder) for benchmark in benchmarks for folder in sorted((RESULTS / benchmark / "run").glob("*-core"))]
    for cores in {result["cores"] for result in results}:
        same = [result for result in results if result["cores"] == cores]
        start = next((result for result in same if result["benchmark"] == START), None)
        for result in same:
            take_off_start(result, start)
    (RESULTS / "report.json").write_text(json.dumps({"results": results}, indent=1) + "\n")
    lines = ["## Benchmarks", "", "neoc needs this many times as much as the others."]
    lines[-1] += f" 🔴 is {MUCH_MORE}x or more, or {TOLERANCE}x of before the change. 🟠 is {MORE}x or more, 🟢 is {LESS}x or less."
    with_start = sorted({f"`{result['benchmark']}`" for result in results if not result["without_start"]})
    lines += ["", f"The times are without the start of the runtime, except for {', '.join(with_start)}."]
    for cores in sorted({result["cores"] for result in results}):
        lines += ["", f"### {cores} {'core' if cores == 1 else 'cores'}", *glance([result for result in results if result["cores"] == cores])]
    print("\n".join(lines))
    for result in results:
        lines += details(result)
    (RESULTS / "report.md").write_text("\n".join(lines) + "\n")
    slower = [f"{r['benchmark']} on {r['cores']} of 2 cores" for r in results if (change(r) or 0) >= TOLERANCE]
    if slower:
        sys.exit(f"FAIL: neoc became slower: {', '.join(slower)}")


if __name__ == "__main__":
    main(sys.argv[1:])
