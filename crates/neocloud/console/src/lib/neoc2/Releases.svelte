<script module lang="ts">
  /** What the last change did. A new version mounts the panel anew while the shell refreshes, and the message has to outlive that. */
  let carried: { app: string; notice: string | null; error: string | null } | undefined;
</script>

<script lang="ts">
  import { onDestroy, onMount, tick } from "svelte";
  import { IconExternalLink, IconEye, IconRefresh, IconRocket } from "@tabler/icons-svelte-runes";
  import Empty from "$lib/components/atoms/Empty.svelte";
  import Failure from "$lib/components/atoms/Failure.svelte";
  import SourceIcon from "$lib/components/atoms/SourceIcon.svelte";
  import CheckField from "$lib/components/molecules/CheckField.svelte";
  import CopyField from "$lib/components/molecules/CopyField.svelte";
  import EmptyPanel from "$lib/components/molecules/EmptyPanel.svelte";
  import StatusBadge from "$lib/components/molecules/StatusBadge.svelte";
  import CardGrid from "$lib/components/templates/CardGrid.svelte";
  import PageFrame from "$lib/components/templates/PageFrame.svelte";
  import { Badge } from "$lib/components/ui/badge";
  import { Button } from "$lib/components/ui/button";
  import * as Card from "$lib/components/ui/card";
  import { Input } from "$lib/components/ui/input";
  import { Label } from "$lib/components/ui/label";
  import { slug } from "$lib/testid";
  import { REVISION_HEADER, isStale, revisionOf, type PanelProps } from "./api";
  import ReleasesConfirmDialog from "./ReleasesConfirmDialog.svelte";
  import { draftOf, draftProblem, holdText, isChanged, isWithoutSource, problemText, saveEffects, sourceBody, syncNotice } from "./ReleasesSource";
  import type { Draft, PreviewAnswer, ReleaseSource } from "./ReleasesSource";

  /** Where an app's releases come from, which one waits, and its preview and promotion. */
  let { app, api, can, refresh }: PanelProps = $props();

  type Action = "load" | "save" | "sync" | "preview" | "promote";
  const pendingText: Record<Action, string> = {
    load: "Reading the source…",
    save: "Saving the source…",
    sync: "Fetching the release. This can take a few minutes…",
    preview: "Starting the waiting release for one request…",
    promote: "Starting the release. This can take a few minutes, and the live version answers until then…",
  };

  // The panel is mounted anew for another app, so that no action can move from one app to the next.
  // svelte-ignore state_referenced_locally
  const name = app.name;
  const base = `/api/apps/${encodeURIComponent(name)}`;

  /** `undefined` until it is read, and `null` for an app without a source. */
  let source = $state.raw<ReleaseSource | null>();
  /** What `source` was read from, and so what a change is for. It only moves together with `source`, and never with the list of apps. */
  let revision = $state.raw<string>();
  /** The revision that the server refused. It is never sent again. */
  let refused: string | undefined;
  let draft = $state<Draft>(draftOf(null));
  let busy = $state<Action>();
  let loadError = $state<string | null>(null);
  /** Nobody knows what the server has now, so nothing may change until it is read again. */
  let isUnsure = $state(false);
  /** The form lost what was typed, because that was for a state that is gone. */
  let isDropped = $state(false);
  let error = $state<string | null>(null);
  let notice = $state<string | null>(null);
  let previewPath = $state("/");
  let answer = $state.raw<PreviewAnswer>();
  /** What the person is asked to promote, kept as it was shown. */
  let review = $state.raw<{ source: ReleaseSource; revision: string }>();
  let isGranted = $state(false);
  type Save = { body: ReturnType<typeof sourceBody>; effects: string[]; revision: string };
  /** What the person is asked to save, kept as it was shown. */
  let saving = $state.raw<Save>();

  let isAlive = true;
  onDestroy(() => (isAlive = false));

  const canRead = $derived(can("GET /api/apps/{app}/source"));
  const canSave = $derived(can("POST /api/apps/{app}/guarded/source"));
  const canSync = $derived(can("POST /api/apps/{app}/guarded/sync"));
  const canPreview = $derived(can("POST /api/apps/{app}/preview"));
  const canPromote = $derived(can("POST /api/apps/{app}/guarded/promote"));
  /** Its changes go by name alone, so they could reach an app that nobody here has seen. They are not used. */
  const isUnguarded = $derived(!canSave && can("POST /api/apps/{app}/source"));

  const isBlocked = $derived(busy !== undefined || isUnsure);
  /** For what changes the app: that also has to name a revision. */
  const isLocked = $derived(isBlocked || revision === undefined);
  const isDirty = $derived(isChanged(source ?? null, draft));
  const wrong = $derived(draftProblem(draft));
  const effects = $derived(saveEffects(source ?? null, draft));
  const candidate = $derived(source?.candidate ?? null);
  /** Only while the release that answered is the one that waits. */
  const preview = $derived(answer && answer.sha256 === candidate?.sha256 ? answer : undefined);

  const messageOf = (problem: unknown) => (problem instanceof Error ? problem.message : "The request failed.");
  const post = (body: unknown): RequestInit => ({ method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });

  /** Sends a change for the revision that was reviewed. The server makes it only if that is still live. */
  const send = (operation: "source" | "sync" | "promote", reviewed: string, body?: unknown) =>
    api<ReleaseSource>(`${base}/guarded/${operation}`, { method: "POST", headers: { [REVISION_HEADER]: reviewed }, body: JSON.stringify(body) });

  type Found = { source: ReleaseSource | null; revision: string | undefined };
  const foundIn = (answer: ReleaseSource): Found => ({ source: answer, revision: revisionOf(answer) });

  function take(next: Found) {
    ({ source, revision } = next);
    draft = draftOf(next.source);
    isDropped = false;
  }

  /** What was typed stays only for the revision that it was typed for. */
  function show(next: Found) {
    const isEdited = isChanged(source ?? null, draft);
    if (isEdited && next.revision === revision) {
      source = next.source;
      return;
    }
    const isLost = isEdited && isChanged(next.source, draft);
    take(next);
    isDropped = isLost;
  }

  async function read(): Promise<Found> {
    // Taken before the request: if this is still live at a save, then there was no source all the time since.
    const listed = revisionOf(app);
    try {
      return foundIn(await api<ReleaseSource>(`${base}/source`));
    } catch (problem) {
      if (isWithoutSource(problem)) return { source: null, revision: listed };
      throw problem;
    }
  }

  /** `isReload` also reads the list of apps, which has the revision of an app without a source. */
  async function load(isReload = false) {
    if (busy || !canRead) return;
    busy = "load";
    loadError = null;
    try {
      if (isReload) {
        await refresh().catch(() => {});
        await tick();
        // Another version is live, and the panel for it reads by itself.
        if (!isAlive) return;
      }
      const next = await read();
      if (refused !== undefined && next.revision === refused) throw new Error("The server has not said yet what is live now. Reload again.");
      show(next);
      if (isUnsure) error = null;
      refused = undefined;
      isUnsure = false;
    } catch (problem) {
      loadError = messageOf(problem);
    }
    busy = undefined;
  }

  /**
   * Runs one change, and never repeats it. After a failure it reads what the server has now.
   * After a conflict the person has to ask for that, and to review it.
   */
  async function change(action: Action, work: () => Promise<string | null>, changesApp = false) {
    if (isBlocked) return;
    // The shell can put other functions here while this waits.
    const refreshShell = refresh;
    busy = action;
    error = notice = loadError = null;
    isDropped = false;
    try {
      notice = await work();
    } catch (problem) {
      error = messageOf(problem);
      if (isStale(problem)) {
        refused = revision;
        isUnsure = true;
        error = `${error.replace(/[.\s]+$/, "")}. Reload, and review what is there now before you try again.`;
      } else {
        try {
          show(await read());
        } catch {
          isUnsure = true;
          error += " The state after this could not be read. Reload before you try again.";
        }
      }
    }
    if (changesApp) {
      const mine = { app: name, notice, error };
      carried = mine;
      // The change is made. A failed refresh is for the shell to show.
      await refreshShell().catch(() => {});
      await tick();
      if (carried === mine) carried = undefined;
    }
    busy = undefined;
  }

  // A save makes another revision, which the other pages get from the list of apps.
  const save = (reviewed: Save) =>
    change("save", async () => {
      take(foundIn(await send("source", reviewed.revision, reviewed.body)));
      return "The source is saved. Sync to look for a release.";
    }, true);

  function submitSource(event: SubmitEvent) {
    event.preventDefault();
    if (isBlocked || revision === undefined || !isDirty || wrong) return;
    const asked: Save = { body: sourceBody(draft), effects, revision };
    if (effects.length > 0) saving = asked;
    else void save(asked);
  }

  function sync() {
    const before = source;
    const reviewed = revision;
    if (!before || reviewed === undefined) return;
    void change("sync", async () => {
      const next = await send("sync", reviewed);
      show(foundIn(next));
      return syncNotice(before, next);
    }, true);
  }

  function submitPreview(event: SubmitEvent) {
    event.preventDefault();
    answer = undefined;
    void change("preview", async () => {
      const next = await api<PreviewAnswer>(`${base}/preview`, post({ path: previewPath }));
      // Another release can have arrived since this panel was read.
      if (next.sha256 !== candidate?.sha256) show(await read());
      answer = next;
      return null;
    });
  }

  function askToPromote() {
    if (isBlocked || revision === undefined || !source?.candidate) return;
    isGranted = false;
    review = { source, revision };
  }

  function promote(reviewed: { source: ReleaseSource; revision: string }) {
    const { repository, asset, candidate } = reviewed.source;
    if (!candidate) return;
    const { tag, sha256, requested_grants: grant } = candidate;
    void change("promote", async () => {
      show(foundIn(await send("promote", reviewed.revision, { repository, asset, tag, sha256, grant })));
      return `${tag} is live now.`;
    }, true);
  }

  onMount(() => {
    if (carried?.app === name) ({ notice, error } = carried);
    void load();
  });
