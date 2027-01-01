<script module lang="ts">
  import { defineMeta } from "@storybook/addon-svelte-csf";
  import { expect, fn, userEvent, waitFor, within } from "storybook/test";
  import Deploy from "./Deploy.svelte";
  import { ApiError, type App, type PanelProps } from "./api";
  import { packSource } from "./deploy";

  const notes: App = { name: "notes", path: "/apps/notes/", state: "running", version: 3 };
  const operations = ["GET /api/apps", "GET /api/apps/{app}/deployments", "POST /api/apps/{app}/deployments", "POST /api/apps/{app}/create"];

  /** Answers as the server does: the list of apps, and a deployment that `deploy` decides. */
  const server = (deploy: (name: string) => Promise<App>): PanelProps["api"] => async <T,>(path: string, init?: RequestInit) => {
    if (path === "/api/apps") return { apps: [notes] } as T;
    if (init?.method !== "POST") throw new Error(`this server has no \`${path}\``);
    return (await deploy(path.split("/")[3])) as T;
  };
  const succeed = server(async (name) => ({ name, path: `/apps/${name}/`, state: "running", version: name === notes.name ? 4 : 1 }));
  const refuse = (problem: string, status: number) => server(() => Promise.reject(new ApiError(problem, status)));

  /** Makes the deployment, and `answer` is what arrives of it. */
  const unclear = (answer: () => Promise<unknown>, historyProblem?: string) =>
    fn(async (path: string, init?: RequestInit): Promise<unknown> => {
      if (init?.method === "POST") return answer();
      if (path === "/api/apps") return { apps: [{ ...notes, version: 4 }] };
      if (historyProblem) throw new ApiError(historyProblem, 502);
      if (path !== "/api/apps/notes/deployments") throw new ApiError("there is no such app", 404);
      return { deployments: [4, 3].map((version) => ({ version, live: version === 4, deployed_at: "2026-12-29T04:47:06Z", live_at: null })) };
    }) as unknown as PanelProps["api"];
  const lose = () => Promise.reject(new ApiError("No answer from the server.", 0));
  const pathsOf = (api: unknown) => (api as ReturnType<typeof fn>).mock.calls.map((call) => call[0]);

  /** One script or a `.tar.gz` becomes a new app, or a new version of one. */
  const { Story } = defineMeta({
    title: "NeoC2/Deploy",
    component: Deploy,
    args: { api: succeed, can: (operation: string) => operations.includes(operation), oncomplete: async () => {} },
  });

  type Play = { canvasElement: HTMLElement };
  /** As a browser does it. `userEvent.upload` leaves a field whose files cannot be set again. */
  const upload = async (canvasElement: HTMLElement, file: File) => {
    const input = within(canvasElement).getByTestId<HTMLInputElement>("app-package");
    const files = new DataTransfer();
    files.items.add(file);
    input.files = files.files;
    input.dispatchEvent(new Event("change", { bubbles: true }));
  };
  const submitVersion = async (canvasElement: HTMLElement) => {
    const canvas = within(canvasElement);
    await userEvent.type(canvas.getByTestId("app-code"), "return 1");
    await userEvent.click(canvas.getByTestId("deploy-submit"));
  };
  const submitNew = async (canvasElement: HTMLElement, name: string) => {
    const canvas = within(canvasElement);
    await userEvent.type(canvas.getByTestId("app-name"), name);
    await userEvent.click(canvas.getByTestId("deploy-submit"));
  };
</script>

