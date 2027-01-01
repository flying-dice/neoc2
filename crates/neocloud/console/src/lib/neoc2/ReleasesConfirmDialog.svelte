<script lang="ts">
  import type { Snippet } from "svelte";
  import { Button } from "$lib/components/ui/button";
  import * as Dialog from "$lib/components/ui/dialog";

  /** Asks before a change of the releases. Mounted only while it asks, so each question starts anew. */
  let { testid, title, description, confirmLabel, confirmTestid, disabled = false, onconfirm, onclose, children }: {
    testid: string;
    title: string;
    description: string;
    confirmLabel: string;
    confirmTestid: string;
    disabled?: boolean;
    onconfirm: () => void;
    onclose: () => void;
    children: Snippet;
  } = $props();

  function confirm() {
    // First, because closing takes away what the question was about.
    onconfirm();
    onclose();
  }
</script>

<Dialog.Root open onOpenChange={(open) => { if (!open) onclose(); }}>
  <Dialog.Content data-testid={testid} class="max-h-[calc(100dvh-2rem)] overflow-y-auto sm:max-w-lg">
    <Dialog.Header>
      <Dialog.Title data-testid="{testid}-title">{title}</Dialog.Title>
      <Dialog.Description data-testid="{testid}-message">{description}</Dialog.Description>
    </Dialog.Header>
    <div class="min-w-0 space-y-4">{@render children()}</div>
    <Dialog.Footer>
      <Button data-testid="{testid}-cancel" variant="outline" onclick={onclose}>Cancel</Button>
      <Button data-testid={confirmTestid} {disabled} onclick={confirm}>{confirmLabel}</Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>
