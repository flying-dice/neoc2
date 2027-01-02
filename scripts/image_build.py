"""Package verified Linux release files with the same runtime stages as source builds."""

import argparse
import subprocess
import tempfile
from pathlib import Path

import release

ROOT = Path(__file__).resolve().parents[1]
MACHINES = {"amd64": "x86_64", "arm64": "aarch64"}


def docker(*args, **kwargs):
    return subprocess.check_output(["docker", *args], text=True, **kwargs).strip()


def smoke(image, program, version, arch):
    run = ["run", "--platform", "linux/" + arch]
    assert_equal(docker(*run, "--rm", "--network", "none", image, "--version"), f"{program} {version}")
    if program == "neoc":
        assert_equal(docker(*run, "--rm", "--network", "none", image, "eval", "print(6*7)"), "42")
        return

    with tempfile.TemporaryDirectory() as app:
        folder = Path(app)
        folder.chmod(0o755)
        (folder / "neocloud.json").write_text('{"app":"smoke","apis":["@neocloud/http"]}')
        (folder / "main.luau").write_text('require("@neocloud/http").on_request(function() return "pears" end)')
        server = docker(*run, "-d", "-p", "127.0.0.1::8080", "-v", f"{folder}:/app:ro", image, "dev", "/app")
        try:
            address = docker("port", server, "8080/tcp")
            answer = subprocess.check_output([
                "curl", "--fail", "--silent", "--show-error", "--max-time", "5", "--retry", "20",
                "--retry-delay", "1", "--retry-all-errors", f"http://{address}/apps/smoke/api/hello",
            ], text=True)
            assert_equal(answer, "pears")
        finally:
            docker("rm", "-f", server)


def assert_equal(actual, expected):
    if actual != expected:
        raise SystemExit(f"Expected {expected!r}, got {actual!r}")


def build(folder, program, arch, version, revision):
    # Supply the release executable at the path normally populated by Cargo.
    source = (ROOT / "docker" / f"{program}.Dockerfile").read_text()
    _, separator, runtime = source.partition("\nFROM debian:")
    if not separator or "COPY --from=build " not in runtime:
        raise SystemExit("Check the runtime stage of the source Dockerfile")
    asset = f"{program}-{MACHINES[arch]}-unknown-linux-gnu"
    recipe = f"FROM scratch AS build\nCOPY --chmod=755 {asset} /src/target/release/{program}" + separator + runtime
    image = f"local/{program}:{revision}-{arch}"
    subprocess.run([
        "docker", "build", "--platform", "linux/" + arch, "--provenance=false", "--sbom=false",
        "--build-arg", "VERSION=" + version, "--build-arg", "REVISION=" + revision,
        "-t", image, "-f", "-", str(folder),
    ], input=recipe, text=True, check=True)
    smoke(image, program, version, arch)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("version")
    parser.add_argument("revision")
    parser.add_argument("arch", choices=MACHINES)
    args = parser.parse_args()
    release.verify(args.folder)
    for name in ("neoc", "neocloud"):
        build(args.folder, name, args.arch, args.version, args.revision)
