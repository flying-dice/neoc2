"""Run from the workspace root after the release build. No external releases."""
import functools
import hashlib
import http.server
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import threading

if not __debug__:
    raise SystemExit("Run the matrix with Python assertions enabled")

release = Path(os.environ["CARGO_TARGET_DIR"]) / "release"
host = release / "neoc-spike"
system = "x86_64-unknown-linux-gnu"


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def publish(root, name):
    repo = root / "example" / name
    archive = repo / "archive/refs/tags/v1.0.0.tar.gz"
    archive.parent.mkdir(parents=True)
    source = root / (name + "-1.0.0")
    source.mkdir()
    for file in (Path("spike") / name).glob("*.luau"):
        shutil.copy(file, source)
    (source / "loom.config.luau").write_text(
        'return { package = { name = "%s" }, native = { systems = { "%s" } } }'
        % (name, system)
    )
    with tarfile.open(archive, "w:gz") as files:
        files.add(source, arcname=source.name)
    assets = repo / "releases/download/v1.0.0"
    assets.mkdir(parents=True)
    lib = assets / f"native-{system}.so"
    shutil.copy(release / f"libspike_{name}.so", lib)
    (assets / "SHA256SUMS").write_text(f"{digest(lib)}  {lib.name}\n")


def check(root, mirror, packages):
    project = root / ("project-" + "-".join(packages))
    project.mkdir()
    env = dict(os.environ, NEOC_GITHUB_URL=mirror, NEOC_ALLOW="")

    def run(*args, denied=False):
        proc = subprocess.run([host, *args], cwd=project, env=env,
                              capture_output=True, text=True, timeout=30)
        if denied:
            assert proc.returncode == 1 and "permission denied" in proc.stderr, proc
        elif proc.returncode:
            raise RuntimeError(proc.stderr + proc.stdout)
        return proc.stdout

    script = project / "main.luau"
    for name in packages:
        print(run("install", f"example/{name}@v1.0.0").strip())
        assert (project / "neoc.lock").exists()
        script.write_text(f'require("{imports[name]}")')
        run(script, denied=True)
    # Permit even the absent packages so a denial cannot masquerade as absence.
    env["NEOC_ALLOW"] = ", ".join(imports)
    tests = ['assert(1 + 1 == 2)']
    for name, path in imports.items():
        if name not in packages:
            tests.append(f'assert(not pcall(require, "{path}"))')
    if "std" in packages:
        tests += ['local s = require("std")', 'assert(s == require("@std"))',
                  'local discarded = s.vec.Vec.new()',
                  's.mem.drop(discarded)',
                  'assert(not pcall(function() discarded:push(1) end))',
                  'local sender, receiver = s.sync.mpsc.channel()',
                  'sender:send("pears")',
                  'assert(receiver:try_recv() == "pears")',
                  'local stock = s.collections.BTreeMap.new()',
                  'stock:insert("pears", 3)',
                  'stock:insert("apples", 5)',
                  'local entries = {}',
                  'for key, value in stock do table.insert(entries, key .. "=" .. value) end',
                  'assert(table.concat(entries, ",") == "apples=5,pears=3")',
                  'local values = s.vec.Vec.new()',
                  'values:push(false)',
                  'values:push("007")',
                  'assert(values:pop() == "007" and values:pop() == false and values:pop() == nil)',
                  'local add = s.primitive.u8.checked_add',
                  'assert(add(254, 1) == 255 and add(255, 1) == nil)',
                  'local duration = s.time.Duration.from_secs_f64(1.25)',
                  'local longer = duration:checked_add(duration)',
                  'assert(longer and longer:as_secs_f64() == 2.5)',
                  'assert(duration:checked_sub(longer) == nil)',
                  'assert(duration:as_secs_f64() == 1.25)',
                  'assert(s.cmp.max("a","z") == "z" and s.cmp.min("a","z") == "a")',
                  'for _, compare in {s.cmp.max, s.cmp.min} do',
                  '    local ok, message = pcall(compare, 10, 9)',
                  '    assert(not ok and string.find(message, "string expected, got number", 1, true))',
                  'end']
    if "lute" in packages:
        tests += ['local fs = require("@lute/fs")',
                  'assert(fs.exists("main.luau") and not fs.exists("missing"))',
                  'local ok, err = pcall(fs.exists, string.char(0))',
                  'assert(not ok and err.code == "invalid_input")',
                  'local task = require("@lute/task")', 'local ran = false',
                  'task.defer(function() ran = true end)', 'assert(not ran)',
                  'task.defer(coroutine.running())', 'coroutine.yield()', 'assert(ran)']
    else:
        tests.append('assert(not pcall(require, "@lute/task"))')
    if "counter" in packages:
        tests += ['local c = require("counter")', 'local a, b = c.new(), c.new()',
                  'local total = 0', 'local function add(n) total += n end',
                  'a.advance(add) a.advance(add) b.advance(add)', 'assert(total == 4)',
                  'a.close()', 'assert(not pcall(a.advance, add))',
                  'b.advance(add)', 'assert(total == 6)']
    script.write_text("\n".join(tests + ['print("passed")']))
    assert run(script).strip() == "passed"
    if not packages:
        check_bare(root, project, env, script, run)
    if set(packages) == {"std", "lute"}:
        check_detach(root, project, script, run)
    print(packages, "passed")


def check_bare(root, project, env, script, run):
    env["HOME"] = str(root)
    (root / "shared.luau").write_text("return 42")
    (project / ".luaurc").write_text('{"aliases":{"shared":"~/shared"}}')
    script.write_text('assert(require("shared") == 42)')
    run(script)
    script.write_text("local function f() " * 2000)
    deep = subprocess.run(["sh", "-c", 'ulimit -s 512 && exec "$0" main.luau', host],
                          cwd=project, env=env, capture_output=True, text=True, timeout=30)
    assert deep.returncode == 1 and "main.luau:1" in deep.stderr, deep


def check_detach(root, project, script, run):
    linked = root / "linked.luau"
    script.rename(linked)
    script.symlink_to(linked)
    assert run(script).strip() == "passed"
    # A new process must be able to run with just the remaining library.
    std = next(project.glob("neoc_packages/**/std/native.so")).parent
    std.rename(project / "detached")
    script.write_text('assert(not pcall(require,"std"))\n'
                      'assert(require("@lute/fs").exists("main.luau"))')
    run(script)


imports = {"std": "std", "lute": "@lute/fs", "counter": "counter"}
graph = subprocess.check_output(
    ["cargo", "tree", "--locked", "-p", "neoc-spike", "--edges", "normal",
     "--prefix", "none", "--no-dedupe"], text=True
)
linked = {line.split()[0] for line in graph.splitlines()}
assert not linked.intersection({"lute", "lute-library", "rust-std"}), linked
symbols = subprocess.check_output(["nm", "-C", "--defined-only", host], text=True)
assert symbols.strip(), "the host must have symbols for the link check"
for omitted in ("lute_type_of_module", "Luau::TypeChecker", "Luau::ConstraintGenerator",
                "luau_vm::child::create"):
    assert omitted not in symbols, f"unexpected host symbol: {omitted}"
before = digest(host)
with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    for package in imports:
        publish(root, package)
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=tmp)
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            for case in [[], ["std"], ["lute"], ["std", "lute"], ["counter"]]:
                check(root, f"http://127.0.0.1:{server.server_port}", case)
        finally:
            server.shutdown()
assert before == digest(host)
print("host SHA256", before)
