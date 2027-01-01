# Check a release candidate

For maintainers. Users follow [Install NeoC2](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2-docs/-/blob/main/docs/install.md).

| | |
| --- | --- |
| Candidate | `v0.0.3-rc.1`. Built from the branch `evidence/release-v0.0.3-rc.1` |
| Supported previous release | `v0.0.2` |
| SHA-256 of its `SHA256SUMS` | `dc374d06b957333ad0eabfe809beac6701e0dbce61442a716dda5c3845bfa5c4` |

A push of the evidence branch builds and tests, but publishes nothing. Only a new tag on `main` does, and a person decides on that separately.

## Results

[Release workflow 53201918073](https://github.com/flying-dice/neoc2/actions/runs/53201918073) built and tested `7430467dd388d31843ffa83d36f00db6c8c83bc2`. The evidence branch produced seven programs and their SHA256SUMS. The [recovery recording](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2/-/wikis/Verify-an-upgrade-and-recover-a-NeoCloud-server) uses the Linux x64 files from that run.

| Check | Linux x64 | Linux ARM64 | macOS ARM64 | Windows x64 |
| --- | --- | --- | --- | --- |
| Clean install | Passed | Passed | Passed | Passed |
| Upgrade neoc from v0.0.2 | Passed | Passed | Passed | Passed |
| Upgrade neocloud from v0.0.2 | Passed | Passed | Passed | — |

The database exercise used PostgreSQL 16 on Linux x64. The original server, the upgraded server and v0.0.2 restored on a fresh cluster all returned `breakfast order 42`. Both project files matched their original checksums. Windows native coverage is for neoc.

## 1. Get both releases

Review the commit first. Then choose the run of [release.yml](.github/workflows/release.yml) for exactly that commit. The commit comes from your review, not from the page of the run.

Use Bash at the top of a trusted checkout, with Python 3.11 or later and `gh` logged in to github.com. Nothing downloaded is run before both checks pass:

```bash
set -eu
RUN_ID=53201918073
COMMIT=7430467dd388d31843ffa83d36f00db6c8c83bc2
work=$(mktemp -d)
gh release download v0.0.2 --repo github.com/flying-dice/neoc2 --dir "$work/old"
gh run download "$RUN_ID" --repo github.com/flying-dice/neoc2 --name release --dir "$work/candidate"
python3 scripts/release_origin.py release v0.0.2 "$work/old"
python3 scripts/release_origin.py evidence "$RUN_ID" "$COMMIT" "$work/candidate" && build="$work/candidate"
```

[release_origin.py](scripts/release_origin.py) needs a complete folder: all seven programs and `SHA256SUMS`, nothing else. It refuses another repository, workflow or commit, a run that did not succeed, and one that was not a push of an `evidence/release-` branch with a version. It downloads the evidence once more to compare it. It cannot know which candidate you mean, so check that the branch it prints is exactly `evidence/release-v0.0.3-rc.1`. This shows the origin of the files and is not a signature.

## 2. Test the installers

The workflow does this on each of the four systems, without downloads during the test. To repeat it on one of them, give its target. The version has no `v`:

```bash
python3 scripts/release_smoke.py x86_64-unknown-linux-gnu 0.0.3-rc.1 "$build" "$work/old"
```

It compares the previous release with the pinned checksum above before it runs any program of it. Without the last argument, it tests only the candidate, not the upgrade.

## 3. Test the upgrade of a server

This needs Linux x64, Docker and a checkout that has `spotlight/upgrade.sh`. The test has two parts:

1. **Upgrade:** v0.0.2 fills a disposable cluster and is stopped for a backup. The candidate then starts on that same cluster.
2. **Recovery:** the backup is restored into a fresh cluster, and v0.0.2 serves it again.

Operators follow the same order to [upgrade](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2-docs/-/blob/main/docs/install.md#upgrade-a-server) and [roll back](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2-docs/-/blob/main/docs/install.md#roll-back-a-server). This test uses disposable data on Linux x64, so it does not replace their rehearsal with a copy of their own.

Build the image `m33-recorder` from [server.Dockerfile](spotlight/server.Dockerfile), which has Playwright's Ubuntu 24.04 image with PostgreSQL 16, `jq` and `ffmpeg`. Only the build needs a network. The container has none and is removed afterwards. Never give it real data or credentials:

```bash
docker build --file spotlight/server.Dockerfile --tag m33-recorder spotlight
docker run --rm --network none --entrypoint bash \
  --env CANDIDATE=v0.0.3-rc.1 \
  --volume "$PWD:/src:ro" \
  --volume "$work/old:/old:ro" \
  --volume "$build:/candidate:ro" \
  m33-recorder /src/spotlight/upgrade.sh test
```

Exit status 0 is a pass. Keep the output with the commit and the run.

## 4. Decide

Do not tag while a planned check is pending or has failed. A tag builds again, so the published files can differ from the evidence. After publication, download and verify the published files in the same shell. The commands below switch `$build` to the published files.

```bash
gh release download v0.0.3-rc.1 --repo github.com/flying-dice/neoc2 --dir "$work/published"
unset build
python3 scripts/release_origin.py release v0.0.3-rc.1 "$work/published" && build="$work/published"
```

Once verification succeeds, repeat steps 2 and 3 in that shell. Both checks now use the published binaries.

Known gaps are in [Install NeoC2](https://gitlab.beluga-sirius.ts.net/flying-dice/nc/neoc2-docs/-/blob/main/docs/install.md#known-gaps). If a check fails, keep the evidence, fix the cause and use the next `-rc.N`. Never move a tag or replace published files.
