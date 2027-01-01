<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import { IconTrash } from "@tabler/icons-svelte-runes";
  import { Button } from "$lib/components/ui/button";
  import * as Dialog from "$lib/components/ui/dialog";
  import Failure from "$lib/components/atoms/Failure.svelte";
  import { type App, type PanelProps, REVISION_HEADER, isStale, messageOf, revisionOf } from "./api";

  /** The button that removes a project, and the question before it. The dialog stays until the server has answered. */
  let { app, api, refresh, onremoved }: {
    app: App;
    api: PanelProps["api"];
    refresh: PanelProps["refresh"];
    onremoved: (name: string) => void;
  } = $props();

  const name = untrack(() => app.name);
  let open = $state(false);
  /** What was asked about is what is removed, whatever has its name by then. */
  let reviewed = $state.raw(untrack(() => app));
  /** The server refused `reviewed`. */
  let isOutdated = $state(false);
  let isReading = $state(false);
  let isRemoving = $state(false);
  let failure = $state<string | null>(null);

  const revision = $derived(revisionOf(reviewed));
  const isCurrent = $derived(revision !== undefined && !isOutdated && app.revision === revision);

  let isMounted = true;
  onDestroy(() => (isMounted = false));

  function review() {
    reviewed = app;
    isOutdated = false;
  }

  function setOpen(next: boolean) {
    if (isRemoving) return;
    failure = null;
    if (next) review();
    open = next;
  }

  /** Asks about what is live now, which needs another confirmation. */
  async function reread() {
    isReading = true;
    failure = null;
    const refused = isOutdated ? revision : undefined;
    await refresh();
    if (!isMounted) return;
    const now = revisionOf(app);
    if (now && now !== refused) review();
    else failure = "What is live now could not be read. Try again.";
    isReading = false;
  }

  async function remove() {
    if (!revision || !isCurrent || isRemoving) return;
    isRemoving = true;
    failure = null;
    try {
      await api(`/api/apps/${encodeURIComponent(name)}/guarded`, { method: "DELETE", headers: { [REVISION_HEADER]: revision } });
      onremoved(name);
    } catch (error) {
      if (isStale(error)) isOutdated = true;
      failure = isStale(error) ? `Nothing was removed: ${messageOf(error)}` : `The removal was not confirmed: ${messageOf(error)}`;
      await refresh(); // it can be gone all the same, and then so is this dialog
    } finally {
      isRemoving = false;
    }
  }
</script>

<Dialog.Root bind:open={() => open, setOpen}>
  <Dialog.Trigger>
    {#snippet child({ props })}<Button {...props} data-testid="remove-project" variant="destructive" size="sm"><IconTrash />Remove</Button>{/snippet}
  </Dialog.Trigger>
  <Dialog.Content data-testid="remove-dialog" showCloseButton={!isRemoving} escapeKeydownBehavior={isRemoving ? "ignore" : "close"} interactOutsideBehavior={isRemoving ? "ignore" : "close"}>
    <Dialog.Header>
      <Dialog.Title>Remove {name}?</Dialog.Title>
      <Dialog.Description>
        Version {reviewed.version} is live, and <code class="font-semibold">{reviewed.path}</code> stops answering. All versions of <code class="font-semibold">{name}</code> go, and with them its release source, grants, settings, secrets and logs. This can't be undone. Its database and key-value data stay on the server, and a new project with this name gets them.
      </Dialog.Description>
    </Dialog.Header>
    <Failure error={failure} testid="remove-error" />
    {#if isRemoving}<p role="status" class="text-sm text-muted-foreground">Removing. This waits for other changes on the server, which can take minutes.</p>
    {:else if !isCurrent}
      <div data-testid="remove-outdated" class="grid justify-items-start gap-2 rounded-md border border-amber-500/40 bg-amber-500/5 p-3 text-sm">
        <p role="status">{revision ? `${name} has changed since you were asked, or is another project by now. Nothing is removed until you review what is live now and confirm again.` : `The server has not identified what is live of ${name}, so it cannot be removed safely yet.`}</p>
        <Button data-testid="remove-reread" variant="outline" size="sm" disabled={isReading} onclick={reread}>{isReading ? "Reading…" : "Review what is live now"}</Button>
      </div>
    {/if}
    <Dialog.Footer>
      <Button data-testid="cancel-remove" variant="outline" disabled={isRemoving} onclick={() => setOpen(false)}>Cancel</Button>
      <Button data-testid="confirm-remove" variant="destructive" disabled={isRemoving || isReading || !isCurrent} onclick={remove}>{isRemoving ? "Removing…" : `Remove ${name}`}</Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>
