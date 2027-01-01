<script lang="ts">
  import { IconPlayerPlay } from "@tabler/icons-svelte-runes";
  import { onDestroy, onMount, untrack } from "svelte";
  import Failure from "$lib/components/atoms/Failure.svelte";
  import PageFrame from "$lib/components/templates/PageFrame.svelte";
  import { Button } from "$lib/components/ui/button";
  import * as Card from "$lib/components/ui/card";
  import { Input } from "$lib/components/ui/input";
  import { Label } from "$lib/components/ui/label";
  import { Textarea } from "$lib/components/ui/textarea";
  import { REVISION_HEADER, isStale, revisionOf, type PanelProps } from "./api";
  import { Loader } from "./InspectLoader.svelte";
  import { messageOf, OPERATIONS, pathOf, type Deployment, type InvokeAnswer } from "./InspectTypes";
  import { readHeaders } from "./InvokeHeaders";
  import InvokeResult from "./InvokeResult.svelte";

  /** Sends one request to a version of the app through the API, and shows what came of it. */
  let { app, api, can, refresh }: PanelProps = $props();

  const LIVE = "live";
  const base = untrack(() => pathOf(app.name));
  const versions = new Loader<{ deployments: Deployment[] }>();
  const others = $derived(versions.data?.deployments.filter((version) => !version.live) ?? []);
  const answer = new Loader<InvokeAnswer>();

  const canLive = $derived(can(OPERATIONS.invoke));
  /** Kept while the list of apps is polled, so that a live request only gets to the app that the operator has seen. */
  let reviewed = $state(untrack(() => revisionOf(app)));
  /** The server refused `reviewed`. */
  let isOutdated = $state(false);
  let rereading = $state(false);
  let rereadProblem = $state<string>();
  const hasMoved = $derived(reviewed !== undefined && (isOutdated || (app.revision !== undefined && app.revision !== reviewed)));
  // Right after a deployment, its revision comes with the next list.
  $effect(() => {
    if (reviewed === undefined) reviewed = revisionOf(app);
  });

  /** Empty while nothing is chosen, which is only so if the live version cannot be. */
  let version = $state<string>(untrack(() => (can(OPERATIONS.invoke) ? LIVE : "")));
  let method = $state("GET");
  let path = $state("/");
  let headers = $state("");
  let body = $state("");
  let invalid = $state<string>();
  /** What the answer belongs to, because the form can have changed since. */
  let sent = $state("");
  let wasLive = $state(true);
  let wasStale = $state(false);
  const hasBody = $derived(method !== "GET" && method !== "HEAD");
  const isLive = $derived(version === LIVE);
  const canIsolate = $derived(can(OPERATIONS.invokeIsolated));
  const isReady = $derived(isLive ? canLive && reviewed !== undefined && !hasMoved : version !== "");

  let isMounted = true;
  onDestroy(() => (isMounted = false));

  onMount(() => {
    if (canIsolate && can(OPERATIONS.deployments)) void versions.load((signal) => api<{ deployments: Deployment[] }>(`${base}/deployments`, { signal }));
    return () => {
      versions.stop();
      answer.stop();
    };
  });

  /** Goes on with what is live now, because the operator asked for it. Another version mounts this anew. */
  async function reread() {
    if (rereading) return;
    rereading = true;
    rereadProblem = undefined;
    await refresh().catch(() => {});
    if (!isMounted) return;
    const now = revisionOf(app);
    if (now && now !== reviewed) {
      reviewed = now;
      isOutdated = false;
    } else {
      rereadProblem = "What is live now could not be read. Try again.";
    }
    rereading = false;
  }

  async function send(event: SubmitEvent) {
    event.preventDefault();
    if (answer.pending || !isReady) return;
    invalid = undefined;
    // `invoke` would run a version that has become live on the data of the app, so it is never used for a chosen one.
    if (!isLive && !canIsolate) {
      invalid = "This server cannot test a version in isolation.";
      return;
    }
    const operation = isLive ? "guarded/invoke" : "invoke-isolated";
    const fixed: Record<string, string> = { "Content-Type": "application/json" };
    if (isLive && reviewed) fixed[REVISION_HEADER] = reviewed;
    // The server refuses `null`, so what is not wanted is left out.
    const request: Record<string, unknown> = { method, path };
    if (!isLive) request.version = Number(version);
    if (hasBody && body !== "") request.body = body;
    try {
      if (!/^\/[!-~]*$/.test(path) || path.includes("#")) throw new Error("The path has to start with / and have only visible ASCII characters, without #.");
      const fields = readHeaders(headers);
      if (Object.keys(fields).length > 0) request.headers = fields;
    } catch (error) {
      invalid = messageOf(error);
      return;
    }
    sent = `${method} ${path}`;
    wasLive = isLive;
    wasStale = false;
    const content = JSON.stringify(request);
    await answer.load(async (signal) => {
      try {
        return await api<InvokeAnswer>(`${base}/${operation}`, { method: "POST", headers: fixed, body: content, signal });
      } catch (error) {
        if (isStale(error)) wasStale = isOutdated = true;
        throw error;
      }
    }, true);
  }
