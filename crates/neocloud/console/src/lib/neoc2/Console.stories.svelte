<script module lang="ts">
  import { defineMeta } from "@storybook/addon-svelte-csf";
  import { expect, userEvent, within } from "storybook/test";
  import Console from "./Console.svelte";
  import { type Options, STORY_TOKEN, olderOperations, serverInMemory } from "./ConsoleFixtures";
  import { router } from "./route.svelte";
  import { Session } from "./session.svelte";

  /** The console as the server embeds it, on a server in memory: no network. Deploying, rolling back and removing work in it. */
  const { Story } = defineMeta({ title: "NeoC2/Console", component: Console, parameters: { layout: "fullscreen" } });

  let session = new Session(serverInMemory());

  /** Opens `hash` on a new server, signed in unless `token` is null. */
  const at = (hash: string, options: Options = {}, token: string | null = STORY_TOKEN) => async () => {
    router.hash = hash;
    session = new Session(serverInMemory(options));
    if (token === null) return;
    const connecting = session.connect(token);
    if (!options.isLoading) await connecting;
  };
</script>

{#snippet template()}<Console {session} />{/snippet}

<!-- The token is “story-token”. -->
<Story name="Connect" beforeEach={at("#/", {}, null)} {template} />
<Story name="Token refused" beforeEach={at("#/", {}, "wrong")} {template} />
<Story name="Token expired" beforeEach={at("#/p/shop", { isExpired: true })} {template} />
<Story name="Projects" beforeEach={at("#/")} {template} />
<Story name="No projects" beforeEach={at("#/", { apps: [] })} {template} />
<Story name="Projects loading" beforeEach={at("#/", { isLoading: true })} {template} />
<Story name="Projects unavailable" beforeEach={at("#/", { listProblem: "the server can't list its apps now" })} {template} />
<Story name="Database down" beforeEach={at("#/", { isDatabaseDown: true })} {template} />
<Story name="New project" beforeEach={at("#/new")} {template} />
<Story name="A project" beforeEach={at("#/p/shop")} {template} />
<Story name="A failed project" beforeEach={at("#/p/invoices")} {template} />
<Story name="A project's versions" beforeEach={at("#/p/guestbook/deployments")} {template} />
<Story name="A project's access" beforeEach={at("#/p/shop/access")} {template} />
<Story name="Removal not confirmed" beforeEach={at("#/p/shop", { removalProblem: "the database of the server did not confirm the change" })} {template} />
<Story name="Project not there" beforeEach={at("#/p/gone")} {template} />
<Story name="Deployment not confirmed" beforeEach={at("#/new", { losesDeployments: true })} {template} play={async ({ canvasElement }: { canvasElement: HTMLElement }) => {
  const canvas = within(canvasElement);
  await userEvent.type(await canvas.findByTestId("app-name"), "blog");
  await userEvent.click(canvas.getByTestId("deploy-submit"));
  await expect(await canvas.findByTestId("deploy-unconfirmed-app")).toHaveTextContent("Version 1, running");
  // Leaving the page is no review.
  router.go("#/");
  await canvas.findByTestId("projects-page");
  router.go("#/new");
  await expect(await canvas.findByTestId("deploy-unconfirmed")).toHaveTextContent("blog");
  await expect(canvas.getByTestId("deploy-unconfirmed-accept")).toBeDisabled();
  await expect(canvas.getByTestId("deploy-submit")).toBeDisabled();
}} />
<Story name="New project on an older server" beforeEach={at("#/new", { can: olderOperations })} {template} />
<Story name="Older server" beforeEach={at("#/p/shop", { can: olderOperations })} {template} />
<Story name="Section not offered" beforeEach={at("#/p/shop/access", { can: olderOperations })} {template} />
