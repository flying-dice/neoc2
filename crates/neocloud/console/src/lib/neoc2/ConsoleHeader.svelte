<script lang="ts">
  import { IconLogout } from "@tabler/icons-svelte-runes";
  import * as Breadcrumb from "$lib/components/ui/breadcrumb";
  import { Button } from "$lib/components/ui/button";
  import { Separator } from "$lib/components/ui/separator";
  import * as Sidebar from "$lib/components/ui/sidebar";
  import StatusBadge from "$lib/components/molecules/StatusBadge.svelte";
  import SettingsDialog from "$lib/components/organisms/SettingsDialog.svelte";
  import { resetSettings, settings, updateSettings } from "$lib/data/settings.svelte";
  import type { Health } from "./api";
  import { type Route, projectHref, projectsHref, titleOf } from "./route.svelte";

  /** The original SiteHeader with the health of this server in place of a cluster's, and the way out. */
  let { route, health, problem, checks, ondisconnect }: {
    route: Route;
    /** undefined while the server is asked. */
    health?: Health;
    /** Why the server did not say how it is. */
    problem: string | null;
    /** Whether the server can say how it is. */
    checks: boolean;
    ondisconnect: () => void;
  } = $props();

  const status = $derived.by(() => {
    if (problem) return { tone: "danger", text: "Unreachable", title: problem } as const;
    if (!health) return { tone: "idle", text: "Checking…", title: "Asking the server how it is" } as const;
    if (health.status === "ok") return { tone: "ok", text: "Healthy", title: "The server and its database answer" } as const;
    return { tone: "warn", text: health.database === "failed" ? "Database down" : health.status, title: `The server is ${health.status}` } as const;
  });
</script>

<header data-testid="site-header" class="flex h-(--header-height) shrink-0 items-center gap-2 border-b">
  <div class="flex w-full min-w-0 items-center gap-1 px-4 lg:gap-2 lg:px-6">
    <Sidebar.Trigger data-testid="sidebar-toggle" class="-ml-1" />
    <Separator orientation="vertical" class="mx-2 data-[orientation=vertical]:h-4" />
    <Breadcrumb.Root data-testid="breadcrumb" class="min-w-0">
      <Breadcrumb.List class="flex-nowrap">
        {#if route.page === "projects"}
          <Breadcrumb.Item><Breadcrumb.Page>Projects</Breadcrumb.Page></Breadcrumb.Item>
        {:else}
          <Breadcrumb.Item class="hidden sm:inline-flex"><Breadcrumb.Link data-testid="breadcrumb-projects" href={projectsHref}>Projects</Breadcrumb.Link></Breadcrumb.Item>
          <Breadcrumb.Separator class="hidden sm:block" />
          {#if route.page === "new"}
            <Breadcrumb.Item><Breadcrumb.Page>New project</Breadcrumb.Page></Breadcrumb.Item>
          {:else if route.view === "overview"}
            <Breadcrumb.Item class="min-w-0"><Breadcrumb.Page class="truncate">{route.app}</Breadcrumb.Page></Breadcrumb.Item>
          {:else}
            <Breadcrumb.Item class="min-w-0"><Breadcrumb.Link data-testid="breadcrumb-app" class="truncate" href={projectHref(route.app)}>{route.app}</Breadcrumb.Link></Breadcrumb.Item>
            <Breadcrumb.Separator class="hidden md:block" />
            <Breadcrumb.Item class="hidden md:inline-flex"><Breadcrumb.Page class="whitespace-nowrap">{titleOf(route.view)}</Breadcrumb.Page></Breadcrumb.Item>
          {/if}
        {/if}
      </Breadcrumb.List>
    </Breadcrumb.Root>
    <div class="ml-auto flex shrink-0 items-center gap-1 sm:gap-2">
      {#if checks}
        <div role="status" title={status.title}><StatusBadge testid="server-health" tone={status.tone} class="gap-1.5">{status.text}</StatusBadge></div>
      {/if}
      <SettingsDialog {settings} onchange={updateSettings} onreset={resetSettings} />
      <Button data-testid="disconnect" variant="ghost" size="sm" aria-label="Disconnect" title="Disconnect and forget the token" onclick={ondisconnect}>
        <IconLogout /><span class="hidden sm:inline">Disconnect</span>
      </Button>
    </div>
  </div>
</header>
