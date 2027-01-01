<script lang="ts">
  import { untrack } from "svelte";
  import Inspect from "./Inspect.svelte";
  import { server, type Scenario } from "./InspectFixtures";
  import type { Section } from "./InspectTypes";

  /** For stories only: a screen on a server of its own, with an app that is read anew on `refresh`, as in the console. */
  let { section, scenario = {} }: { section: Section; scenario?: Scenario } = $props();
  const fake = untrack(() => server(scenario));
  let app = $state.raw(fake.app());
</script>

<Inspect {app} {section} api={fake.api} can={fake.can} refresh={async () => { app = fake.app(); }} />
