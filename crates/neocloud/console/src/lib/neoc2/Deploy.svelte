<script lang="ts">
  import { IconFileZip, IconLoader2, IconRocket, IconX } from "@tabler/icons-svelte-runes";
  import { onDestroy, tick, untrack } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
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
  import { isRefusal } from "./AccessChange";
  import { ApiError, REVISION_HEADER, messageOf, type App, type PanelProps } from "./api";
  import {
    CREATE, EXAMPLE, MAIN, MANIFEST, isApp, nameProblem, packSource, readApps, readOutcome, readPackage, readSource, requestedApis,
    type Outcome, type Package, type Unconfirmed,
  } from "./deploy";
  import { when } from "./InspectTypes";
  import { REPLACE } from "./route.svelte";

  /** The live version that a replacement is for, as the operator has seen it. */
  type Base = { version: number; revision: string };
  const baseOf = (one: App | undefined): Base | undefined =>
    one?.revision && /^[0-9a-f]{32}$/.test(one.revision) ? { version: one.version, revision: one.revision } : undefined;

  /** Deploys a new app, or a new version of `app`, from one script or a `.tar.gz`. Nothing is sent before the operator submits. */
  let { app, api, can, oncomplete, unconfirmed = new SvelteSet() }: {
    /** The app that gets a new version. Without it, this makes a new one. */
    app?: App;
    api: PanelProps["api"];
    can: PanelProps["can"];
    oncomplete: (app: App) => Promise<void>;
    /** Kept by the shell, so that leaving this page and coming back does not skip the review. */
    unconfirmed?: SvelteSet<Unconfirmed>;
  } = $props();

  let newName = $state("");
  // A replacement starts empty: the example would take the place of the live version. Its source is on the page “Code”.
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
  let submitButton = $state<HTMLElement | null>(null);
  let looking = $state(false);
  let lookProblem = $state("");
  let found = $state.raw<Outcome & { of: Unconfirmed }>();

  /** Kept while the list of apps is polled, so that only what the operator has seen is replaced. It changes after a deployment, or when they ask for it. */
  let base = $state.raw(untrack(() => baseOf(app)));
  /** What the list said when `base` was taken. The list can be behind it. */
  let listed = $state(untrack(() => app?.revision));
  /** The server refused `base`, or an operator has seen that it is gone. */
  let isOutdated = $state(false);
  let rereading = $state(false);
  let rereadProblem = $state("");
  let note = $state("");

  let isAlive = true;
  /** Counts the choices of a file, so that a slow read never replaces a later one. */
  let choice = 0;
  onDestroy(() => (isAlive = false));

  const allowed = $derived(can(app ? REPLACE : CREATE));
  const name = $derived(app?.name ?? newName.trim());
  const busy = $derived(stage !== "idle");
  const version = $derived(base?.version ?? app?.version);
  const hasMoved = $derived(Boolean(app && base && (isOutdated || (app.revision && app.revision !== base.revision && app.revision !== listed))));

  // After a deployment, the revision of the new version comes with the next list.
  $effect(() => {
    if (base || busy) return;
    const first = baseOf(app);
    if (first) take(first);
  });

  const pending = $derived([...unconfirmed].find((sent) => (app ? sent.name === app.name : sent.isNew)));
  /** Only what was read for this very deployment counts as its review. */
  const outcome = $derived(found && found.of === pending ? found : undefined);
  const invalidName = $derived(app || !name ? undefined : nameProblem(name));
  const manifest = $derived(chosen?.preview.manifest);
  const mismatch = $derived(name && manifest?.app && manifest.app !== name ? `This archive is for the app “${manifest.app}”, not “${name}”.` : "");
  const requests = $derived(chosen ? manifest?.requests : requestedApis(code));
  const ready = $derived(Boolean(allowed && !pending && (!app || (base && !hasMoved)) && name && !invalidName && !reading && !fileProblem && !mismatch && (chosen || code.trim())));

  function edited() {
    failure = "";
    deployed = undefined;
    refreshProblem = "";
    note = "";
  }

  function take(next: Base) {
    base = next;
    listed = app?.revision;
    isOutdated = false;
    rereadProblem = "";
  }

  /** A 409 can also be about access. Only the list tells whether the app has changed. */
  async function compare(refused: Base) {
    let isSame = false;
    try {
      isSame = (await readApps(api)).find((other) => other.name === name)?.revision === refused.revision;
    } catch {
      // Then the operator has to read it.
    }
    if (base === refused) isOutdated = !isSame;
  }

  /** Goes on from what is live now, because the operator asked for it. */
  async function reread() {
    if (rereading) return;
    rereading = true;
    rereadProblem = "";
    try {
      const now = (await readApps(api)).find((other) => other.name === name);
      const next = baseOf(now);
      if (next) {
        edited();
        take(next);
        note = `This form now replaces version ${next.version}.`;
        // The button that had the focus is gone.
        await tick();
        submitButton?.focus();
      } else {
        rereadProblem = now ? "The server did not identify the live version, so it cannot be replaced safely from here." : `There is no app “${name}” on the server now. A new version cannot bring it back. To have it again, create a new project.`;
      }
    } catch (error) {
      rereadProblem = `What is live now could not be read. ${messageOf(error)}`;
    } finally {
      rereading = false;
    }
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
    // Before anything is awaited: this is what the operator saw when they submitted.
    const replaced = isNew ? undefined : base;
    edited();
    stage = "checking";
    let body: Blob;
    try {
      body = chosen?.archive ?? (await packSource(target, code));
      // Only to say so before the upload. The server has the last word, and refuses a name that is taken by then.
      if (isNew && (await readApps(api)).some((other) => other.name === target)) {
        throw new Error(`There is already an app “${target}”. Choose another name, or open that app to deploy a new version of it.`);
      }
    } catch (error) {
      failure = `Nothing was sent. ${messageOf(error)}`;
      stage = "idle";
      return;
    }
    if (!isAlive) return;

    stage = "deploying";
    // Kept from here on, so that the form knows of it also if this page is left before the answer.
    const sent: Unconfirmed = { name: target, isNew, before: replaced?.version };
    unconfirmed.add(sent);
    let answer: App;
    try {
      const headers: Record<string, string> = { "Content-Type": "application/gzip" };
      if (replaced) headers[REVISION_HEADER] = replaced.revision;
      const given = await api<unknown>(`/api/apps/${encodeURIComponent(target)}/${isNew ? "create" : "replace"}`, { method: "POST", headers, body });
      if (!isApp(given) || given.name !== target) throw new Error("The server's answer does not say what was deployed.");
      answer = given;
    } catch (error) {
      const isOpen = unconfirmed.delete(sent);
      if (isRefusal(error)) {
        failure = messageOf(error);
        if (replaced && error instanceof ApiError && error.status === 409 && isAlive) void compare(replaced);
      } else if (isOpen) {
        // The server finishes a deployment that has arrived, so this one can be live.
        const lost: Unconfirmed = { ...sent, problem: messageOf(error), isStoreFailure: error instanceof ApiError && error.status === 500 };
        unconfirmed.add(lost);
        if (isAlive) void look(lost);
      }
      stage = "idle";
      return;
    }
    unconfirmed.delete(sent);
    if (!isAlive) return;
    deployed = answer;
    // It is not live any more. The next deployment from here is for what the refreshed list has.
    base = undefined;
    try {
      await oncomplete(answer);
    } catch {
      refreshProblem = "The app is deployed, but this page could not be refreshed. Reload it to see the current state.";
    } finally {
      stage = "idle";
    }
  }

  /** Only reads, so it can be repeated. */
  async function look(sent: Unconfirmed) {
    if (looking) return;
    looking = true;
    lookProblem = "";
    found = undefined;
    try {
      found = { of: sent, ...(await readOutcome(api, sent.name)) };
    } catch (error) {
      lookProblem = `What the server has now could not be read. ${messageOf(error)}`;
    } finally {
      looking = false;
    }
  }

  async function accept() {
    if (!pending || !outcome || looking) return;
    if (app) {
      // The next one is for the version that was just reviewed, which the list of the page can be behind.
      const reviewed = baseOf(outcome.app);
      if (reviewed) take(reviewed);
      else isOutdated = true;
    }
    unconfirmed.delete(pending);
    found = undefined;
    // The button that had the focus is gone.
    await tick();
    submitButton?.focus();
  }
