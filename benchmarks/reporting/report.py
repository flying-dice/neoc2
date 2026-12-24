#!/usr/bin/env python3
"""report.py GROUP/NAME...: turns what run.sh measured into results/report.json and results/report.md, and prints the table to glance at.

Fails if neoc has become slower than before the change, by more than TOLERANCE.
"""
import json, os, statistics, sys
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent
RESULTS = Path(os.environ.get("BENCH_RESULTS", HERE / "results"))
NAMES = {"neoc": "neoc", "before": "before", "node": "Node.js", "bun": "Bun", "lute": "Lute", "python": "Python", "openresty": "OpenResty"}
NAMES["cpp"] = "C++"
TOLERANCE = 1.10  # the medians of two equal builds differ by up to 5%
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
    runtimes = {name: summary(measured) for name, measured in runs.items()}
    skipped = "before" not in runtimes and (folder.parent / "before.out").exists()  # run.sh tried it, and it failed or printed something else
    return {"benchmark": benchmark, "what": what, "cores": int(folder.name.split("-")[0]), "before_skipped": skipped, "runtimes": runtimes}


def factor(result, other, figure):
    """How many times as much neoc needs as another runtime."""
    runtimes = result["runtimes"]
    return figure(runtimes["neoc"]) / figure(runtimes[other]) if {"neoc", other} <= runtimes.keys() else None


def time(runtime):
    return runtime["ms"]["med"]


def memory(runtime):
    return runtime["memory_peak_resident"]


def marked(value, bad=2, poor=1.1, good=0.9):
    if value is None:
        return ""
    return f"{value:.2f}x" + (" 🔴" if value >= bad else " 🟠" if value >= poor else " 🟢" if value <= good else "")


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
        before = "🔴 not comparable" if result["before_skipped"] else marked(factor(result, "before", time), TOLERANCE)
        times = [before, *(marked(factor(result, other, time)) for other in ("node", "lute", "cpp"))]
        memories = [f"{memory(neoc) / 2**20:.1f} MB", *(marked(factor(result, other, memory)) for other in ("node", "lute"))]
        rows.append([f"**{result['benchmark']}**", ms(time(neoc)), *times, *memories])
    return table(["Benchmark", "neoc", "to before", "to Node.js", "to Lute", "to C++", "memory", "to Node.js", "to Lute"], rows)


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
    (RESULTS / "report.json").write_text(json.dumps({"results": results}, indent=1) + "\n")
    lines = ["## Benchmarks", "", "neoc needs this many times as much as the others."]
    lines[-1] += f" 🔴 is 2x or more, or {TOLERANCE}x of before the change. 🟠 is 1.1x or more, 🟢 is 0.9x or less."
    for cores in sorted({result["cores"] for result in results}):
        lines += ["", f"### {cores} {'core' if cores == 1 else 'cores'}", *glance([result for result in results if result["cores"] == cores])]
    print("\n".join(lines))
    for result in results:
        lines += details(result)
    (RESULTS / "report.md").write_text("\n".join(lines) + "\n")
    slower = [f"{r['benchmark']} on {r['cores']} of 2 cores" for r in results if (factor(r, "before", time) or 0) >= TOLERANCE]
    if slower:
        sys.exit(f"FAIL: neoc became slower: {', '.join(slower)}")


if __name__ == "__main__":
    main(sys.argv[1:])
