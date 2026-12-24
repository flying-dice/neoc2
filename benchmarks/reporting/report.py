#!/usr/bin/env python3
"""report.py GROUP/NAME...: turns what run.sh measured into results/report.json and results/report.md, and prints the table to glance at.

Fails if neoc takes TOLERANCE times as long as before the change, or more. These benchmarks are also in results/slower.txt, one per line, and in
results/code-quality.json, for GitLab.
"""
import json, os, statistics, sys
from pathlib import Path

HERE = Path(__file__).resolve().parent.parent
RESULTS = Path(os.environ.get("BENCH_RESULTS") or HERE / "results")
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
    return {"runs": len(runs), "ms": times, **others, "too_short": False}


def read(benchmark, folder):
    """One benchmark on one number of cores, from the files of all turns."""
    runs, commands = {}, {}
    for turn in sorted(folder.glob("turn-*.json")):
        for result in json.loads(turn.read_text())["results"]:  # each has a name, because run.sh gives one, and always its command and measurements
            runs.setdefault(result["name"], []).extend(result["measurements"])
            commands[result["name"]] = result["command"]
    if min(map(len, runs.values()), default=0) < 2:  # the percentiles need two
        sys.exit(f"{benchmark} has too few runs for a report. Start run.sh again.")
    # There is a program, or run.sh would have measured nothing. The first line of each says what it does, by convention.
    source = min(path for path in (HERE / benchmark).iterdir() if path.name.startswith("benchmark.") or path.suffix == ".sh")
    what = next(iter(source.read_text().splitlines()), "no description").lstrip("/#- ")
    runtimes = {name: {"command": commands[name], **summary(runs[name])} for name in NAMES if name in runs}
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
            # The start varies too much to compare so little work.
            figures["too_short"] = time(figures) < time(own_start) / 10 or fastest(figures) <= 0


def factor(result, other, figure):
    """How many times as much neoc needs as another runtime. None if one was not measured, or if its time is too short."""
    neoc, theirs = (result["runtimes"].get(name) for name in ("neoc", other))
    if not neoc or not theirs:
        return None
    if figure is not memory and (neoc["too_short"] or theirs["too_short"]):
        return None
    return figure(neoc) / figure(theirs)


def time(runtime):
    return runtime["ms"]["med"]


def fastest(runtime):
    return runtime["ms"]["min"]


def change(result):
    """How many times as long neoc takes as before the change. The median and the fastest run have to agree, in case the server was busy."""
    factors = [factor(result, "before", figure) for figure in (time, fastest)]
    # The smaller change of the two, or 1 if they point in different directions.
    return statistics.median([*factors, 1]) if None not in factors else None


def memory(runtime):
    return runtime["memory_peak_resident"]


def cell(result, other, value, much_more=MUCH_MORE):
    """How neoc compares with another runtime, for the table."""
    if value is None:
        return "too short" if other in result["runtimes"] else ""
    return f"{value:.2f}x" + (" 🔴" if value >= much_more else " 🟠" if value >= MORE else " 🟢" if value <= LESS else "")


def table(head, rows):
    return ["", *("| " + " | ".join(row) + " |" for row in (head, ["---"] * len(head), *rows)), ""]


def ms(value):
    return f"{value:.2f} ms" if value < 10 else f"{value:.1f} ms"


def mebibytes(runtime):
    return f"{memory(runtime) / 2**20:.1f} MiB"


def glance(results):
    """One row per benchmark: neoc's time and memory, and how they compare."""
    others, others_memory = ("node", "lute", "cpp"), ("node", "lute")
    rows = []
    for result in results:
        neoc = result["runtimes"].get("neoc")
        if not neoc:
            continue
        before = "🔴 not comparable" if result["before_skipped"] else cell(result, "before", change(result), TOLERANCE)
        times = [before, *(cell(result, other, factor(result, other, time)) for other in others)]
        memories = [mebibytes(neoc), *(cell(result, other, factor(result, other, memory)) for other in others_memory)]
        rows.append([f"**{result['benchmark']}**", ms(time(neoc)), *times, *memories])
    heads = [*(f"to {NAMES[other]}" for other in others), "memory", *(f"memory to {NAMES[other]}" for other in others_memory)]
    return table(["Benchmark", "neoc", "to before", *heads], rows)


