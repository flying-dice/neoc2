<script lang="ts">
  import { IconFileZip, IconLoader2, IconRocket, IconX } from "@tabler/icons-svelte-runes";
  import { onDestroy, untrack } from "svelte";
  import Failure from "$lib/components/atoms/Failure.svelte";
  import Notice from "$lib/components/atoms/Notice.svelte";
  import NameInput from "$lib/components/molecules/NameInput.svelte";
  import { Badge } from "$lib/components/ui/badge";
  import { Button } from "$lib/components/ui/button";
  import * as Card from "$lib/components/ui/card";
  import { Input } from "$lib/components/ui/input";
  import { Label } from "$lib/components/ui/label";
  import { Textarea } from "$lib/components/ui/textarea";
  import { bytes, plural } from "$lib/format";
  import type { App, PanelProps } from "./api";
  import { EXAMPLE, MAIN, MANIFEST, nameProblem, packSource, readPackage, readSource, requestedApis, type Package } from "./deploy";

  /** Deploys a new app, or a new version of `app`, from one script or a `.tar.gz`. Nothing is sent before the operator submits. */
  let { app, api, can, oncomplete }: {
    /** The app that gets a new version. Without it, this makes a new one. */
    app?: App;
    api: PanelProps["api"];
    can: PanelProps["can"];
    oncomplete: (app: App) => Promise<void>;
  } = $props();

  let newName = $state("");
  // The server never shows the files of a live version, so a replacement starts empty: the example would take its place.
  let code = $state(untrack(() => (app ? "" : EXAMPLE)));
  let chosen = $state.raw<Package>();
  let reading = $state(false);
  let loaded = $state("");
  let fileProblem = $state("");
  let stage = $state<"idle" | "checking" | "deploying">("idle");
  let failure = $state("");
  let deployed = $state.raw<App>();
  let refreshProblem = $state("");
  let picker = $state<HTMLInputElement | null>(null);

  let isAlive = true;
  /** Counts the choices of a file, so that a slow read never replaces a later one. */
  let choice = 0;
  onDestroy(() => (isAlive = false));

  const allowed = $derived(can("POST /api/apps/{app}/deployments"));
  const name = $derived(app?.name ?? newName.trim());
  const busy = $derived(stage !== "idle");
  const invalidName = $derived(app || !name ? undefined : nameProblem(name));
  const manifest = $derived(chosen?.preview.manifest);
  const mismatch = $derived(name && manifest?.app && manifest.app !== name ? `This archive is for the app “${manifest.app}”, not “${name}”.` : "");
  const requests = $derived(chosen ? manifest?.requests : requestedApis(code));
  const ready = $derived(Boolean(allowed && name && !invalidName && !reading && !fileProblem && !mismatch && (chosen || code.trim())));

  function edited() {
    failure = "";
    deployed = undefined;
    refreshProblem = "";
  }

  function clearFile() {
    choice++;
    chosen = undefined;
    reading = false;
    fileProblem = "";
    loaded = "";
    if (picker) picker.value = "";
    edited();
  }

  async function choose(event: Event & { currentTarget: HTMLInputElement }) {
    const file = event.currentTarget.files?.[0];
    // A browser clears the field when its dialog is cancelled.
    if (!file) return clearFile();
    const mine = ++choice;
    chosen = undefined;
    fileProblem = "";
    loaded = "";
    reading = true;
    edited();
    try {
      if (/\.luau$/i.test(file.name)) {
        const text = await readSource(file);
        if (mine !== choice) return;
        code = text;
        loaded = file.name;
        if (picker) picker.value = "";
      } else {
        const read = await readPackage(file);
        if (mine !== choice) return;
        chosen = read;
        if (!app && !newName.trim() && read.preview.manifest?.app) newName = read.preview.manifest.app;
      }
    } catch (error) {
      if (mine === choice) fileProblem = error instanceof Error ? error.message : "The file could not be read.";
    } finally {
      if (mine === choice) reading = false;
    }
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (!ready || busy) return;
    const target = name;
    const isNew = !app;
    edited();
    stage = "checking";
    let answer: App;
    try {
      const body = chosen?.archive ?? (await packSource(target, code));
      if (isNew) {
        // The same request would replace an app that is there.
        const { apps } = await api<{ apps: App[] }>("/api/apps");
        if (apps.some((other) => other.name === target)) throw new Error(`There is already an app “${target}”. Choose another name, or open that app to deploy a new version of it.`);
      }
      if (!isAlive) return;
      stage = "deploying";
      answer = await api<App>(`/api/apps/${encodeURIComponent(target)}/deployments`, { method: "POST", headers: { "Content-Type": "application/gzip" }, body });
    } catch (error) {
      failure = error instanceof Error ? error.message : "The deployment failed.";
      stage = "idle";
      return;
    }
    if (!isAlive) return;
    deployed = answer;
    try {
      await oncomplete(answer);
    } catch {
      refreshProblem = "The app is deployed, but this page could not be refreshed. Reload it to see the current state.";
    } finally {
      stage = "idle";
    }
  }
