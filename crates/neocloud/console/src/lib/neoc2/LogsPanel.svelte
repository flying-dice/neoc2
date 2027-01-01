<script lang="ts">
  import { IconRefresh } from "@tabler/icons-svelte-runes";
  import { onMount, untrack } from "svelte";
  import Empty from "$lib/components/atoms/Empty.svelte";
  import Surface from "$lib/components/atoms/Surface.svelte";
  import PageFrame from "$lib/components/templates/PageFrame.svelte";
  import { Badge } from "$lib/components/ui/badge";
  import { Button } from "$lib/components/ui/button";
  import { Skeleton } from "$lib/components/ui/skeleton";
  import * as ToggleGroup from "$lib/components/ui/toggle-group";
  import type { PanelProps } from "./api";
  import { Loader } from "./InspectLoader.svelte";
  import { pathOf, when, type LogEntry } from "./InspectTypes";

  /** What has happened to the app lately, as the server tells it: fixed texts, and never what the app prints. */
  let { app, api }: PanelProps = $props();

  const base = untrack(() => pathOf(app.name));
  const logs = new Loader<{ logs: LogEntry[] }>();
  let level = $state("all");
  const entries = $derived(logs.data?.logs ?? []);
  const shown = $derived(level === "all" ? entries : entries.filter((entry) => entry.level === level));
  const tone: Record<string, string> = { error: "text-red-600 dark:text-red-400", warn: "text-amber-700 dark:text-amber-400", info: "text-sky-700 dark:text-sky-400" };

  const load = () => logs.load((signal) => api<{ logs: LogEntry[] }>(`${base}/logs`, { signal }));
  onMount(() => {
    void load();
    return () => logs.stop();
  });
</script>

<PageFrame testid="logs-page" title="Logs" description="Deployments, rollbacks, starts, and errors and warnings of the running app, the newest first. The server keeps them until it restarts." error={logs.error}>
  {#snippet actions()}
    <ToggleGroup.Root data-testid="logs-level" type="single" variant="outline" size="sm" value={level} onValueChange={(value) => value && (level = value)} aria-label="Level">
      {#each ["all", "error", "warn", "info"] as name (name)}<ToggleGroup.Item data-testid="logs-level-{name}" value={name}>{name}</ToggleGroup.Item>{/each}
    </ToggleGroup.Root>
    <Button data-testid="refresh-logs" size="sm" variant="outline" disabled={logs.pending} onclick={load}><IconRefresh /> {logs.pending ? "Refreshing…" : "Refresh"}</Button>
  {/snippet}
  <p data-testid="logs-redaction-note" class="rounded-md border bg-muted/40 px-3 py-2 text-sm text-muted-foreground">
    Messages are fixed texts of the server. What the app prints is not in here, and source lines are left out once the app has settings or secrets from an operator.
  </p>
  {#if logs.data}
    <Surface testid="logs-list">
      {#if shown.length === 0}
        <Empty testid="logs-empty">{entries.length === 0 ? "Nothing has been logged since the server started." : `No entries with the level ${level}.`}</Empty>
      {:else}
        <ol class="divide-y text-sm">
          {#each shown as entry (entry.id)}
            <li data-testid="log-entry-{entry.id}" data-level={entry.level} data-event={entry.event} class="flex flex-col gap-1 px-3 py-2 sm:flex-row sm:gap-3">
              <time datetime={entry.at} class="shrink-0 text-xs text-muted-foreground sm:w-44 sm:pt-0.5">{when(entry.at)}</time>
              <span class="w-12 shrink-0 font-mono text-xs sm:pt-0.5 {tone[entry.level] ?? 'text-muted-foreground'}">{entry.level}</span>
              <div class="min-w-0 flex-1 space-y-1">
                <p data-testid="log-entry-{entry.id}-message" class="break-words">{entry.message}</p>
                <p class="flex flex-wrap items-center gap-1.5 text-xs text-muted-foreground">
                  <Badge variant="outline" class="font-mono text-[10px]">{entry.event}</Badge>
                  {#if entry.version !== null}<span data-testid="log-entry-{entry.id}-version">version {entry.version}</span>{/if}
                  {#if entry.reason}<span data-testid="log-entry-{entry.id}-reason">reason <code>{entry.reason}</code></span>{/if}
                  {#if entry.location}<span>at <code data-testid="log-entry-{entry.id}-location" class="break-all">{entry.location.file}:{entry.location.line}</code></span>{/if}
                </p>
              </div>
            </li>
          {/each}
        </ol>
      {/if}
      <div data-testid="logs-count" class="border-t px-3 py-1.5 text-xs text-muted-foreground" role="status">{shown.length} of {entries.length} entries</div>
    </Surface>
  {:else if logs.pending}
    <Skeleton data-testid="logs-loading" class="h-64" />
  {/if}
</PageFrame>
