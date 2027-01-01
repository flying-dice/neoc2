<script lang="ts">
  import { IconPlus, IconRefresh } from "@tabler/icons-svelte-runes";
  import { Button } from "$lib/components/ui/button";
  import { Skeleton } from "$lib/components/ui/skeleton";
  import * as ToggleGroup from "$lib/components/ui/toggle-group";
  import Failure from "$lib/components/atoms/Failure.svelte";
  import Notice from "$lib/components/atoms/Notice.svelte";
  import EmptyPanel from "$lib/components/molecules/EmptyPanel.svelte";
  import ProjectsToolbar from "$lib/components/organisms/ProjectsToolbar.svelte";
  import DashboardPage from "$lib/components/templates/DashboardPage.svelte";
  import { plural } from "$lib/format";
  import type { App, PanelProps } from "./api";
  import ConsoleCard from "./ConsoleCard.svelte";
  import ConsoleHero from "./ConsoleHero.svelte";
  import { CREATE } from "./deploy";
  import { newHref } from "./route.svelte";

  /** All projects of the server, with a search and a filter by state. */
  let { apps, problem, notice, can, refresh }: {
    /** undefined until the first list arrives. */
    apps?: App[];
    problem: string | null;
    notice?: string;
    can: PanelProps["can"];
    refresh: PanelProps["refresh"];
  } = $props();

  let query = $state("");
  let wanted = $state("all");
  let isRefreshing = $state(false);

  const counts = $derived(["running", "starting", "failed"].map((state) => ({ state, count: apps?.filter((app) => app.state === state).length ?? 0 })));
  const shown = $derived(apps?.filter((app) => app.name.includes(query.trim().toLowerCase()) && (wanted === "all" || app.state === wanted)));
  const dots: Record<string, string> = { running: "bg-emerald-400", starting: "bg-violet-400", failed: "bg-red-400" };

  async function reload() {
    isRefreshing = true;
    await refresh();
    isRefreshing = false;
  }
</script>

<svelte:head><title>Projects · NeoCloud</title></svelte:head>

<DashboardPage testid="projects-page">
  <ConsoleHero>
    {#if apps}
      {#each counts as { state, count } (state)}
        <span data-testid="count-{state}" class="flex items-center gap-2 rounded-lg border border-white/10 bg-white/5 px-3 py-1.5 text-xs">
          <span class="size-2 rounded-full {dots[state]}"></span><span class="font-medium">{count}</span><span class="text-white/70">{state}</span>
        </span>
      {/each}
    {:else if !problem}
      {#each [0, 1, 2] as i (i)}<Skeleton class="h-8 w-28 bg-white/10" />{/each}
    {/if}
  </ConsoleHero>

  {#if notice}<Notice testid="projects-notice">{notice}</Notice>{/if}

  <ProjectsToolbar count={apps?.length} bind:query>
    {#snippet actions()}
      <Button data-testid="projects-refresh" variant="outline" size="icon" aria-label="Refresh projects" disabled={isRefreshing} onclick={reload}><IconRefresh class={isRefreshing ? "animate-spin" : ""} /></Button>
      {#if can(CREATE)}<Button data-testid="create-project" href={newHref}><IconPlus />New project</Button>{/if}
    {/snippet}
  </ProjectsToolbar>

  {#if problem}
    <div class="grid justify-items-start gap-3">
      <Failure error={apps ? `This list may be out of date. ${problem}` : problem} testid="projects-error" />
      {#if !apps}<Button data-testid="projects-retry" variant="outline" disabled={isRefreshing} onclick={reload}>{isRefreshing ? "Trying…" : "Try again"}</Button>{/if}
    </div>
  {/if}

  {#if apps && apps.length > 1}
    <ToggleGroup.Root data-testid="projects-filter" type="single" variant="outline" size="sm" aria-label="Filter by state" bind:value={() => wanted, (value) => (wanted = value || "all")}>
      <ToggleGroup.Item data-testid="projects-filter-all" value="all">All</ToggleGroup.Item>
      {#each counts as { state } (state)}<ToggleGroup.Item data-testid="projects-filter-{state}" value={state} class="capitalize">{state}</ToggleGroup.Item>{/each}
    </ToggleGroup.Root>
  {/if}

  {#if shown && apps}
    {#if shown.length > 0}
      <p class="sr-only" role="status">{plural(shown.length, "project")} shown</p>
      <div data-testid="project-grid" class="grid grid-cols-1 gap-4 sm:grid-cols-2 xl:grid-cols-3">
        {#each shown as app (app.name)}<ConsoleCard {app} {can} />{/each}
      </div>
    {:else if apps.length > 0}
      <EmptyPanel testid="projects-no-match" message="No {wanted === 'all' ? '' : `${wanted} `}projects match{query.trim() ? ` “${query.trim()}”` : ' this filter'}." />
    {:else}
      <EmptyPanel testid="projects-empty" message={can(CREATE) ? "No projects yet. Use New project to deploy your first app." : "No projects yet."} />
    {/if}
  {:else if !problem}
    <div data-testid="projects-loading" role="status" aria-label="Loading projects" class="grid grid-cols-1 gap-4 sm:grid-cols-2 xl:grid-cols-3">{#each [0, 1, 2] as i (i)}<Skeleton class="h-32 rounded-xl" />{/each}</div>
  {/if}
</DashboardPage>
