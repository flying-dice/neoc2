<script lang="ts">
  import { IconFile, IconRefresh } from "@tabler/icons-svelte-runes";
  import { onMount, untrack } from "svelte";
  import Empty from "$lib/components/atoms/Empty.svelte";
  import Failure from "$lib/components/atoms/Failure.svelte";
  import Surface from "$lib/components/atoms/Surface.svelte";
  import StatusBadge from "$lib/components/molecules/StatusBadge.svelte";
  import PageFrame from "$lib/components/templates/PageFrame.svelte";
  import { Badge } from "$lib/components/ui/badge";
  import { Button } from "$lib/components/ui/button";
  import { Label } from "$lib/components/ui/label";
  import { Skeleton } from "$lib/components/ui/skeleton";
  import * as Table from "$lib/components/ui/table";
  import { plural } from "$lib/format";
  import { revisionOf, type PanelProps } from "./api";
  import CodeViewer, { CODE_OPERATION } from "./CodeViewer.svelte";
  import InspectFacts from "./InspectFacts.svelte";
  import { Loader } from "./InspectLoader.svelte";
  import { OPERATIONS, pathOf, size, type Deployment, type DeploymentDetail } from "./InspectTypes";

  /** What is in each version. A server that gives no source code gets a note that says so, and no viewer. */
  let { app, api, can }: PanelProps = $props();

  const base = untrack(() => pathOf(app.name));
  let selected = $state(untrack(() => app.version));
  const versions = new Loader<{ deployments: Deployment[] }>();
  const detail = new Loader<DeploymentDetail>();
  // The live version can be looked at before the list is there, and also without it.
  const choices = $derived(versions.data?.deployments ?? [{ version: app.version, live: true }]);

  const loadDetail = (clear: boolean) => void detail.load((signal) => api<DeploymentDetail>(`${base}/deployments/${selected}`, { signal }), clear);
  async function loadVersions(clear: boolean) {
    await versions.load((signal) => api<{ deployments: Deployment[] }>(`${base}/deployments`, { signal }), clear);
    // A project that was made again can lack the version that was selected.
    if (!versions.data || selected === app.version || versions.data.deployments.some((choice) => choice.version === selected)) return;
    selected = app.version;
    loadDetail(true);
  }
  function load(clear = false) {
    if (can(OPERATIONS.deployments)) void loadVersions(clear);
    loadDetail(clear);
  }
  onMount(() => () => {
    versions.stop();
    detail.stop();
  });
  /** Each poll brings another `app` object. This only changes when the revision does. */
  const revision = $derived(revisionOf(app));
  // The same name and version can be another project by now, so nothing that was read before stays.
  $effect(() => {
    void revision;
    untrack(() => load(true));
  });
</script>

<PageFrame testid="code-page" title="Code" description="The files of each version, as they were deployed." error={detail.error}>
  {#snippet actions()}
    <div class="flex items-center gap-2">
      <Label for="code-version">Version</Label>
      <select id="code-version" data-testid="code-version" bind:value={selected} onchange={() => loadDetail(true)} class="h-8 rounded-md border bg-background px-2 text-sm">
        {#each choices as choice (choice.version)}<option value={choice.version}>{choice.version}{choice.live ? " (live)" : ""}</option>{/each}
      </select>
    </div>
    <Button data-testid="refresh-code" variant="outline" size="sm" disabled={detail.pending || versions.pending} onclick={() => load()}><IconRefresh /> Refresh</Button>
  {/snippet}
  <Failure error={versions.error && `Other versions could not be listed: ${versions.error}`} testid="code-versions-error" />
  {#if !can(CODE_OPERATION)}
    <p data-testid="code-contents-note" class="rounded-md border bg-muted/40 px-3 py-2 text-sm text-muted-foreground">
      The server lists files and sizes only, and has no operation that returns source code. Read the source in your repository, or in the archive that was deployed.
    </p>
  {/if}
  {#if detail.data}
    {@const shown = detail.data}
    <Surface testid="code-detail" class="p-4">
      <h3 data-testid="code-detail-version" data-live={shown.live} class="mb-3 flex items-center gap-2 font-medium">
        Version {shown.version}{#if shown.live}<StatusBadge testid="code-detail-live" class="gap-1" tone="ok">live</StatusBadge>{/if}
      </h3>
      <InspectFacts detail={shown} testid="code-facts" />
    </Surface>
    <Surface testid="code-files">
      {#if shown.files.length === 0}
        <Empty testid="code-files-empty">This version has no files.</Empty>
      {:else}
        <Table.Root>
          <Table.Header><Table.Row><Table.Head>{plural(shown.files.length, "file")}</Table.Head><Table.Head class="text-right">Size</Table.Head></Table.Row></Table.Header>
          <Table.Body>
            {#each shown.files as file (file.path)}
              <Table.Row data-testid="code-file" data-path={file.path} data-bytes={file.bytes}>
                <Table.Cell class="font-mono text-xs break-all whitespace-normal">
                  <span class="flex items-center gap-2">
                    <IconFile class="size-4 shrink-0 text-muted-foreground" />{file.path}
                    {#if file.path === shown.entry}<Badge data-testid="code-file-entry" variant="outline" class="text-[10px]">entry</Badge>{/if}
                  </span>
                </Table.Cell>
                <Table.Cell class="text-right text-muted-foreground" title="{file.bytes} bytes">{size(file.bytes)}</Table.Cell>
              </Table.Row>
            {/each}
          </Table.Body>
        </Table.Root>
      {/if}
    </Surface>
  {:else if detail.pending}
    <Skeleton data-testid="code-loading" class="h-64" />
  {/if}
  {#if can(CODE_OPERATION)}
    <!-- Another version or revision starts afresh, which drops the source of the one before and stops its request. It is only read again when asked for. -->
    {#key `${selected}/${revision}`}<CodeViewer app={app.name} version={selected} entry={detail.data?.entry} {api} />{/key}
  {/if}
</PageFrame>
