<script lang="ts">
  import Releases from "./Releases.svelte";
  import { panel, type Options } from "./ReleasesFixtures";

  /** For stories only: the Releases panel on an API in memory, which starts anew with each mount. As in the shell, only a refresh brings what the list of apps says, and another version mounts the panel again. */
  let options: Options = $props();

  // svelte-ignore state_referenced_locally
  const fixed = panel(options);
  let app = $state.raw({ ...fixed.app });
  const refresh = async () => { app = { ...fixed.app }; };
</script>

{#key app.version}<Releases {...fixed} {app} {refresh} />{/key}
