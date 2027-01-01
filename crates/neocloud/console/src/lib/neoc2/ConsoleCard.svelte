<script lang="ts">
  import { IconCode, IconHistory, IconPlayerPlay, IconTerminal2 } from "@tabler/icons-svelte-runes";
  import { Button } from "$lib/components/ui/button";
  import AppAvatar from "$lib/components/atoms/AppAvatar.svelte";
  import type { App, PanelProps } from "./api";
  import ConsoleState from "./ConsoleState.svelte";
  import { type Section, projectHref, sections } from "./route.svelte";

  /** The original ProjectCard with what this server lists of an app: its state, version and address, and shortcuts into it. */
  let { app, can }: { app: App; can: PanelProps["can"] } = $props();

  const icons = { code: IconCode, deployments: IconHistory, logs: IconTerminal2 };
  const isShortcut = (id: Section): id is keyof typeof icons => id in icons;
  const shortcuts = $derived(sections.flatMap((s) => (isShortcut(s.id) && can(s.needs) ? [{ id: s.id, title: s.title, icon: icons[s.id] }] : [])));
</script>

<article data-testid="project-card-{app.name}" data-state={app.state} class="group relative flex flex-col gap-4 rounded-xl border bg-card p-4 transition duration-200 focus-within:border-primary/50 hover:-translate-y-0.5 hover:border-primary/50 hover:shadow-xl hover:shadow-primary/10">
  <div class="flex items-start gap-3">
    <AppAvatar name={app.name} size="lg" testid="project-card-{app.name}-avatar" />
    <div class="min-w-0 flex-1">
      <h3 class="truncate leading-tight font-semibold">
        <a data-testid="project-{app.name}" href={projectHref(app.name)} title={app.name} class="after:absolute after:inset-0 after:content-['']">{app.name}</a>
      </h3>
      <p class="truncate text-xs text-muted-foreground">Version {app.version} · <span class="font-mono">{app.path}</span></p>
    </div>
    <ConsoleState state={app.state} testid="project-card-{app.name}-state" />
  </div>
  <div class="relative z-10 flex flex-wrap items-center gap-1 border-t pt-3 text-xs">
    {#each shortcuts as shortcut (shortcut.id)}
      <Button data-testid="project-card-{app.name}-{shortcut.id}" size="sm" variant="ghost" class="h-7 px-2" href={projectHref(app.name, shortcut.id)}>
        <shortcut.icon /> {shortcut.title}
      </Button>
    {/each}
    <Button data-testid="project-card-{app.name}-launch" size="sm" variant="ghost" class="ml-auto h-7 px-2 text-primary" href={app.path} target="_blank" rel="noopener noreferrer" aria-label="Open {app.name} in a new tab">
      <IconPlayerPlay /> Open
    </Button>
  </div>
</article>
