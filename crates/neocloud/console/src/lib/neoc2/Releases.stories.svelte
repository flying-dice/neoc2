<script module lang="ts">
  import { defineMeta } from "@storybook/addon-svelte-csf";
  import { expect, fn, screen, userEvent, waitFor } from "storybook/test";
  import ReleasesDemo from "./ReleasesDemo.svelte";
  import { operations, revisionAt, waiting } from "./ReleasesFixtures";

  /** The Releases panel on an API in memory: no network. Save, sync, preview and promote work in it. */
  const { Story } = defineMeta({ title: "NeoC2/Releases", component: ReleasesDemo, parameters: { layout: "fullscreen" }, args: { onchange: fn() } });

  // Dialogs are outside the canvas, so that everything is looked up in the whole page.
  const find = (id: string) => screen.findByTestId(id);
  const click = async (id: string) => userEvent.click(await find(id));
  const isGone = (id: string) => waitFor(() => expect(screen.queryByTestId(id)).toBeNull());
  const release = waiting.candidate!;
  /** Reads what is there now, as the operator has to after a conflict. */
  const reload = async () => {
    await waitFor(async () => expect(await find("releases-reload")).toBeEnabled());
    await click("releases-reload");
    await isGone("releases-page-error");
    await waitFor(async () => expect(await find("releases-reload")).toBeEnabled());
  };
</script>

<Story name="Release waits" />

<Story name="Promote" play={async ({ args }) => {
  await click("promote-release");
  await expect(await find("confirm-promote")).toBeDisabled();
  await click("promote-dialog-cancel");
  await isGone("promote-dialog");
  await expect(args.onchange).not.toHaveBeenCalled();

  await click("promote-release");
  await click("promote-grants-accept");
  await click("confirm-promote");
  // The panel was mounted again for the new version, and still says what happened.
  await find("release-candidate-none");
  await expect(await find("releases-page-notice")).toHaveTextContent("v1.1.0 is live now.");
  await expect(args.onchange).toHaveBeenCalledTimes(1);
  await expect(args.onchange).toHaveBeenCalledWith("/api/apps/shop/guarded/promote", {
    repository: "flying-dice/shop", asset: "shop.tar.gz", tag: release.tag, sha256: release.sha256, grant: release.requested_grants,
  }, revisionAt(1));
}} />

<Story name="Change the source" play={async ({ args }) => {
  await expect(await find("save-source")).toBeDisabled();
  await userEvent.type(await find("release-source-pinned"), "v2.0.0");
  await click("release-source-automatic");
  await expect(await find("sync-release")).toBeDisabled();
  await click("save-source");
  await expect(await find("save-source-effects")).toHaveTextContent("v1.1.0 is dropped");
  await expect(args.onchange).not.toHaveBeenCalled();
  await click("confirm-save-source");
  await find("releases-page-notice");
  await expect(args.onchange).toHaveBeenCalledWith("/api/apps/shop/guarded/source", {
    repository: "flying-dice/shop", asset: "shop.tar.gz", pinned: "v2.0.0", automatic: true, resume: false,
  }, revisionAt(1));
}} />

<Story name="Preview" play={async ({ args }) => {
  await click("preview-release");
  await expect(await find("preview-body")).toHaveTextContent("<h1>Shop</h1>");
  await expect(args.onchange).toHaveBeenCalledWith("/api/apps/shop/preview", { path: "/" }, null);
}} />

<Story name="First source" args={{ source: null }} play={async ({ args }) => {
  await userEvent.type(await find("release-source-repository"), "flying-dice");
  await userEvent.type(await find("release-source-asset"), "shop.tar.gz");
  await expect(await find("save-source")).toBeDisabled();
  await userEvent.type(await find("release-source-repository"), "/shop");
  await click("save-source");
  await find("releases-page-notice");
  await waitFor(async () => expect(await find("sync-release")).toBeEnabled());
  await click("sync-release");
  await find("release-candidate-tag");
  await expect(args.onchange).toHaveBeenLastCalledWith("/api/apps/shop/guarded/sync", undefined, revisionAt(2));
}} />

<Story name="Changed by someone else" args={{ meanwhile: { source: { ...waiting, repository: "someone/else" } } }} play={async ({ args }) => {
  await userEvent.type(await find("release-source-pinned"), "v2.0.0");
  await click("save-source");
  await click("confirm-save-source");
  await expect(await find("releases-page-error")).toHaveTextContent("nothing has changed");
  // Nothing can be sent again before the operator has read what is there now.
  for (const id of ["save-source", "sync-release", "promote-release"]) await expect(await find(id)).toBeDisabled();

  await reload();
  await expect(await find("release-source-name")).toHaveTextContent("someone/else");
  await expect(await find("release-source-pinned")).toHaveValue("");
  await find("release-source-dropped");
  await expect(await find("save-source")).toBeDisabled();
  await expect(args.onchange).toHaveBeenCalledTimes(1);
  await click("sync-release");
  await find("releases-page-notice");
  await expect(args.onchange).toHaveBeenLastCalledWith("/api/apps/shop/guarded/sync", undefined, revisionAt(2));
}} />

