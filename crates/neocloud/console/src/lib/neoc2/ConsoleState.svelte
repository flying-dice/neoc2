<script lang="ts">
  import StatusBadge from "$lib/components/molecules/StatusBadge.svelte";
  import type { Tone } from "$lib/components/atoms/StatusDot.svelte";

  /** An app's state as a badge. One that this console does not know is shown as the server says it. */
  let { state, testid }: { state: string; testid: string } = $props();

  const known = new Map<string, { tone: Tone; text: string }>([
    ["running", { tone: "ok", text: "Running" }],
    ["starting", { tone: "busy", text: "Starting" }],
    ["failed", { tone: "danger", text: "Failed" }],
  ]);
  const look = $derived(known.get(state) ?? { tone: "idle" as const, text: state });
</script>

<StatusBadge {testid} tone={look.tone} class="gap-1.5">{look.text}</StatusBadge>
