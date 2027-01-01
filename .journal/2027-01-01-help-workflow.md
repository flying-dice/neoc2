# NeoC2 documentation workflow

The [site map](../docs/sitemap.md) indexes Markdown files. Every entry carries a title, description and editorial metadata identifying its audience, section, kind, status and required user reviewer. The reviewer field assigns a role. Record actual results separately. Existing pages retain their original content. Planned pages are editorial briefs. Exclude them and internal pages from the public build and navigation until written and reviewed. Only existing and ready entries are included. After Luna passes a new article, set its editorial status and site map label to ready.

Use the Windows XP Help and Support model. Offer topic and task routes with search near the top, a pale blue task pane and white reading area. Keep support separate. End each procedure with an observable result and related topics.

For the first article, put NeoC2 v0.0.2 on PATH. From the repository root, create a fresh output directory outside the checkout and run `bunx github:flying-dice/spotlight spotlight/first-script.ts ../take/first-script.webm` if you created `../take/`. The script creates a temporary project. Review first-script.png alongside the written steps. Store the WebM separately as described below.

## Spotlight capture plan

Use one tour index with independently playable chapters. Each row names the destination procedure, a recording source and the PNGs to take during that recording. These are planned captures. The issue numbers identify existing scripts in [the recording guide](../spotlight/README.md).

| Chapter and destination | Spotlight source | What to hold on screen for the stills |
| --- | --- | --- |
| **Run your first script** · first script | `m32.ts` #15, terminal | Starter command and greeting, then the preserved edit after repeating setup. |
| **Find the failing line** · test | `m32.ts` #16, terminal | File and line beside the failed check, then the corrected run with status 0. |
| **Send one file** · hand over a program | `m32.ts` #17, terminal | Both outputs in a separate receiving folder, then the executable running without neoc on the path. |
| **Reuse a package** · install and publish | `m32.ts` #18, terminal | Checked version, then `3 ripe pears` in the second project. |
| **Open the shop** · first app | #15 plus a new Spotlight browser take | Printed URL, then the greeting at `/apps/shop/`. Keep this first success separate from recovery. |
| **Keep the shop open** · reload | `m32.ts` #19 plus browser stills | Last working response, rejected edit and repaired response. See storyboard below. |
| **Find a failed deployment** · deployment help | `admin.ts` #35, terminal | `deployment_failed` and live version 1, then version 2 and `Shop ready`. |
| **Change one app's access** · access | `admin.ts` #36, terminal | Granted names, unmet requirement and restored response. Show only whether the key is configured. |
| **Choose when an update goes live** · releases and rollback | `admin.ts` #37, terminal | Candidate beside live version, hold reason, then restored version and paused updates. |

### Keep the shop open

| Moment | Action and caption | Screenshot and alternative text |
| --- | --- | --- |
| Orient | Save a valid response and refresh. “Your shop now answers at the same address.” | `open.png` — The shop page reads “Shop open”. |
| Demonstrate | Save the broken handler. “NeoCloud tells you which edit failed.” | `error.png` — The terminal reports the failed start and says the last working version is still running. |
| Confirm | Request the page again, repair the handler, wait for a successful reload and refresh. “Refresh the same page to see your corrected message.” | `fixed.png` — The same shop page now reads “Back online”. |

Keep the working app local for this example. Use the terminal take to show the save and the next request together. Take browser PNGs against the matching states with Spotlight's screenshot-only mode. A saved change does not refresh an open browser tab.

### Recording and publication

- Keep reusable scripts in `spotlight/`. Replay the older #15–19 examples against the documented build before reuse. The supplied replay targets v0.0.2. Use the disposable server and database setup for #35–37. Keep authentication outside the frame.
- Wait for distinctive output or page content before each shot. Start wide, focus the relevant line, pause and reset. Capture clean PNGs without overlays and use captioned WebM for motion. Provide numbered steps and a visible result beside each video.
- Proposed stills location is `docs/public/spotlight/<chapter>/`. Reference them through the configured VitePress base. Keep issue WebMs in the separate wiki's `spotlight/` directory as required by `AGENTS.md`. For a self-contained site, stage verified copies at build time from a pinned wiki revision. Never expose repository credentials to the browser. Keep the written route usable if playback is unavailable.
- Check the published page at desktop and phone widths, play the actual video and follow the procedure with media hidden. Update captures when the output or route changes.

