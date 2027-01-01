<script module lang="ts">
  import { defineMeta } from "@storybook/addon-svelte-csf";
  import { expect, userEvent, waitFor, within } from "storybook/test";
  import Access from "./Access.svelte";
  import { panel, sent } from "./AccessFixtures";
  import { GUARDED } from "./api";

  /** What one app may use: its grants, settings and secrets. Rendered on a server in memory: no network. */
  const { Story } = defineMeta({ title: "NeoC2/Access", component: Access, parameters: { layout: "fullscreen" } });

  const page = () => within(document.body);
  const click = async (testid: string) => userEvent.click(await page().findByTestId(testid));
  const SECRET = "first line{enter}second line";

  async function addSecret() {
    await userEvent.type(await page().findByTestId("access-name"), "TOKEN");
    await userEvent.type(page().getByTestId("access-value"), SECRET);
    await click("access-add");
  }

  async function confirm() {
    await click("save-access");
    await click("confirm-access");
  }

  /** Sends only the differences, keeps line breaks, and shows the secret nowhere. */
  async function saves() {
    await addSecret();
    await click("access-remove-MODE");
    await click("grant-neocloud-sql");
    await click("save-access");
    await page().findByTestId("access-dialog");
    await expect(document.body.textContent).not.toContain("first line");
    await click("confirm-access");
    await expect(await page().findByTestId("access-page-notice")).toHaveTextContent("Access saved");
    await expect(sent).toEqual([{ grant: ["@neocloud/sql"], settings: { MODE: null }, secrets: { TOKEN: "first line\nsecond line" } }]);
    await expect(page().getByTestId("access-value")).toHaveValue("");
    await expect(page().queryByTestId("access-row-MODE")).toBeNull();
    await expect(page().getByTestId("access-row-API_KEY")).toBeVisible();
  }

  /** Withdrawing what the live version requests says so first, and then shows why the app has stopped. */
  async function stops() {
    await click("grant-neocloud-http");
    await click("save-access");
    await expect(await page().findByTestId("access-dialog-stops")).toHaveTextContent("@neocloud/http");
    await click("confirm-access");
    await expect(await page().findByTestId("access-page-error")).toHaveTextContent("the app has stopped");
    await expect(sent).toEqual([{ withdraw: ["@neocloud/http"] }]);
  }

  /** Nothing goes to an app that was not reviewed. */
  async function isRedeployed() {
    await addSecret();
    await confirm();
    await expect(await page().findByTestId("access-page-error")).toHaveTextContent("Nothing was sent");
    await expect(sent).toEqual([]);
    await expect(page().queryByTestId("access-row-TOKEN")).toBeNull();
  }

  /** The check before a save never takes the place of the review: what was typed goes, and the page shows what is live now. */
  async function isChanged() {
    await isRedeployed();
    await expect(page().getByTestId("grant-neocloud-kv")).not.toBeChecked();
    await expect(page().getByTestId("save-access")).toBeDisabled();
  }

  /** The server refuses a change for what was reviewed, which is not live any more. Nothing is sent again by itself. */
  async function isOvertaken() {
    await addSecret();
    await click("access-remove-MODE");
    await confirm();
    await waitFor(() => expect(page().getByTestId("access-page-error")).toHaveTextContent("Nothing has changed"));
    await waitFor(() => expect(page().getByTestId("grant-neocloud-sql")).toBeEnabled());
    await expect(sent).toHaveLength(1);
    await expect(page().getByTestId("grant-neocloud-kv")).not.toBeChecked();
    await expect(page().queryByTestId("access-row-TOKEN")).toBeNull();
    await expect(page().queryByTestId("access-row-MODE-changed")).toBeNull();
    await expect(page().getByTestId("save-access")).toBeDisabled();
    // After another review, a change is for what is live now.
    await waitFor(() => userEvent.click(page().getByTestId("grant-neocloud-sql")));
    await confirm();
    await expect(await page().findByTestId("access-page-notice")).toHaveTextContent("Access saved");
    await expect(sent).toHaveLength(2);
  }

  /** The secret is gone once it was sent, and the rest stays. Without the secret, the rest is not saved by mistake. */
  async function isRefused() {
    await addSecret();
    await click("access-remove-MODE");
    await click("grant-neocloud-sql");
    await confirm();
    await expect(await page().findByTestId("access-page-error")).toHaveTextContent("NEOCLOUD_SECRET_KEY");
    await expect(page().getByTestId("access-row-TOKEN-missing")).toBeVisible();
    await expect(page().getByTestId("access-value")).toHaveValue("");
    await expect(page().getByTestId("access-row-MODE-changed")).toHaveTextContent("will be removed");
    await expect(page().getByTestId("grant-neocloud-sql-changed")).toBeVisible();
    await expect(page().getByTestId("save-access")).toBeDisabled();
    // The dialog blocks the pointer until it has closed.
    await waitFor(() => userEvent.click(page().getByTestId("access-reenter-TOKEN")));
    await expect(page().getByTestId("access-name")).toHaveValue("TOKEN");
    await userEvent.type(page().getByTestId("access-value"), "again");
    await click("access-add");
    await expect(page().queryByTestId("access-row-TOKEN-missing")).toBeNull();
    await expect(page().getByTestId("save-access")).toBeEnabled();
    await expect(sent).toHaveLength(1);
  }

  /** What is not secret can be sent again as it is. */
  async function isRefusedWithoutSecret() {
    await click("grant-neocloud-sql");
    await confirm();
    await page().findByTestId("access-page-error");
    await expect(page().getByTestId("save-access")).toBeEnabled();
  }

  /** A change with an unknown outcome is not offered again until the operator has looked. */
  async function isUnsure() {
    await addSecret();
    await confirm();
    await expect(await page().findByTestId("access-page-error")).toHaveTextContent("unknown whether");
    await expect(page().getByTestId("access-add")).toBeDisabled();
    await expect(page().getByTestId("grant-neocloud-sql")).toBeDisabled();
    // The dialog blocks the pointer until it has closed.
    await waitFor(() => userEvent.click(page().getByTestId("access-reload")));
    await waitFor(() => expect(page().getByTestId("grant-neocloud-sql")).toBeEnabled());
    await expect(page().getByTestId("save-access")).toBeDisabled();
  }

  /** A proxy can answer 503 for a change that the server has made, so the page does not call it a refusal. */
  async function isUnavailable() {
    await addSecret();
    await confirm();
    const problem = await page().findByTestId("access-page-error");
    await expect(problem).toHaveTextContent("unknown whether");
    await expect(problem).not.toHaveTextContent("Nothing has changed");
    await expect(page().queryByTestId("access-row-TOKEN-missing")).toBeNull();
    await expect(page().getByTestId("access-value")).toHaveValue("");
    await expect(page().getByTestId("access-add")).toBeDisabled();
    await expect(page().getByTestId("save-access")).toBeDisabled();
    // The dialog blocks the pointer until it has closed.
    await waitFor(() => userEvent.click(page().getByTestId("access-reload")));
    await expect(await page().findByTestId("access-row-TOKEN")).toBeVisible();
    await waitFor(() => expect(page().getByTestId("grant-neocloud-sql")).toBeEnabled());
    await expect(page().getByTestId("save-access")).toBeDisabled();
    await expect(sent).toHaveLength(1);
  }

  async function asks() {
    await addSecret();
    await click("access-remove-MODE");
    await click("grant-neocloud-http");
    await click("save-access");
    await expect(await page().findByTestId("confirm-access")).toHaveTextContent("stop the app");
    await expect(sent).toEqual([]);
  }

  /** As in the shell, where another version mounts the panel anew. */
  let live = $state(3);
  const shell = panel({ next: () => { live = 4; } });
  async function isRemounted() {
    await addSecret();
    await confirm();
    await waitFor(() => expect(page().getByTestId("access-version")).toHaveTextContent("Version 4"));
    await expect(await page().findByTestId("access-page-error")).toHaveTextContent("Nothing was sent");
    await expect(sent).toEqual([]);
    await expect(page().queryByTestId("access-row-TOKEN")).toBeNull();
  }

  async function keepsSecret() {
    await userEvent.type(await page().findByTestId("access-name"), "API_KEY");
    await userEvent.selectOptions(page().getByTestId("access-kind"), "plain");
    await userEvent.type(page().getByTestId("access-value"), "x");
    await expect(await page().findByTestId("access-input-problem")).toHaveTextContent("is a secret");
    await expect(page().getByTestId("access-add")).toBeDisabled();
    // What is typed and not added is not left out silently.
    await click("grant-neocloud-sql");
    await expect(page().getByTestId("save-access")).toBeDisabled();
    await click("access-discard");
    await expect(page().getByTestId("access-value")).toHaveValue("");
  }

  async function waits() {
    await click("grant-neocloud-sql");
    await confirm();
    await waitFor(() => expect(page().getByTestId("access-status")).toHaveTextContent("Saving"));
  }

  const failed = { state: "failed", granted: ["@neocloud/http"], unmet: ["@neocloud/env"], unused: [], problem: "the app needs a grant for `@neocloud/env`" };