</script>

{#snippet grants(requested: string[], added: string[], testid: string)}
  {#if requested.length === 0}
    <p data-testid="{testid}-none" class="text-sm text-muted-foreground">It asks for no access.</p>
  {:else}
    <ul data-testid={testid} class="flex flex-wrap gap-1.5">
      {#each requested as grant (grant)}
        <li data-testid="{testid}-{slug(grant)}" data-new={added.includes(grant)}>
          <Badge variant="outline" class="font-mono">{grant}{#if added.includes(grant)}<span class="font-sans font-semibold text-amber-700 dark:text-amber-300">new</span>{/if}</Badge>
        </li>
      {/each}
    </ul>
  {/if}
{/snippet}

<PageFrame testid="releases-page" title="Releases" description="Follow the releases of a GitHub repository. A new release waits until you promote it, unless updates are automatic." {error} {notice}>
  {#snippet actions()}
    {#if canRead}
      <Button data-testid="releases-reload" size="sm" variant="outline" disabled={busy !== undefined} onclick={() => load(true)}><IconRefresh /> Reload</Button>
    {/if}
  {/snippet}

  <p data-testid="releases-pending" role="status" class={busy ? "text-sm text-muted-foreground" : "sr-only"}>{busy ? pendingText[busy] : ""}</p>
  <Failure error={loadError} testid="releases-load-error" />

  {#if !canRead}
    <EmptyPanel testid="releases-unsupported" message="This server cannot follow releases." />
  {:else if source === undefined}
    {#if !loadError}<Empty testid="releases-loading">Loading…</Empty>{/if}
  {:else}
    {#if isUnguarded}
      <p data-testid="releases-unguarded" class="text-sm text-muted-foreground">This server cannot change releases without the risk of undoing what someone else has changed. Update the server to change them here.</p>
    {:else if revision === undefined && (canSave || canSync || canPromote)}
      <p data-testid="releases-unidentified" class="text-sm text-muted-foreground">The server has not said which version is live, so nothing can be changed. Reload to try again.</p>
    {/if}
    {#if source?.problem}<div data-testid="releases-problem" data-problem={source.problem}><Failure error={problemText(source.problem)} testid="releases-problem-text" /></div>{/if}
    <CardGrid>
      <Card.Root data-testid="release-source">
        <Card.Header>
          <Card.Title class="flex min-w-0 items-center gap-2 text-base">
            <SourceIcon kind="github" class="size-5 shrink-0" testid="release-source-icon" />
            <span data-testid="release-source-name" class="min-w-0 break-all">{source?.repository ?? "No source yet"}</span>
          </Card.Title>
          <Card.Description>
            {#if source}{source.asset} in {source.pinned ? `release ${source.pinned}` : "the latest release"}
            {:else}This app does not follow releases. Saving a source deploys nothing.{/if}
          </Card.Description>
        </Card.Header>
        <Card.Content class="space-y-4">
          {#if source}
            <div class="flex flex-wrap gap-1.5">
              <StatusBadge testid="release-source-live" class="gap-1" tone={source.live ? "ok" : "idle"}>{source.live ? `${source.live} is live` : "live version is not from here"}</StatusBadge>
              <StatusBadge testid="release-source-updates" class="gap-1" tone={source.paused ? "warn" : source.automatic ? "info" : "idle"}>{source.paused ? "updates paused" : source.automatic ? "automatic updates" : "manual updates"}</StatusBadge>
              {#if source.pinned}<StatusBadge testid="release-source-pin" class="gap-1" tone="info">pinned to {source.pinned}</StatusBadge>{/if}
            </div>
          {/if}
          {#if canSave}
            <form data-testid="release-source-form" onsubmit={submitSource} class="grid gap-4">
              <div class="grid gap-1.5">
                <Label for="release-source-repository">Repository</Label>
                <Input id="release-source-repository" data-testid="release-source-repository" bind:value={draft.repository} disabled={isBlocked} placeholder="owner/name" autocomplete="off" required />
              </div>
              <div class="grid gap-1.5">
                <Label for="release-source-asset">Archive in each release</Label>
                <Input id="release-source-asset" data-testid="release-source-asset" bind:value={draft.asset} disabled={isBlocked} placeholder="app.tar.gz" autocomplete="off" required />
              </div>
              <div class="grid gap-1.5">
                <Label for="release-source-pinned">Pinned tag (optional)</Label>
                <Input id="release-source-pinned" data-testid="release-source-pinned" bind:value={draft.pinned} disabled={isBlocked} placeholder="empty follows the latest" autocomplete="off" aria-describedby="release-source-pinned-hint" />
                <p id="release-source-pinned-hint" class="text-xs text-muted-foreground">Only this release is taken, for example v1.1.0.</p>
              </div>
              <CheckField testid="release-source-automatic" checked={draft.automatic} disabled={isBlocked} title="Automatic updates"
                hint="A release that nothing holds goes live at the next sync, without a review. More access always needs a promotion." onchange={(checked) => (draft.automatic = checked)} />
              {#if source?.paused}
                <CheckField testid="release-source-resume" checked={draft.resume} disabled={isBlocked} title="Resume updates"
                  hint="Ends the pause after a rollback or a deployment by hand." onchange={(checked) => (draft.resume = checked)} />
              {/if}
              {#if isDropped}<p data-testid="release-source-dropped" role="status" class="text-xs text-muted-foreground">The project has changed, so your edits were dropped. Review the source, and enter them again if they still apply.</p>{/if}
              {#if isDirty && wrong}<p data-testid="release-source-invalid" class="text-xs text-muted-foreground">{wrong}</p>{/if}
              <div class="flex flex-wrap gap-2">
                <Button data-testid="save-source" type="submit" size="sm" disabled={isLocked || !isDirty || wrong !== null}>{busy === "save" ? "Saving…" : "Save source"}</Button>
                {#if isDirty}<Button data-testid="release-source-discard" type="button" size="sm" variant="ghost" disabled={isBlocked} onclick={() => (draft = draftOf(source ?? null))}>Discard changes</Button>{/if}
              </div>
            </form>
          {/if}
        </Card.Content>
      </Card.Root>

      <Card.Root data-testid="release-candidate" data-waiting={candidate !== null}>
        <Card.Header>
          <Card.Title class="text-base">Waiting release</Card.Title>
          <Card.Description>{source?.automatic && !source.paused ? "A sync can put a new release live at once." : "A sync only brings a release here. You decide when it goes live."}</Card.Description>
        </Card.Header>
        <Card.Content class="space-y-4">
          {#if source && canSync}
            <div class="space-y-1.5">
              <Button data-testid="sync-release" size="sm" variant="outline" disabled={isLocked || isDirty} onclick={sync}><IconRefresh /> {busy === "sync" ? "Syncing…" : "Sync now"}</Button>
              {#if isDirty}<p data-testid="sync-release-hint" class="text-xs text-muted-foreground">Save or discard the changes of the source first.</p>{/if}
            </div>
          {/if}
          {#if !source}
            <Empty testid="release-candidate-no-source">Save a source first.</Empty>
          {:else if !candidate}
            <Empty testid="release-candidate-none">No release waits.</Empty>
          {:else}
            <div class="flex flex-wrap items-center gap-2">
              <StatusBadge testid="release-candidate-tag" class="gap-1 font-mono" tone="warn">{candidate.tag}</StatusBadge>
              <a data-testid="release-candidate-web" href="https://github.com/{source.repository}/releases/tag/{encodeURIComponent(candidate.tag)}" target="_blank" rel="noreferrer"
                class="inline-flex items-center gap-1 text-xs text-muted-foreground underline hover:text-foreground">Open on GitHub <IconExternalLink class="size-3.5" /></a>
            </div>
            <div class="space-y-1.5">
              <h3 class="text-sm font-medium">SHA-256 of the archive</h3>
              <CopyField text={candidate.sha256} label="Copy the SHA-256" testid="release-candidate-sha256" />
            </div>
            <div class="space-y-1.5">
              <h3 class="text-sm font-medium">Access it asks for</h3>
              {@render grants(candidate.requested_grants, candidate.new_grants, "release-candidate-grants")}
            </div>
            {#if candidate.held_for.length > 0}
              <div class="space-y-1.5">
                <h3 class="text-sm font-medium">Why it waits</h3>
                <ul data-testid="release-candidate-holds" class="list-disc space-y-0.5 pl-5 text-sm text-muted-foreground">
                  {#each candidate.held_for as hold (hold)}<li data-testid="release-candidate-hold-{slug(hold)}">{holdText(hold)}</li>{/each}
                </ul>
              </div>
            {/if}
            {#if canPreview}
              <form data-testid="preview-form" onsubmit={submitPreview} class="grid gap-1.5 border-t pt-4">
                <Label for="preview-path">Preview a page</Label>
                <div class="flex flex-wrap gap-2">
                  <Input id="preview-path" data-testid="preview-path" class="min-w-32 flex-1 font-mono" bind:value={previewPath} disabled={isBlocked} pattern="/.*" title="A path that starts with /" autocomplete="off" required aria-describedby="preview-hint" />
                  <Button data-testid="preview-release" type="submit" size="sm" variant="outline" disabled={isBlocked}><IconEye /> {busy === "preview" ? "Starting…" : "Preview"}</Button>
                </div>
                <p id="preview-hint" class="text-xs text-muted-foreground">Sends one GET request to this release, apart from the live app and without its data, settings and secrets. A release that needs SQL or a secret to start can fail here and still run live.</p>
              </form>
            {/if}
            {#if preview}
              <section data-testid="preview-answer" data-outcome={preview.outcome} aria-label="Answer of the preview" class="min-w-0 space-y-2 rounded-lg border p-3">
                <div class="flex flex-wrap items-center gap-2 text-sm">
                  <StatusBadge testid="preview-status" class="gap-1" tone={preview.outcome !== "answered" ? "error" : (preview.status ?? 0) >= 400 ? "warn" : "ok"}>{preview.outcome === "answered" ? "answered" : "no answer"}{preview.status ? ` ${preview.status}` : ""}</StatusBadge>
                  <span class="font-mono text-xs text-muted-foreground">{preview.tag}</span>
                </div>
                {#if preview.problem?.message}<Failure error={preview.problem.message} variant="inline" testid="preview-problem" />{/if}
                {#if preview.redacted}
                  <p data-testid="preview-redacted" class="text-xs text-muted-foreground">The server hides the content of this answer.</p>
                {:else if preview.outcome === "answered"}
                  {#if preview.body}<pre data-testid="preview-body" class="max-h-64 overflow-auto rounded bg-muted p-2 text-xs whitespace-pre-wrap break-words">{preview.body}</pre>
                  {:else}<p data-testid="preview-body-empty" class="text-xs text-muted-foreground">The answer has no body.</p>{/if}
                  {#if preview.truncated}<p data-testid="preview-truncated" class="text-xs text-muted-foreground">Only the start of the body is shown.</p>{/if}
                  {#if preview.binary}<p data-testid="preview-binary" class="text-xs text-muted-foreground">The body is not all text, so some of it was replaced.</p>{/if}
                {/if}
              </section>
            {/if}
            {#if canPromote}
              <div class="border-t pt-4">
                <Button data-testid="promote-release" size="sm" disabled={isLocked} onclick={askToPromote}><IconRocket /> {busy === "promote" ? "Promoting…" : `Promote ${candidate.tag}`}</Button>
              </div>
            {/if}
          {/if}
        </Card.Content>
      </Card.Root>
    </CardGrid>
  {/if}
</PageFrame>

{#if saving}
  {@const asked = saving}
  <ReleasesConfirmDialog testid="save-source-dialog" title="Save this source?" description="This changes how {name} is updated." confirmLabel="Save source" confirmTestid="confirm-save-source"
    onconfirm={() => save(asked)} onclose={() => (saving = undefined)}>
    <ul data-testid="save-source-effects" class="list-disc space-y-1 pl-5">{#each asked.effects as effect (effect)}<li>{effect}</li>{/each}</ul>
  </ReleasesConfirmDialog>
{/if}

{#if review?.source.candidate}
  {@const reviewed = review}
  {@const waiting = review.source.candidate}
  <ReleasesConfirmDialog testid="promote-dialog" title="Promote {waiting.tag}?" confirmLabel="Promote {waiting.tag}" confirmTestid="confirm-promote"
    description="It replaces the live version of {name}. What its code writes to the data of the app stays, also if it then fails to start."
    disabled={waiting.requested_grants.length > 0 && !isGranted} onconfirm={() => promote(reviewed)} onclose={() => (review = undefined)}>
    <dl class="grid gap-3">
      <div><dt class="text-xs text-muted-foreground">Source</dt><dd data-testid="promote-source" class="font-mono text-xs break-all">{reviewed.source.repository} · {reviewed.source.asset}</dd></div>
      <div><dt class="text-xs text-muted-foreground">SHA-256</dt><dd data-testid="promote-sha256" class="font-mono text-xs break-all">{waiting.sha256}</dd></div>
      <div><dt class="mb-1 text-xs text-muted-foreground">Access</dt><dd>{@render grants(waiting.requested_grants, waiting.new_grants, "promote-grants")}</dd></div>
    </dl>
    {#if waiting.requested_grants.length > 0}
      <CheckField testid="promote-grants-accept" checked={isGranted} title="Grant all of this access"
        hint="The app keeps these grants until you withdraw them. A release cannot be promoted with only a part of them." onchange={(checked) => (isGranted = checked)} />
    {/if}
  </ReleasesConfirmDialog>
{/if}
