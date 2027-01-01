<script lang="ts">
  import Stat from "$lib/components/molecules/Stat.svelte";
  import { Badge } from "$lib/components/ui/badge";
  import { slug } from "$lib/testid";
  import { when, type DeploymentDetail } from "./InspectTypes";

  /** What the server knows about one version, but for its files. */
  let { detail, testid }: { detail: DeploymentDetail; testid: string } = $props();
  /** A manifest can name a module twice, also as `neocloud:http` and `@neocloud/http`, and the server keeps both. */
  const modules = $derived([...new Set(detail.apis ?? [])]);
</script>

<div data-testid={testid} class="grid gap-4 text-sm sm:grid-cols-3">
  <Stat label="Entry file" testid="{testid}-entry"><code class="text-xs break-all">{detail.entry}</code></Stat>
  <Stat label="Deployed" testid="{testid}-deployed">{when(detail.deployed_at)}</Stat>
  <Stat label="Last went live" testid="{testid}-live-at">{when(detail.live_at)}</Stat>
  <div class="sm:col-span-3">
    <Stat label="Modules it requests" testid="{testid}-apis">
      {#if detail.apis === null}
        No <code>neocloud.json</code>, so this version names none.
      {:else if detail.apis.length === 0}
        None
      {:else}
        <span class="mt-1 flex flex-wrap gap-1">
          {#each modules as module (module)}<Badge data-testid="{testid}-api-{slug(module)}" variant="outline" class="font-mono">{module}</Badge>{/each}
        </span>
      {/if}
    </Stat>
  </div>
</div>
