<script module lang="ts">
  /** As `GET /api/capabilities` names it. */
  export const CODE_OPERATION = "GET /api/apps/{app}/deployments/{version}/code";
</script>

<script lang="ts">
  import { IconCode } from "@tabler/icons-svelte-runes";
  import { onDestroy } from "svelte";
  import Empty from "$lib/components/atoms/Empty.svelte";
  import Failure from "$lib/components/atoms/Failure.svelte";
  import Surface from "$lib/components/atoms/Surface.svelte";
  import { Button } from "$lib/components/ui/button";
  import { Label } from "$lib/components/ui/label";
  import { Skeleton } from "$lib/components/ui/skeleton";
  import type { PanelProps } from "./api";
  import { Loader } from "./InspectLoader.svelte";
  import { pathOf } from "./InspectTypes";

  type SourceFile = { path: string; source: string };

  /** The scripts of one version, read only when asked for and kept only while this is shown. Mount it anew for another version. */
  let { app, version, entry, api }: { app: string; version: number; /** Shown first, if it is there. */ entry?: string; api: PanelProps["api"] } = $props();

  const code = new Loader<SourceFile[]>();
  let chosen = $state<string>();
  const file = $derived(code.data?.find((f) => f.path === chosen) ?? code.data?.find((f) => f.path === entry) ?? code.data?.[0]);

  const isFile = (value: unknown): value is SourceFile => {
    const candidate = value as SourceFile | null;
    return typeof candidate === "object" && candidate !== null && typeof candidate.path === "string" && typeof candidate.source === "string";
  };

  const view = () => void code.load(async (signal) => {
    const answer = await api<{ files?: unknown } | undefined>(`${pathOf(app)}/deployments/${version}/code`, { signal });
    if (!Array.isArray(answer?.files) || !answer.files.every(isFile)) throw new Error("The server sent source code that this console can't read.");
    return answer.files;
  });
  onDestroy(() => code.stop());
</script>

<Surface testid="code-viewer">
  <div class="flex flex-wrap items-center justify-between gap-3 border-b px-4 py-3">
    <div class="min-w-0">
      <h3 class="font-medium">Source of version {version}</h3>
      <p class="text-sm text-muted-foreground">The <code>.luau</code> and <code>.lua</code> files as they were deployed, read from the server when you ask for them.</p>
    </div>
    <Button data-testid="code-view" variant="outline" size="sm" disabled={code.pending} onclick={view}>
      <IconCode />{code.pending ? "Loading…" : code.data ? "Reload source" : code.error ? "Try again" : "View source"}
    </Button>
  </div>
  {#if code.error}<div class="p-4"><Failure error={code.error} testid="code-source-error" /></div>{/if}
  {#if file}
    <div class="flex flex-wrap items-center gap-2 border-b px-4 py-2">
      <Label for="code-path">File</Label>
      <select id="code-path" data-testid="code-path" value={file.path} onchange={(event) => (chosen = event.currentTarget.value)} class="h-8 max-w-full min-w-0 rounded-md border bg-background px-2 font-mono text-xs">
        {#each code.data ?? [] as choice (choice.path)}<option value={choice.path}>{choice.path}</option>{/each}
      </select>
    </div>
    {#if file.source}
      <!-- The source is always text, never markup. It can be scrolled with the keyboard, so it takes the focus. -->
      {#key file.path}
        <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
        <pre data-testid="code-source" data-path={file.path} role="region" aria-label="Source of {file.path}" tabindex="0" class="max-h-[36rem] overflow-auto p-4 font-mono text-xs leading-5 focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring">{file.source}</pre>
      {/key}
    {:else}
      <Empty testid="code-source-blank">This file is empty.</Empty>
    {/if}
  {:else if code.data}
    <Empty testid="code-source-empty">This version has no .luau or .lua files.</Empty>
  {:else if code.pending}
    <div role="status" class="p-4"><span class="sr-only">Loading the source…</span><Skeleton data-testid="code-source-loading" class="h-48" /></div>
  {/if}
</Surface>
