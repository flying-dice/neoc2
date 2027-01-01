<script module lang="ts">
  import { defineMeta } from "@storybook/addon-svelte-csf";
  import { IconCode, IconHome, IconTerminal2 } from "@tabler/icons-svelte-runes";
  import AppShell from "./AppShell.svelte";
  import Logo from "../molecules/Logo.svelte";
  import NavGroup, { type NavItem } from "../molecules/NavGroup.svelte";
  import SidebarProject from "../molecules/SidebarProject.svelte";
  import StatusBadge from "../molecules/StatusBadge.svelte";
  import * as Breadcrumb from "$lib/components/ui/breadcrumb";
  import * as Sidebar from "$lib/components/ui/sidebar";
  import PageFrame from "./PageFrame.svelte";

  /** The console's frame: sidebar, header and the page. */
  const { Story } = defineMeta({ title: "Templates/AppShell", component: AppShell, parameters: { layout: "fullscreen" } });
  const items: NavItem[] = [
    { id: "overview", href: "#/p/notes", icon: IconHome, label: "Overview", active: false },
    { id: "code", href: "#/p/notes/code", icon: IconCode, label: "Code", active: false },
    { id: "logs", href: "#/p/notes/logs", icon: IconTerminal2, label: "Logs", active: true },
  ];
</script>

<Story name="A project page">
  {#snippet template()}
    <div style="min-height: 36rem; display: flex">
      <AppShell>
        {#snippet sidebar()}
          <Sidebar.Root collapsible="offcanvas" variant="inset">
            <Sidebar.Header><Logo markClass="size-9" /></Sidebar.Header>
            <Sidebar.Content>
              <Sidebar.Group><SidebarProject name="notes" revision="Version 3" /></Sidebar.Group>
              <NavGroup label="Project" {items} />
            </Sidebar.Content>
          </Sidebar.Root>
        {/snippet}
        {#snippet header()}
          <header class="flex h-(--header-height) shrink-0 items-center gap-2 border-b px-4">
            <Sidebar.Trigger data-testid="story-sidebar-toggle" class="-ml-1" />
            <Breadcrumb.Root>
              <Breadcrumb.List>
                <Breadcrumb.Item><Breadcrumb.Link data-testid="story-breadcrumb-app" href="#/p/notes">notes</Breadcrumb.Link></Breadcrumb.Item>
                <Breadcrumb.Separator />
                <Breadcrumb.Item><Breadcrumb.Page>Logs</Breadcrumb.Page></Breadcrumb.Item>
              </Breadcrumb.List>
            </Breadcrumb.Root>
            <StatusBadge tone="ok" class="ml-auto gap-1.5">Healthy</StatusBadge>
          </header>
        {/snippet}
        <PageFrame title="Logs" description="A page in the shell.">Content.</PageFrame>
      </AppShell>
    </div>
  {/snippet}
</Story>
