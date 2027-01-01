<script lang="ts">
  import { IconExternalLink, IconRefresh } from "@tabler/icons-svelte-runes";
  import { onMount, untrack } from "svelte";
  import Failure from "$lib/components/atoms/Failure.svelte";
  import type { Tone } from "$lib/components/atoms/StatusDot.svelte";
  import CopyField from "$lib/components/molecules/CopyField.svelte";
  import Stat from "$lib/components/molecules/Stat.svelte";
  import StatusBadge from "$lib/components/molecules/StatusBadge.svelte";
  import CardGrid from "$lib/components/templates/CardGrid.svelte";
  import PageFrame from "$lib/components/templates/PageFrame.svelte";
  import { Button } from "$lib/components/ui/button";
  import * as Card from "$lib/components/ui/card";
  import { Skeleton } from "$lib/components/ui/skeleton";
  import { plural } from "$lib/format";
  import type { PanelProps } from "./api";
  import InspectFacts from "./InspectFacts.svelte";
  import { Loader } from "./InspectLoader.svelte";
  import { OPERATIONS, pathOf, size, when, type AppDetail, type DeploymentDetail } from "./InspectTypes";

  /** How the app is now, why its last change failed, and what its live version is. */
  let { app, api, can, refresh }: PanelProps = $props();

  const base = untrack(() => pathOf(app.name));
  const version = untrack(() => app.version);
  const detail = new Loader<AppDetail>();
  const live = new Loader<DeploymentDetail>();
  const now = $derived(detail.data ?? app);
  const pending = $derived(detail.pending || live.pending);
  const problem = $derived(detail.data?.problem);
  const url = $derived(new URL(now.path, location.origin).href);
  const tones: Record<string, Tone> = { running: "ok", starting: "busy", failed: "error" };
  let refreshFailed = $state(false);

  function load() {
    if (can(OPERATIONS.app)) void detail.load((signal) => api<AppDetail>(base, { signal }));
    if (can(OPERATIONS.deployment)) void live.load((signal) => api<DeploymentDetail>(`${base}/deployments/${version}`, { signal }));
  }
  /** If another version is live by now, the new props mount this anew. */
  async function reload() {
    refreshFailed = false;
    load();
    try {
      await refresh();
    } catch {
      refreshFailed = true;
    }
  }
  onMount(() => {
    load();
    return () => {
      detail.stop();
      live.stop();
    };
  });
</script>

<PageFrame testid="overview-page" title="Overview" error={detail.error ?? (refreshFailed ? "The list of apps could not be refreshed." : undefined)}>
  {#snippet description()}<span data-testid="overview-summary">Version <span data-testid="overview-live-version" class="font-mono">{now.version}</span> is the live version.</span>{/snippet}
  {#snippet actions()}
    <Button data-testid="overview-open" variant="outline" size="sm" href={now.path} target="_blank" rel="noopener noreferrer"><IconExternalLink /> Open app</Button>
    <Button data-testid="refresh-overview" variant="outline" size="sm" disabled={pending} onclick={reload}><IconRefresh /> {pending ? "Refreshing…" : "Refresh"}</Button>
  {/snippet}
  {#if problem}
    <div data-testid="overview-problem" role="alert" class="space-y-1 rounded-md border border-destructive/30 bg-destructive/5 px-3 py-2 text-sm text-destructive">
      <p class="font-medium">The last change of this app failed</p>
      <p data-testid="overview-problem-message">{problem.message}</p>
      <p class="text-xs">
        {when(problem.at)}{#if problem.version !== null}{" · "}version {problem.version}{/if}{#if problem.location}{" · "}<code data-testid="overview-problem-location">{problem.location.file}:{problem.location.line}</code>{/if}
      </p>
    </div>
  {/if}
  <CardGrid>
    <Card.Root data-testid="overview-status-card">
      <Card.Header><Card.Title class="text-base">Status</Card.Title></Card.Header>
      <Card.Content class="space-y-4 text-sm">
        <Stat label="State" testid="overview-state"><StatusBadge testid="overview-state-badge" class="mt-1 gap-1" tone={tones[now.state] ?? "idle"}>{now.state}</StatusBadge></Stat>
        <Stat label="Address" testid="overview-address"><CopyField text={url} label="Copy the address of the app" testid="overview-url" /></Stat>
      </Card.Content>
    </Card.Root>
    {#if can(OPERATIONS.deployment)}
      <Card.Root data-testid="overview-version-card">
        <Card.Header>
          <Card.Title class="text-base">Version {version}</Card.Title>
          {#if live.data}<Card.Description data-testid="overview-version-files">{plural(live.data.files.length, "file")}, {size(live.data.files.reduce((sum, file) => sum + file.bytes, 0))} in all</Card.Description>{/if}
        </Card.Header>
        <Card.Content>
          <Failure error={live.error} testid="overview-version-error" />
          {#if live.data}
            <InspectFacts detail={live.data} testid="overview-version" />
          {:else if live.pending}
            <Skeleton data-testid="overview-version-loading" class="h-24" />
          {/if}
        </Card.Content>
      </Card.Root>
    {/if}
  </CardGrid>
</PageFrame>