<Story name="New app" />
<Story name="New version" args={{ app: notes }} play={async ({ canvasElement }: Play) => {
  const canvas = within(canvasElement);
  await expect(canvas.getByTestId("app-name")).toHaveAttribute("readonly");
  await expect(canvas.getByTestId("deploy-submit")).toBeDisabled();
}} />
<Story name="Invalid name" play={async ({ canvasElement }: Play) => {
  const canvas = within(canvasElement);
  await userEvent.type(canvas.getByTestId("app-name"), "my shop");
  await expect(canvas.getByTestId("deploy-name-problem")).toBeVisible();
  await expect(canvas.getByTestId("deploy-submit")).toBeDisabled();
}} />
<Story name="Archive chosen" play={async ({ canvasElement }: Play) => {
  const archive = await packSource("shop", 'local http = require("@neocloud/http")\nlocal kv = require("@neocloud/kv")\n');
  await upload(canvasElement, new File([archive], "shop.tar.gz", { type: "application/gzip" }));
  const canvas = within(canvasElement);
  await waitFor(() => expect(canvas.getByTestId("deploy-archive")).toHaveTextContent("2 files"));
  await expect(canvas.getByTestId("app-name")).toHaveValue("shop");
  await expect(canvas.getByTestId("deploy-impact")).toHaveTextContent("@neocloud/kv");
}} />
<Story name="Archive of another app" args={{ app: notes }} play={async ({ canvasElement }: Play) => {
  const archive = await packSource("shop", "return 1\n");
  await upload(canvasElement, new File([archive], "shop.tar.gz", { type: "application/gzip" }));
  const canvas = within(canvasElement);
  await waitFor(() => expect(canvas.getByTestId("deploy-package-mismatch")).toBeVisible());
  await expect(canvas.getByTestId("deploy-submit")).toBeDisabled();
}} />
<Story name="Archive removed" play={async ({ canvasElement }: Play) => {
  const canvas = within(canvasElement);
  const file = new File([await packSource("shop", "return 1\n")], "shop.tar.gz", { type: "application/gzip" });
  // Also twice the same.
  for (const _ of [1, 2]) {
    await upload(canvasElement, file);
    await userEvent.click(await canvas.findByTestId("deploy-package-clear"));
    await expect(canvas.getByTestId("app-package")).toHaveValue("");
    await expect((canvas.getByTestId("app-code") as HTMLTextAreaElement).value).toContain("Hello from NeoCloud");
  }
}} />
<Story name="Script opened" args={{ app: notes }} play={async ({ canvasElement }: Play) => {
  await upload(canvasElement, new File(['local http = require("@neocloud/http")\n'], "notes.luau"));
  const canvas = within(canvasElement);
  await expect(await canvas.findByTestId("deploy-loaded")).toHaveTextContent("notes.luau");
  await expect(canvas.getByTestId("deploy-impact")).toHaveTextContent("@neocloud/http");
  await expect(canvas.getByTestId("deploy-submit")).toBeEnabled();
}} />
<Story name="Submitted twice" args={{ api: fn(succeed) as PanelProps["api"], oncomplete: fn(async () => {}) }} play={async ({ canvasElement, args }) => {
  const canvas = within(canvasElement);
  await userEvent.type(canvas.getByTestId("app-name"), "shop");
  const form = canvas.getByTestId<HTMLFormElement>("deploy-form");
  form.requestSubmit();
  form.requestSubmit();
  await canvas.findByTestId("deploy-success");
  await expect(args.api).toHaveBeenCalledTimes(2); // the list of apps, and one deployment
  await expect(args.api).toHaveBeenLastCalledWith("/api/apps/shop/create", expect.objectContaining({ method: "POST", body: expect.any(Blob) }));
  await expect(args.oncomplete).toHaveBeenCalledTimes(1);
  await expect(args.oncomplete).toHaveBeenCalledWith({ name: "shop", path: "/apps/shop/", state: "running", version: 1 });
}} />
<Story name="Not an archive"play={async ({ canvasElement }: Play) => {
  await upload(canvasElement, new File(["plain text"], "shop.tar.gz"));
  const canvas = within(canvasElement);
  await waitFor(() => expect(canvas.getByTestId("deploy-package-problem")).toBeVisible());
  await expect(canvas.getByTestId("deploy-submit")).toBeDisabled();
}} />
<Story name="Deploying" args={{ api: server(() => new Promise(() => {})) }} play={async ({ canvasElement }: Play) => {
  await submitNew(canvasElement, "shop");
  const canvas = within(canvasElement);
  await waitFor(() => expect(canvas.getByTestId("deploy-submit")).toHaveTextContent("Deploying"));
  await expect(canvas.getByTestId("deploy-submit")).toBeDisabled();
}} />
<Story name="Deployed" play={async ({ canvasElement }: Play) => {
  await submitNew(canvasElement, "shop");
  await waitFor(() => expect(within(canvasElement).getByTestId("deploy-success")).toHaveTextContent("Version 1 of shop"));
}} />
<Story name="Name is taken" play={async ({ canvasElement }: Play) => {
  await submitNew(canvasElement, "notes");
  await waitFor(() => expect(within(canvasElement).getByTestId("deploy-failure")).toHaveTextContent("already an app"));
}} />
<Story name="Refused" args={{ api: refuse("shop: main.luau:1: no", 422) }} play={async ({ canvasElement }: Play) => {
  await submitNew(canvasElement, "shop");
  const canvas = within(canvasElement);
  await waitFor(() => expect(canvas.getByTestId("deploy-failure")).toBeVisible());
  await expect(canvas.queryByTestId("deploy-unconfirmed")).toBeNull();
  await expect(canvas.getByTestId("deploy-submit")).toBeEnabled();
}} />
<Story name="Name taken meanwhile" args={{ api: refuse("the name `shop` is taken: nothing has changed", 409) }} play={async ({ canvasElement }: Play) => {
  await submitNew(canvasElement, "shop");
  const canvas = within(canvasElement);
  await waitFor(() => expect(canvas.getByTestId("deploy-failure")).toHaveTextContent("is taken"));
  await expect(canvas.queryByTestId("deploy-unconfirmed")).toBeNull();
}} />
<Story name="Not confirmed" args={{ app: notes, api: unclear(lose) }} play={async ({ canvasElement, args }) => {
  await submitVersion(canvasElement);
  const canvas = within(canvasElement);
  await expect(await canvas.findByTestId("deploy-unconfirmed-history")).toHaveTextContent("Version 4 (live)");
  await expect(canvas.getByTestId("deploy-unconfirmed-before")).toHaveTextContent("Version 3");
  // The deployment, and then the history before the list.
  await expect(pathsOf(args.api)).toEqual(["/api/apps/notes/deployments", "/api/apps/notes/deployments", "/api/apps"]);
  await expect(canvas.getByTestId("deploy-submit")).toBeDisabled();
  canvas.getByTestId<HTMLFormElement>("deploy-form").requestSubmit();
  await expect(args.api).toHaveBeenCalledTimes(3);
  await userEvent.click(canvas.getByTestId("deploy-unconfirmed-accept"));
  await waitFor(() => expect(canvas.getByTestId("deploy-submit")).toBeEnabled());
  await expect(canvas.queryByTestId("deploy-unconfirmed")).toBeNull();
}} />
<Story name="New app not confirmed" args={{ api: unclear(() => Promise.reject(new ApiError("the database did not confirm the change", 500))) }} play={async ({ canvasElement }: Play) => {
  await submitNew(canvasElement, "shop");
  const canvas = within(canvasElement);
  await expect(await canvas.findByTestId("deploy-unconfirmed-app")).toHaveTextContent("No app has this name");
  await expect(canvas.getByTestId("deploy-unconfirmed-store")).toBeVisible();
  await expect(canvas.getByTestId("deploy-submit")).toBeDisabled();
}} />
<Story name="Unavailable after sending" args={{ app: notes, api: unclear(() => Promise.reject(new ApiError("The server can't be reached right now.", 503))) }} play={async ({ canvasElement, args }) => {
  await submitVersion(canvasElement);
  const canvas = within(canvasElement);
  await expect(await canvas.findByTestId("deploy-unconfirmed-history")).toHaveTextContent("Version 4 (live)");
  await expect(pathsOf(args.api)).toEqual(["/api/apps/notes/deployments", "/api/apps/notes/deployments", "/api/apps"]);
  await expect(canvas.queryByTestId("deploy-failure")).toBeNull();
  await expect(canvas.getByTestId("deploy-submit")).toBeDisabled();
}} />
<Story name="Unreadable answer" args={{ app: notes, api: unclear(async () => ({ name: "notes" })) }} play={async ({ canvasElement }: Play) => {
  await submitVersion(canvasElement);
  const canvas = within(canvasElement);
  await expect(await canvas.findByTestId("deploy-unconfirmed-outcome")).toBeVisible();
  await expect(canvas.queryByTestId("deploy-success")).toBeNull();
  await expect(canvas.getByTestId("deploy-submit")).toBeDisabled();
}} />
<Story name="Not confirmed and not readable" args={{ app: notes, api: unclear(lose, "The server can't be reached right now.") }} play={async ({ canvasElement }: Play) => {
  await submitVersion(canvasElement);
  const canvas = within(canvasElement);
  await expect(await canvas.findByTestId("deploy-unconfirmed-read-problem")).toBeVisible();
  await expect(canvas.getByTestId("deploy-unconfirmed-check")).toBeEnabled();
  await expect(canvas.getByTestId("deploy-unconfirmed-accept")).toBeDisabled();
}} />
<Story name="Creation not offered" args={{ can: (operation: string) => operation === "POST /api/apps/{app}/deployments" }} play={async ({ canvasElement }: Play) => {
  const canvas = within(canvasElement);
  await expect(canvas.getByTestId("deploy-unavailable")).toBeVisible();
  await expect(canvas.queryByTestId("deploy-form")).toBeNull();
}} />
<Story name="Not offered" args={{ app: notes, can: () => false }} />
