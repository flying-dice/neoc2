<script module lang="ts">
  import { defineMeta } from "@storybook/addon-svelte-csf";
  import Notice from "./Notice.svelte";

  /** A success line in green: what the last action did. */
  const { Story } = defineMeta({ title: "Atoms/Notice", component: Notice });
</script>

<Story name="Success">{#snippet template()}<Notice>Version 4 of notes is deployed.</Notice>{/snippet}</Story>
