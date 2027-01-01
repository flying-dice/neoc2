<script module lang="ts">
  /** Why a change was not made as reviewed. Another version mounts the panel anew while the shell refreshes, and the message has to outlive that. */
  let carried: { app: string; text: string } | undefined;
</script>

<script lang="ts">
  import { IconDeviceFloppy, IconPlus, IconRefresh, IconReplace, IconTrash, IconX } from "@tabler/icons-svelte-runes";
  import { onMount, tick } from "svelte";
  import Failure from "$lib/components/atoms/Failure.svelte";
  import CheckField from "$lib/components/molecules/CheckField.svelte";
  import GrantRequestedNotice from "$lib/components/organisms/GrantRequestedNotice.svelte";
  import CardGrid from "$lib/components/templates/CardGrid.svelte";
  import PageFrame from "$lib/components/templates/PageFrame.svelte";
  import { Badge } from "$lib/components/ui/badge";
  import { Button } from "$lib/components/ui/button";
  import * as Card from "$lib/components/ui/card";
  import * as Dialog from "$lib/components/ui/dialog";
  import { Input } from "$lib/components/ui/input";
  import { Label } from "$lib/components/ui/label";
  import { Skeleton } from "$lib/components/ui/skeleton";
  import { Textarea } from "$lib/components/ui/textarea";
  import { slug } from "$lib/testid";
  import { GUARDED, REVISION_HEADER, isStale, messageOf, revisionOf, type PanelProps } from "./api";
  import {
    ENV, MOST_VALUES, capabilitiesOf, changeOf, countAfter, isRefusal, problemOf, unmetAfter,
    type Access, type Kind, type Staged,
  } from "./AccessChange";

  /** What one app may use: its grants, settings and secrets. Changes are collected here, reviewed in a dialog and sent together. */
  let { app, api, can, refresh }: PanelProps = $props();

  // The panel stays with the app that it was opened for, whatever the shell selects while a request is under way.
  // svelte-ignore state_referenced_locally
  const name = app.name;
  const path = `/api/apps/${encodeURIComponent(name)}`;
  const canRead = $derived(can("GET /api/apps/{app}/access"));
  const canChange = $derived(can(GUARDED.access));

  /** What the operator sees, with the revision that it was read from. A change is for that one, whatever is live by then. */
  let access = $state.raw<Access>();
  let wanted = $state<Record<string, boolean>>({});
  let staged = $state<Staged[]>([]);
  /** Names of secrets that were sent and refused. Their values have left the page, so nothing is saved until each is entered again or dropped. */
  let missing = $state<string[]>([]);
  let phase = $state<"idle" | "loading" | "checking" | "saving">("idle");
  let failure = $state<string>();
  let notice = $state<string>();
  /** A change was sent and its outcome is unknown, so nothing else is until the operator has looked. */
  let uncertain = $state(false);
  let asking = $state(false);

  let newName = $state("");
  let newKind = $state<Kind>("secret");
  let newValue = $state("");
  let storesEmpty = $state(false);
  let valueField = $state<HTMLElement | null>(null);

  let isOpen = true;

  const revision = $derived(revisionOf(access));
  const settings = $derived(access?.settings ?? {});
  const names = $derived(Object.keys(settings).sort());
  const busy = $derived(phase !== "idle");
  const locked = $derived(busy || uncertain || !canChange || !revision);
  const change = $derived(access ? changeOf(access, wanted, staged) : {});
  const isChanged = $derived(Object.keys(change).length > 0);
  const stopsFor = $derived(access ? unmetAfter(access, change) : []);
  const readsValues = $derived(access ? access.requested.includes(ENV) : false);
  const count = $derived(countAfter(settings, staged));
  const inputProblem = $derived(newName ? problemOf(newName, newKind, newValue, settings) : undefined);
  const canAdd = $derived(!locked && newName !== "" && !inputProblem && (newValue !== "" || storesEmpty));
  /** Typed and not added, so a save would leave it out. */
  const hasInput = $derived(newName !== "" || newValue !== "");
  const removed = $derived(staged.filter((s) => s.action === "remove"));
  const set = $derived(staged.filter((s) => s.action !== "remove"));

  function discard() {
    wanted = {};
    staged = [];
    missing = [];
    clearInput();
  }

  function clearInput() {
    newName = "";
    newValue = "";
    storesEmpty = false;
  }

  /** Waits on the server for changes under way. */
  const look = () => api<Access>(`${path}/access`);

  async function load() {
    if (busy || !canRead) return;
    phase = "loading";
    failure = notice = undefined;
    try {
      const now = await look();
      if (!isOpen) return;
      // What was typed for one revision is never sent to another.
      if (access && access.revision !== now.revision) {
        if (isChanged || hasInput || missing.length > 0) failure = "The app has changed since you reviewed it, so your unsaved changes were discarded. Review its access again.";
        discard();
      }
      access = now;
      uncertain = false;
    } catch (error) {
      if (isOpen) failure = `The access could not be loaded. ${messageOf(error)}`;
    } finally {
      phase = "idle";
    }
  }

  /** Begins another review, because the app is not what was reviewed. Everything that was typed for it goes. `now` is what the server has, if that was read. */
  async function startOver(text: string, now?: Access) {
    discard();
    failure = text;
    if (now) access = now;
    else uncertain = true;
    // If another version is live, this usually ends the panel, and the next one shows the text.
    carried = { app: name, text };
    await refresh().catch(() => {});
    await tick();
    if (!isOpen) return;
    carried = undefined;
    if (now) return;
    try {
      const latest = await look();
      if (!isOpen) return;
      access = latest;
      uncertain = false;
    } catch (error) {
      if (isOpen) failure = `${text} What is live now could not be read, so reload the access first. ${messageOf(error)}`;
    }
  }

  onMount(() => {
    const told = carried?.app === name ? carried.text : undefined;
    carried = undefined;
    void load().then(() => { if (isOpen) failure ??= told; });
    return () => {
      isOpen = false;
      discard();
    };
  });

  function toggle(capability: string, on: boolean) {
    notice = undefined;
    if (on === access?.granted.includes(capability)) delete wanted[capability];
    else wanted[capability] = on;
  }

  function stage(entry: Staged) {
    notice = undefined;
    unstage(entry.name);
    staged = [...staged, entry];
  }

  function unstage(name: string) {
    staged = staged.filter((s) => s.name !== name);
    missing = missing.filter((other) => other !== name);
  }

  function add(event: SubmitEvent) {
    event.preventDefault();
    if (!canAdd) return;
    stage({ name: newName, action: newKind, value: newValue });
    clearInput();
  }

  async function replace(name: string, kind: Kind = settings[name] ?? "secret") {
    newName = name;
    newKind = kind;
    newValue = "";
    storesEmpty = false;
    await tick();
    valueField?.focus();
  }

  async function save() {
    // Before anything is awaited: this is what the operator has reviewed, and no later read takes its place.
    const reviewed = revision;
    if (locked || !reviewed || !isChanged || missing.length > 0) return;
    asking = false;
    failure = notice = undefined;
    phase = "checking";
    try {
      const now = await look();
      // Closed in the meantime, and nothing was sent.
      if (!isOpen) return;
      // Only so that no value leaves this page for nothing. The server has the last word, and refuses a change for another revision.
      if (now.revision !== reviewed) {
        await startOver("Nothing was sent: the app has changed since you reviewed it, so your changes were discarded. Review its access again.", now);
        return;
      }
    } catch (error) {
      if (isOpen) failure = `Nothing was sent, because the access could not be checked first. ${messageOf(error)}`;
      return;
    } finally {
      if (phase === "checking") phase = "idle";
    }

    phase = "saving";
    const secrets = staged.filter((s) => s.action === "secret").map((s) => s.name);
    try {
      const sending = api<Access>(`${path}/guarded/access`, { method: "POST", body: JSON.stringify(change), headers: { "Content-Type": "application/json", [REVISION_HEADER]: reviewed } });
      // The request has them now, and the page keeps none, whatever comes of it.
      staged = staged.filter((s) => s.action !== "secret");
      const after = await sending;
      if (!isOpen) return;
      discard();
      access = after;
      if (after.state === "failed") {
        failure = `The change is saved, but the app has stopped. ${after.problem ?? ""} Correct the access here, which starts the app again.`;
      } else if (after.pending || after.problem) {
        failure = `The change is saved, but not in effect yet. ${after.problem ?? "The app still runs with its earlier access."}`;
      } else {
        notice = `Access saved. Version ${after.version} is ${after.state} with it.`;
      }
      await refresh().catch(() => {});
    } catch (error) {
      if (!isOpen) return;
      if (isStale(error)) {
        await startOver("Nothing has changed: the app is not what you reviewed any more, so the server refused this and your changes were discarded. Review its access again.");
      } else if (isRefusal(error)) {
        missing = secrets;
        failure = `Nothing has changed. ${messageOf(error)}${secrets.length > 0 ? " Your other changes are still here, but secrets leave this page when they are sent, so enter them again." : ""}`;
      } else {
        // The server makes a change that has arrived to its end, so a repeat could hit something else.
        discard();
        uncertain = true;
        failure = `It is unknown whether the change was made. ${messageOf(error)} Reload the access to go on. It shows grants and names, but not whether a new value has arrived, so treat a replaced secret as still in use.`;
      }
    } finally {
      phase = "idle";
    }
  }
