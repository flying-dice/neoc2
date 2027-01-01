<script module lang="ts">
  import { defineMeta } from "@storybook/addon-svelte-csf";
  import { expect, screen, userEvent, waitFor, within } from "storybook/test";
  import Console from "./Console.svelte";
  import { type Options, STORY_TOKEN, olderOperations, oldestOperations, serverInMemory, unguardedOperations } from "./ConsoleFixtures";
  import { router } from "./route.svelte";
  import { Session } from "./session.svelte";

  /** The console as the server embeds it, on a server in memory: no network. Deploying, rolling back and removing work in it. */
  const { Story } = defineMeta({ title: "NeoC2/Console", component: Console, parameters: { layout: "fullscreen" } });

  let server = serverInMemory();
  let session = new Session(server);
  /** What another operator does on the same server. */
  const elsewhere = (method: string, path: string) => server(path, { method, headers: { authorization: `Bearer ${STORY_TOKEN}` } });

  /** Opens `hash` on a new server, signed in unless `token` is null. */
  const at = (hash: string, options: Options = {}, token: string | null = STORY_TOKEN) => async () => {
    router.hash = hash;
    server = serverInMemory(options);
    session = new Session(server);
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
<Story name="Recreated while asking to remove" beforeEach={at("#/p/status-page")} {template} play={async ({ canvasElement }: { canvasElement: HTMLElement }) => {
  const canvas = within(canvasElement);
  await userEvent.click(await canvas.findByTestId("remove-project"));
  await expect(await screen.findByTestId("confirm-remove")).toBeEnabled();
  // The same name and version again, but not the same app.
  await elsewhere("DELETE", "/api/apps/status-page");
  await elsewhere("POST", "/api/apps/status-page/create");
  await userEvent.click(screen.getByTestId("confirm-remove"));
  await expect(await screen.findByTestId("remove-outdated")).toBeVisible();
  await expect(screen.getByTestId("remove-error")).toHaveTextContent("Nothing was removed");
  await expect(screen.getByTestId("confirm-remove")).toBeDisabled();
  await userEvent.click(screen.getByTestId("remove-reread"));
  await waitFor(() => expect(screen.getByTestId("confirm-remove")).toBeEnabled());
  await userEvent.click(screen.getByTestId("confirm-remove"));
  await expect(await canvas.findByTestId("projects-notice")).toHaveTextContent("status-page is removed");
}} />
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
<Story name="Recreated while deploying" beforeEach={at("#/p/status-page/deploy")} {template} play={async ({ canvasElement }: { canvasElement: HTMLElement }) => {
  const canvas = within(canvasElement);
  await userEvent.type(await canvas.findByTestId("app-code"), "return 1");
  await expect(canvas.getByTestId("deploy-submit")).toBeEnabled();
  // The same name and version again, but not the same app.
  await elsewhere("DELETE", "/api/apps/status-page");
  await elsewhere("POST", "/api/apps/status-page/create");
  await session.poll();
  await expect(await canvas.findByTestId("deploy-outdated")).toBeVisible();
  await expect(canvas.getByTestId("deploy-submit")).toBeDisabled();
  await expect(canvas.getByTestId("app-code")).toHaveValue("return 1");
}} />
<Story name="Deployed twice" beforeEach={at("#/p/shop/deploy")} {template} play={async ({ canvasElement }: { canvasElement: HTMLElement }) => {
  const canvas = within(canvasElement);
  for (const version of [13, 14]) {
    router.go("#/p/shop/deploy");
    await userEvent.type(await canvas.findByTestId("app-code"), "return 1");
    await waitFor(() => expect(canvas.getByTestId("deploy-submit")).toBeEnabled());
    await userEvent.click(canvas.getByTestId("deploy-submit"));
    await waitFor(() => expect(canvas.getByTestId("project-notice")).toHaveTextContent(`Version ${version} of shop`));
  }
}} />
<Story name="New project on an older server" beforeEach={at("#/new", { can: olderOperations })} {template} />
<Story name="Server without guarded changes" beforeEach={at("#/p/shop/access", { can: unguardedOperations })} {template} play={async ({ canvasElement }: { canvasElement: HTMLElement }) => {
  const canvas = within(canvasElement);
  await expect(await canvas.findByTestId("access-read-only")).toBeVisible();
  await expect(canvas.queryByTestId("save-access")).toBeNull();
  await expect(canvas.queryByTestId("remove-project")).toBeNull();
}} />
<Story name="Older server" beforeEach={at("#/p/shop", { can: olderOperations })} {template} />
<Story name="New version on an older server" beforeEach={at("#/p/shop/deploy", { can: olderOperations })} {template} />
<Story name="New version on the oldest server" beforeEach={at("#/p/shop/deploy", { can: oldestOperations })} {template} />
<Story name="Section not offered" beforeEach={at("#/p/shop/access", { can: olderOperations })} {template} />