def details(result):
    """All figures of one benchmark, folded away."""
    runtimes = {NAMES[name]: figures for name, figures in result["runtimes"].items()}
    columns = list(next(iter(runtimes.values()))["ms"])
    counters = {key: label for key, label in COUNTERS.items() if all(key in figures for figures in runtimes.values())}
    title = f"{result['benchmark']}, {result['cores']} of 2 cores: {result['what']}"
    times = [[name, *(ms(r["ms"][c]) for c in columns), str(r["runs"])] for name, r in runtimes.items()]
    needs = [[name, mebibytes(r), *(f"{r[key] / 1e6:,.2f} M" for key in counters)] for name, r in runtimes.items()]
    tables = [*table(["", *columns, "runs"], times), *table(["", "memory", *counters.values()], needs)]
    return [f"<details><summary>{title}</summary>", *tables, "</details>"]


def finding(result):
    """A benchmark that became slower, as GitLab wants it for a merge request: https://docs.gitlab.com/ci/testing/code_quality/."""
    return {
        "description": f"{label(result)}: neoc takes {change(result):.2f} times as long as before the change",
        "check_name": "slower than before",
        "fingerprint": label(result),
        "severity": "critical",
        "location": {"path": f"benchmarks/{result['benchmark']}/{program(result)}", "lines": {"begin": 1}},  # GitLab insists on a line
    }


def label(result):
    return f"{result['benchmark']} on {result['cores']} of 2 cores"


def program(result):
    """The benchmark's file that neoc ran. hyperfine recorded the command, which ends with its path, in quotes."""
    return result["runtimes"]["neoc"]["command"].rpartition("/")[2].strip("'")


def main(benchmarks):
    results = [read(benchmark, folder) for benchmark in benchmarks for folder in sorted((RESULTS / benchmark / "run").glob("*-core"))]
    missing = {*benchmarks} - {result["benchmark"] for result in results} - {START}  # run.sh lets only the start be missing
    if missing or not results:
        sys.exit(f"Not measured: {', '.join(sorted(missing))}." if missing else "Nothing was measured.")
    for cores in {result["cores"] for result in results}:
        same = [result for result in results if result["cores"] == cores]
        start = next((result for result in same if result["benchmark"] == START), None)
        for result in same:
            take_off_start(result, start)
    (RESULTS / "report.json").write_text(json.dumps({"results": results}, indent=1) + "\n")
    lines = ["## Benchmarks", "", "neoc needs this many times as much as the others."]
    lines[-1] += f" 🔴 is {MUCH_MORE}x or more, or {TOLERANCE}x of before the change. 🟠 is {MORE}x or more, 🟢 is {LESS}x or less."
    lines += ["", "The change to before is the smaller one of the median and the fastest run, or 1x if one is slower and the other faster."]
    with_start = sorted({f"`{result['benchmark']}`" for result in results if not result["without_start"]})
    lines += ["", f"The times are without the start of the runtime, except for {', '.join(with_start)}."]
    for cores in sorted({result["cores"] for result in results}):
        lines += ["", f"### {cores} {'core' if cores == 1 else 'cores'}", *glance([result for result in results if result["cores"] == cores])]
    print("\n".join(lines))
    for result in results:
        lines += details(result)
    (RESULTS / "report.md").write_text("\n".join(lines) + "\n")
    slower = [result for result in results if (change(result) or 0) >= TOLERANCE]
    (RESULTS / "slower.txt").write_text("".join(f"{benchmark}\n" for benchmark in sorted({result["benchmark"] for result in slower})))
    (RESULTS / "code-quality.json").write_text(json.dumps([finding(result) for result in slower], indent=1) + "\n")
    if slower:
        sys.exit(f"FAIL: neoc became slower: {', '.join(map(label, slower))}")


if __name__ == "__main__":
    main(sys.argv[1:])
