# Record a Spotlight demo

Show the task from the user's point of view. Start with the problem, run the actual commands and wait for an observable result. Show recovery when failure is part of the story. Use disposable data and keep credentials out of the recording.

Commit the recording script under `spotlight/` in NeoC2. Put the WebM in the separate GitLab wiki repository under `spotlight/`. Embed it in the guide with `![Demo](spotlight/neoc2-15.webm)` from a top-level page and link the video from the ticket. Write a separate wiki guide for that ticket with prerequisites, steps, expected output and any limits. Link the guide from the ticket and the ticket from the guide. Follow the guide and play back the uploaded file before checking the two items under **Done when**.

## Replay the M3.2 examples

Use Linux x64, Docker, GitHub CLI and the [Spotlight v0.4.0 release](https://github.com/flying-dice/spotlight/releases/tag/v0.4.0). Run from the repository root with Bash. The CLI downloads are about 350 MB in total. Each run uses a fresh container with networking disabled. HTTP requests stay on its loopback interface.

```bash
set -eu
work=$(mktemp -d)
mkdir "$work/out"
gh release download v0.4.0 -R flying-dice/spotlight -p 'spotlight-linux-x64*' -D "$work/tools"
(cd "$work/tools" && echo "$(cat spotlight-linux-x64.sha256)  spotlight-linux-x64" | sha256sum -c -)
gh release download v0.0.2 -R flying-dice/neoc2 -D "$work/assets"
for issue in 15 16 17 18 19; do
  docker run --rm --network none --shm-size=1g \
    -v "$work/tools:/tools:ro" -v "$work/assets:/assets:ro" \
    -v "$PWD:/src:ro" -v "$work/out:/out" \
    mcr.microsoft.com/playwright:v1.66.1-noble \
    bash -ec 'install /tools/spotlight-linux-x64 /usr/local/bin/spotlight
              bash /src/spotlight/record.sh "$1"' bash "$issue"
done
echo "$work/out"
```

[record.sh](record.sh) sets up each example. [m32.ts](m32.ts) contains the captions, commands and output checks for installation (#15), script tests (#16), distribution (#17), local packages (#18) and development reload (#19). These examples replay v0.0.2. For new work, use artifacts built from the change being demonstrated.

## Record the NeoCloud API examples

Use Linux x64, Docker and a locally built `neocloud`. Build the server from this checkout with the [repository toolchain](../AGENTS.md). The recording runs in a fresh container using a dedicated PostgreSQL cluster and loopback HTTP. Each run creates disposable credentials and fixtures.

```bash
set -eu
git submodule update --init
cargo build --locked -p neocloud
work=$(mktemp -d)
mkdir "$work/out"
gh release download v0.4.0 -R flying-dice/spotlight -p 'spotlight-linux-x64*' -D "$work/tools"
(cd "$work/tools" && echo "$(cat spotlight-linux-x64.sha256)  spotlight-linux-x64" | sha256sum -c -)
cp "${CARGO_TARGET_DIR:-target}/debug/neocloud" "$work/tools/neocloud"
docker build -f spotlight/server.Dockerfile -t neocloud-spotlight spotlight
cargo build --locked -p neocloud-mcp --example operator
cp "${CARGO_TARGET_DIR:-target}/debug/examples/operator" "$work/tools/operator"
for issue in 20 35 36 37 38 39; do
  docker run --rm --network none --shm-size=1g \
    -v "$work/tools:/tools:ro" -v "$PWD:/src:ro" -v "$work/out:/out" \
    neocloud-spotlight "$issue"
done
echo "$work/out"
```

[server.sh](server.sh) prepares the demo and [admin.ts](admin.ts) checks the results shown in the terminal. The `api` helper accepts a path below `/api/` followed by curl options and adds the operator header from a private file. Ticket #20 deploys a menu twice and restores the first version from the operator CLI. Ticket #35 demonstrates diagnosis and recovery after a failed deployment. Ticket #36 shows how to rotate a private key for one app, check a second app and restore access. Ticket #37 uses the authenticated CI upload path to preview, promote, hold and roll back local release archives.

Ticket #39 uses the Rust MCP client example to discover tools, read logs, deploy a selected archive and restore the original version. Each `operator` command starts `neocloud mcp` over stdio.

Ticket #38 opens the embedded console in Chromium and uses [console.ts](console.ts) to deploy two menus, inspect the project, restore the first version and verify its HTTP response.

## Rehearse an upgrade and recovery (#41)

Follow the [release candidate guide](../release-candidate.md) to obtain and verify both sets of assets, build the recorder image and run the recovery check. Use the same `work` directory for this recording. Put the verified Spotlight v0.4.0 Linux x64 binary in `$work/tools` as above.

```bash
mkdir -p "$work/out"
docker run --rm --network none --shm-size=1g --entrypoint bash \
  -e CANDIDATE=v0.0.3-rc.1 \
  -v "$work/old:/old:ro" -v "$work/candidate:/candidate:ro" \
  -v "$work/tools:/tools:ro" -v "$PWD:/src:ro" -v "$work/out:/out" \
  m33-recorder /src/spotlight/upgrade.sh
```

[upgrade.sh](upgrade.sh) installs both programs and checks the same order in KV and SQL before the upgrade, after the upgrade and after restoring the previous release on a fresh cluster. [upgrade.ts](upgrade.ts) records each step in `neoc2-41.webm`.