</script>

<PageFrame testid="access-page" title="Access" description="What this app may use. Grants, settings and secrets belong to the app and stay the same through updates and rollbacks." error={failure} {notice}>
  {#snippet actions()}
    {#if access}
      <Badge data-testid="access-version" variant="outline">Version {access.version}</Badge>
      <Badge data-testid="access-state" variant={access.state === "failed" ? "destructive" : "secondary"}>{access.state}</Badge>
    {/if}
    {#if canRead}
      <Button data-testid="access-reload" size="sm" variant="outline" disabled={busy} onclick={load}><IconRefresh /> {phase === "loading" ? "Loading…" : "Reload"}</Button>
    {/if}
  {/snippet}

  {#if !canRead}
    <p data-testid="access-unsupported" class="text-sm text-muted-foreground">This server cannot show the access of an app.</p>
  {:else if !access}
    {#if phase === "loading"}
      <div data-testid="access-loading" role="status" class="grid gap-4 xl:grid-cols-2">
        <span class="sr-only">Loading the access…</span>
        <Skeleton class="h-72" /><Skeleton class="h-72" />
      </div>
    {/if}
  {:else}
    {#if access.problem && !failure}<Failure error={access.problem} testid="access-problem" />{/if}
    {#if access.pending}<p data-testid="access-pending" role="status" class="text-sm text-amber-700 dark:text-amber-300">The app still runs with its access from before the latest change.</p>{/if}
    {#if !canChange}<p data-testid="access-read-only" class="text-sm text-muted-foreground">This server shows the access, but cannot change it without the risk of changing an app that you have not reviewed. Update the server to change it here.</p>
    {:else if !revision}<p data-testid="access-unidentified" role="status" class="text-sm text-muted-foreground">The server did not identify what is live, so its access cannot be changed safely. Reload to try again.</p>{/if}
    {#if access.unmet.some((capability) => !wanted[capability]) && canChange}
      <GrantRequestedNotice testid="access-unmet" pending={access.unmet} busy={locked} message="The live version requests capabilities that it has not been granted, so it cannot run. This selects them. Nothing is granted until you save."
        ongrant={() => access?.unmet.forEach((capability) => toggle(capability, true))} />
    {/if}

    <CardGrid testid="access-cards">
      <Card.Root data-testid="access-grants-card">
        <Card.Header>
          <Card.Title class="text-base">Grants</Card.Title>
          <Card.Description>A version gets only what it requests. If an update was refused because it needs more, grant that here and deploy it again.</Card.Description>
        </Card.Header>
        <Card.Content>
          <ul data-testid="access-grants" class="space-y-1">
            {#each capabilitiesOf(access) as capability (capability.name)}
              {@const id = `grant-${slug(capability.name)}`}
              {@const isGranted = access.granted.includes(capability.name)}
              {@const isWanted = wanted[capability.name] ?? isGranted}
              <li class="flex flex-wrap items-start justify-between gap-2 rounded-md px-2 py-1.5 hover:bg-muted">
                <CheckField testid={id} title={capability.name} hint={capability.summary} checked={isWanted} disabled={locked} onchange={(on) => toggle(capability.name, on)} />
                <span class="flex flex-wrap gap-1">
                  {#if access.requested.includes(capability.name)}<Badge data-testid="{id}-requested" variant="secondary">requested</Badge>
                  {:else if isGranted}<Badge data-testid="{id}-unused" variant="outline">not requested</Badge>{/if}
                  {#if access.unmet.includes(capability.name)}<Badge data-testid="{id}-unmet" variant="destructive">not granted</Badge>{/if}
                  {#if isWanted !== isGranted}<Badge data-testid="{id}-changed">{isWanted ? "will be granted" : "will be withdrawn"}</Badge>{/if}
                </span>
              </li>
            {/each}
          </ul>
        </Card.Content>
      </Card.Root>

      <Card.Root data-testid="access-values-card">
        <Card.Header>
          <Card.Title class="text-base">Settings and secrets</Card.Title>
          <Card.Description>They come before variables of the same name in the app's manifest. The server never shows a value again, and what you do not change here stays as it is.</Card.Description>
        </Card.Header>
        <Card.Content class="space-y-4">
          {#if !readsValues}
            <p data-testid="access-values-unread" class="text-sm text-amber-700 dark:text-amber-300">The live version does not request {ENV}, so it does not get these values.</p>
          {/if}
          <ul data-testid="access-values" class="space-y-1">
            {#each names as setting (setting)}
              {@const waiting = staged.find((s) => s.name === setting)}
              <li data-testid="access-row-{setting}" class="flex flex-wrap items-center gap-2 rounded-md px-2 py-1 hover:bg-muted">
                <Badge variant={settings[setting] === "secret" ? "secondary" : "outline"}>{settings[setting]}</Badge>
                <code class="min-w-0 text-sm break-all">{setting}</code>
                {#if waiting}<Badge data-testid="access-row-{setting}-changed" variant={waiting.action === "remove" ? "destructive" : "default"}>{waiting.action === "remove" ? "will be removed" : "will be replaced"}</Badge>{/if}
                {#if missing.includes(setting)}
                  {@render reentry(setting)}
                {:else if canChange}
                  <span class="ml-auto flex gap-1">
                    {#if waiting}
                      <Button data-testid="access-undo-{setting}" size="sm" variant="ghost" aria-label="Keep {setting} as it is" disabled={locked} onclick={() => unstage(setting)}><IconX /> Undo</Button>
                    {:else}
                      <Button data-testid="access-replace-{setting}" size="sm" variant="ghost" aria-label="Replace the value of {setting}" disabled={locked} onclick={() => replace(setting)}><IconReplace /> Replace</Button>
                      <Button data-testid="access-remove-{setting}" size="sm" variant="ghost" aria-label="Remove {setting}" disabled={locked} onclick={() => stage({ name: setting, action: "remove" })}><IconTrash /> Remove</Button>
                    {/if}
                  </span>
                {/if}
              </li>
            {/each}
            {#each set.filter((s) => !Object.hasOwn(settings, s.name)) as entry (entry.name)}
              <li data-testid="access-row-{entry.name}" class="flex flex-wrap items-center gap-2 rounded-md px-2 py-1 hover:bg-muted">
                <Badge variant={entry.action === "secret" ? "secondary" : "outline"}>{entry.action}</Badge>
                <code class="min-w-0 text-sm break-all">{entry.name}</code>
                <Badge data-testid="access-row-{entry.name}-changed">will be added</Badge>
                <Button data-testid="access-undo-{entry.name}" class="ml-auto" size="sm" variant="ghost" aria-label="Do not add {entry.name}" disabled={locked} onclick={() => unstage(entry.name)}><IconX /> Undo</Button>
              </li>
            {/each}
            {#each missing.filter((name) => !Object.hasOwn(settings, name)) as secret (secret)}
              <li data-testid="access-row-{secret}" class="flex flex-wrap items-center gap-2 rounded-md px-2 py-1 hover:bg-muted">
                <Badge variant="secondary">secret</Badge>
                <code class="min-w-0 text-sm break-all">{secret}</code>
                {@render reentry(secret)}
              </li>
            {/each}
            {#if names.length === 0 && set.length === 0 && missing.length === 0}<li data-testid="access-values-empty" class="text-sm text-muted-foreground">No settings or secrets.</li>{/if}
          </ul>

          {#if canChange}
            <form data-testid="access-form" onsubmit={add} class="space-y-3 border-t pt-4" autocomplete="off">
              <div class="grid gap-3 sm:grid-cols-[1fr_auto]">
                <div class="space-y-1.5">
                  <Label for="access-name">Name</Label>
                  <Input id="access-name" data-testid="access-name" bind:value={newName} disabled={locked} placeholder="API_KEY" autocomplete="off" spellcheck={false} class="font-mono text-xs" />
                </div>
                <div class="space-y-1.5">
                  <Label for="access-kind">Kind</Label>
                  <select id="access-kind" data-testid="access-kind" bind:value={newKind} disabled={locked} class="h-9 w-full rounded-md border bg-background px-2 text-sm">
                    <option value="secret">Secret</option>
                    <option value="plain">Plain setting</option>
                  </select>
                </div>
              </div>
              <div class="space-y-1.5">
                <Label for="access-value">New value</Label>
                <!-- A text area, because a one-line field drops the line breaks of a key. -->
                <Textarea id="access-value" data-testid="access-value" bind:ref={valueField} bind:value={newValue} disabled={locked} autocomplete="off" autocapitalize="off" spellcheck={false}
                  class="max-h-40 font-mono text-xs {newKind === 'secret' ? '[-webkit-text-security:disc]' : ''}" />
              </div>
              {#if newName && newValue === ""}
                <label class="flex items-center gap-2 text-sm">
                  <input type="checkbox" data-testid="access-empty" bind:checked={storesEmpty} disabled={locked} class="size-4 accent-primary" />
                  Store an empty value. To clear {newName}, use Remove instead.
                </label>
              {/if}
              <Failure error={inputProblem} variant="inline" testid="access-input-problem" />
              <Button data-testid="access-add" type="submit" size="sm" variant="outline" disabled={!canAdd}><IconPlus /> {Object.hasOwn(settings, newName) ? "Replace value" : "Add value"}</Button>
            </form>
          {/if}
        </Card.Content>
      </Card.Root>
    </CardGrid>

    {#if canChange}
      <div class="flex flex-wrap items-center gap-2">
        <Button data-testid="save-access" disabled={locked || !isChanged || hasInput || missing.length > 0 || count > MOST_VALUES} onclick={() => (asking = true)}><IconDeviceFloppy /> Review and save</Button>
        <Button data-testid="access-discard" variant="ghost" disabled={locked || (!isChanged && !hasInput && missing.length === 0)} onclick={discard}>Discard changes</Button>
        <p data-testid="access-status" role="status" class="text-sm text-muted-foreground">
          {#if phase === "checking"}Checking that nothing has changed since your review…
          {:else if phase === "saving"}Saving and starting the app again. This can take minutes, so keep this page open.
          {:else if count > MOST_VALUES}An app can have {MOST_VALUES} settings and secrets, and this would be {count}.
          {:else if hasInput && canChange}Add the value that you have typed, or discard it, before you save.
          {:else if missing.length > 0}Enter {missing.join(", ")} again, or undo it, before you save.
          {:else if isChanged}Not saved yet.{/if}
        </p>
      </div>
    {/if}
  {/if}
</PageFrame>

{#snippet reentry(secret: string)}
  <Badge data-testid="access-row-{secret}-missing" variant="destructive">enter again</Badge>
  <span class="ml-auto flex gap-1">
    <Button data-testid="access-reenter-{secret}" size="sm" variant="ghost" aria-label="Enter the value of {secret} again" disabled={locked} onclick={() => replace(secret, "secret")}><IconReplace /> Enter again</Button>
    <Button data-testid="access-undo-{secret}" size="sm" variant="ghost" aria-label="Do not change {secret}" disabled={locked} onclick={() => unstage(secret)}><IconX /> Undo</Button>
  </span>
{/snippet}

{#snippet list(title: string, testid: string, items: string[])}
  {#if items.length > 0}
    <div data-testid={testid}>
      <h3 class="text-sm font-medium">{title}</h3>
      <ul class="mt-1 flex flex-wrap gap-1.5">{#each items as item (item)}<li><code class="rounded bg-muted px-1.5 py-0.5 text-xs break-all">{item}</code></li>{/each}</ul>
    </div>
  {/if}
{/snippet}

{#if access}
  <Dialog.Root bind:open={asking}>
    <Dialog.Content data-testid="access-dialog" class="max-h-[85vh] overflow-y-auto sm:max-w-lg">
      <Dialog.Header>
        <Dialog.Title data-testid="access-dialog-title">Change the access of {name}?</Dialog.Title>
        <Dialog.Description>This is for version {access.version}, as you have reviewed it. Saving starts the app again, so its main.luau runs again with all that it writes.</Dialog.Description>
      </Dialog.Header>
      <div data-testid="access-dialog-changes" class="space-y-3">
        {@render list("Grant", "access-dialog-grant", change.grant ?? [])}
        {@render list("Withdraw", "access-dialog-withdraw", change.withdraw ?? [])}
        {@render list("Set plain settings", "access-dialog-plain", set.filter((s) => s.action === "plain").map((s) => s.name))}
        {@render list("Set secrets", "access-dialog-secret", set.filter((s) => s.action === "secret").map((s) => s.name))}
        {@render list("Remove for good", "access-dialog-remove", removed.map((s) => s.name))}
      </div>
      {#if stopsFor.length > 0}
        <Failure testid="access-dialog-stops" error="The app stops with this change, because its live version requests {stopsFor.join(', ')}. It starts again once that is granted." />
      {/if}
      {#if readsValues && count > 0 && names.length === 0}
        <p data-testid="access-dialog-hides" class="text-sm text-muted-foreground">Once the app has a setting or a secret, the server hides the app's own texts in logs and test answers.</p>
      {/if}
      <Dialog.Footer>
        <Button data-testid="access-dialog-cancel" variant="outline" onclick={() => (asking = false)}>Cancel</Button>
        <Button data-testid="confirm-access" variant={stopsFor.length > 0 || removed.length > 0 ? "destructive" : "default"} disabled={locked || !isChanged} onclick={save}>{stopsFor.length > 0 ? "Save and stop the app" : "Save and restart"}</Button>
      </Dialog.Footer>
    </Dialog.Content>
  </Dialog.Root>
{/if}
