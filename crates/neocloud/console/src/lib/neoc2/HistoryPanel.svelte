<script lang="ts" module>
  /** A rollback changes the live version, which mounts this screen anew. So what it did waits here for the new one. */
  let done: { app: string; version: number; at: number } | undefined;

  function takeDone(app: string, version: number): number | undefined {
    const last = done;
    done = undefined;
    const isIt = last?.app === app && last.version === version && Date.now() - last.at < 30_000;
    return isIt ? version : undefined;
  }
</script>

<script lang="ts">
  import { IconArrowBackUp, IconRefresh } from "@tabler/icons-svelte-runes";
  import { onMount, untrack } from "svelte";
  import Empty from "$lib/components/atoms/Empty.svelte";
  import Surface from "$lib/components/atoms/Surface.svelte";
  import StatusBadge from "$lib/components/molecules/StatusBadge.svelte";
  import PageFrame from "$lib/components/templates/PageFrame.svelte";
  import { Button } from "$lib/components/ui/button";
  import * as Dialog from "$lib/components/ui/dialog";
  import { Skeleton } from "$lib/components/ui/skeleton";
  import * as Table from "$lib/components/ui/table";
  import { ago } from "$lib/format";
  import type { PanelProps } from "./api";
  import { Loader } from "./InspectLoader.svelte";
  import { isRefusal, messageOf, OPERATIONS, pathOf, seconds, when, type Deployment } from "./InspectTypes";

  /** Every version, the newest first, and the way back to an earlier one. */
  let { app, api, can, refresh }: PanelProps = $props();

  const base = untrack(() => pathOf(app.name));
  const history = new Loader<{ deployments: Deployment[] }>();
  const versions = $derived(history.data?.deployments ?? []);
  const live = $derived(versions.find((version) => version.live)?.version);
  const canRollBack = $derived(can(OPERATIONS.rollback));

  let asked = $state<number>();
  let open = $state(false);
  let busy = $state<number>();
  let failure = $state<string>();
  let restored = $state(untrack(() => takeDone(app.name, app.version)));
  let isMounted = false;

  const load = () => history.load((signal) => api<{ deployments: Deployment[] }>(`${base}/deployments`, { signal }));
  onMount(() => {
    isMounted = true;
    void load();
    return () => {
      isMounted = false;
      history.stop();
    };
  });

  function ask(version: number) {
    asked = version;
    failure = undefined;
    restored = undefined;
    open = true;
  }

  /** Never repeats by itself: after some failures nobody knows whether the change was made. */
  async function rollBack() {
    if (asked === undefined || busy !== undefined) return;
    const version = asked;
    // Taken now, because this screen can be gone by the time that the server answers.
    const name = app.name;
    const update = refresh;
    busy = version;
    try {
      await api(`${base}/rollback`, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ version }) });
      if (isMounted) {
        restored = version;
        done = { app: name, version, at: Date.now() };
      }
    } catch (error) {
      failure = isRefusal(error)
        ? `Version ${version} did not go live: ${messageOf(error)}`
        : `The rollback to version ${version} was not confirmed: ${messageOf(error)} — Check which version is live before you try again.`;
    }
    open = false;
    busy = undefined;
    if (isMounted) await load();
    try {
      await update();
    } catch {
      // The history is from the server, so this screen is right even if the list of apps is not.
    }
  }
</script>

<PageFrame testid="deployments-page" title="Deployments" description="Every version of this app, the newest first. A version keeps its number and its files." error={failure ?? history.error}
  notice={restored === undefined ? undefined : `Version ${restored} is live again.`}>
  {#snippet actions()}
    <Button data-testid="refresh-deployments" variant="outline" size="sm" disabled={history.pending || busy !== undefined} onclick={load}><IconRefresh /> {history.pending ? "Refreshing…" : "Refresh"}</Button>
  {/snippet}
  {#if history.data}
    <Surface testid="history-table">
      {#if versions.length === 0}
        <Empty testid="history-empty">No versions yet.</Empty>
      {:else}
        <Table.Root>
          <Table.Header>
            <Table.Row>
              <Table.Head>Version</Table.Head><Table.Head>Deployed</Table.Head><Table.Head>Last went live</Table.Head>
              {#if canRollBack}<Table.Head><span class="sr-only">Actions</span></Table.Head>{/if}
            </Table.Row>
          </Table.Header>
          <Table.Body>
            {#each versions as item (item.version)}
              <Table.Row data-testid="history-row-{item.version}" data-live={item.live}>
                <Table.Cell class="font-mono">{item.version}{#if item.live}<StatusBadge testid="history-row-{item.version}-live" class="ml-2 gap-1 font-sans" tone="ok">live</StatusBadge>{/if}</Table.Cell>
                <Table.Cell class="text-muted-foreground" title={when(item.deployed_at)}>{ago(seconds(item.deployed_at))}</Table.Cell>
                <Table.Cell class="text-muted-foreground" title={when(item.live_at)}>{ago(seconds(item.live_at))}</Table.Cell>
                {#if canRollBack}
                  <Table.Cell class="text-right">
                    {#if !item.live}
                      <Button data-testid="rollback-{item.version}" size="sm" variant="outline" disabled={busy !== undefined || history.pending} onclick={() => ask(item.version)} aria-label="Roll back to version {item.version}">
                        <IconArrowBackUp /> Roll back
                      </Button>
                    {/if}
                  </Table.Cell>
                {/if}
              </Table.Row>
            {/each}
          </Table.Body>
        </Table.Root>
      {/if}
    </Surface>
  {:else if history.pending}
    <Skeleton data-testid="history-loading" class="h-48" />
  {/if}
</PageFrame>

<Dialog.Root bind:open={() => open, (next) => { if (busy === undefined) open = next; }}>
  <Dialog.Content data-testid="rollback-dialog" showCloseButton={busy === undefined}>
    <Dialog.Header>
      <Dialog.Title data-testid="rollback-dialog-title">Roll back {app.name} to version {asked}?</Dialog.Title>
      <Dialog.Description data-testid="rollback-dialog-message">
        Version {asked} replaces {live === undefined ? "the live version" : `version ${live}`} for everyone once it runs.
      </Dialog.Description>
    </Dialog.Header>
    <ul class="list-disc space-y-1 pl-5 text-sm text-muted-foreground">
      <li>The app keeps its current data, grants, settings and secrets.</li>
      <li><code>main.luau</code> runs again, with everything that it writes.</li>
      <li>If version {asked} does not start, the live version stays.</li>
      <li>This can take minutes, because changes on a server wait for each other.</li>
    </ul>
    <Dialog.Footer>
      <Button data-testid="cancel-rollback" variant="outline" disabled={busy !== undefined} onclick={() => (open = false)}>Cancel</Button>
      <Button data-testid="confirm-rollback" disabled={busy !== undefined} onclick={rollBack}><IconArrowBackUp /> {busy === undefined ? `Roll back to version ${asked}` : "Rolling back…"}</Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>
