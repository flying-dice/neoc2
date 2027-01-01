<script module lang="ts">
  import { defineMeta } from "@storybook/addon-svelte-csf";
  import { expect, screen, userEvent, waitFor, within } from "storybook/test";
  import InspectDemo from "./InspectDemo.svelte";
  import { LOGS } from "./InspectFixtures";
  import { OPERATIONS } from "./InspectTypes";

  /** One app: how it is, what is in its versions, its history with a rollback, its logs, and a test request. */
  const { Story } = defineMeta({ title: "NeoC2/Inspect", component: InspectDemo, args: { section: "overview" } });
  type Play = { canvasElement: HTMLElement };

  async function rollBack({ canvasElement }: Play) {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByTestId("rollback-1"));
    // The dialog is at the end of the page, outside of the canvas.
    await userEvent.click(await screen.findByTestId("confirm-rollback"));
  }
  async function send({ canvasElement }: Play) {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByTestId("invoke-submit"));
    return canvas;
  }
  async function sendTo2(context: Play) {
    const canvas = within(context.canvasElement);
    await canvas.findByRole("option", { name: "2" });
    await userEvent.selectOptions(canvas.getByTestId("invoke-version"), "2");
    return send(context);
  }
</script>

<Story name="Overview" />
<Story name="Overview of a failed app" args={{ scenario: { state: "failed", problem: { id: 7, at: "2026-12-29T16:00:00Z", level: "error", event: "start_failed", version: 3, message: "the version did not start with the server: a grant is missing or a secret cannot be read: review the access of the app", reason: "not_allowed" } } }} />
<Story name="Overview that fails to load" args={{ scenario: { refusals: { [OPERATIONS.app]: "The server could not be reached.", [OPERATIONS.deployment]: "the database of the server fails: it cannot give the version now" } } }} />

<Story name="Code" args={{ section: "code" }} />
<Story name="Code of an earlier version" args={{ section: "code" }} play={async ({ canvasElement }) => {
  const canvas = within(canvasElement);
  await canvas.findByRole("option", { name: "1" });
  await userEvent.selectOptions(canvas.getByTestId("code-version"), "1");
  await waitFor(() => expect(canvas.getByTestId("code-detail-version")).toHaveTextContent("Version 1"));
  expect(canvas.getAllByTestId("code-file").map((file) => file.dataset.path)).toEqual(["main.luau"]);
}} />

<Story name="Code with a module that is named twice" args={{ section: "code", scenario: { apis: ["@neocloud/http", "@neocloud/kv", "@neocloud/http"] } }} play={async ({ canvasElement }) => {
  const canvas = within(canvasElement);
  await waitFor(() => expect(canvas.getAllByTestId("code-facts-api-neocloud-http")).toHaveLength(1));
  expect(canvas.getByTestId("code-facts-api-neocloud-kv")).toBeVisible();
}} />

<Story name="Code with its source" args={{ section: "code" }} play={async ({ canvasElement }) => {
  const canvas = within(canvasElement);
  await userEvent.click(await canvas.findByTestId("code-view"));
  await waitFor(() => expect(canvas.getByTestId("code-source").textContent).toContain("http.on_request"));
}} />

<Story name="Deployments" args={{ section: "deployments" }} />
<Story name="Deployments after a rollback" args={{ section: "deployments" }} play={async (context) => {
  await rollBack(context);
  const canvas = within(context.canvasElement);
  // All at once, because the screen is mounted anew for the other version and reads the history again.
  await waitFor(() => {
    expect(canvas.getByTestId("deployments-page-notice")).toHaveTextContent("Version 1 is live again.");
    expect(canvas.getByTestId("history-row-1")).toHaveAttribute("data-live", "true");
    expect(canvas.getByTestId("history-row-3")).toHaveAttribute("data-live", "false");
  });
}} />
<Story name="Deployments after a refused rollback" args={{ section: "deployments", scenario: { refusals: { [OPERATIONS.rollback]: "the app needs `@neocloud/kv`, which it is not granted. Nothing has changed." } } }} play={async (context) => {
  await rollBack(context);
  const canvas = within(context.canvasElement);
  await waitFor(() => expect(canvas.getByTestId("deployments-page-error")).toHaveTextContent("@neocloud/kv"));
  expect(canvas.getByTestId("history-row-3")).toHaveAttribute("data-live", "true");
}} />
<Story name="Deployments of an app that was made again" args={{ section: "deployments", scenario: { recreated: true } }} play={async (context) => {
  await rollBack(context);
  const canvas = within(context.canvasElement);
  await waitFor(() => expect(canvas.getByTestId("deployments-page-error")).toHaveTextContent("Nothing has changed"));
  expect(canvas.getByTestId("history-row-3")).toHaveAttribute("data-live", "true");
  // Only another question, about what is live now, gets through.
  await waitFor(() => expect(screen.queryByTestId("rollback-dialog")).toBeNull());
  await waitFor(() => expect(canvas.getByTestId("rollback-1")).toBeEnabled());
  await rollBack(context);
  await waitFor(() => expect(canvas.getByTestId("deployments-page-notice")).toHaveTextContent("Version 1 is live again."));
}} />
<Story name="Deployments without rollback" args={{ section: "deployments", scenario: { without: [OPERATIONS.rollback] } }} play={async ({ canvasElement }) => {
  const canvas = within(canvasElement);
  await canvas.findByTestId("history-row-1");
  expect(canvas.getByTestId("history-rollback-unsupported")).toBeVisible();
  expect(canvas.queryByTestId("rollback-1")).toBeNull();
}} />
<Story name="Deployments that load" args={{ section: "deployments", scenario: { hangs: true } }} />

