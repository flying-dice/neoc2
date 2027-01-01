<script lang="ts">
  import { IconRocket } from "@tabler/icons-svelte-runes";
  import type { SvelteSet } from "svelte/reactivity";
  import { Button } from "$lib/components/ui/button";
  import * as Sidebar from "$lib/components/ui/sidebar";
  import AppAvatar from "$lib/components/atoms/AppAvatar.svelte";
  import Notice from "$lib/components/atoms/Notice.svelte";
  import EmptyPanel from "$lib/components/molecules/EmptyPanel.svelte";
  import { cn } from "$lib/utils";
  import { type App, GUARDED, type PanelProps } from "./api";
  import Access from "./Access.svelte";
  import ConsoleRemove from "./ConsoleRemove.svelte";
  import ConsoleState from "./ConsoleState.svelte";
  import type { Unconfirmed } from "./deploy";
  import Deploy from "./Deploy.svelte";
  import Inspect from "./Inspect.svelte";
  import Releases from "./Releases.svelte";
  import { type ProjectView, REPLACE, projectHref, sections, titleOf } from "./route.svelte";

  /** One project: what it is, what can be done to it, and the panel for `view`. */
  let { app, view, notice, api, can, refresh, unconfirmed, oncomplete, onremoved }: PanelProps & {
    view: ProjectView;
    notice?: string;
    unconfirmed: SvelteSet<Unconfirmed>;
    oncomplete: (app: App) => Promise<void>;
    onremoved: (name: string) => void;
  } = $props();

  const sidebar = Sidebar.useSidebar();
  const shown = $derived(sections.filter((s) => s.id === "overview" || can(s.needs)));
  const isOffered = $derived(view === "deploy" ? can(REPLACE) : shown.some((s) => s.id === view));
  const panel = $derived({ app, api, can, refresh });

  /** The open section can be beyond the edge of a phone. */
  const reveal = (isActive: boolean) => (link: HTMLElement) => {
    if (isActive) link.scrollIntoView({ block: "nearest", inline: "center" });
  };
</script>

<svelte:head><title>{app.name} · {titleOf(view)} · NeoCloud</title></svelte:head>

<div data-testid="project-page" class="flex flex-1 flex-col">
  <div data-testid="project-header" class="flex flex-wrap items-center gap-3 border-b px-4 py-4 lg:px-6">
    <AppAvatar name={app.name} size="lg" testid="project-avatar" />
    <div class="min-w-0 flex-1 basis-48">
      <h1 class="flex min-w-0 items-center gap-2 text-lg font-semibold tracking-tight">
        <span data-testid="project-name" class="truncate" title={app.name}>{app.name}</span>
        <ConsoleState state={app.state} testid="project-state" />
      </h1>
      <p class="truncate text-xs text-muted-foreground"><span data-testid="project-version">Version {app.version}</span> · <span class="font-mono">{app.path}</span></p>
    </div>
    <div class="flex flex-wrap items-center gap-2">
      {#if can(REPLACE)}
        <Button data-testid="deploy-project" size="sm" href={projectHref(app.name, "deploy")} aria-current={view === "deploy" ? "page" : undefined}><IconRocket />Deploy</Button>
      {/if}
      {#if can(GUARDED.remove)}<ConsoleRemove {app} {api} {refresh} {onremoved} />{/if}
    </div>
  </div>

  {#if sidebar.isMobile}
    <nav aria-label="Sections of {app.name}" class="flex gap-1 overflow-x-auto border-b px-4 py-2">
      {#each shown as section (section.id)}
        {@const isActive = section.id === view}
        <a data-testid="tab-{section.id}" href={projectHref(app.name, section.id)} aria-current={isActive ? "page" : undefined} {@attach reveal(isActive)}
          class={cn("shrink-0 rounded-md px-3 py-1.5 text-sm whitespace-nowrap text-muted-foreground outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring", isActive && "bg-muted font-medium text-foreground")}>{section.title}</a>
      {/each}
    </nav>
  {/if}

  {#if notice}<div class="px-4 pt-4 lg:px-6"><Notice testid="project-notice">{notice}</Notice></div>{/if}

  {#if !isOffered}
    <div class="px-4 py-4 lg:px-6"><EmptyPanel testid="section-unsupported" message={view === "deploy" ? "This server cannot deploy a new version without the risk of undoing what someone else has changed. Update the server to deploy new versions here." : `This server does not offer “${titleOf(view)}”.`} /></div>
  {:else if view === "deploy"}
    <div class="px-4 py-4 lg:px-6"><Deploy {app} {api} {can} {unconfirmed} {oncomplete} /></div>
  {:else}
    <!-- Nothing that was typed or read for one version is left when another one is live. -->
    {#key `${view}/${app.version}`}
      {#if view === "access"}
        <Access {...panel} />
      {:else if view === "releases"}
        <Releases {...panel} />
      {:else}
        <Inspect {...panel} section={view} />
      {/if}
    {/key}
  {/if}
</div>