</script>

<Story name="Ready" args={panel()} />
<Story name="No values" args={panel({ access: { settings: {} } })} />
<Story name="Does not read values" args={panel({ access: { requested: ["@neocloud/http"], unused: ["@neocloud/env", "@neocloud/kv"] } })} />
<Story name="Needs a grant" args={panel({ access: failed })} />
<Story name="Loading" args={panel({ load: "never" })} />
<Story name="Cannot load" args={panel({ load: "fails" })} />
<!-- An older server can change access, but not only that of the app that was reviewed. -->
<Story name="Read only" args={panel({ without: [GUARDED.access] })} />
<Story name="Unsupported" args={panel({ without: ["GET /api/apps/{app}/access"] })} />
<Story name="Confirming" args={panel()} play={asks} />
<Story name="Another version since the review" play={isRemounted}>
  {#snippet template()}{#key live}<Access {...shell} app={{ ...shell.app, version: live }} />{/key}{/snippet}
</Story>
<Story name="Saving" args={panel({ change: "never" })} play={waits} />
<Story name="Saved" args={panel()} play={saves} />
<Story name="Withdrawal stops the app" args={panel()} play={stops} />
<Story name="Redeployed since the review" args={panel({ redeployed: true })} play={isRedeployed} />
<Story name="Changed since the review" args={panel({ changed: true })} play={isChanged} />
<Story name="Changed while it was sent" args={panel({ overtaken: true })} play={isOvertaken} />
<Story name="Refused" args={panel({ change: "refused" })} play={isRefused} />
<Story name="Refused without a secret" args={panel({ change: "refused" })} play={isRefusedWithoutSecret} />
<Story name="Outcome unknown" args={panel({ change: "unsure" })} play={isUnsure} />
<Story name="Unavailable after sending" args={panel({ change: "unavailable" })} play={isUnavailable} />
<Story name="A secret stays secret" args={panel()} play={keepsSecret} />