</script>

<Card.Root data-testid="deploy-panel">
  <Card.Header>
    <Card.Title>{app ? `Deploy a new version of ${app.name}` : "Deploy a new app"}</Card.Title>
    <Card.Description>{app ? `Replaces version ${app.version} once the new one has started.` : "Start from the example, paste a script, or upload an archive."}</Card.Description>
  </Card.Header>
  <Card.Content>
    {#if !allowed}
      <p data-testid="deploy-unavailable" role="status" class="text-sm text-muted-foreground">This server does not offer deployments.</p>
    {:else}
      <form data-testid="deploy-form" onsubmit={submit} aria-busy={busy} class="grid grid-cols-1 gap-6">
        <fieldset disabled={busy} class="grid min-w-0 grid-cols-1 gap-6">
          <legend class="sr-only">What to deploy</legend>
          <div class="grid grid-cols-1 gap-2">
            <Label for="deploy-name">App name</Label>
            {#if app}
              <Input id="deploy-name" data-testid="app-name" value={app.name} readonly aria-describedby="deploy-name-hint" class="bg-muted font-mono" />
              <p id="deploy-name-hint" class="text-xs text-muted-foreground">A new version keeps the name of its app.</p>
            {:else}
              <NameInput id="deploy-name" testid="app-name" bind:value={() => newName, (value) => { newName = value; edited(); }} placeholder="my-app" label="App name" />
              {#if invalidName}
                <Failure error={invalidName} variant="inline" testid="deploy-name-problem" />
              {:else}
                <p class="text-xs text-muted-foreground">The app answers at <code class="break-all">/apps/{name || "my-app"}/</code>.</p>
              {/if}
            {/if}
          </div>

          {#if chosen}
            <div data-testid="deploy-archive" class="flex items-start gap-3 rounded-md border p-3 text-sm">
              <IconFileZip class="mt-0.5 size-5 shrink-0 text-muted-foreground" aria-hidden="true" />
              <div class="grid min-w-0 flex-1 gap-1">
                <p class="font-medium break-all">{chosen.name}</p>
                <p class="text-xs text-muted-foreground">
                  {bytes(chosen.archive.size)}{chosen.preview.complete ? `, ${plural(chosen.preview.files, "file")}` : ""}{manifest?.version ? `, version ${manifest.version} in its manifest` : ""}
                </p>
                {#if !chosen.preview.complete}
                  <p class="text-xs text-amber-700 dark:text-amber-400">The contents could not be fully read here. The server checks the archive when you deploy it.</p>
                {:else if !manifest && !chosen.preview.hasMain}
                  <p class="text-xs text-amber-700 dark:text-amber-400">There is no {MAIN} or {MANIFEST} at the top of this archive. Pack the contents of the app's folder, not the folder itself.</p>
                {/if}
              </div>
              <Button data-testid="deploy-package-clear" variant="ghost" size="icon-sm" aria-label="Remove {chosen.name}" onclick={clearFile}><IconX /></Button>
            </div>
          {:else}
            <div class="grid grid-cols-1 gap-2">
              <div class="flex flex-wrap items-center justify-between gap-2">
                <Label for="deploy-code">Source of <code>{MAIN}</code></Label>
                {#if code !== EXAMPLE && !code.trim()}
                  <Button data-testid="deploy-example" variant="outline" size="xs" onclick={() => { code = EXAMPLE; loaded = ""; edited(); }}>Use the example</Button>
                {/if}
              </div>
              <Textarea id="deploy-code" data-testid="app-code" bind:value={() => code, (value) => { code = value ?? ""; edited(); }} rows={12} wrap="off" spellcheck="false" autocapitalize="off" autocomplete="off"
                aria-describedby="deploy-code-hint" class="field-sizing-fixed min-h-56 resize-y font-mono text-[13px] leading-relaxed whitespace-pre [tab-size:2] md:text-[13px]" />
              <p id="deploy-code-hint" class="text-xs text-muted-foreground">
                Deployed with a generated {MANIFEST} that requests each <code>@neocloud</code> module the script requires by name.
                {#if app}The files and variables of version {app.version} are not carried over. Upload an archive to deploy more than one file.{/if}
              </p>
            </div>
          {/if}

          <div class="grid grid-cols-1 gap-2">
            <Label for="deploy-package">{chosen ? "Choose another file" : "Or upload a file"}</Label>
            <Input bind:ref={picker} id="deploy-package" data-testid="app-package" type="file" accept=".tar.gz,.tgz,.gz,.luau" onchange={choose} aria-invalid={Boolean(fileProblem)} aria-describedby="deploy-package-hint" />
            <p id="deploy-package-hint" class="text-xs text-muted-foreground">A <code>.tar.gz</code> of the app's folder, up to 8 MiB. A <code>.luau</code> file opens in the editor and replaces the source there.</p>
            {#if reading}<p data-testid="deploy-reading" role="status" class="text-xs text-muted-foreground">Reading the file…</p>{/if}
            {#if loaded}<p data-testid="deploy-loaded" role="status" class="text-xs text-muted-foreground">Opened {loaded} in the editor.</p>{/if}
            {#if fileProblem}
              <div class="flex flex-wrap items-center gap-2">
                <Failure error={fileProblem} variant="inline" testid="deploy-package-problem" />
                <Button data-testid="deploy-package-dismiss" variant="outline" size="xs" onclick={clearFile}>Clear file</Button>
              </div>
            {/if}
            <Failure error={mismatch} variant="inline" testid="deploy-package-mismatch" />
          </div>
        </fieldset>

        <section data-testid="deploy-impact" aria-labelledby="deploy-impact-title" class="grid grid-cols-1 gap-3 rounded-md border bg-muted/40 p-3 text-sm">
          <h3 id="deploy-impact-title" class="font-medium">What this deployment does</h3>
          <div class="flex flex-wrap items-center gap-1.5">
            <span class="text-xs text-muted-foreground">Requested access:</span>
            {#if requests}
              {#each requests as request (request)}<Badge variant="outline" class="h-auto max-w-full font-mono text-[11px] break-all whitespace-normal">{request}</Badge>{:else}<span class="text-xs">none</span>{/each}
            {:else if chosen?.preview.complete}
              <span class="text-xs">legacy access, because the archive has no {MANIFEST}</span>
            {:else}
              <span class="text-xs">unknown until the server reads the archive</span>
            {/if}
          </div>
          <ul class="grid list-disc gap-1 pl-4 text-xs text-muted-foreground">
            {#if app}
              <li>Version {app.version} stays live if the new one does not start. Settings, secrets and stored data are kept.</li>
              <li>If it requests access that has not been granted, the server refuses it and nothing changes.</li>
            {:else}
              <li>The first deployment grants the access that the app requests.</li>
              <li>The app goes live as soon as it has started.</li>
            {/if}
            <li>The startup code runs before the version is live. What it writes to the database stays, even if the deployment fails.</li>
          </ul>
        </section>

        <Failure error={failure} testid="deploy-failure" />
        {#if deployed}
          <Notice testid="deploy-success">Version {deployed.version} of {deployed.name} is deployed and {deployed.state}.</Notice>
          <Failure error={refreshProblem} variant="inline" testid="deploy-refresh-problem" />
        {/if}

        <div class="flex flex-wrap items-center justify-end gap-3">
          <p data-testid="deploy-progress" role="status" class="text-xs text-muted-foreground">
            {#if stage === "deploying" && !deployed}Starting the app. This can take a few minutes, so keep this page open.{/if}
          </p>
          <Button data-testid="deploy-submit" type="submit" disabled={!ready || busy} class="max-w-full">
            {#if busy}<IconLoader2 class="animate-spin" aria-hidden="true" />{:else}<IconRocket aria-hidden="true" />{/if}
            {#if stage === "checking"}Checking…{:else if stage === "deploying"}Deploying…{:else if app}Deploy new version{:else}Deploy app{/if}
          </Button>
        </div>
      </form>
    {/if}
  </Card.Content>
</Card.Root>
