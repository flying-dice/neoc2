<script module lang="ts">
  import { defineMeta } from "@storybook/addon-svelte-csf";
  import { expect, fn, screen, userEvent, waitFor } from "storybook/test";
  import ReleasesDemo from "./ReleasesDemo.svelte";
  import { operations, waiting } from "./ReleasesFixtures";

  /** The Releases panel on an API in memory: no network. Save, sync, preview and promote work in it. */
  const { Story } = defineMeta({ title: "NeoC2/Releases", component: ReleasesDemo, parameters: { layout: "fullscreen" }, args: { onchange: fn() } });

  // Dialogs are outside the canvas, so that everything is looked up in the whole page.
  const find = (id: string) => screen.findByTestId(id);
  const click = async (id: string) => userEvent.click(await find(id));
  const isGone = (id: string) => waitFor(() => expect(screen.queryByTestId(id)).toBeNull());
  const release = waiting.candidate!;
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
  await expect(args.onchange).toHaveBeenCalledWith("/api/apps/shop/promote", {
    repository: "flying-dice/shop", asset: "shop.tar.gz", tag: release.tag, sha256: release.sha256, grant: release.requested_grants,
  });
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
  await expect(args.onchange).toHaveBeenCalledWith("/api/apps/shop/source", {
    repository: "flying-dice/shop", asset: "shop.tar.gz", pinned: "v2.0.0", automatic: true, resume: false,
  });
}} />

<Story name="Preview" play={async ({ args }) => {
  await click("preview-release");
  await expect(await find("preview-body")).toHaveTextContent("<h1>Shop</h1>");
  await expect(args.onchange).toHaveBeenCalledWith("/api/apps/shop/preview", { path: "/" });
}} />

<Story name="First source" args={{ source: null }} play={async ({ args }) => {
  await userEvent.type(await find("release-source-repository"), "flying-dice");
  await userEvent.type(await find("release-source-asset"), "shop.tar.gz");
  await expect(await find("save-source")).toBeDisabled();
  await userEvent.type(await find("release-source-repository"), "/shop");
  await click("save-source");
  await find("releases-page-notice");
  await click("sync-release");
  await find("release-candidate-tag");
  await expect(args.onchange).toHaveBeenLastCalledWith("/api/apps/shop/sync", undefined);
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

<Story name="Promotion fails" args={{ failing: { operation: "POST /promote", message: "the release does not start. The log of the server has the details" } }} play={async () => {
  await click("promote-release");
  await click("promote-grants-accept");
  await click("confirm-promote");
  await expect(await find("releases-page-error")).toHaveTextContent("does not start");
  await waitFor(async () => expect(await find("promote-release")).toBeEnabled());
}} />

<Story name="Sync failed" args={{ source: { ...waiting, candidate: null, problem: "sync_failed" } }} play={async () => {
  await expect(await find("releases-problem-text")).toHaveTextContent("could not be fetched");
}} />
<Story name="Syncing" args={{ hanging: "POST /sync" }} play={async () => {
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
<Story name="Not supported" args={{ can: [] }} play={async () => { await find("releases-unsupported"); }} />
