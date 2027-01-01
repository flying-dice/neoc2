<script module lang="ts">
  import { defineMeta } from "@storybook/addon-svelte-csf";
  import { IconPlus } from "@tabler/icons-svelte-runes";
  import { Button } from "$lib/components/ui/button";
  import ProjectsToolbar from "./ProjectsToolbar.svelte";

  /** The "Projects" heading with the count, a search box and, at the top right, the page's actions. */
  const { Story } = defineMeta({ title: "Organisms/ProjectsToolbar", component: ProjectsToolbar });
</script>

<Story name="With a count" args={{ count: 4, query: "" }} />
<Story name="Loading" args={{ count: undefined }} />
<Story name="Searching" args={{ count: 4, query: "not" }} />
<Story name="With New project" args={{ count: 4, query: "" }}>
  {#snippet template(args)}
    <ProjectsToolbar {...args}>
      {#snippet actions()}<Button data-testid="story-new-project" href="#/new"><IconPlus />New project</Button>{/snippet}
    </ProjectsToolbar>
  {/snippet}
</Story>
