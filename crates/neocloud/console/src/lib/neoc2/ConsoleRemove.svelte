<script lang="ts">
  import { untrack } from "svelte";
  import { IconTrash } from "@tabler/icons-svelte-runes";
  import { Button } from "$lib/components/ui/button";
  import * as Dialog from "$lib/components/ui/dialog";
  import Failure from "$lib/components/atoms/Failure.svelte";
  import { type App, type PanelProps, messageOf } from "./api";

  /** The button that removes a project, and the question before it. The dialog stays until the server has answered. */
  let { app, api, refresh, onremoved }: {
    app: App;
    api: PanelProps["api"];
    refresh: PanelProps["refresh"];
    onremoved: (name: string) => void;
  } = $props();

  // What was asked about is what is removed, whatever the page shows by then.
  const name = untrack(() => app.name);
  let open = $state(false);
  let isRemoving = $state(false);
  let failure = $state<string | null>(null);

  function setOpen(next: boolean) {
    if (isRemoving) return;
    failure = null;
    open = next;
  }

  async function remove() {
    isRemoving = true;
    failure = null;
    try {
      await api(`/api/apps/${encodeURIComponent(name)}`, { method: "DELETE" });
      onremoved(name);
    } catch (error) {
      failure = `The removal was not confirmed: ${messageOf(error)}`;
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
        <code class="font-semibold">{app.path}</code> stops answering. All versions of <code class="font-semibold">{name}</code> go, and with them its release source, grants, settings, secrets and logs. This can't be undone. Its database and key-value data stay on the server, and a new project with this name gets them.
      </Dialog.Description>
    </Dialog.Header>
    <Failure error={failure} testid="remove-error" />
    {#if isRemoving}<p role="status" class="text-sm text-muted-foreground">Removing. This waits for other changes on the server, which can take minutes.</p>{/if}
    <Dialog.Footer>
      <Button data-testid="cancel-remove" variant="outline" disabled={isRemoving} onclick={() => setOpen(false)}>Cancel</Button>
      <Button data-testid="confirm-remove" variant="destructive" disabled={isRemoving} onclick={remove}>{isRemoving ? "Removing…" : `Remove ${name}`}</Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>