<Story name="Logs" args={{ section: "logs" }} />
<Story name="Logs without source lines" args={{ section: "logs", scenario: { logs: LOGS.map(({ location: _, ...entry }) => entry) } }} />
<Story name="Logs with nothing yet" args={{ section: "logs", scenario: { logs: [] } }} />
<Story name="Logs on a server without them" args={{ section: "logs", scenario: { without: [OPERATIONS.logs] } }} />

<Story name="Test request" args={{ section: "invoke" }} play={async (context) => {
  const canvas = await send(context);
  await waitFor(() => expect(canvas.getByTestId("invoke-status")).toHaveTextContent("200"));
  expect(canvas.getByTestId("invoke-response")).toHaveTextContent("pears");
}} />
<Story name="Test request to an earlier version" args={{ section: "invoke" }} play={async (context) => {
  const canvas = await sendTo2(context);
  await waitFor(() => expect(canvas.getByTestId("invoke-answered-version")).toHaveTextContent("2"));
  expect(canvas.getByTestId("invoke-effect")).toHaveAttribute("data-live", "false");
}} />
<Story name="Test request to a version that has become live" args={{ section: "invoke", scenario: { refusals: { [OPERATIONS.invokeIsolated]: "version 2 is live, so it cannot be tested in isolation" } } }} play={async (context) => {
  const canvas = await sendTo2(context);
  await waitFor(() => expect(canvas.getByTestId("invoke-error")).toHaveTextContent("version 2 is live"));
  expect(canvas.queryByTestId("invoke-result")).toBeNull();
}} />
<Story name="Test request on a server without isolated tests" args={{ section: "invoke", scenario: { without: [OPERATIONS.invokeIsolated] } }} play={async (context) => {
  const canvas = await send(context);
  await waitFor(() => expect(canvas.getByTestId("invoke-answered-version")).toHaveTextContent("3"));
  expect(canvas.getByTestId("invoke-isolated-unsupported")).toBeVisible();
  expect(within(canvas.getByTestId("invoke-version")).getAllByRole("option")).toHaveLength(1);
}} />
<Story name="Test request to an app that was made again" args={{ section: "invoke", scenario: { recreated: true } }} play={async (context) => {
  const canvas = await send(context);
  await waitFor(() => expect(canvas.getByTestId("invoke-error")).toHaveTextContent("The app did not get it."));
  expect(canvas.queryByTestId("invoke-result")).toBeNull();
  expect(canvas.getByTestId("invoke-submit")).toBeDisabled();
  await userEvent.click(canvas.getByTestId("invoke-outdated-reread"));
  await waitFor(() => expect(canvas.getByTestId("invoke-submit")).toBeEnabled());
  await send(context);
  await waitFor(() => expect(canvas.getByTestId("invoke-status")).toHaveTextContent("200"));
}} />
<Story name="Test request on a server without guarded requests" args={{ section: "invoke", scenario: { without: [OPERATIONS.invoke] } }} play={async (context) => {
  const canvas = within(context.canvasElement);
  expect(await canvas.findByTestId("invoke-live-unsupported")).toBeVisible();
  expect(canvas.getByTestId("invoke-submit")).toBeDisabled();
  await sendTo2(context);
  await waitFor(() => expect(canvas.getByTestId("invoke-answered-version")).toHaveTextContent("2"));
}} />
<Story name="Test request with a hidden answer" args={{ section: "invoke", scenario: { answer: { outcome: "answered", version: 3, live: true, status: 201, redacted: true } } }} play={async (context) => {
  const canvas = await send(context);
  await canvas.findByTestId("invoke-redacted");
  expect(canvas.queryByTestId("invoke-response")).toBeNull();
}} />
<Story name="Test request to a version that does not start" args={{ section: "invoke", scenario: { answer: { outcome: "not_started", version: 3, live: true, problem: { message: "a script raised an error", reason: "script_error", location: { file: "main.luau", line: 1 } } } } }} play={async (context) => { await (await send(context)).findByTestId("invoke-problem"); }} />
<Story name="Test request with a login" args={{ section: "invoke" }} play={async ({ canvasElement }) => {
  const canvas = within(canvasElement);
  await userEvent.type(await canvas.findByTestId("invoke-headers"), "Authorization: Bearer example");
  await userEvent.click(canvas.getByTestId("invoke-submit"));
  await waitFor(() => expect(canvas.getByTestId("invoke-invalid")).toHaveTextContent("authorization"));
  expect(canvas.queryByTestId("invoke-result")).toBeNull();
}} />
