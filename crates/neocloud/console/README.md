# NeoCloud console

The page that `neocloud serve` has at `/console/`. It is made with Svelte 5, shadcn-svelte (vega preset), Vite and Tailwind 4. [Use the NeoCloud console](../../../docs/neocloud-console.md) is the guide for operators.

It is built into `dist/` and packed into `../console.tar.gz`, which is checked in and goes into the `neocloud` binary. So Rust builds, also those of releases, need neither Bun nor Node, and the page needs no other server.

## Change it

This needs Bun 1.5.0, and Node 22 for the scripts.

```sh
bun install --frozen-lockfile
NEOCLOUD_API=http://127.0.0.1:8080 bun run dev    # http://localhost:5173/console/, with the API of that server
```

After a change, build and pack it, and commit `../console.tar.gz` with the source. CI fails if the two do not match:

```sh
bun run build
node scripts/pack.mjs
```

| Command | What it does |
| --- | --- |
| `bun run check` | Checks the types, with no errors and no warnings |
| `bun run build` | Writes `dist/` |
| `node scripts/pack.mjs` | Writes `../console.tar.gz` from `dist/`. With `--check`, it only compares them |
| `bun run storybook` | Shows the stories at <http://localhost:6020> |
| `bun run build-storybook` | Writes `storybook-static/` |
| `bun run check:testids` | Renders each built story, and fails for an interactive element without a `data-testid` |
| `node scripts/lifecycle.mjs` | Uses the console in Chromium, against a running server without apps |

## Check it as CI does

`scripts/ci.sh` is what the job `console` of [the workflow](../../../.github/workflows/ci.yml) runs:

```sh
bash scripts/ci.sh frontend                       # all of the above without a server
cargo build -p neocloud --bin neocloud
bash scripts/ci.sh lifecycle                      # starts a server and a PostgreSQL of its own, and ends them
```

It needs Linux. With Node 26, the Playwright in `bun.lock` never ends unpacking its Chromium, so use Node 22 or set `PLAYWRIGHT_CHROMIUM`.

`lifecycle` also needs the package `postgresql` and `openssl`. The PostgreSQL is a new one in a temporary folder, only on a socket, because the logins that NeoCloud makes for apps belong to a whole PostgreSQL. Each run has a new token.
Build the server after you have packed the console: the first scenario fails if the binary has another page than `../console.tar.gz`.

| Variable | What it changes |
| --- | --- |
| `NEOCLOUD_BIN` | The server to use, `target/debug/neocloud` by default |
| `PLAYWRIGHT_CHROMIUM` | A Chromium to use. Without it, the script downloads the one that belongs to the Playwright in `bun.lock` |
| `CONSOLE_SCREENSHOTS` | A folder for pictures of the pages |

[The feature](features/045-embedded-console.feature) says what `lifecycle.mjs` does, scenario by scenario.

## Where things are

| Folder | What it has |
| --- | --- |
| `src/lib/neoc2` | The pages of this console, its client of the API, and their stories with mocked answers |
| `src/lib/components` | Parts from the original console, as atoms, molecules, organisms and templates. They ask no server for anything |
| `src/lib/components/ui` | The primitives of shadcn-svelte |
| `src/lib/data` | The settings of the page, such as its theme |

Rules for a change:

- **Only offer what the server has.** A page asks `can("GET /api/apps/{app}/logs")`, which comes from `GET /api/capabilities`. [The API](../../../docs/neocloud-api.md) is the contract.
- **The token stays in memory**, in the closure of `connect` in `neoc2/api.ts`. It must not get into state, storage, a URL or a message. The same holds for the values of secrets once they are sent.
- **Load nothing from other servers.** The policy of the page forbids it, and `pack.mjs` refuses it.
- Mocked answers are only for stories. Nothing that is shown by the real page may come from them.

## Where it comes from

Commit `b8df1982` imported the console of the original NeoCloud without a change:

| | |
| --- | --- |
| Repository | `flying-dice/nc/neoc` |
| Commit | `80c532bee74ca1d697b9bef37dc29baff04d120a` |
| Folder | `crates/neocloud/console` |
| Tree | `c167d906cc54ab178d395d186752f60a3d3e67e5` |

The tree is a digest of all files, so this shows that the import is the original:

```sh
git rev-parse b8df1982:crates/neocloud/console
```

The original had pages for operations that this server does not have. They are gone from the source, so that nothing looks as if it worked, and the import is their archive:

| Original | Here |
| --- | --- |
| Projects, Overview, Code, Deployments, Releases, Logs | Made anew in `src/lib/neoc2` for the API of this server, with parts of the original |
| Environment | Access: grants, settings and secrets |
| The card “Try it” | Test request |
| Editing the files of a deployed app | Archived. Deploy a script or a `.tar.gz` instead |
| KV, SQL, Queues | Archived, with their stories |
| Cluster, namespaces, Adapters | Archived, with their stories |
| Templates and webhooks | Archived |
| The features for Karate, and their apps | Archived. `features/045-embedded-console.feature` and `scripts/lifecycle.mjs` take their place |

[From the NeoCloud before this one](../../../docs/neocloud-parity.md#where-each-workflow-is) says what this server has for each of them. To look at an original file, or at all that has changed since:

```sh
git show b8df1982:crates/neocloud/console/src/lib/pages/project/Kv.svelte
git diff b8df1982 -- crates/neocloud/console
```

## Test ids

Each interactive element has a `data-testid`, and so has each element that a test has to find or read: pages, cards, rows, dialogs, badges, and empty and error states. Tests and the play functions of stories find things only by these ids.
They check texts, but never search for them.

An id is in kebab-case, as `<area>-<element>[-<qualifier>]`:

- The area is the component or the page, such as `access-page` or `promote-dialog`. A part of it adds its own name: `access-dialog-cancel`.
- Something that repeats has an identifier behind it, such as the name of the app, the version or the capability: `project-shop`, `rollback-3`, `grant-neocloud-http`. It is never a text that is shown or a position.
  `slug()` in `src/lib/testid.ts` makes that part where the identifier has other characters.
- Ids stay when texts change. Tests read a state from attributes, such as `data-live`, `data-waiting` or `data-outcome`, and not from classes.

Atoms and molecules take `testid`, and name their parts `{testid}-<part>`. Primitives in `components/ui` pass `data-testid` on. `check:testids` leaves out the story that shows the primitives alone. Two arguments help with it: `--dark` also renders the
dark theme, and any other text selects stories by their id.
