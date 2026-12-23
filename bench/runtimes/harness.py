"""What the comparison and the guard share: the runtimes, how a program is run and timed, and the statistics."""
import argparse, hashlib, json, math, os, random, subprocess, sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
TOOLS = Path(os.environ.get("BENCH_TOOLS", Path.home() / ".cache/neoc-bench"))
BIN, BUILD = TOOLS / "bin", TOOLS / "build"
NEOC = Path(os.environ.get("NEOC", HERE.parent.parent / "target/release/neoc"))
ENV = dict(os.environ, DENO_NO_UPDATE_CHECK="1", GOTOOLCHAIN="local", GOTELEMETRY="off", GOFLAGS="", GOCACHE=str(TOOLS / "gocache"))
OPERATIONS = ["start", "calls", "numbers", "text", "map", "sort", "objects"]
REPEATS = 11  # repeats inside one process for the warm time, which is the median of the later 6
PINS = {line.split()[0]: line.split()[1:] for line in (HERE / "pins.txt").read_text().splitlines() if line and line[0] != "#"}
LUAU = ("luau", "lua")
KEY = {"whole": "wall_ns", "warm": "op_ns"}  # which time of a measurement each mode reports
RUNTIMES = {  # name: (the source files it takes, the command before the file)
    "neoc": (LUAU, [NEOC]), "neoc-again": (LUAU, [NEOC]), "luau": (LUAU, [BIN / "luau"]), "lute": (LUAU, [BIN / "lute", "run"]),
    "lua": (("lua",), [BIN / "lua"]), "luajit": (("lua",), [BIN / "luajit"]), "python": (("py",), [BIN / "python3"]),
    "node": (("js",), [BIN / "node"]), "bun": (("js",), [BIN / "bun"]), "deno": (("js",), [BIN / "deno", "run"]),
    "ruby": (("rb",), [BIN / "ruby"]), "go": (("go",), []), "rust": (("rs",), []),
}


def neoc_hash():
    """The first 16 digits of the SHA-256 of the neoc that is measured."""
    return hashlib.sha256(NEOC.read_bytes()).hexdigest()[:16]


def prepare(operation, name, repeats):
    """The command that runs one operation: its program with the timing code after it, built if it is compiled."""
    extensions, command = RUNTIMES[name]
    source = next(p for p in (HERE / operation / f"{operation}.{e}" for e in extensions) if p.exists())
    kind = "lua" if source.suffix == ".luau" else source.suffix[1:]
    timing = "" if operation == "start" else (HERE / "timing" / f"timing.{kind}").read_text().replace("@REPEATS@", str(repeats))
    folder = BUILD / operation / str(repeats)
    folder.mkdir(parents=True, exist_ok=True)
    # A name of its own per language: Lute refuses main.luau beside main.lua.
    main = folder / f"main_{source.suffix[1:]}{source.suffix}"
    main.write_text(source.read_text() + ("" if kind == "go" else timing))
    if kind == "go":
        files = [main]
        if timing:
            files.append(folder / "timing.go")
            files[-1].write_text(timing)
        subprocess.run([BIN / "go", "build", "-o", folder / "go", *files], check=True, env=ENV)
        return [folder / "go"]
    if kind == "rs":
        rustc = ["rustc", "+" + PINS["rust"][0], "--edition", "2024", "-C", "opt-level=3", "-o", folder / "rust", main]
        subprocess.run(rustc, check=True, env=ENV)
        return [folder / "rust"]
    return [*command, main]


def measure(command):
    stats = BUILD / "stats"
    done = subprocess.run([BIN / "spawn", stats, *command], capture_output=True, text=True, env=ENV, timeout=300)
    wall, cpu, peak, status = map(int, stats.read_text().split()) if not done.returncode else (0, 0, 0, done.returncode)
    if status:
        sys.exit(f"{command} failed:\n{done.stdout}{done.stderr}")
    lines = done.stdout.splitlines() + done.stderr.splitlines()
    ns = [int(line[3:]) for line in lines if line.startswith("ns ")]
    result = " | ".join(line for line in done.stdout.splitlines() if not line.startswith("ns "))
    return {"wall_ns": wall, "cpu_us": cpu, "peak_kb": peak, "op_ns": ns[0] if ns else None, "result": result}


def run(operation, names, modes, rounds, raw):
    """Appends rounds to raw: in each, every runtime once per mode, in random order."""
    commands = {(n, m): prepare(operation, n, 1 if m == "whole" else REPEATS) for n in names for m in modes}
    for command in commands.values():
        measure(command)  # not counted: brings the files into memory
    old = [r["round"] for r in load(raw) if r["operation"] == operation]
    jobs = list(commands)
    with raw.open("a", newline="\n") as out:
        first = max(old, default=0) + 1
        for number in range(first, first + rounds):
            random.shuffle(jobs)
            for name, mode in jobs:
                row = {"operation": operation, "round": number, "runtime": name, "mode": mode}
                out.write(json.dumps(row | measure(commands[name, mode])) + "\n")


def load(raw):
    return [json.loads(line) for line in raw.read_text().splitlines()] if raw.exists() else []


def median_with_interval(values):
    """The median and its 95% interval, from the order of the values alone."""
    s, n = sorted(values), len(values)
    k = tail = 0
    while (tail := tail + math.comb(n, k) / 2**n) <= 0.025:
        k += 1
    return (s[(n - 1) // 2] + s[n // 2]) / 2, s[max(k, 1) - 1], s[n - max(k, 1)]


def modes_of(operation):
    """The times an operation has: a whole run, and the operation alone unless it is only starting up."""
    return ["whole"] if operation == "start" else ["whole", "warm"]


def rounds_of(rows, operation, name, mode, key):
    return {r["round"]: r[key] for r in rows if (r["operation"], r["runtime"], r["mode"]) == (operation, name, mode)}


def ratio(rows, operation, name, other, mode, key):
    """name divided by other, round by round."""
    a, b = (rounds_of(rows, operation, x, mode, key) for x in (name, other))
    return median_with_interval([a[r] / b[r] for r in a if r in b])


def operation_name(text):
    if text not in OPERATIONS:
        raise argparse.ArgumentTypeError("operations are " + " ".join(OPERATIONS))
    return text


def command_line(description):
    """A command line that takes operations, or none for all of them."""
    parser = argparse.ArgumentParser(description=description, formatter_class=argparse.RawDescriptionHelpFormatter, allow_abbrev=False)
    parser.add_argument("operations", nargs="*", type=operation_name, metavar="OPERATION", help=" ".join(OPERATIONS))
    return parser
