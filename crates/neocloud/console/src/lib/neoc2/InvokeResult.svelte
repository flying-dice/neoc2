<script lang="ts">
  import { Badge } from "$lib/components/ui/badge";
  import * as Card from "$lib/components/ui/card";
  import { slug } from "$lib/testid";
  import type { InvokeAnswer } from "./InspectTypes";

  /** What came of a test request. The body is shown as the app gave it. */
  let { answer, sent }: { answer: InvokeAnswer; sent: string } = $props();

  const outcomes: Record<string, string> = { answered: "The app answered", no_answer: "The app gave no answer", not_started: "The version did not start" };
  const headers = $derived(Object.entries(answer.headers ?? {}));
  const isBad = $derived(answer.outcome !== "answered" || (answer.status ?? 0) >= 400);
</script>

<Card.Root data-testid="invoke-result" data-outcome={answer.outcome}>
  <Card.Header role="status">
    <Card.Title class="flex flex-wrap items-center gap-2 text-base">
      {outcomes[answer.outcome] ?? answer.outcome}
      {#if answer.status !== undefined}<Badge data-testid="invoke-status" variant={isBad ? "destructive" : "outline"}>{answer.status}</Badge>{/if}
    </Card.Title>
    <Card.Description class="break-all"><code data-testid="invoke-sent">{sent}</code> to version <span data-testid="invoke-answered-version">{answer.version}</span>{answer.live ? " (live)" : ""}</Card.Description>
  </Card.Header>
  <Card.Content class="space-y-4">
    {#if answer.problem}
      <div data-testid="invoke-problem" class="space-y-1 rounded-md border border-destructive/30 bg-destructive/5 px-3 py-2 text-sm text-destructive">
        <p>{answer.problem.message}</p>
        {#if answer.problem.reason}<p class="text-xs">reason <code>{answer.problem.reason}</code>{#if answer.problem.location}{" at "}<code>{answer.problem.location.file}:{answer.problem.location.line}</code>{/if}</p>{/if}
      </div>
    {/if}
    {#if answer.redacted}
      <p data-testid="invoke-redacted" class="rounded-md border bg-muted/40 px-3 py-2 text-sm text-muted-foreground">
        The server hides everything but the status, because this app runs with settings or secrets from an operator.
      </p>
    {:else if answer.outcome === "answered"}
      <div class="space-y-2">
        <h3 class="text-sm font-medium">Headers</h3>
        {#if headers.length === 0}
          <p class="text-sm text-muted-foreground">None</p>
        {:else}
          <dl data-testid="invoke-response-headers" class="space-y-1 rounded-md border p-3 font-mono text-xs">
            {#each headers as [name, value] (name)}
              <div data-testid="invoke-response-header-{slug(name)}" class="flex flex-wrap gap-x-2"><dt class="text-muted-foreground">{name}:</dt><dd class="min-w-0 break-all">{value}</dd></div>
            {/each}
          </dl>
        {/if}
      </div>
      <div class="space-y-2">
        <h3 class="text-sm font-medium">Body</h3>
        {#if answer.binary}<p data-testid="invoke-binary" class="text-xs text-muted-foreground">This is not all text. Bytes that are not UTF-8 are replaced.</p>{/if}
        {#if answer.body}
          <!-- It scrolls, so the keyboard has to reach it. -->
          <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
          <pre data-testid="invoke-response" tabindex="0" role="region" aria-label="Body of the answer" class="max-h-96 overflow-auto rounded-md border bg-muted/40 p-3 font-mono text-xs break-words whitespace-pre-wrap">{answer.body}</pre>
        {:else}
          <p data-testid="invoke-response-empty" class="text-sm text-muted-foreground">Empty</p>
        {/if}
        {#if answer.truncated}<p data-testid="invoke-truncated" class="text-xs text-muted-foreground">There is more. The server shows only the start of a long body.</p>{/if}
      </div>
    {/if}
  </Card.Content>
</Card.Root>
