"""Tests the assets of a release, and the installer with them, on the system that it runs on. Needs no network.

  release_smoke.py TARGET VERSION FOLDER [PREVIOUS]

PREVIOUS is a folder with the official release v0.0.2. With it, the upgrade from that release is tested too.
"""

import hashlib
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
PREVIOUS_VERSION = "0.0.2"
# Of its SHA256SUMS, which has the checksums of all its programs.
PREVIOUS_SUMS = "dc374d06b957333ad0eabfe809beac6701e0dbce61442a716dda5c3845bfa5c4"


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
    check_app(program, app, b"Hello from NeoCloud")


def check_app(program, app, expected):
    """`app` is a folder with the name of its app."""
    started = time.monotonic()
    command = [program, "dev", "--listen", "127.0.0.1:0", app]
    with subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, text=True) as server:
        # Ends the wait for the line too.
        timer = threading.Timer(30, server.kill)
        timer.start()
        try:
            # It says where it is once the app runs.
            line = server.stdout.readline()
            address = re.search(rf"http://127\.0\.0\.1:[0-9]+/apps/{app.name}/", line)
            if not address:
                release.fail(f"neocloud did not say where it is, but {line!r}")
            with urllib.request.urlopen(f"{address[0]}api/hello", timeout=10) as answer:
                check("answer of neocloud", answer.read(), expected)
            print(f"neocloud was ready after {(time.monotonic() - started) * 1000:.0f} ms", flush=True)
        finally:
            timer.cancel()
            server.kill()


def check_versions(programs, version):
    """`programs` has the path of each by its name."""
    for name, path in programs.items():
        check(f"version of {path}", output(path, "--version"), f"{name} {version}")


def check_programs(programs, version, work):
    (work / "main.luau").write_text("print(6 * 7, ...)")
    check_versions(programs, version)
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


def files(folder):
    return {path.relative_to(folder).as_posix(): path.read_bytes() for path in folder.rglob("*") if path.is_file()}


def check_unchanged(what, folder, before):
    now = files(folder)
    changed = sorted(name for name in before.keys() | now.keys() if before.get(name) != now.get(name))
    check(f"files changed by {what}", changed, [])


def write_projects(projects):
    """By hand, so that the previous release needs no `init`. The names are those of the programs that use them."""
    texts = {
        "neoc/libs/pears/init.luau": "return 3\n",
        "neoc/main.luau": 'print("my edit", require("@pears"))\n',
        "neoc/neoc.json": "{}\n",
        "neocloud/main.luau": 'local http = require("@neocloud/http")\n\nhttp.on_request(function()\n\treturn "my edit"\nend)\n',
        "neocloud/neocloud.json": '{ "app": "neocloud", "apis": ["@neocloud/http"] }\n',
    }
    for name, text in texts.items():
        (projects / name).parent.mkdir(parents=True, exist_ok=True)
        release.write(projects / name, text)


def use_projects(programs, projects):
    check("script with a package", output(programs["neoc"], "main.luau", cwd=projects / "neoc"), "my edit\t3")
    if "neocloud" in programs:
        check_app(programs["neocloud"], projects / "neocloud", b"my edit")


def check_upgrade(assets, ending, version, folder, previous, work):
    """From the previous release to this one, with projects that were made and used before."""
    to = work / "bin"
    programs = {name: to / f"{name}{ending}" for name in assets}
    check("status of the previous installation", install(PREVIOUS_VERSION, previous, to), 0)
    check_versions(programs, PREVIOUS_VERSION)
    projects = work / "projects"
    write_projects(projects)
    output(programs["neoc"], "install", "./libs/pears", cwd=projects / "neoc")
    use_projects(programs, projects)

    before = files(projects)
    check("status of the upgrade", install(version, folder, to), 0)
    check_versions(programs, version)
    # A run by hand can have the version of the previous release.
    for name, asset in assets.items():
        check(f"{name} is the one of this release", programs[name].read_bytes() == (folder / asset).read_bytes(), True)
    check("files of the installation", sorted(path.name for path in to.iterdir()), sorted(path.name for path in programs.values()))
    check_unchanged("the upgrade", projects, before)

    use_projects(programs, projects)
    output(programs["neoc"], "install", "--locked", cwd=projects / "neoc")
    for name, program in programs.items():
        again = subprocess.run([program, "init", projects / name], cwd=work, timeout=30, capture_output=True)
        check(f"refuse {name} init in an old project", again.returncode, 1)
    check_unchanged("the upgraded programs", projects, before)
    use_projects(programs, projects)

    check_programs(programs, version, work)
    check_projects(programs, work)


def main(target, version, folder, previous=None):
    folder = Path(folder).resolve()
    release.verify(folder)
    if previous:
        previous = Path(previous).resolve()
        # Before any of its programs runs.
        sums = hashlib.sha256((previous / release.SUMS).read_bytes()).hexdigest()
        check(f"SHA-256 of {release.SUMS} of v{PREVIOUS_VERSION}", sums, PREVIOUS_SUMS)
        release.verify(previous)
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

    if previous:
        with temporary_folder() as work:
            check_upgrade(assets, ending, version, folder, previous, work)


if __name__ == "__main__":
    if len(sys.argv) not in (4, 5):
        sys.exit(__doc__)
    main(*sys.argv[1:])
