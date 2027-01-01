<script lang="ts">
  import { tick, untrack } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { Button } from "$lib/components/ui/button";
  import { Skeleton } from "$lib/components/ui/skeleton";
  import Failure from "$lib/components/atoms/Failure.svelte";
  import EmptyPanel from "$lib/components/molecules/EmptyPanel.svelte";
  import AppShell from "$lib/components/templates/AppShell.svelte";
  import type { App } from "./api";
  import ConsoleHeader from "./ConsoleHeader.svelte";
  import ConsoleProject from "./ConsoleProject.svelte";
  import ConsoleProjects from "./ConsoleProjects.svelte";
  import ConsoleSidebar from "./ConsoleSidebar.svelte";
  import { CREATE, type Unconfirmed } from "./deploy";
  import Deploy from "./Deploy.svelte";
  import { projectHref, projectsHref, router } from "./route.svelte";
  import type { Session } from "./session.svelte";

  /** Everything for who is signed in. It is mounted for one sign-in, so that nothing of it is left after. */
  let { session, ondisconnect }: { session: Session; ondisconnect: () => void } = $props();

  const POLL_EVERY = 10_000;
  const { can, refresh } = untrack(() => session);
  // Not followed: a panel from this sign-in must not act with the token of a later one.
  const api = untrack(() => session.api);

  /** Deployments without a clear answer. They outlive the form, and end with this sign-in. */
  const unconfirmed = new SvelteSet<Unconfirmed>();

  const route = $derived(router.route);
  const app = $derived(route.page === "project" ? session.apps?.find((one) => one.name === route.app) : undefined);

  /** What the last change did, for as long as the page that it is about is open. */
  let notice = $state.raw<{ href: string; text: string } | null>(null);
  const noticeHere = $derived(notice?.href === router.hash ? notice.text : undefined);
  let page = $state<HTMLElement | null>(null);

  let lastHash = router.hash;
  $effect(() => {
    const hash = router.hash;
    if (hash === lastHash) return;
    lastHash = hash;
    if (untrack(() => notice)?.href !== hash) notice = null;
    window.scrollTo(0, 0);
    // For who uses a keyboard or a screen reader, as a new page would.
    void tick().then(() => page?.focus({ preventScroll: true }));
  });

  $effect(() => {
    const poll = () => { if (!document.hidden) void session.poll(); };
    const timer = setInterval(poll, POLL_EVERY);
    document.addEventListener("visibilitychange", poll);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", poll);
    };
  });

  /** Called by the form while it is open, so the page is still the one that it was sent from. */
  async function deployed(app: App) {
    session.put(app);
    const href = projectHref(app.name);
    notice = { href, text: `Version ${app.version} of ${app.name} is deployed.` };
    router.go(href);
    await refresh();
  }

  function removed(name: string) {
    // Someone can have opened another page while the server was at it.
    if (route.page === "project" && route.app === name) {
      notice = { href: projectsHref, text: `${name} is removed.` };
      router.go(projectsHref, { replace: true });
    }
    session.drop(name);
    void refresh();
  }

  let isRetrying = $state(false);
  async function retry() {
    isRetrying = true;
    await refresh();
    isRetrying = false;
  }
</script>

<AppShell testid="console-shell">
  {#snippet sidebar()}<ConsoleSidebar {route} {app} {can} version={session.serverVersion} />{/snippet}
  {#snippet header()}
    <ConsoleHeader {route} health={session.health} problem={session.healthProblem} checks={can("GET /api/health")} {ondisconnect} />
  {/snippet}
  <div bind:this={page} tabindex="-1" class="flex min-w-0 flex-1 flex-col outline-none">
    {#if route.page === "projects"}
      <ConsoleProjects apps={session.apps} problem={session.appsProblem} notice={noticeHere} {can} {refresh} />
    {:else if route.page === "new"}
      <div data-testid="new-project-page" class="grid gap-4 px-4 py-4 lg:px-6">
        <h1 class="text-xl font-semibold tracking-tight">New project</h1>
        {#if can(CREATE)}
          <Deploy {api} {can} {unconfirmed} oncomplete={deployed} />
        {:else}
          <EmptyPanel testid="section-unsupported" message="This server cannot create a project without the risk of replacing one that has the same name. Update the server to create projects here." />
        {/if}
      </div>
    {:else}
      {#if session.appsProblem}
        <div class="grid justify-items-start gap-3 px-4 pt-4 lg:px-6">
          <Failure error={app ? `This page may be out of date. ${session.appsProblem}` : session.appsProblem} testid="project-error" />
          {#if !session.apps}<Button data-testid="project-retry" variant="outline" disabled={isRetrying} onclick={retry}>{isRetrying ? "Trying…" : "Try again"}</Button>{/if}
        </div>
      {/if}
      {#if app}
        {#key app.name}
          <ConsoleProject {app} view={route.view} notice={noticeHere} {api} {can} {refresh} {unconfirmed} oncomplete={deployed} onremoved={removed} />
        {/key}
      {:else if session.apps}
        <div data-testid="project-missing" class="grid justify-items-start gap-3 px-4 py-4 lg:px-6">
          <h1 class="text-xl font-semibold tracking-tight break-all">{route.app}</h1>
          <p class="text-sm text-muted-foreground">There is no project with this name on the server. It may have been removed, or never deployed successfully.</p>
          <Button data-testid="project-missing-back" variant="outline" href={projectsHref}>All projects</Button>
        </div>
      {:else if !session.appsProblem}
        <div data-testid="project-loading" role="status" aria-label="Loading the project" class="grid gap-4 px-4 py-4 lg:px-6">
          <Skeleton class="h-12 w-64" /><Skeleton class="h-48 rounded-xl" />
        </div>
      {/if}
    {/if}
  </div>
</AppShell>
