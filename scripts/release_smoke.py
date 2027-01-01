"""Tests the assets of a release, and the installer with them, on the system that it runs on. Needs no network.

  release_smoke.py TARGET VERSION FOLDER
"""

import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request
from contextlib import contextmanager
from pathlib import Path

import release

SCRIPTS = Path(__file__).resolve().parent


def check(what, actual, expected):
    print(f"{what}: {actual!r}", flush=True)
    if actual != expected:
        release.fail(f"{what} is {actual!r}, not {expected!r}")


def output(*command, **options):
    done = subprocess.run(command, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, text=True, timeout=60, check=True, **options)
    return done.stdout.strip()


def check_neocloud(program, work):
    app = work / "smoke"
    output(program, "init", app, cwd=work)
    started = time.monotonic()
    command = [program, "dev", "--listen", "127.0.0.1:0", app]
    with subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, text=True) as server:
        # Ends the wait for the line too.
        timer = threading.Timer(30, server.kill)
        timer.start()
        try:
            # It says where it is once the app runs.
            line = server.stdout.readline()
            address = re.search(r"http://127\.0\.0\.1:[0-9]+/apps/smoke/", line)
            if not address:
                release.fail(f"neocloud did not say where it is, but {line!r}")
            with urllib.request.urlopen(f"{address[0]}api/hello", timeout=10) as answer:
                check("answer of neocloud", answer.read(), b"Hello from NeoCloud")
            print(f"neocloud was ready after {(time.monotonic() - started) * 1000:.0f} ms", flush=True)
        finally:
            timer.cancel()
            server.kill()


def check_programs(programs, version, work):
    """`programs` has the path of each by its name."""
    (work / "main.luau").write_text("print(6 * 7, ...)")
    for name, path in programs.items():
        check(f"version of {path}", output(path, "--version"), f"{name} {version}")
    check("output of the script", output(programs["neoc"], "main.luau", "pears", cwd=work), "42\tmain.luau\tpears")
    if "neocloud" in programs:
        with temporary_folder() as folder:
            check_neocloud(programs["neocloud"], folder)


def install(version, folder, to, shell="pwsh"):
    """The status of the installer."""
    if os.name == "nt":
        command = [shell, "-NoProfile", "-File", SCRIPTS / "install.ps1"]
    else:
        command = ["bash", SCRIPTS / "install.sh", "neoc", "neocloud"]
    settings = {
        "NEOC_INSTALL_DIR": str(to),
        "NEOC_VERSION": f"v{version}",
        "NEOC_RELEASE_DIR": str(folder),
        "NEOC_NO_PATH": "1",
        # Nobody listens there, so a download fails.
        "http_proxy": "http://127.0.0.1:9",
        "https_proxy": "http://127.0.0.1:9",
    }
    return subprocess.run(command, stdin=subprocess.DEVNULL, env={**os.environ, **settings}, timeout=120).returncode


def state(programs):
    """Differs also if a file was replaced by an equal one."""
    return {name: (path.read_bytes(), path.stat().st_mtime_ns, path.stat().st_ino) for name, path in programs.items()}


@contextmanager
def temporary_folder():
    folder = Path(tempfile.mkdtemp()).resolve()
    try:
        yield folder
    finally:
        # Windows can still hold a program that has just ended.
        shutil.rmtree(folder, ignore_errors=True)


def check_projects(programs, work):
    """Use the installed programs outside the source tree. No Rust toolchain or service is needed."""
    cli = programs["neoc"]
    project = work / "first project"
    output(cli, "init", project, cwd=work)
    entry = project / "main.luau"
    check("first script", output(cli, entry, cwd=work), "Hello from neoc")
    entry.write_text('print("retained")')
    again = subprocess.run([cli, "init", project], cwd=work, timeout=30, capture_output=True)
    check("refuse to replace a script", again.returncode, 1)
    check("user edits", output(cli, entry, cwd=work), "retained")


def main(target, version, folder):
    folder = Path(folder).resolve()
    release.verify(folder)
    ending = ".exe" if target == release.WINDOWS else ""
    names = ["neoc"] if target == release.WINDOWS else ["neoc", "neocloud"]
    assets = {name: f"{name}-{target}{ending}" for name in names}

    with temporary_folder() as work:
        staged = {}
        (work / "staged").mkdir()
        for name, asset in assets.items():
            staged[name] = Path(shutil.copy(folder / asset, work / "staged"))
            # Artifacts do not keep the mode.
            staged[name].chmod(0o755)
        check_programs(staged, version, work)

        to = work / "bin"
        check("status of the installer", install(version, folder, to), 0)
        installed = {name: to / f"{name}{ending}" for name in names}
        check_programs(installed, version, work)
        check_projects(installed, work)

        check("reinstall over an existing version", install(version, folder, to, "powershell.exe"), 0)
        check_programs(installed, version, work)
        before = state(installed)
        for name, asset in assets.items():
            corrupt = work / f"corrupt-{name}"
            shutil.copytree(folder, corrupt)
            with open(corrupt / asset, "ab") as file:
                file.write(b"\0")
            if install(version, corrupt, to) == 0:
                release.fail(f"the installer took a corrupt {asset}")
            if state(installed) != before:
                release.fail(f"the installer changed what was installed, though {asset} is corrupt")
            print(f"the installer refused a corrupt {asset}", flush=True)
        check_programs(installed, version, work)


if __name__ == "__main__":
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    main(*sys.argv[1:])