## Present behaviour only

Describe how to accomplish the task with the product as it works. Apply this to metadata, navigation, briefs and Spotlight captions as well as article text. Reject product history, migration comparisons, version retrospectives and roadmap promises. Express a compatibility constraint as a requirement. For example, “Standalone builds require Linux or Windows.” Check the rendered site and search results for the same rule. Keep exact API literals, diagnostics and operational instructions for managing an app’s releases.

## Required peer review by Luna

Before accepting the sitemap or publishing a changed reader journey, have a fresh user agent named `luna` try it. Repeat this review for each affected journey, including changes to navigation, screenshots or Spotlight demos. The author owns technical checks. Luna tests whether a reader can find and use the guidance.

1. Start a new agent with no inherited conversation (`fork_turns: "none"`). Supply only the reader's starting situation, goal and entry point. For a plan, provide the sitemap. For a built site, provide Help home and a disposable environment with the same access a reader would have. Withhold the intended route, expected answer, author notes, source tree and earlier reviews.
2. Ask Luna to report the first choice, actual path, what happened, where a guess was needed and how they knew they had succeeded. For example, “You saved a change to your local shop, but the page looks the same. Find out why.” For media changes, have Luna try the written route without playback, then compare the stills and demo with the steps.
3. Record the reviewed revision, task, path, observations, verdict and disposition in the review record outside the published pages. Distinguish a sitemap walkthrough from a hands-on test. Mark inaccessible steps untested.
4. Fix blockers and repeat the task with a new contextless Luna on the revised material. Require a pass on the current journey before sign-off. A pass means Luna reached and recognised the intended outcome or correctly identified a documented limit without coaching. Record reasons for declining suggestions. A successful site build or code review cannot substitute for this check.

## Build order and source checks

1. **First visit.** Set the VitePress root to `docs/`. Add local search, Help home, the start and tour indexes, installation, both first tasks, the reload walkthrough and its troubleshooting and support pages together. Publish only links with real destinations. Use the starter strings from `crates/neoc-cli/src/init.rs` and `crates/neocloud/src/init.rs`.
2. **Everyday work.** Add the scripts and apps paths with their related symptoms. Check features 009, 012, 017, 022, 024, 033–036 and 038–040 under `requirements/features/`. End each task with **Related Topics** linking to its next task and recovery route.
3. **Operations.** Add the server path, API and release guides together with the three operator demos. Check `requirements/NEOCLOUD.md` and features 027–029, 030 (client), 041–043. Preserve `docs/neocloud-api.md` as the executable contract tested by CI.
4. **Rust extensions.** Check the Rust path against `requirements/MODULE-BINDGEN.md` and the host example.

## Publish Help

Use Node 22.17 or later. From `docs/`, run `npm ci`, then `npm run dev` while editing. Run `npm run build` followed by `npm run preview` to check the generated site. Set `CI_PAGES_URL` to the project Pages URL for both commands to test a deployment prefix.

Merge requests that change the docs or CI produce a one-week preview artifact. Pushes to the default branch publish the site to GitLab Pages. Keep existing filenames stable. The renderer resolves links outside the site to the matching GitLab commit. Check local search, deep links and screenshots at the deployed address.

## CLI chapter 1

Run `bunx github:flying-dice/spotlight spotlight/getting-started.ts ../chapter-take/chapter.webm` from the repository root with a fresh sibling output directory and NeoC2 v0.0.2 on PATH. It uses a temporary greeting script. Review the output before copying eval.png, input.png and fixed.png to docs/start/. The chapter uses a separate page per lesson. Keep the numbered contents, editorial order and sitemap aligned. Each platform guide leads to the same command-line lesson.