<Story name="Promotion of what has changed" args={{ meanwhile: { source: { ...waiting, candidate: { ...release, tag: "v1.2.0", sha256: "0".repeat(64) } } } }} play={async ({ args }) => {
  await click("promote-release");
  await click("promote-grants-accept");
  await click("confirm-promote");
  await expect(await find("releases-page-error")).toHaveTextContent("nothing has changed");
  await expect(await find("promote-release")).toBeDisabled();
  await reload();
  await expect(await find("release-candidate-tag")).toHaveTextContent("v1.2.0");
  await click("promote-release");
  // The access has to be granted anew.
  await expect(await find("confirm-promote")).toBeDisabled();
  await expect(args.onchange).toHaveBeenCalledTimes(1);
}} />

<Story name="Made again without a source" args={{ source: null, meanwhile: { source: null } }} play={async ({ args }) => {
  const fillAndSave = async () => {
    await userEvent.type(await find("release-source-repository"), "flying-dice/shop");
    await userEvent.type(await find("release-source-asset"), "shop.tar.gz");
    await click("save-source");
  };
  const body = { repository: "flying-dice/shop", asset: "shop.tar.gz", pinned: null, automatic: false, resume: false };
  await fillAndSave();
  await expect(await find("releases-page-error")).toHaveTextContent("nothing has changed");
  await expect(args.onchange).toHaveBeenLastCalledWith("/api/apps/shop/guarded/source", body, revisionAt(1));
  await reload();
  await expect(await find("release-source-repository")).toHaveValue("");
  await fillAndSave();
  await find("releases-page-notice");
  await expect(args.onchange).toHaveBeenCalledTimes(2);
  await expect(args.onchange).toHaveBeenLastCalledWith("/api/apps/shop/guarded/source", body, revisionAt(2));
}} />

<Story name="No source" args={{ source: null }} />
<Story name="Nothing waits" args={{ source: { ...waiting, candidate: null } }} />
<Story name="Pinned and automatic" args={{ source: { ...waiting, pinned: "v1.1.0", automatic: true } }} />

<Story name="Resume after a rollback" args={{ source: { ...waiting, automatic: true, paused: true, candidate: { ...release, held_for: ["rolled_back"], new_grants: [] } } }} play={async () => {
  await click("release-source-resume");
  await click("save-source");
  await click("confirm-save-source");
  await isGone("release-source-resume");
}} />

<Story name="Promotion fails" args={{ failing: { operation: "POST /guarded/promote", message: "the release does not start. The log of the server has the details" } }} play={async () => {
  await click("promote-release");
  await click("promote-grants-accept");
  await click("confirm-promote");
  await expect(await find("releases-page-error")).toHaveTextContent("does not start");
  await waitFor(async () => expect(await find("promote-release")).toBeEnabled());
}} />

<Story name="Sync failed" args={{ source: { ...waiting, candidate: null, problem: "sync_failed" } }} play={async () => {
  await expect(await find("releases-problem-text")).toHaveTextContent("could not be fetched");
}} />
<Story name="Syncing" args={{ hanging: "POST /guarded/sync" }} play={async () => {
  await click("sync-release");
  await expect(await find("releases-pending")).toHaveTextContent("Fetching the release");
  await expect(await find("promote-release")).toBeDisabled();
}} />
<Story name="Loading" args={{ hanging: "GET /source" }} />
<Story name="Load fails" args={{ failing: { operation: "GET /source", message: "PostgreSQL does not answer" } }} play={async () => {
  await expect(await find("releases-load-error")).toHaveTextContent("PostgreSQL");
  await expect(await find("releases-reload")).toBeEnabled();
}} />
<Story name="Read only" args={{ can: operations.slice(0, 1) }} play={async () => {
  await find("release-candidate-tag");
  for (const id of ["save-source", "sync-release", "preview-release", "promote-release"]) await expect(screen.queryByTestId(id)).toBeNull();
}} />
<Story name="Server without guarded changes" args={{ can: ["GET", "POST"].map((method) => `${method} /api/apps/{app}/source`) }} play={async () => {
  await find("releases-unguarded");
  for (const id of ["save-source", "sync-release", "promote-release"]) await expect(screen.queryByTestId(id)).toBeNull();
}} />
<Story name="Not supported" args={{ can: [] }} play={async () => { await find("releases-unsupported"); }} />