</script>

<PageFrame testid="invoke-page" title="Test request" description="Send one request to a version of this app and see its answer. The app never gets your token.">
  <Card.Root data-testid="invoke-card">
    <Card.Content>
      <form data-testid="invoke-form" onsubmit={send} class="space-y-4">
        <div class="grid gap-4 sm:grid-cols-[10rem_8rem_1fr]">
          <div class="space-y-2">
            <Label for="invoke-version">Version</Label>
            <select id="invoke-version" data-testid="invoke-version" bind:value={version} class="h-9 w-full rounded-md border bg-background px-2 text-sm">
              {#if canLive}<option value={LIVE}>{app.version} (live)</option>{:else}<option value="" disabled>Choose one</option>{/if}
              {#each others as other (other.version)}<option value={String(other.version)}>{other.version}</option>{/each}
            </select>
          </div>
          <div class="space-y-2">
            <Label for="invoke-method">Method</Label>
            <select id="invoke-method" data-testid="invoke-method" bind:value={method} class="h-9 w-full rounded-md border bg-background px-2 text-sm">
              {#each ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"] as name (name)}<option value={name}>{name}</option>{/each}
            </select>
          </div>
          <div class="min-w-0 space-y-2">
            <Label for="invoke-path">Path in the app</Label>
            <Input id="invoke-path" data-testid="invoke-path" bind:value={path} class="font-mono" required autocomplete="off" spellcheck="false" />
          </div>
        </div>
        <Failure error={versions.error && `Other versions could not be listed: ${versions.error}`} variant="inline" testid="invoke-versions-error" />
        {#if !canIsolate}<p data-testid="invoke-isolated-unsupported" class="text-sm text-muted-foreground">This server can only test the live version here. It does not offer isolated tests of other versions.</p>{/if}
        {#if !canLive}<p data-testid="invoke-live-unsupported" class="text-sm text-muted-foreground">This server cannot send a request to the live version without the risk that it gets to an app that you have not reviewed. Update the server to test the live version here. {others.length > 0 ? "Earlier versions can be tested in isolation." : ""}</p>{/if}
        <div class="space-y-2">
          <Label for="invoke-headers">Headers, one per line</Label>
          <Textarea id="invoke-headers" data-testid="invoke-headers" bind:value={headers} placeholder="Accept: application/json" class="min-h-16 font-mono text-xs" autocomplete="off" spellcheck="false" aria-describedby="invoke-headers-help" />
          <p id="invoke-headers-help" class="text-xs text-muted-foreground">Logins, cookies, the host and forwarding headers are refused, so this tests what the app answers without a login.</p>
        </div>
        {#if hasBody}
          <div class="space-y-2">
            <Label for="invoke-body">Body</Label>
            <Textarea id="invoke-body" data-testid="invoke-body" bind:value={body} class="min-h-24 font-mono text-xs" spellcheck="false" />
          </div>
        {/if}
        {#if version !== ""}
          <p data-testid="invoke-effect" data-live={isLive} class="rounded-md border px-3 py-2 text-sm {isLive ? 'border-amber-500/40 bg-amber-500/5' : 'bg-muted/40 text-muted-foreground'}">
            {#if isLive}
              While the live version runs, this is a real request: what the app changes for it stays changed.
            {:else}
              Version {version} runs apart for this request, without the app's data, database, settings and secrets. It needs its grants, and a version whose start uses SQL cannot start here. If it has become live in the meantime, the server refuses the request.
            {/if}
          </p>
        {/if}
        {#if isLive && hasMoved}
          <div data-testid="invoke-outdated" class="grid justify-items-start gap-2 rounded-md border border-amber-500/40 bg-amber-500/5 px-3 py-2 text-sm">
            <p role="status">{app.name} has changed since you opened this form, or is another app by now. What you entered is kept, and nothing is sent to the live version until you go on from what is live now.</p>
            <Failure error={rereadProblem} variant="inline" testid="invoke-outdated-problem" />
            <Button data-testid="invoke-outdated-reread" variant="outline" size="sm" disabled={rereading || answer.pending} onclick={reread}>{rereading ? "Reading…" : "Use what is live now"}</Button>
          </div>
        {:else if isLive && !reviewed}
          <p data-testid="invoke-unidentified" role="status" class="text-sm text-muted-foreground">The server has not identified what is live yet, so nothing can be sent to it safely.</p>
        {/if}
        <Failure error={invalid} testid="invoke-invalid" />
        <Button data-testid="invoke-submit" type="submit" disabled={answer.pending || !isReady}><IconPlayerPlay /> {answer.pending ? "Sending…" : "Send request"}</Button>
      </form>
    </Card.Content>
  </Card.Root>
  <Failure error={answer.error && `${sent} gave no result. ${answer.error} — ${wasStale ? "The app did not get it." : wasLive ? "If the request changes something, look whether it did before you repeat it." : "It was for an isolated test, so the live version did not get it."}`} testid="invoke-error" />
  {#if answer.data}<InvokeResult answer={answer.data} {sent} />{/if}
</PageFrame>
