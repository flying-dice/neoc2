<script lang="ts">
  import {
    IconArrowLeft, IconCode, IconHistory, IconHome, IconLayoutGrid, IconLock, IconPackage, IconPlus, IconSend, IconTerminal2,
  } from "@tabler/icons-svelte-runes";
  import type { Component } from "svelte";
  import * as Sidebar from "$lib/components/ui/sidebar";
  import { Badge } from "$lib/components/ui/badge";
  import Logo from "$lib/components/molecules/Logo.svelte";
  import SidebarProject from "$lib/components/molecules/SidebarProject.svelte";
  import type { App, PanelProps } from "./api";
  import { CREATE } from "./deploy";
  import { type Route, type Section, newHref, projectHref, projectsHref, sectionGroups, sections } from "./route.svelte";

  /** The original AppSidebar for this server's pages. On a phone it is a sheet, and the project page has the sections itself. */
  let { route, app, can, version }: { route: Route; app?: App; can: PanelProps["can"]; version: string } = $props();

  const sidebar = Sidebar.useSidebar();
  const icons = {
    overview: IconHome, code: IconCode, deployments: IconHistory, releases: IconPackage, access: IconLock, logs: IconTerminal2, invoke: IconSend,
  } satisfies Record<Section, Component>;

  type Item = { testid: string; href: string; icon: Component; label: string; active: boolean };
  const groups = $derived.by<{ label: string; items: Item[] }[]>(() => {
    if (route.page === "project") {
      if (!app || sidebar.isMobile) return [];
      const shown = sections.filter((s) => s.id === "overview" || can(s.needs));
      return sectionGroups.map((label) => ({
        label,
        items: shown.filter((s) => s.group === label).map((s) => ({
          testid: `tab-${s.id}`, href: projectHref(app.name, s.id), icon: icons[s.id], label: s.title, active: route.view === s.id,
        })),
      })).filter((group) => group.items.length > 0);
    }
    const items: Item[] = [{ testid: "nav-projects", href: projectsHref, icon: IconLayoutGrid, label: "Projects", active: route.page === "projects" }];
    if (can(CREATE)) items.push({ testid: "nav-new", href: newHref, icon: IconPlus, label: "New project", active: route.page === "new" });
    return [{ label: "Console", items }];
  });

  // The sheet would otherwise stay open over the page that was asked for.
  $effect(() => {
    void route;
    sidebar.setOpenMobile(false);
  });
</script>

<Sidebar.Root data-testid="console-sidebar" collapsible="offcanvas" variant="inset">
  <Sidebar.Header>
    <Sidebar.Menu>
      <Sidebar.MenuItem>
        <Sidebar.MenuButton size="lg" class="data-[slot=sidebar-menu-button]:p-1.5!">
          {#snippet child({ props })}<a data-testid="nav-home" href={projectsHref} {...props}><Logo markClass="size-9" /></a>{/snippet}
        </Sidebar.MenuButton>
      </Sidebar.MenuItem>
    </Sidebar.Menu>
  </Sidebar.Header>
  <Sidebar.Content>
    <nav aria-label="Console">
      {#if route.page === "project"}
        <Sidebar.Group>
          <Sidebar.Menu>
            <Sidebar.MenuItem>
              <Sidebar.MenuButton>
                {#snippet child({ props })}<a data-testid="nav-all-projects" href={projectsHref} {...props}><IconArrowLeft />All projects</a>{/snippet}
              </Sidebar.MenuButton>
            </Sidebar.MenuItem>
          </Sidebar.Menu>
        </Sidebar.Group>
        {#if app}
          <Sidebar.Group class="pt-0"><SidebarProject name={app.name} revision="Version {app.version}" testid="nav-project" /></Sidebar.Group>
        {/if}
      {/if}
      {#each groups as group (group.label)}
        <Sidebar.Group>
          <Sidebar.GroupLabel>{group.label}</Sidebar.GroupLabel>
          <Sidebar.GroupContent>
            <Sidebar.Menu>
              {#each group.items as item (item.href)}
                <Sidebar.MenuItem>
                  <Sidebar.MenuButton isActive={item.active}>
                    {#snippet child({ props })}<a data-testid={item.testid} href={item.href} aria-current={item.active ? "page" : undefined} {...props}><item.icon />{item.label}</a>{/snippet}
                  </Sidebar.MenuButton>
                </Sidebar.MenuItem>
              {/each}
            </Sidebar.Menu>
          </Sidebar.GroupContent>
        </Sidebar.Group>
      {/each}
    </nav>
  </Sidebar.Content>
  {#if version}
    <Sidebar.Footer>
      <Badge data-testid="server-version" variant="outline" class="w-fit text-[10px] text-muted-foreground">NeoCloud {version}</Badge>
    </Sidebar.Footer>
  {/if}
</Sidebar.Root>
