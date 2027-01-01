<script lang="ts">
  import EmptyPanel from "$lib/components/molecules/EmptyPanel.svelte";
  import PageFrame from "$lib/components/templates/PageFrame.svelte";
  import type { PanelProps } from "./api";
  import CodePanel from "./CodePanel.svelte";
  import HistoryPanel from "./HistoryPanel.svelte";
  import { OPERATIONS, type Section } from "./InspectTypes";
  import InvokePanel from "./InvokePanel.svelte";
  import LogsPanel from "./LogsPanel.svelte";
  import OverviewPanel from "./OverviewPanel.svelte";

  /** The screens that look at one app, and roll it back. Each is shown only if the server has what it needs. */
  let { app, api, can, refresh, section }: PanelProps & { section: Section } = $props();

  const panels = {
    overview: { title: "Overview", Panel: OverviewPanel, needs: undefined },
    code: { title: "Code", Panel: CodePanel, needs: [OPERATIONS.deployment] },
    deployments: { title: "Deployments", Panel: HistoryPanel, needs: [OPERATIONS.deployments] },
    logs: { title: "Logs", Panel: LogsPanel, needs: [OPERATIONS.logs] },
    // Either is enough: the panel offers only what the server has.
    invoke: { title: "Test request", Panel: InvokePanel, needs: [OPERATIONS.invoke, OPERATIONS.invokeIsolated] },
  };
  const shown = $derived(panels[section]);
</script>

{#if shown.needs && !shown.needs.some((operation) => can(operation))}
  <PageFrame testid="{section}-page" title={shown.title}>
    <EmptyPanel testid="{section}-unsupported" message="This server does not offer this operation." />
  </PageFrame>
{:else}
  <!-- Another app or version starts afresh, so that nothing of the one before stays on the screen. -->
  {#key `${app.name}/${app.version}`}
    <shown.Panel {app} {api} {can} {refresh} />
  {/key}
{/if}
