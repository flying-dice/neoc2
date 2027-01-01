<script module lang="ts">
  import { defineMeta } from "@storybook/addon-svelte-csf";
  import { expect, userEvent, waitFor, within } from "storybook/test";
  import type { PanelProps } from "./api";
  import CodePanel from "./CodePanel.svelte";
  import CodeViewer, { CODE_OPERATION } from "./CodeViewer.svelte";
  import { server } from "./InspectFixtures";

  type Files = { path: string; source: string }[];
  const MAIN = 'local orders = require("./lib/orders")\n\nrequire("@lute/net/server").serve(function()\n\treturn orders.page("<b>pears</b>")\nend)\n';
  const FILES: Files = [
    { path: "lib/orders.luau", source: "return { page = function(item: string) return item end }\n" },
    { path: "lib/text.lua", source: "return { trim = function(text) return (text:gsub('^%s+', '')) end }\n" },
    { path: "main.luau", source: MAIN },
  ];

  /** Answers every request with these files. */
  const answers = (files: unknown): PanelProps["api"] => async <T,>() => ({ files }) as T;
  const fails: PanelProps["api"] = () => Promise.reject(new Error("No answer from the server."));
  const hangs: PanelProps["api"] = (_, init) => new Promise((_resolve, reject) => init?.signal?.addEventListener("abort", () => reject(new Error("stopped"))));

  /** The whole page on the server of the other stories, but with the source above. The source of version 2 never arrives. */
  const fake = server({});
  const stopped: string[] = [];
  const withCode: PanelProps["api"] = async <T,>(path: string, init?: RequestInit) => {
    if (!path.endsWith("/code")) return fake.api<T>(path, init);
    if (!path.includes("/deployments/2/")) return { files: FILES } as T;
    init?.signal?.addEventListener("abort", () => stopped.push(path));
    return hangs<T>(path, init);
  };

  /** The source of one version, after a click. */
  const { Story } = defineMeta({ title: "NeoC2/CodeViewer", component: CodeViewer, args: { app: "shop", version: 3, entry: "main.luau", api: answers(FILES) } });

  type Play = { canvasElement: HTMLElement };
  async function view({ canvasElement }: Play) {
    const canvas = within(canvasElement);
    await userEvent.click(await canvas.findByTestId("code-view"));
    return canvas;
  }
</script>

<Story name="Before it is asked for" play={async ({ canvasElement }: Play) => {
  await expect(within(canvasElement).queryByTestId("code-source")).toBeNull();
}} />
<Story name="Source" play={async (context: Play) => {
  const canvas = await view(context);
  const source = await canvas.findByTestId("code-source");
  await expect(source.textContent).toBe(MAIN);
  // Markup in the source stays text.
  await expect(source.querySelector("b")).toBeNull();
}} />
<Story name="Another file" play={async (context: Play) => {
  const canvas = await view(context);
  await userEvent.selectOptions(await canvas.findByTestId("code-path"), "lib/orders.luau");
  await waitFor(() => expect(canvas.getByTestId("code-source")).toHaveAttribute("data-path", "lib/orders.luau"));
  await expect(canvas.getByTestId("code-source").textContent).toBe(FILES[0].source);
}} />
<Story name="Loading" args={{ api: hangs }} play={async (context: Play) => { await (await view(context)).findByTestId("code-source-loading"); }} />
<Story name="Failed" args={{ api: fails }} play={async (context: Play) => {
  const canvas = await view(context);
  await waitFor(() => expect(canvas.getByTestId("code-source-error")).toHaveTextContent("No answer from the server."));
  await expect(canvas.getByTestId("code-view")).toBeEnabled();
}} />
<Story name="Unreadable answer" args={{ api: answers([{ path: "main.luau" }]) }} play={async (context: Play) => { await (await view(context)).findByTestId("code-source-error"); }} />
<Story name="No scripts" args={{ api: answers([]) }} play={async (context: Play) => { await (await view(context)).findByTestId("code-source-empty"); }} />
<Story name="Empty file" args={{ api: answers([{ path: "main.luau", source: "" }]) }} play={async (context: Play) => { await (await view(context)).findByTestId("code-source-blank"); }} />

<Story name="Another version" play={async (context: Play) => {
  stopped.length = 0;
  const canvas = await view(context);
  await canvas.findByTestId("code-source");
  await canvas.findByRole("option", { name: "2" });
  // The source goes at once, and is not read again without a click.
  await userEvent.selectOptions(canvas.getByTestId("code-version"), "2");
  await waitFor(() => expect(canvas.queryByTestId("code-source")).toBeNull());
  await expect(canvas.queryByTestId("code-source-loading")).toBeNull();
  // A request under way is stopped.
  await userEvent.click(canvas.getByTestId("code-view"));
  await canvas.findByTestId("code-source-loading");
  await userEvent.selectOptions(canvas.getByTestId("code-version"), "1");
  await waitFor(() => expect(stopped).toEqual(["/api/apps/shop/deployments/2/code"]));
  await expect(canvas.queryByTestId("code-source-loading")).toBeNull();
}}>
  {#snippet template()}<CodePanel app={fake.app()} api={withCode} can={() => true} refresh={async () => {}} />{/snippet}
</Story>
<Story name="Server without source" play={async ({ canvasElement }: Play) => {
  const canvas = within(canvasElement);
  await canvas.findByTestId("code-contents-note");
  await expect(canvas.queryByTestId("code-view")).toBeNull();
}}>
  {#snippet template()}<CodePanel app={fake.app()} api={fake.api} can={(operation) => operation !== CODE_OPERATION} refresh={async () => {}} />{/snippet}
</Story>