</script>

<Card.Root data-testid="deploy-panel">
  <Card.Header>
    <Card.Title>{app ? `Deploy a new version of ${app.name}` : "Deploy a new app"}</Card.Title>
    <Card.Description>{app ? `Replaces version ${version} once the new one has started.` : "Start from the example, paste a script, or upload an archive."}</Card.Description>
  </Card.Header>
  <Card.Content>
    {#if !allowed}
      <p data-testid="deploy-unavailable" role="status" class="text-sm text-muted-foreground">
        {app ? "This server cannot deploy a new version without the risk of undoing what someone else has changed. Update the server to deploy new versions here." : "This server cannot create an app without the risk of replacing one that has the same name. Update the server to create apps here."}
      </p>
    {:else}
      <form data-testid="deploy-form" onsubmit={submit} aria-busy={busy} class="grid grid-cols-1 gap-6">
        <fieldset disabled={busy || Boolean(pending)} class="grid min-w-0 grid-cols-1 gap-6">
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
                {#if app}The files and variables of version {version} are not carried over. Upload an archive to deploy more than one file.{/if}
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
              <li>Version {version} stays live if the new one does not start. Settings, secrets and stored data are kept.</li>
              <li>If {app.name} is changed, removed or recreated before this arrives, the server refuses it and nothing changes.</li>
              <li>If it requests access that has not been granted, the server refuses it and nothing changes.</li>
            {:else}
              <li>The first deployment grants the access that the app requests.</li>
              <li>The app goes live as soon as it has started.</li>
            {/if}
            <li>The startup code runs before the version is live. What it writes to the database stays, even if the deployment fails.</li>
          </ul>
        </section>

        <Failure error={failure} testid="deploy-failure" />
        {#if pending && !busy}
          <section data-testid="deploy-unconfirmed" aria-labelledby="deploy-unconfirmed-title" class="grid grid-cols-1 gap-3 rounded-md border border-amber-500/40 bg-amber-500/5 p-3 text-sm">
            <h3 id="deploy-unconfirmed-title" class="font-medium break-words">It is not confirmed whether {pending.name} was deployed</h3>
            <Failure error={pending.problem ?? "It was sent from this console, and no answer has arrived yet."} variant="inline" testid="deploy-unconfirmed-problem" />
            <p class="text-xs text-muted-foreground">
              The server finishes a deployment that has arrived, so look at what it has now before you send another one. That would run the startup code again, with everything that it writes.
            </p>
            <div role="status" class="grid grid-cols-1 gap-2 text-xs">
              {#if looking}
                <p data-testid="deploy-unconfirmed-reading">Reading the history, then the apps. The history waits for changes under way, which can take minutes.</p>
              {:else if outcome}
                <dl data-testid="deploy-unconfirmed-outcome" class="grid grid-cols-1 gap-2">
                  <div>
                    <dt class="text-muted-foreground">When it was sent</dt>
                    <dd data-testid="deploy-unconfirmed-before">{pending.before === undefined ? "The list of apps did not have this name." : `Version ${pending.before} was live.`}</dd>
                  </div>
                  <div>
                    <dt class="text-muted-foreground">Latest versions now</dt>
                    <dd data-testid="deploy-unconfirmed-history">
                      {#each outcome.versions.slice(0, 3) as version (version.version)}
                        <p>Version {version.version}{version.live ? " (live)" : ""}, deployed {when(version.deployed_at)}</p>
                      {:else}
                        None. The server has no history for this name.
                      {/each}
                    </dd>
                  </div>
                  <div>
                    <dt class="text-muted-foreground">In the list of apps now</dt>
                    <dd data-testid="deploy-unconfirmed-app">{outcome.app ? `Version ${outcome.app.version}, ${outcome.app.state}` : "No app has this name."}</dd>
                  </div>
                </dl>
                {#if pending.isStoreFailure}
                  <p data-testid="deploy-unconfirmed-store">The server had an internal error, so its database can have kept something else. Only a restart of the server shows that for certain.</p>
                {/if}
                <p>Someone else can have deployed in between. The startup code can have run even if no new version is here.</p>
              {/if}
            </div>
            <Failure error={lookProblem} variant="inline" testid="deploy-unconfirmed-read-problem" />
            <div class="flex flex-wrap gap-2">
              <Button data-testid="deploy-unconfirmed-check" variant="outline" size="sm" disabled={looking} onclick={() => look(pending)}>{looking ? "Checking…" : outcome || lookProblem ? "Check again" : "Check the server"}</Button>
              <Button data-testid="deploy-unconfirmed-accept" variant="outline" size="sm" disabled={looking || !outcome} onclick={accept} class="h-auto min-h-8 max-w-full whitespace-normal">I have reviewed this, allow another deployment</Button>
            </div>
          </section>
        {/if}
        {#if app && !pending && !busy && (hasMoved || !base)}
          <section data-testid="deploy-outdated" aria-labelledby="deploy-outdated-title" class="grid grid-cols-1 gap-3 rounded-md border border-amber-500/40 bg-amber-500/5 p-3 text-sm">
            <h3 id="deploy-outdated-title" class="font-medium break-words">{base ? `Version ${base.version} of ${app.name} may not be live any more` : `It is not known yet what is live of ${app.name}`}</h3>
            <p role="status" class="text-xs text-muted-foreground">
              {#if base}
                Someone may have deployed, rolled back, removed or recreated this app since you opened this form. What you entered is kept, and nothing is sent until you go on from what is live now.
              {:else}
                A new version can be deployed once the server has identified the one that it replaces.
              {/if}
            </p>
            <Failure error={rereadProblem} variant="inline" testid="deploy-outdated-problem" />
            <div><Button data-testid="deploy-outdated-reread" variant="outline" size="sm" disabled={rereading} onclick={reread} class="h-auto min-h-8 max-w-full whitespace-normal">{rereading ? "Reading…" : base ? "Use the version that is live now" : "Read what is live now"}</Button></div>
          </section>
        {/if}
        {#if deployed}
          <Notice testid="deploy-success">Version {deployed.version} of {deployed.name} is deployed and {deployed.state}.</Notice>
          <Failure error={refreshProblem} variant="inline" testid="deploy-refresh-problem" />
        {/if}

        <div class="flex flex-wrap items-center justify-end gap-3">
          <p data-testid="deploy-progress" role="status" class="text-xs text-muted-foreground">
            {#if stage === "deploying" && !deployed}Starting the app. This can take a few minutes, so keep this page open.{:else}{note}{/if}
          </p>
          <Button bind:ref={submitButton} data-testid="deploy-submit" type="submit" disabled={!ready || busy} class="max-w-full">
            {#if busy}<IconLoader2 class="animate-spin" aria-hidden="true" />{:else}<IconRocket aria-hidden="true" />{/if}
            {#if stage === "checking"}Checking…{:else if stage === "deploying"}Deploying…{:else if app}Deploy new version{:else}Deploy app{/if}
          </Button>
        </div>
      </form>
    {/if}
  </Card.Content>
</Card.Root>
