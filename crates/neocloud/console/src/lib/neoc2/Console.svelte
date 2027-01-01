<script lang="ts">
  import ConsoleConnect from "./ConsoleConnect.svelte";
  import ConsoleWorkspace from "./ConsoleWorkspace.svelte";
  import { projectsHref, router } from "./route.svelte";
  import { Session } from "./session.svelte";

  /** The console of one NeoCloud server. Stories pass a `session` that answers from memory. */
  let { session = new Session() }: { session?: Session } = $props();

  /** The address names the open project, so leaving on purpose clears it. After a refused token it stays, to go on from there. */
  function leave() {
    session.disconnect();
    router.go(projectsHref, { replace: true });
  }
</script>

<svelte:head>{#if session.phase !== "connected"}<title>Connect · NeoCloud</title>{/if}</svelte:head>

{#if session.phase === "connected"}
  <ConsoleWorkspace {session} ondisconnect={leave} />
{:else}
  <ConsoleConnect connecting={session.phase === "connecting"} problem={session.problem} onconnect={(token) => session.connect(token)} oncancel={session.disconnect} />
{/if}
