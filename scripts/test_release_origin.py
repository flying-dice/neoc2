"""Tests of release_origin.py. Need neither a network nor `gh`.

  python3 scripts/test_release_origin.py
"""

import contextlib
import hashlib
import io
import json
import subprocess
import tempfile
import unittest
import warnings
import zipfile
from pathlib import Path
from unittest import mock

import release
import release_origin as origin

TAG = "v0.0.3-rc.1"
RUN = "123"
COMMIT = "a" * 40
RELEASE = f"releases/tags/{TAG}"
RUN_PATH = f"actions/runs/{RUN}"
ARTIFACTS = f"{RUN_PATH}/artifacts?name=release&per_page=100"
ARCHIVE = "actions/artifacts/7/zip"
GH = ["gh", "api", "--hostname", "github.com"]
REPOSITORY = "repos/flying-dice/neoc2/"


def digest(content):
    return f"sha256:{hashlib.sha256(content).hexdigest()}"


def zipped(entries):
    file = io.BytesIO()
    with zipfile.ZipFile(file, "w", zipfile.ZIP_DEFLATED) as archive, warnings.catch_warnings():
        warnings.simplefilter("ignore")  # A name that is there twice.
        for name, content in entries:
            archive.writestr(name, content)
    return file.getvalue()


class Case(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.folder = Path(temporary.name)
        for name in release.ASSETS:
            (self.folder / name).write_bytes(f"program {name}".encode())
        release.checksums(self.folder)
        self.files = {name: (self.folder / name).read_bytes() for name in [*release.ASSETS, release.SUMS]}
        self.requests = []
        self.answers = {}

    def gh(self, command, stdout, **_):
        """In the place of `subprocess.run`."""
        self.assertEqual(command[:-1], GH)
        self.assertTrue(command[-1].startswith(REPOSITORY), command)
        path = command[-1].removeprefix(REPOSITORY)
        self.requests.append(path)
        answer = self.answers[path]
        stdout.write(answer if isinstance(answer, bytes) else json.dumps(answer).encode())
        return subprocess.CompletedProcess(command, 0, stderr=b"")

    def run_main(self, *arguments, gh=None):
        with mock.patch.object(subprocess, "run", side_effect=gh or self.gh):
            with contextlib.redirect_stdout(io.StringIO()) as output:
                origin.main([*arguments, str(self.folder)])
        return output.getvalue()

    def refuses(self, problem, *arguments, gh=None):
        with self.assertRaisesRegex(SystemExit, problem) as caught:
            self.run_main(*arguments, gh=gh)
        return str(caught.exception)

    def change_asset(self):
        """Another program, with a SHA256SUMS that matches it. The sizes stay."""
        path = self.folder / release.ASSETS[0]
        path.write_bytes(path.read_bytes().upper())
        (self.folder / release.SUMS).unlink()
        release.checksums(self.folder)


class Release(Case):
    def setUp(self):
        super().setUp()
        self.release = self.answers[RELEASE] = {
            "tag_name": TAG,
            "draft": False,
            "assets": [
                {"name": name, "size": len(content), "digest": digest(content)} for name, content in self.files.items()
            ],
        }

    def test_accepts_the_assets_of_the_release(self):
        self.assertIn(TAG, self.run_main("release", TAG))
        self.assertEqual(self.requests, [RELEASE])

    def test_refuses_a_bad_folder_before_it_asks_github(self):
        asset = self.folder / release.ASSETS[0]
        content = asset.read_bytes()
        for what, problem, change in [
            ("tampered", "does not match", lambda: asset.write_bytes(b"tampered")),
            ("empty", "is empty", lambda: asset.write_bytes(b"")),
            ("missing", r"not \[", asset.unlink),
            ("unexpected", r"not \[", lambda: (self.folder / "extra").write_bytes(b"x")),
        ]:
            with self.subTest(what):
                change()
                self.refuses(problem, "release", TAG)
                asset.write_bytes(content)
        self.folder /= "missing"
        self.refuses("is not a folder", "release", TAG)
        self.assertEqual(self.requests, [])

    def test_refuses_a_changed_asset_with_matching_checksums(self):
        self.change_asset()
        self.refuses("on GitHub is", "release", TAG)

    def test_refuses_another_form_of_tag(self):
        for tag in ["latest", "0.0.2", "v0.0.2/../../latest", "v0.0.2\n", ""]:
            with self.subTest(tag):
                self.refuses("is not a tag", "release", tag)
        self.assertEqual(self.requests, [])

    def test_refuses_another_release(self):
        for key, value, problem in [("tag_name", "v0.0.2", "the tag of"), ("draft", True, "is a draft")]:
            with self.subTest(key), mock.patch.dict(self.release, {key: value}):
                self.refuses(problem, "release", TAG)

    def test_refuses_other_assets_on_github(self):
        assets = self.release["assets"]
        for what, changed in [
            ("missing", assets[1:]),
            ("twice", [*assets, assets[0]]),
            ("unexpected", [*assets, {**assets[0], "name": "extra"}]),
        ]:
            with self.subTest(what), mock.patch.dict(self.release, {"assets": changed}):
                self.refuses("the list of files", "release", TAG)
        for key, value in [("size", 1), ("digest", None), ("digest", digest(b"other"))]:
            with self.subTest(key, value=value), mock.patch.dict(assets[0], {key: value}):
                self.refuses("on GitHub is", "release", TAG)


class Evidence(Case):
    def setUp(self):
        super().setUp()
        self.run_answer = self.answers[RUN_PATH] = {
            "head_repository": {"full_name": "flying-dice/neoc2"},
            "path": ".github/workflows/release.yml",
            "event": "push",
            "head_sha": COMMIT,
            "head_branch": f"evidence/release-{TAG}",
            "status": "completed",
            "conclusion": "success",
        }
        self.artifact = {"id": 7, "name": "release", "expired": False}
        self.artifacts = self.answers[ARTIFACTS] = {"total_count": 1, "artifacts": [self.artifact]}
        self.upload(self.files.items())

    def upload(self, entries):
        content = self.answers[ARCHIVE] = zipped(entries)
        self.artifact.update(digest=digest(content), size_in_bytes=len(content))

    def refuses_evidence(self, problem):
        self.refuses(problem, "evidence", RUN, COMMIT)

    def test_accepts_the_artifact_of_the_run(self):
        self.assertIn(COMMIT, self.run_main("evidence", RUN, COMMIT))
        self.assertEqual(self.requests, [RUN_PATH, ARTIFACTS, ARCHIVE])

    def test_refuses_arguments_of_another_form(self):
        for run, commit in [("0", COMMIT), ("1/../2", COMMIT), (RUN, "a" * 7), (RUN, "A" * 40), (RUN, "main")]:
            with self.subTest(run=run, commit=commit):
                self.refuses("is not", "evidence", run, commit)
        self.assertEqual(self.requests, [])

    def test_refuses_another_run(self):
        for key, value, problem in [
            ("head_sha", "b" * 40, "the commit of"),
            ("head_repository", {"full_name": "someone/neoc2"}, "the repository of"),
            ("head_repository", None, "cannot check"),
            ("path", ".github/workflows/ci.yml", "the workflow of"),
            ("event", "workflow_dispatch", "the event of"),
            ("head_branch", "main", "the branch of"),
            ("head_branch", TAG, "the branch of"),
            ("head_branch", "evidence/release-next", "the branch of"),
            ("head_branch", f"evidence/release-{TAG}-2", "the branch of"),
            ("head_branch", None, "the branch of"),
            ("status", "in_progress", "the status of"),
            ("conclusion", "failure", "the status of"),
        ]:
            with self.subTest(key, value=value), mock.patch.dict(self.run_answer, {key: value}):
                self.refuses_evidence(problem)
        self.assertNotIn(ARTIFACTS, self.requests)

    def test_refuses_another_artifact_before_the_download(self):
        for total, artifacts in [(0, []), (2, [self.artifact] * 2), (2, [self.artifact])]:
            with self.subTest(total), mock.patch.dict(self.artifacts, total_count=total, artifacts=artifacts):
                self.refuses_evidence("the number of artifacts")
        for key, value, problem in [
            ("name", "assets", "the name of"),
            ("expired", True, "has expired"),
            ("size_in_bytes", 2 * 1024 * 1024, "too large"),
        ]:
            with self.subTest(key), mock.patch.dict(self.artifact, {key: value}):
                self.refuses_evidence(problem)
        self.assertNotIn(ARCHIVE, self.requests)

    def test_refuses_a_download_with_another_digest(self):
        self.answers[ARCHIVE] += b"x"
        self.refuses_evidence("the digest of the downloaded")

    def test_refuses_a_changed_asset_with_matching_checksums(self):
        self.change_asset()
        self.refuses_evidence("the digest of .* in the artifact")

    def test_refuses_other_names_or_sizes_before_it_unpacks(self):
        entries = list(self.files.items())
        name, content = entries[0]
        for what, problem, changed in [
            ("missing", "the list of files", entries[1:]),
            ("twice", "the list of files", [*entries, entries[0]]),
            ("unexpected", "the list of files", [*entries, ("../extra", b"x")]),
            ("in a folder", "the list of files", [(f"release/{name}", content), *entries[1:]]),
            ("larger", "the size of", [*entries[1:], (name, content + b"x")]),
        ]:
            with self.subTest(what):
                self.upload(changed)
                with mock.patch.object(zipfile.ZipFile, "open", side_effect=AssertionError("unpacked")):
                    self.refuses_evidence(problem)

    def test_refuses_what_is_not_an_archive(self):
        content = self.answers[ARCHIVE] = b"not an archive"
        self.artifact["digest"] = digest(content)
        self.refuses_evidence("cannot check .*BadZipFile")


class Failure(Case):
    def test_explains_its_use(self):
        for arguments in [[], ["release"], ["release", TAG], ["evidence", RUN, "folder"], ["other", TAG, "folder"]]:
            with self.subTest(arguments), self.assertRaisesRegex(SystemExit, "RUN_ID COMMIT FOLDER"):
                origin.main(arguments)

    def test_explains_a_failure_of_gh_without_its_text(self):
        for status, text, problem in [
            (1, b"https://example.com/?sig=secret (HTTP 404)", "HTTP 404"),
            (4, b"secret", "logged in"),
        ]:
            with self.subTest(status):
                done = subprocess.CompletedProcess([], status, stderr=text)
                self.assertNotIn("secret", self.refuses(problem, "release", TAG, gh=lambda *_, **__: done))
        self.refuses("gh is not installed", "release", TAG, gh=FileNotFoundError())
        self.refuses("took too long", "release", TAG, gh=subprocess.TimeoutExpired("gh", 600))

    def test_explains_an_answer_of_another_form(self):
        for answer in [b"not JSON", b"", [], {}]:
            with self.subTest(answer):
                self.answers[RELEASE] = answer
                self.refuses("cannot check", "release", TAG)


if __name__ == "__main__":
    unittest.main()
