<script lang="ts">
  import Releases from "./Releases.svelte";
  import { panel, type Options } from "./ReleasesFixtures";

  /** For stories only: the Releases panel on an API in memory, which starts anew with each mount. As in the shell, a refresh mounts the panel again. */
  let options: Options = $props();

  // svelte-ignore state_referenced_locally
  const fixed = panel(options);
  let version = $state(fixed.app.version);
  const refresh = async () => { version += 1; };
</script>

{#key version}<Releases {...fixed} app={{ ...fixed.app, version }} {refresh} />{/key}
