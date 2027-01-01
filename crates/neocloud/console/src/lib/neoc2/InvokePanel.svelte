<script lang="ts">
  import { IconPlayerPlay } from "@tabler/icons-svelte-runes";
  import { onMount, untrack } from "svelte";
  import Failure from "$lib/components/atoms/Failure.svelte";
  import PageFrame from "$lib/components/templates/PageFrame.svelte";
  import { Button } from "$lib/components/ui/button";
  import * as Card from "$lib/components/ui/card";
  import { Input } from "$lib/components/ui/input";
  import { Label } from "$lib/components/ui/label";
  import { Textarea } from "$lib/components/ui/textarea";
  import type { PanelProps } from "./api";
  import { Loader } from "./InspectLoader.svelte";
  import { messageOf, OPERATIONS, pathOf, type Deployment, type InvokeAnswer } from "./InspectTypes";
  import { readHeaders } from "./InvokeHeaders";
  import InvokeResult from "./InvokeResult.svelte";

  /** Sends one request to a version of the app through the API, and shows what came of it. */
  let { app, api, can }: PanelProps = $props();

  const LIVE = "live";
  const base = untrack(() => pathOf(app.name));
  const versions = new Loader<{ deployments: Deployment[] }>();
  const others = $derived(versions.data?.deployments.filter((version) => !version.live) ?? []);
  const answer = new Loader<InvokeAnswer>();

  let version = $state(LIVE);
  let method = $state("GET");
  let path = $state("/");
  let headers = $state("");
  let body = $state("");
  let invalid = $state<string>();
  /** What the answer belongs to, because the form can have changed since. */
  let sent = $state("");
  let wasLive = $state(true);
  const hasBody = $derived(method !== "GET" && method !== "HEAD");
  const isLive = $derived(version === LIVE);
  const canIsolate = $derived(can(OPERATIONS.invokeIsolated));

  onMount(() => {
    if (canIsolate && can(OPERATIONS.deployments)) void versions.load((signal) => api<{ deployments: Deployment[] }>(`${base}/deployments`, { signal }));
    return () => {
      versions.stop();
      answer.stop();
    };
  });

  async function send(event: SubmitEvent) {
    event.preventDefault();
    if (answer.pending) return;
    invalid = undefined;
    // `invoke` would run a version that has become live on the data of the app, so it is never used for a chosen one.
    if (!isLive && !canIsolate) {
      invalid = "This server cannot test a version in isolation.";
      return;
    }
    const operation = isLive ? "invoke" : "invoke-isolated";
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
    const content = JSON.stringify(request);
    await answer.load((signal) => api<InvokeAnswer>(`${base}/${operation}`, { method: "POST", headers: { "Content-Type": "application/json" }, body: content, signal }), true);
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
              <option value={LIVE}>{app.version} (live)</option>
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
        <p data-testid="invoke-effect" data-live={isLive} class="rounded-md border px-3 py-2 text-sm {isLive ? 'border-amber-500/40 bg-amber-500/5' : 'bg-muted/40 text-muted-foreground'}">
          {#if isLive}
            While the live version runs, this is a real request: what the app changes for it stays changed.
          {:else}
            Version {version} runs apart for this request, without the app's data, database, settings and secrets. It needs its grants, and a version whose start uses SQL cannot start here. If it has become live in the meantime, the server refuses the request.
          {/if}
        </p>
        <Failure error={invalid} testid="invoke-invalid" />
        <Button data-testid="invoke-submit" type="submit" disabled={answer.pending}><IconPlayerPlay /> {answer.pending ? "Sending…" : "Send request"}</Button>
      </form>
    </Card.Content>
  </Card.Root>
  <Failure error={answer.error && `${sent} gave no result. ${answer.error} — ${wasLive ? "If the request changes something, look whether it did before you repeat it." : "It was for an isolated test, so the live version did not get it."}`} testid="invoke-error" />
  {#if answer.data}<InvokeResult answer={answer.data} {sent} />{/if}
</PageFrame>
