<script lang="ts" module>
  /** A rollback changes the live version, which mounts this screen anew. So what it did waits here for the new one. */
  let done: { app: string; version: number; at: number } | undefined;

  function takeDone(app: string, version: number): number | undefined {
    const last = done;
    done = undefined;
    const isIt = last?.app === app && last.version === version && Date.now() - last.at < 30_000;
    return isIt ? version : undefined;
  }

  /** Why a rollback was not made, while the shell refreshes: if another version is live by then, that also mounts this screen anew. */
  let carried: { app: string; text: string } | undefined;
</script>

<script lang="ts">
  import { IconArrowBackUp, IconRefresh } from "@tabler/icons-svelte-runes";
  import { onMount, tick, untrack } from "svelte";
  import Empty from "$lib/components/atoms/Empty.svelte";
  import Surface from "$lib/components/atoms/Surface.svelte";
  import StatusBadge from "$lib/components/molecules/StatusBadge.svelte";
  import PageFrame from "$lib/components/templates/PageFrame.svelte";
  import { Button } from "$lib/components/ui/button";
  import * as Dialog from "$lib/components/ui/dialog";
  import { Skeleton } from "$lib/components/ui/skeleton";
  import * as Table from "$lib/components/ui/table";
  import { ago } from "$lib/format";
  import { REVISION_HEADER, isStale, revisionOf, type PanelProps } from "./api";
  import { Loader } from "./InspectLoader.svelte";
  import { isRefusal, messageOf, OPERATIONS, pathOf, seconds, when, type Deployment } from "./InspectTypes";

  /** Every version, the newest first, and the way back to an earlier one. */
  let { app, api, can, refresh }: PanelProps = $props();

  const base = untrack(() => pathOf(app.name));
  /** The history with the revision that was live before it was read. If that is still live at a rollback, this is its history. */
  const history = new Loader<{ deployments: Deployment[]; revision?: string }>();
  const versions = $derived(history.data?.deployments ?? []);
  const live = $derived(versions.find((version) => version.live)?.version);
  const reviewed = $derived(history.data?.revision);
  const canRollBack = $derived(can(OPERATIONS.rollback));

  /** What the question is about, kept as it was shown, whatever is live by the time of the answer. */
  let asked = $state.raw<{ version: number; live?: number; revision: string }>();
  let open = $state(false);
  let busy = $state<number>();
  let failure = $state(untrack(() => (carried?.app === app.name ? carried.text : undefined)));
  let restored = $state(untrack(() => takeDone(app.name, app.version)));
  let isMounted = false;

  function load() {
    const revision = revisionOf(app);
    return history.load(async (signal) => ({ ...(await api<{ deployments: Deployment[] }>(`${base}/deployments`, { signal })), revision }));
  }
  onMount(() => {
    isMounted = true;
    return () => {
      isMounted = false;
      history.stop();
    };
  });
  /** Each poll brings another `app` object. This only changes when the revision does. */
  const current = $derived(revisionOf(app));
  // The same version can be another app by now, with another history. An open question keeps what it is about.
  $effect(() => {
    void current;
    untrack(() => void load());
  });

  function ask(version: number) {
    if (!reviewed) return;
    asked = { version, live, revision: reviewed };
    failure = undefined;
    restored = undefined;
    open = true;
  }

  /** Never repeats by itself: after some failures nobody knows whether the change was made. */
  async function rollBack() {
    if (asked === undefined || busy !== undefined) return;
    const { version, revision } = asked;
    // Taken now, because this screen can be gone by the time that the server answers.
    const name = app.name;
    const update = refresh;
    busy = version;
    try {
      await api(`${base}/guarded/rollback`, { method: "POST", headers: { "Content-Type": "application/json", [REVISION_HEADER]: revision }, body: JSON.stringify({ version }) });
      if (isMounted) {
        restored = version;
        done = { app: name, version, at: Date.now() };
      }
    } catch (error) {
      failure = isStale(error)
        ? `Nothing has changed: ${name} is not what it was when you were asked about version ${version}. Review its versions again before you roll back.`
        : isRefusal(error)
          ? `Version ${version} did not go live: ${messageOf(error)}`
          : `The rollback to version ${version} was not confirmed: ${messageOf(error)} — Check which version is live before you try again.`;
    }
    open = false;
    busy = undefined;
    if (isMounted) await load();
    const mine = isMounted && failure ? { app: name, text: failure } : undefined;
    if (mine) carried = mine;
    try {
      await update();
    } catch {
      // The history is from the server, so this screen is right even if the list of apps is not.
    }
    await tick();
    if (mine && carried === mine) carried = undefined;
  }
</script>

<PageFrame testid="deployments-page" title="Deployments" description="Every version of this app, the newest first. A version keeps its number and its files." error={failure ?? history.error}
  notice={restored === undefined ? undefined : `Version ${restored} is live again.`}>
  {#snippet actions()}
    <Button data-testid="refresh-deployments" variant="outline" size="sm" disabled={history.pending || busy !== undefined} onclick={load}><IconRefresh /> {history.pending ? "Refreshing…" : "Refresh"}</Button>
  {/snippet}
  {#if !canRollBack}
    <p data-testid="history-rollback-unsupported" class="text-sm text-muted-foreground">This server cannot roll back without the risk of undoing what someone else has changed. Update the server to roll back here.</p>
  {:else if history.data && !reviewed}
    <p data-testid="history-unidentified" role="status" class="text-sm text-muted-foreground">The server has not identified what is live yet, so nothing can be rolled back safely.</p>
  {/if}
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
                      <Button data-testid="rollback-{item.version}" size="sm" variant="outline" disabled={busy !== undefined || history.pending || !reviewed} onclick={() => ask(item.version)} aria-label="Roll back to version {item.version}">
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
      <Dialog.Title data-testid="rollback-dialog-title">Roll back {app.name} to version {asked?.version}?</Dialog.Title>
      <Dialog.Description data-testid="rollback-dialog-message">
        Version {asked?.version} replaces {asked?.live === undefined ? "the live version" : `version ${asked.live}`} for everyone once it runs.
      </Dialog.Description>
    </Dialog.Header>
    <ul class="list-disc space-y-1 pl-5 text-sm text-muted-foreground">
      <li>The app keeps its current data, grants, settings and secrets.</li>
      <li><code>main.luau</code> runs again, with everything that it writes.</li>
      <li>If version {asked?.version} does not start, the live version stays.</li>
      <li>If someone else changes the app before this arrives, the server refuses it and nothing changes.</li>
      <li>This can take minutes, because changes on a server wait for each other.</li>
    </ul>
    <Dialog.Footer>
      <Button data-testid="cancel-rollback" variant="outline" disabled={busy !== undefined} onclick={() => (open = false)}>Cancel</Button>
      <Button data-testid="confirm-rollback" disabled={busy !== undefined} onclick={rollBack}><IconArrowBackUp /> {busy === undefined ? `Roll back to version ${asked?.version}` : "Rolling back…"}</Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>
