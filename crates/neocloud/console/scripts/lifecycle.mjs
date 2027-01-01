// Runs features/045-embedded-console.feature: Chromium uses the console inside a real `neocloud serve`, from signing in to removing an app.
//
//   NEOCLOUD_API_TOKEN=... node scripts/lifecycle.mjs
//
// The server needs a PostgreSQL of its own without any app, and NEOCLOUD_SECRET_KEY (64 hexadecimal digits), because the run stores a secret.
// If the server has an app already, the run stops before it changes anything. It only ever removes the two apps that it makes.
//
//   NEOCLOUD_URL           the server, http://127.0.0.1:8080 by default
//   NEOCLOUD_API_TOKEN     its token. It is taken out of everything that this prints.
//   PLAYWRIGHT_CHROMIUM    a Chromium to use in place of the one in Playwright's cache
//   CONSOLE_SCREENSHOTS    a folder for pictures of the pages, and of the page on which the run failed. None are made without it.
//
// What is real: the page comes from the binary, and every change that succeeds is made by the server and checked there without the browser.
// What is not: `hold` delays a real request, `fail` answers in place of the server and only ever with a failure, `lose` does so after the server has
// done what it was asked for, a session with `mask` gets the server's own capabilities without some of them, and one with `hidesRevisions` its own reads
// without their revisions. `push` is explained where it is made.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { mkdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { gunzipSync, gzipSync } from "node:zlib";
import { chromium } from "playwright-core";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const TOKEN = process.env.NEOCLOUD_API_TOKEN ?? "";
const ORIGIN = new URL(process.env.NEOCLOUD_URL || "http://127.0.0.1:8080").origin;
const CONSOLE = `${ORIGIN}/console/`;
const SCREENSHOTS = process.env.CONSOLE_SCREENSHOTS;
/** For what the page does by itself. */
const SOON = 10_000;
/** For what starts an app, in one VM for each core. */
const CHANGE = 60_000;

const run = `${Date.now().toString(36)}-${randomBytes(2).toString("hex")}`;
const APP = `console-test-${run}`;
/** For what happens when somebody else removes an app. */
const OTHER = `${APP}-other`;
const SECRET = `secret-${randomBytes(12).toString("hex")}`;
const REPOSITORY = `console-test/${run}`;
const ASSET = "app.tar.gz";

const redact = (text) => [TOKEN, SECRET].filter(Boolean).reduce((rest, value) => rest.replaceAll(value, "[redacted]"), String(text));

// ---- The server without the browser

/** `body` is an archive, or what becomes JSON. */
async function api(method, where, body, headers = {}) {
  const isArchive = Buffer.isBuffer(body);
  const response = await fetch(`${ORIGIN}${where}`, {
    method,
    headers: { authorization: `Bearer ${TOKEN}`, ...(body && { "content-type": isArchive ? "application/gzip" : "application/json" }), ...headers },
    body: isArchive ? body : body && JSON.stringify(body),
    signal: AbortSignal.timeout(CHANGE),
  });
  const text = await response.text();
  return { status: response.status, body: text ? JSON.parse(text) : undefined };
}

const appApi = (rest = "", app = APP) => `/api/apps/${app}${rest}`;
/** The same change, but only to what the header `X-NeoCloud-Revision` names. */
const guarded = (rest = "", app = APP) => appApi(`/guarded${rest}`, app);
/** A change that goes to whatever has the name. Other clients may send these, and the page never. */
const UNGUARDED = /^\/api\/apps\/[^/]+(\/(deployments|access|source|sync|promote|rollback|invoke))?$/;
const NEEDS_REVISION = /^\/api\/apps\/[^/]+\/(replace|guarded(\/.+)?)$/;
const REVISION = /^[0-9a-f]{32}$/;
const live = async (app = APP) => (await api("GET", appApi("", app))).body;

/** How the server names what is live now. */
async function revisionOf(app = APP) {
  const { body } = await api("GET", "/api/apps", undefined, { "x-neocloud-revisions": "1" });
  const revision = body.apps.find((one) => one.name === app)?.revision;
  assert.match(String(revision), REVISION, `the list has no revision of ${app}`);
  return revision;
}

/** What everyone gets from the app. */
async function answer(app = APP) {
  const response = await fetch(`${ORIGIN}/apps/${app}/`, { signal: AbortSignal.timeout(SOON) });
  return { status: response.status, body: await response.text() };
}

async function runs(version, text, app = APP) {
  const { state, version: now } = await live(app);
  assert.deepEqual({ state, version: now }, { state: "running", version }, "the server has another version or state than the page");
  assert.deepEqual(await answer(app),{ status: 200, body: text }, "the app answers something else");
}

/** A `.tar.gz` as an operator would upload it. */
function archive(files) {
  const entries = Object.entries(files).map(([name, text]) => {
    const content = Buffer.from(text);
    const header = Buffer.alloc(512);
    const octal = (value, digits) => `${value.toString(8).padStart(digits, "0")}\0`;
    header.write(name, 0);
    header.write(octal(0o644, 7), 100);
    header.write(octal(0, 7), 108);
    header.write(octal(0, 7), 116);
    header.write(octal(content.length, 11), 124);
    header.write(octal(0, 11), 136);
    header.write("        0", 148);
    header.write("ustar\x0000", 257, "latin1");
    header.write(`${octal(header.reduce((sum, byte) => sum + byte, 0), 6)} `, 148);
    return Buffer.concat([header, content, Buffer.alloc((512 - (content.length % 512)) % 512)]);
  });
  return gzipSync(Buffer.concat([...entries, Buffer.alloc(1024)]));
}

/** One file of the archive that the binary was built with. */
function packed(name) {
  const tar = gunzipSync(readFileSync(path.join(root, "..", "console.tar.gz")));
  for (let at = 0; tar[at]; ) {
    const size = parseInt(tar.toString("latin1", at + 124, at + 135), 8);
    if (tar.toString("latin1", at, at + 100).replace(/\0.*$/s, "") === name) return tar.toString("utf8", at + 512, at + 512 + size);
    at += 512 * (1 + Math.ceil(size / 512));
  }
  return assert.fail(`console.tar.gz has no ${name}`);
}

// ---- The browser

let browser;
/** Of each session, for a picture if the run fails. */
const sessions = [];

/**
 * A browser window with an empty cache. It can reach nothing but the server, and `settle` fails if anything went wrong in it that no scenario has asked for.
 * `mask` has operations that the server has and the page does not get to know of. With `hidesRevisions`, it gets no revision of any app.
 */
async function open({ mask, hidesRevisions } = {}) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 900 }, serviceWorkers: "block" });
  const page = await context.newPage();
  page.setDefaultTimeout(SOON);
  await (await context.newCDPSession(page)).send("Network.setCacheDisabled", { cacheDisabled: true });

  const problems = [];
  const requests = [];
  const assets = [];
  const rules = new Set();
  let allowed = [];
  /** By app, from the latest list that the page got. */
  const revisions = new Map();
  const session = { page, requests, assets, mask, revisions };
  sessions.push(session);

  const matching = (method, where) => [...rules].filter((rule) => rule.method === method && rule.where === where);

  async function handle(route) {
    const request = route.request();
    const url = new URL(request.url());
    const method = request.method();
    const sent = request.postDataBuffer()?.toString("latin1") ?? "";
    const isApi = url.pathname.startsWith("/api/");
    const revision = request.headers()["x-neocloud-revision"];
    requests.push({ method, where: url.pathname, revision });
    if (method !== "GET" && UNGUARDED.test(url.pathname)) problems.push(`${method} ${url.pathname} can change an app that nobody has seen`);
    if (NEEDS_REVISION.test(url.pathname) && !REVISION.test(revision ?? "")) problems.push(`${method} ${url.pathname} does not say which revision it is for`);
    if (request.url().includes(TOKEN) || sent.includes(TOKEN)) problems.push(`the token is in the URL or the body of ${method} ${url.pathname}`);
    if (request.headers().authorization && !isApi) problems.push(`the token goes to ${url.pathname}`);
    if (sent.includes(SECRET) && ![guarded("/access"), guarded("/access", OTHER)].includes(url.pathname)) problems.push(`the secret goes to ${url.pathname}`);
    if (url.origin !== ORIGIN) {
      problems.push(`the page asks another server: ${url.origin}${url.pathname}`);
      return route.abort();
    }
    for (const rule of matching(method, url.pathname)) {
      rule.seen();
      await rule.released;
      if (rule.isLost) await route.fetch({ ...(rule.content && { postData: rule.content }), timeout: CHANGE });
      if (rule.answer) return route.fulfill(rule.answer);
      if (rule.push) {
        assert.equal(revision, await revisionOf(), "the page syncs for another revision than the one that is live");
        const response = await route.fetch({ ...rule.push, timeout: CHANGE });
        if (!response.ok()) return route.fulfill({ response });
        return route.fulfill({ response, json: { ...(await response.json()), revision: await revisionOf() } });
      }
    }
    if (session.mask && url.pathname === "/api/capabilities") {
      const response = await route.fetch();
      const real = await response.json();
      for (const operation of session.mask) assert(real.operations.includes(operation), `the server does not have ${operation}, so hiding it proves nothing`);
      return route.fulfill({ response, json: { ...real, operations: real.operations.filter((operation) => !session.mask.includes(operation)) } });
    }
    if (hidesRevisions && method === "GET" && url.pathname === "/api/apps") {
      const response = await route.fetch();
      const { apps } = await response.json();
      assert(apps.every((app) => app.revision), "the list has no revisions, so hiding them proves nothing");
      return route.fulfill({ response, json: { apps: apps.map(({ name, path, state, version }) => ({ name, path, state, version })) } });
    }
    if (hidesRevisions && method === "GET" && /^\/api\/apps\/[^/]+\/(access|source)$/.test(url.pathname)) {
      const response = await route.fetch();
      const { revision: hidden, ...rest } = await response.json();
      assert(hidden, `${url.pathname} has no revision, so hiding it proves nothing`);
      return route.fulfill({ response, json: rest });
    }
    return route.continue();
  }
  // What is thrown in here would end the process, and the app would stay.
  await context.route("**/*", (route) => handle(route).catch((error) => problems.push(`a request could not be passed on: ${error.message}`)));

  page.on("pageerror", (error) => problems.push(`an error in the page: ${error.stack ?? error}`));
  page.on("crash", () => problems.push("the page has crashed"));
  page.on("websocket", (socket) => problems.push(`the page opens a WebSocket: ${socket.url()}`));
  context.on("page", (other) => problems.push(`the page opens a window: ${other.url()}`));
  page.on("requestfailed", (request) => {
    // The page stops what it no longer waits for.
    const reason = request.failure()?.errorText;
    if (reason !== "net::ERR_ABORTED") problems.push(`no answer to ${request.method()} ${request.url()}: ${reason}`);
  });
  page.on("response", (response) => {
    const where = new URL(response.url()).pathname;
    const method = response.request().method();
    if (where.startsWith("/console/assets/")) assets.push({ where, status: response.status(), cached: response.fromServiceWorker() });
    if (method === "GET" && where === "/api/apps" && response.status() === 200) {
      // An answer that the page no longer waits for can have no body.
      void response.json().then(({ apps }) => {
        revisions.clear();
        for (const app of apps) revisions.set(app.name, app.revision);
      }).catch(() => {});
    }
    if (response.status() < 400) return;
    const meant = allowed.filter((one) => one.method === method && one.where === where && one.status === response.status());
    // A scenario can expect the same failure more than once, and each has to come.
    const expected = meant.find((one) => !one.came) ?? meant[0];
    if (expected) expected.came = true;
    else problems.push(`${method} ${where} answers ${response.status()}`);
  });
  const messages = [];
  page.on("console", (message) => {
    if (message.type() === "error") messages.push({ text: message.text(), url: message.location().url });
  });

  /** Chromium writes each failed request to the console. Only for those that a scenario expects, this is no problem. */
  const isExpected = ({ text, url }) => {
    const status = /^Failed to load resource: the server responded with a status of (\d+)/.exec(text)?.[1];
    return status !== undefined && allowed.some((one) => one.status === Number(status) && url.startsWith(ORIGIN) && new URL(url).pathname === one.where);
  };

  function rule(method, where, more = {}) {
    const added = { method, where, ...more };
    const arrived = new Promise((resolve) => (added.seen = resolve));
    rules.add(added);
    return { added, arrived: () => within(arrived, `the page does not send ${method} ${where}`), end: () => rules.delete(added) };
  }

  return Object.assign(session, {
    /** The next failures of this kind are meant, and at least one has to come before the scenario ends. */
    expect: (method, where, status) => void allowed.push({ method, where, status, came: false }),
    /** Keeps requests from the server until `release`. */
    hold(method, where) {
      let go;
      const { added, arrived, end } = rule(method, where);
      added.released = new Promise((resolve) => (go = resolve));
      return { arrived, release() { end(); go(); } };
    },
    /** Answers with a failure until `end`. The server does not get the request. */
    fail(method, where, status, { json = { error: `the test answers ${status}` }, html } = {}) {
      assert(status >= 400, "a success has to come from the server");
      session.expect(method, where, status);
      const answer = html ? { status, contentType: "text/html", body: html } : { status, json };
      return rule(method, where, { answer });
    },
    /**
     * The server gets the request and does all of it, but the page gets a failure in place of the answer, as from a proxy that has given up.
     * `content` is the body that the page sends if that is a file, because Playwright cannot always read one.
     */
    lose(method, where, { content, status = 502 } = {}) {
      session.expect(method, where, status);
      return rule(method, where, { isLost: true, content, answer: { status, contentType: "text/html", body: "<h1>The proxy has given up</h1>" } });
    },
    /**
     * "Sync now" makes the server fetch from GitHub, which this run must not need. So the archive goes to the server as a CI sends it, which only the
     * operation without a revision takes. That the page has named the live one is checked here. It gets the real answer, with the revision that the
     * server has after it.
     */
    push: (tag, content) => rule("POST", guarded("/sync"), { push: { url: `${ORIGIN}${appApi(pushTo(tag))}`, postData: content } }),
    async settle() {
      await page.waitForTimeout(50); // for messages that are on their way
      problems.push(...messages.splice(0).filter((message) => !isExpected(message)).map(({ text, url }) => `in the console of the browser: ${text} ${url}`));
      problems.push(...allowed.filter((one) => !one.came).map((one) => `${one.method} ${one.where} never answers ${one.status}`));
      allowed = [];
      assert.deepEqual([...rules].map((one) => `${one.method} ${one.where}`), [], "the scenario leaves a rule behind");
      await keepsNoSecrets(page);
      assert.deepEqual(problems.splice(0).map(redact), [], "something went wrong in the browser");
    },
    close: () => context.close(),
  });
}

async function within(promise, problem, time = SOON) {
  let timer;
  const late = new Promise((_, reject) => (timer = setTimeout(() => reject(new Error(problem)), time)));
  try { return await Promise.race([promise, late]); } finally { clearTimeout(timer); }
}

/** Where a page could leave the token or the secret for others: what it shows, its address and all its storage. */
async function keepsNoSecrets(page) {
  const places = await page.evaluate(async () => ({
    page: document.documentElement.outerHTML,
    fields: [...document.querySelectorAll("input, textarea")].map((field) => field.value).join("\n"),
    address: location.href,
    title: document.title,
    history: JSON.stringify(history.state) ?? "",
    "local storage": JSON.stringify({ ...localStorage }),
    "session storage": JSON.stringify({ ...sessionStorage }),
    cookies: document.cookie,
    databases: JSON.stringify((await indexedDB.databases()).map((database) => database.name)),
    caches: "caches" in window ? JSON.stringify(await caches.keys()) : "",
  }));
  for (const [place, text] of Object.entries(places)) {
    assert(!text.includes(TOKEN), `the token is in: ${place}`);
    assert(!text.includes(SECRET), `the secret is in: ${place}`);
  }
}

/** All that a person can operate has an id for tests, and a name for who cannot see it. The same rule as in check-testids.mjs. */
async function isOperable(page) {
  const wrong = await page.evaluate(() => {
    const operable = "button, a[href], input, select, textarea, [role=button], [role=dialog], [role=switch], [role=tab], [role=radio], [role=checkbox]";
    const ignored = "[data-sonner-toaster], input[aria-hidden=true], input[type=hidden], [data-sidebar=rail]";
    const nameOf = (element) => {
      const ids = element.getAttribute("aria-labelledby")?.split(/\s+/) ?? [];
      const labels = [...ids.map((id) => document.getElementById(id)), ...(element.labels ?? [])];
      return [element.getAttribute("aria-label"), element.title, ...labels.map((label) => label?.textContent), element.matches("input, select, textarea") ? "" : element.textContent].join("").trim();
    };
    return [...document.querySelectorAll(operable)]
      .filter((element) => element.checkVisibility() && !element.closest(ignored))
      .filter((element) => !element.dataset.testid || !nameOf(element))
      .map((element) => element.cloneNode(false).outerHTML.slice(0, 200));
  });
  assert.deepEqual(wrong, [], "these have no data-testid or no name");
}

async function shot(page, name) {
  if (!SCREENSHOTS) return;
  await keepsNoSecrets(page); // also not as dots
  mkdirSync(SCREENSHOTS, { recursive: true });
  await page.screenshot({ path: path.join(SCREENSHOTS, `${name}.png`), fullPage: true, animations: "disabled" });
}

// ---- What a person does, by `data-testid`

const at = (s, id) => s.page.getByTestId(id);
const click = (s, id) => at(s, id).click();
const sees = (s, id, timeout = SOON) => at(s, id).waitFor({ state: "visible", timeout });
const seesNo = (s, id, timeout = SOON) => at(s, id).waitFor({ state: "hidden", timeout });

/** Waits for the text, and says what there was in its place. */
async function says(s, id, expected, timeout = SOON) {
  try {
    await at(s, id).filter({ hasText: expected }).waitFor({ state: "visible", timeout });
  } catch {
    const texts = await at(s, id).allTextContents();
    assert.fail(`${id} has to say ${expected}, and ${texts.length ? `says ${JSON.stringify(texts)}` : "is not there"}`);
  }
}

async function isOff(s, id) {
  assert(await at(s, id).isDisabled(), `${id} can be used`);
}

async function counts(s, ids, expected) {
  for (const id of ids) assert.equal(await at(s, id).count(), expected, `${id} is ${expected ? "not there" : "there"}`);
}

async function connect(s, token = TOKEN) {
  await at(s, "connect-token").fill(token);
  await click(s, "connect-submit");
}

const goes = (s, hash) => s.page.evaluate((to) => { location.hash = to; }, hash);

/** Makes the page look at the server now, and not only when its next turn comes. */
const polls = (s) => s.page.evaluate(() => { document.dispatchEvent(new Event("visibilitychange")); });

/** Lets the page get the list of apps a few times more. */
async function pollsAgain(s) {
  for (let turn = 0; turn < 3; turn += 1) {
    const listed = s.page.waitForResponse((response) => new URL(response.url()).pathname === "/api/apps");
    await polls(s);
    await listed;
    await s.page.waitForTimeout(50); // for the page to take it
  }
}

/** Waits until the page knows what is live now, and gives its revision. A form that is opened then is for that, and for nothing else. */
async function isCurrent(s, app = APP) {
  const revision = await revisionOf(app);
  const end = Date.now() + CHANGE;
  while (s.revisions.get(app) !== revision) {
    assert(Date.now() < end, `the page does not get the revision of ${app}`);
    await polls(s);
    await s.page.waitForTimeout(100);
  }
  await s.page.waitForTimeout(50); // for the page to take it
  return revision;
}

/** Opens a section of the app that the page shows, once the page knows what is live now. What is done there is for that. */
async function opens(s, section, app = APP) {
  const revision = await isCurrent(s, app);
  await click(s, `tab-${section}`);
  return revision;
}

/** The same from the list of projects, so that nothing of the page before is left. */
async function opensAnew(s, section, app) {
  await goes(s, "#/");
  const revision = await isCurrent(s, app);
  await sees(s, `project-${app}`);
  await goes(s, section === "overview" ? `#/p/${app}` : `#/p/${app}/${section}`);
  await says(s, "project-name", app);
  return revision;
}

/** Opens the form for the next version, and gives the revision that it is for. */
async function opensEditor(s, app = APP) {
  const revision = await isCurrent(s, app);
  await goes(s, `#/p/${app}/deploy`);
  await says(s, "deploy-panel", `new version of ${app}`);
  return revision;
}

async function deploySource(s, source) {
  await isCurrent(s);
  await click(s, "deploy-project");
  await says(s, "deploy-panel", `new version of ${APP}`);
  assert.equal(await at(s, "app-code").inputValue(), "", "an update must not start from the example, which would replace the app");
  await at(s, "app-code").fill(source);
  await click(s, "deploy-submit");
}

/** The changes that a session has sent, from its request number `from` on. */
const changesBy = (s, from = 0) => s.requests.slice(from).filter((request) => request.method !== "GET");
/** Where it has sent them to. */
const sentBy = (s, from) => changesBy(s, from).map((request) => request.where);

/**
 * Does `change` while a request of the page is on its way, so that only the server can tell that it comes too late. The server has to refuse it.
 * The page does not poll while it waits, so it cannot see the change before the refusal.
 */
async function isTooLate(s, method, where, send, change) {
  const sending = s.hold(method, where);
  await send();
  await sending.arrived();
  await change();
  s.expect(method, where, 409);
  sending.release();
}

/** Enters a value of the access, which is not saved yet. */
async function stages(s, name, kind, value) {
  await at(s, "access-name").fill(name);
  await at(s, "access-kind").selectOption(kind);
  await at(s, "access-value").fill(value);
  await click(s, "access-add");
  await sees(s, `access-row-${name}-changed`);
}

/** Reviews what is staged, and saves it. */
async function saveAccess(s) {
  await click(s, "save-access");
  await sees(s, "access-dialog");
  await isOperable(s.page);
}

/** Opens the source of the version that the page shows, and compares all of it with what was deployed. */
async function viewsCode(s, source) {
  await click(s, "code-view");
  await sees(s, "code-source");
  // The space around it is up to the page.
  assert.equal((await at(s, "code-source").textContent()).trim(), source.trim(), "the page shows another source than the one that was deployed");
}

async function invoke(s) {
  await click(s, "invoke-submit");
  await sees(s, "invoke-result", CHANGE);
}

// ---- The apps

const EXAMPLE_ANSWER = "Hello from NeoCloud";
const script = (answer) => `local http = require("@neocloud/http")

http.on_request(function()
	return "${answer}"
end)
`;
const SECOND = "Hello from version 2";
const BROKEN = `local http = require("@neocloud/http")
error("this does not start")
`;
const WITH_ENV = `local env = require("@neocloud/env")
local http = require("@neocloud/http")

http.on_request(function()
	local key = if env.get("API_KEY") then "set" else "not set"
	return "mode " .. tostring(env.get("MODE")) .. ", key " .. key
end)
`;
const manifest = (...apis) => JSON.stringify({ app: APP, apis });
const upload = { name: "with-env.tar.gz", mimeType: "application/gzip", buffer: archive({ "main.luau": WITH_ENV, "neocloud.json": manifest("@neocloud/env", "@neocloud/http") }) };
/** Requires its modules by long brackets, and has `@neocloud/kv` only where that is no call. */
const LONG_BRACKETS = `local http = require([==[@neocloud/http]==])
local env = require [[@neocloud/env]]
-- require([[@neocloud/kv]])
--[=[ this comment goes on after ]]
require([[@neocloud/kv]])
]=]
local text = [==[ this text goes on after ]] and ]=]
require("@neocloud/kv") require([[@neocloud/kv]])
]==]
local quoted = "require([[@neocloud/kv]])"

http.on_request(function()
	return "long brackets, mode " .. tostring(env.get("MODE")) .. ", texts " .. tostring(#text > 0 and #quoted > 0)
end)
`;
const packageOf = (app, text) => archive({ "main.luau": script(text), "neocloud.json": JSON.stringify({ app, apis: ["@neocloud/http"] }) });
const TAG = "v1.0.0";
const RELEASED = `Hello from ${TAG}`;
const release = archive({ "main.luau": script(RELEASED), "neocloud.json": manifest("@neocloud/http") });

// What others do to the second app, without the browser.

/** One that answers with its setting and its secret. */
const configurable = archive({ "main.luau": WITH_ENV, "neocloud.json": JSON.stringify({ app: OTHER, apis: ["@neocloud/env", "@neocloud/http"] }) });

/** Makes the second app, which has version 1 then. More packages are its next versions. */
async function creates(...packages) {
  for (const [index, content] of packages.entries()) {
    ours.add(OTHER);
    const { status, body } = await api("POST", appApi(index === 0 ? "/create" : "/deployments", OTHER), content);
    assert.deepEqual([status, body.version], [201, index + 1], `version ${index + 1} of ${OTHER} could not be made`);
  }
}

async function removes() {
  assert.equal((await api("DELETE", appApi("", OTHER))).status, 204, `${OTHER} could not be removed`);
  ours.delete(OTHER);
}

/** The next app has the same name, and the same version and state if it gets as many packages. */
async function recreates(...packages) {
  await removes();
  await creates(...packages);
}

/** Changes the second app as a client does that knows of no revisions. */
async function changes(rest, body) {
  const answer = await api("POST", appApi(rest, OTHER), body);
  assert.equal(answer.status, 200, `${rest} answers ${JSON.stringify(answer.body)}`);
  assert(!("revision" in answer.body), `${rest} has a revision for who does not ask for it`);
  return answer.body;
}

const sourceOf = (more = {}) => ({ repository: REPOSITORY, asset: ASSET, pinned: null, automatic: false, resume: false, ...more });
/** Where a CI sends a release to. */
const pushTo = (tag) => `/sync?${new URLSearchParams({ repository: REPOSITORY, asset: ASSET, tag })}`;

/** The second app gets a source, and a release that waits. */
async function followsReleases() {
  await changes("/source", sourceOf());
  const { candidate } = await changes(pushTo(TAG), packageOf(OTHER, RELEASED));
  assert.equal(candidate?.tag, TAG, "no release waits");
  return candidate;
}

/** The operations that change only what is live under a revision, as the server names them. */
const GUARDED = ["DELETE /api/apps/{app}/guarded", ...["access", "source", "sync", "promote", "rollback", "invoke"].map((name) => `POST /api/apps/{app}/guarded/${name}`)];

// ---- The scenarios, by their titles in the feature

/** The session of the whole story. */
let s;
/** The apps that are ours to remove. */
const ours = new Set();
/** What the editor had when version 1 was deployed. */
let example;
/** Of the version with `@neocloud/env`. */
let third;
/** Of the release. */
let fourth;

const scenarios = {
  async "The page comes from the program and needs no other server"() {
    const { status, body } = await api("GET", "/api/apps");
    assert.equal(status, 200, "the server does not accept NEOCLOUD_API_TOKEN");
    assert.deepEqual(body.apps, [], "the server has apps already: start one with an empty database for this");

    s = await open();
    const response = await s.page.goto(CONSOLE);
    assert.equal(response.status(), 200);
    assert(!response.fromServiceWorker());
    assert.equal(await response.text(), packed("index.html"), "the binary has another console than console.tar.gz: build it again");
    const policy = (await response.allHeaders())["content-security-policy"] ?? "";
    for (const part of ["default-src 'none'", "script-src 'self'", "connect-src 'self'", "frame-ancestors 'none'"]) assert(policy.includes(part), `the policy has no ${part}: ${policy}`);

    await sees(s, "connect-page");
    for (const kind of [".js", ".css"]) assert(s.assets.some((asset) => asset.where.endsWith(kind) && asset.status === 200), `the page loads no ${kind} from the server`);
    assert.deepEqual(s.requests.filter((request) => request.where.startsWith("/api/")), [], "the page asks the API before anybody has signed in");
    assert.equal(await at(s, "connect-token").getAttribute("type"), "password");
    await isOff(s, "connect-submit");
    await isOperable(s.page);
    await shot(s.page, "01-connect");
  },

  async "A wrong token is refused"() {
    s.expect("GET", "/api/capabilities", 401);
    await connect(s, `wrong-${run}`);
    await says(s, "connect-error", "did not accept this token");
    await sees(s, "connect-page");
    await counts(s, ["console-shell"], 0);
    await at(s, "connect-token").fill("");
  },

  async "I connect, and see a server without apps"() {
    const connecting = s.hold("GET", "/api/capabilities");
    const listing = s.hold("GET", "/api/apps");
    await connect(s);
    await connecting.arrived();
    await says(s, "connect-submit", "Connecting…");
    await isOff(s, "connect-submit");
    connecting.release();

    await listing.arrived();
    await sees(s, "projects-loading");
    await counts(s, ["projects-empty"], 0);
    listing.release();
    await says(s, "projects-empty", "No projects yet");
    await counts(s, ["projects-loading"], 0);
    for (const state of ["running", "starting", "failed"]) await says(s, `count-${state}`, `0${state}`);

    const health = (await api("GET", "/api/health")).body;
    assert.equal(health.status, "ok");
    await says(s, "server-health", "Healthy");
    await says(s, "server-version", (await api("GET", "/api/capabilities")).body.server_version);
    await isOperable(s.page);
    await shot(s.page, "02-empty");
  },

  async "A list that cannot be read is no empty list"() {
    await click(s, "disconnect");
    const broken = s.fail("GET", "/api/apps", 502, { html: "<h1>Bad Gateway</h1>" });
    await connect(s);
    await says(s, "projects-error", "can't be reached");
    await counts(s, ["projects-empty", "projects-loading"], 0);
    await shot(s.page, "03-failure");
    broken.end();
    await click(s, "projects-retry");
    await sees(s, "projects-empty");
    await seesNo(s, "projects-error");
  },

  async "The token is forgotten when I disconnect or reload"() {
    await click(s, "disconnect");
    await sees(s, "connect-page");
    assert.equal(await at(s, "connect-token").inputValue(), "");
    await counts(s, ["console-shell", "connect-error"], 0);
    await keepsNoSecrets(s.page);

    await connect(s);
    await sees(s, "projects-empty");
    await s.page.reload();
    await sees(s, "connect-page");
    assert.equal(await at(s, "connect-token").inputValue(), "");
    await counts(s, ["console-shell"], 0);

    await connect(s);
    await sees(s, "projects-empty");
  },

  async "I create an app from the example"() {
    await click(s, "create-project");
    await sees(s, "new-project-page");
    await at(s, "app-name").fill("-no-name");
    await sees(s, "deploy-name-problem");
    await isOff(s, "deploy-submit");

    await at(s, "app-name").fill(APP);
    await seesNo(s, "deploy-name-problem");
    example = await at(s, "app-code").inputValue();
    assert(example.includes(`return "${EXAMPLE_ANSWER}"`), "the editor does not start with the example");
    await says(s, "deploy-impact", "@neocloud/http");
    await isOperable(s.page);
    await shot(s.page, "04-create");

    const deploying = s.hold("POST", appApi("/create"));
    ours.add(APP);
    await click(s, "deploy-submit");
    await deploying.arrived();
    await says(s, "deploy-submit", "Deploying…");
    await isOff(s, "deploy-submit");
    assert.equal((await api("GET", appApi())).status, 404, "the app is there before the server got it");

    // Somebody else wants the same name while it is still free, and is a moment late.
    const late = await open();
    await late.page.goto(CONSOLE);
    await connect(late);
    await click(late, "create-project");
    await at(late, "app-name").fill(APP);
    await at(late, "app-code").fill(script("Hello from somebody else"));
    const creating = late.hold("POST", appApi("/create"));
    await click(late, "deploy-submit");
    await creating.arrived();
    deploying.release();

    await says(s, "project-notice", `Version 1 of ${APP} is deployed`, CHANGE);
    await says(s, "project-name", APP);
    await says(s, "project-state", "Running");
    await says(s, "overview-live-version", /^1$/);
    await says(s, "overview-version-files", "2 files");
    await runs(1, EXAMPLE_ANSWER);
    await isOperable(s.page);
    await shot(s.page, "05-overview");

    late.expect("POST", appApi("/create"), 409);
    creating.release();
    await says(late, "deploy-failure", "taken", CHANGE);
    await runs(1, EXAMPLE_ANSWER);
    assert.deepEqual(sentBy(late), [appApi("/create")], "the page tries something else after the refusal");
    await late.settle();
    await late.close();
    sessions.pop();
  },

  async "The name of an app that is there is not taken twice"() {
    await click(s, "nav-all-projects");
    await sees(s, `project-${APP}`);
    await says(s, `project-card-${APP}-state`, "Running");
    await says(s, "count-running", "1running");
    await shot(s.page, "06-projects");
    await click(s, "create-project");
    await at(s, "app-name").fill(APP);
    const before = s.requests.length;
    await click(s, "deploy-submit");
    await says(s, "deploy-failure", "There is already an app");
    assert.deepEqual(s.requests.slice(before).filter((request) => request.method !== "GET"), []);
    await runs(1, EXAMPLE_ANSWER);
    await click(s, "nav-projects");
    await click(s, `project-${APP}`);
    await sees(s, "overview-page");
  },

  async "I see what is in a version"() {
    const where = appApi("/deployments/1");
    const loading = s.hold("GET", where);
    await click(s, "tab-code");
    await loading.arrived();
    await sees(s, "code-loading");
    loading.release();
    await sees(s, "code-files");
    await says(s, "code-detail-version", "Version 1");
    await sees(s, "code-detail-live");

    const { files, entry } = (await api("GET", where)).body;
    assert.deepEqual(files.map((file) => file.path).sort(), ["main.luau", "neocloud.json"]);
    const shown = await at(s, "code-file").evaluateAll((rows) => rows.map((row) => ({ path: row.dataset.path, bytes: Number(row.dataset.bytes) })));
    assert.deepEqual(shown, files);
    const row = at(s, "code-file").filter({ has: at(s, "code-file-entry") });
    assert.equal(await row.getAttribute("data-path"), entry);
    await isOperable(s.page);

    const broken = s.fail("GET", where, 500);
    await click(s, "refresh-code");
    await says(s, "code-page-error", "the test answers 500");
    broken.end();
    await click(s, "refresh-code");
    await seesNo(s, "code-page-error");
    await sees(s, "code-files");
  },

  async "I read the source of a version"() {
    const where = appApi("/deployments/1/code");
    // The manifest can have values in its `vars`, so only scripts are here.
    assert.deepEqual(await api("GET", where), { status: 200, body: { files: [{ path: "main.luau", source: example }] } });
    await counts(s, ["code-contents-note", "code-source"], 0);

    const broken = s.fail("GET", where, 500);
    await click(s, "code-view");
    await says(s, "code-source-error", "the test answers 500");
    await counts(s, ["code-source"], 0);
    await sees(s, "code-files");
    broken.end();

    const reading = s.hold("GET", where);
    await click(s, "code-view");
    await reading.arrived();
    await sees(s, "code-source-loading");
    await isOff(s, "code-view");
    await counts(s, ["code-source", "code-source-error"], 0);
    reading.release();
    await sees(s, "code-source");
    assert.equal(await at(s, "code-path").inputValue(), "main.luau");
    assert.equal((await at(s, "code-source").textContent()).trim(), example.trim(), "the page shows another source than the one that was deployed");
    await sees(s, "code-files");
    await isOperable(s.page);
    await shot(s.page, "07-code");
  },

  async "A server that gives no source still lists the files"() {
    const other = await open({ mask: ["GET /api/apps/{app}/deployments/{version}/code"] });
    await other.page.goto(CONSOLE);
    await connect(other);
    await click(other, `project-${APP}`);
    await click(other, "tab-code");
    await sees(other, "code-files");
    await says(other, "code-detail-version", "Version 1");
    assert.equal(await at(other, "code-file").count(), 2);
    await says(other, "code-contents-note", "no operation that returns source code");
    await counts(other, ["code-viewer", "code-view", "code-source"], 0);
    assert.deepEqual(other.requests.filter((request) => request.where.endsWith("/code")), [], "the page asks for what the server does not have");
    await isOperable(other.page);
    await shot(other.page, "07-code-without-source");
    await other.settle();
    await other.close();
    sessions.pop();
  },

  async "I send a test request to the live version"() {
    await opens(s, "invoke");
    const first = s.requests.length;
    await invoke(s);
    assert.deepEqual(sentBy(s, first), [guarded("/invoke")]);
    assert.equal(await at(s, "invoke-result").getAttribute("data-outcome"), "answered");
    await says(s, "invoke-status", /^200$/);
    await says(s, "invoke-answered-version", /^1$/);
    await says(s, "invoke-response", EXAMPLE_ANSWER);
    await isOperable(s.page);
    await shot(s.page, "08-invoke");

    // The page refuses this itself, so that no login is ever sent along.
    await at(s, "invoke-headers").fill("Cookie: a=b");
    const before = s.requests.length;
    await click(s, "invoke-submit");
    await says(s, "invoke-invalid", "cookie");
    assert.deepEqual(s.requests.slice(before).filter((request) => request.method === "POST"), []);
  },

  async "I deploy version 2"() {
    const { apps } = (await api("GET", "/api/apps")).body;
    assert(apps.every((app) => !("revision" in app)), "the list has revisions for who does not ask for them");
    const revision = await revisionOf();
    const start = s.requests.length;
    await deploySource(s, script(SECOND));
    await says(s, "project-notice", `Version 2 of ${APP} is deployed`, CHANGE);
    assert.deepEqual(changesBy(s, start), [{ method: "POST", where: appApi("/replace"), revision }]);
    assert.notEqual(await revisionOf(), revision, "another version is live under the same revision");
    await says(s, "project-version", "Version 2");
    await runs(2, SECOND);

    await opens(s, "deployments");
    assert.equal(await at(s, "history-row-2").getAttribute("data-live"), "true");
    assert.equal(await at(s, "history-row-1").getAttribute("data-live"), "false");
    await counts(s, ["rollback-2"], 0);
    await sees(s, "rollback-1");
    await isOperable(s.page);
    await shot(s.page, "09-deployments");

    await click(s, "tab-code");
    await says(s, "code-detail-version", "Version 2");
    await viewsCode(s, script(SECOND));
    await at(s, "code-version").selectOption("1");
    await says(s, "code-detail-version", "Version 1");
    // What is open must never be of another version than the one that is named.
    await at(s, "code-source").filter({ hasText: SECOND }).waitFor({ state: "hidden" });
    await viewsCode(s, example);

    await click(s, "tab-invoke");
    await at(s, "invoke-version").selectOption("1");
    const before = s.requests.length;
    await invoke(s);
    assert.deepEqual(sentBy(s, before), [appApi("/invoke-isolated")], "only this operation never reaches the live version");
    await says(s, "invoke-answered-version", /^1$/);
    await says(s, "invoke-response", EXAMPLE_ANSWER);
    await runs(2, SECOND);
  },

  async "A version that does not start changes nothing, and the page says why"() {
    s.expect("POST", appApi("/replace"), 422);
    await deploySource(s, BROKEN);
    await says(s, "deploy-failure", "this does not start", CHANGE);
    await runs(2, SECOND);

    await click(s, "tab-overview");
    await says(s, "overview-problem-message", "a script raised an error");
    await says(s, "overview-problem-location", "main.luau:2");
    await shot(s.page, "10-problem");

    await click(s, "tab-logs");
    await sees(s, "logs-list");
    const failed = s.page.locator('[data-testid="logs-list"] [data-event="deployment_failed"]');
    assert.equal(await failed.count(), 1);
    const text = await failed.textContent();
    assert(text.includes("script_error") && text.includes("main.luau:2"), text);
    assert(!text.includes("this does not start"), "the logs have a text of the app");
    assert.equal(await s.page.locator('[data-testid="logs-list"] [data-event="deployed"]').count(), 2);

    await click(s, "logs-level-error");
    await says(s, "logs-count", "1 of 3 entries");
    const refreshing = s.hold("GET", appApi("/logs"));
    await click(s, "refresh-logs");
    await refreshing.arrived();
    await says(s, "refresh-logs", "Refreshing…");
    await isOff(s, "refresh-logs");
    refreshing.release();
    await says(s, "refresh-logs", /^\s*Refresh\s*$/);
    await says(s, "logs-count", "1 of 3 entries");
    await isOperable(s.page);
    await shot(s.page, "11-logs");
  },

  async "An update that asks for more waits for my grant"() {
    const choose = async () => {
      await isCurrent(s);
      await click(s, "deploy-project");
      await at(s, "app-package").setInputFiles(upload);
      await says(s, "deploy-archive", "2 files");
      await says(s, "deploy-impact", "@neocloud/env");
      await click(s, "deploy-submit");
    };
    s.expect("POST", appApi("/replace"), 409);
    await choose();
    await says(s, "deploy-failure", "@neocloud/env", CHANGE);
    await runs(2, SECOND);
    await shot(s.page, "12-refused");

    await click(s, "tab-logs");
    await says(s, "logs-list", "not_allowed");

    await opens(s, "access");
    assert.equal(await at(s, "grant-neocloud-http").isChecked(), true);
    assert.equal(await at(s, "grant-neocloud-env").isChecked(), false);
    await isOff(s, "save-access");
    await at(s, "grant-neocloud-env").check();
    await says(s, "grant-neocloud-env-changed", "will be granted");
    assert.deepEqual((await api("GET", appApi("/access"))).body.granted, ["@neocloud/http"], "it is granted before I have confirmed it");
    await saveAccess(s);
    await says(s, "access-dialog-grant", "@neocloud/env");
    await click(s, "confirm-access");
    await says(s, "access-page-notice", "Access saved", CHANGE);
    assert.deepEqual((await api("GET", appApi("/access"))).body.granted.sort(), ["@neocloud/env", "@neocloud/http"]);

    await choose();
    await says(s, "project-notice", `of ${APP} is deployed`, CHANGE);
    third = (await live()).version;
    assert(third > 2, `version ${third} is no new one`);
    await says(s, "project-version", `Version ${third}`);
    await runs(third, "mode nil, key not set");
    await counts(s, ["overview-problem"], 0);
  },

  async "A secret that the server refuses has left the page"() {
    await opens(s, "access");
    await sees(s, "access-values-empty");
    for (const [name, kind, value] of [["MODE", "plain", "fast"], ["API_KEY", "secret", SECRET]]) {
      await at(s, "access-name").fill(name);
      await at(s, "access-kind").selectOption(kind);
      await at(s, "access-value").fill(value);
      await click(s, "access-add");
    }
    const refused = s.fail("POST", guarded("/access"), 422);
    const before = s.requests.length;
    await saveAccess(s);
    await click(s, "confirm-access");
    await says(s, "access-page-error", "Nothing has changed");
    refused.end();
    await sees(s, "access-row-API_KEY-missing");
    await says(s, "access-row-MODE-changed", "will be added");
    await isOff(s, "save-access");
    await keepsNoSecrets(s.page);
    await isOperable(s.page);

    await click(s, "access-reenter-API_KEY");
    assert.equal(await at(s, "access-name").inputValue(), "API_KEY");
    assert.equal(await at(s, "access-kind").inputValue(), "secret");
    assert.equal(await at(s, "access-value").inputValue(), "", "the page still has the secret");
    await click(s, "access-discard");
    await sees(s, "access-values-empty");
    assert.deepEqual(sentBy(s, before), [guarded("/access")], "the page sends the change again by itself");
    assert.deepEqual((await api("GET", appApi("/access"))).body.settings, {});
  },

  async "I set a setting and a secret"() {
    await opens(s, "access");
    await sees(s, "access-values-empty");
    for (const [name, kind, value] of [["MODE", "plain", "fast"], ["API_KEY", "secret", SECRET]]) {
      await at(s, "access-name").fill(name);
      await at(s, "access-kind").selectOption(kind);
      await at(s, "access-value").fill(value);
      await click(s, "access-add");
      await says(s, `access-row-${name}-changed`, "will be added");
      assert.equal(await at(s, "access-value").inputValue(), "", "the value stays in its field");
    }
    await saveAccess(s);
    await says(s, "access-dialog-plain", "MODE");
    await says(s, "access-dialog-secret", "API_KEY");
    await keepsNoSecrets(s.page);
    await click(s, "confirm-access");
    await says(s, "access-page-notice", "Access saved", CHANGE);
    await says(s, "access-row-API_KEY", /^\s*secret\s*API_KEY/);
    await says(s, "access-row-MODE", /^\s*plain\s*MODE/);
    assert.deepEqual((await api("GET", appApi("/access"))).body.settings, { API_KEY: "secret", MODE: "plain" });
    await runs(third, "mode fast, key set");
    await isOperable(s.page);
    await shot(s.page, "13-access");

    await opens(s, "invoke");
    await invoke(s);
    await says(s, "invoke-status", /^200$/);
    await sees(s, "invoke-redacted");
    await counts(s, ["invoke-response", "invoke-response-headers"], 0);
  },

  async "Withdrawing what an app needs stops it until I grant it again"() {
    await opens(s, "access");
    await at(s, "grant-neocloud-http").uncheck();
    await saveAccess(s);
    await says(s, "access-dialog-stops", "The app stops with this change");
    await click(s, "confirm-access");
    await says(s, "access-page-error", "the app has stopped", CHANGE);
    await says(s, "project-state", "Failed");
    assert.equal((await live()).state, "failed");
    assert.notEqual((await answer()).status, 200);
    await shot(s.page, "14-stopped");

    await click(s, "access-unmet-grant");
    await saveAccess(s);
    await says(s, "access-dialog-grant", "@neocloud/http");
    await click(s, "confirm-access");
    await says(s, "access-page-notice", "Access saved", CHANGE);
    await says(s, "project-state", "Running");
    await runs(third, "mode fast, key set");
  },

  async "An access change that a proxy answers with 503 is not called refused"() {
    await opens(s, "access");
    const setMode = async (value) => {
      await click(s, "access-replace-MODE");
      await at(s, "access-value").fill(value);
      await click(s, "access-add");
      await says(s, "access-row-MODE-changed", "will be replaced");
      await saveAccess(s);
    };
    await setMode("slow");
    const before = s.requests.length;
    const lost = s.lose("POST", guarded("/access"), { status: 503 });
    await click(s, "confirm-access");
    await says(s, "access-page-error", "unknown whether the change was made", CHANGE);
    lost.end();
    assert(!(await at(s, "access-page-error").textContent()).includes("Nothing has changed"), "the page calls a change refused that was made");
    await runs(third, "mode slow, key set");

    // It is not only that nothing is left to save: nothing can be entered either.
    for (const id of ["save-access", "access-replace-MODE", "access-name", "access-value", "access-add", "grant-neocloud-http"]) await isOff(s, id);
    await counts(s, ["access-row-MODE-changed", "access-dialog"], 0);
    await at(s, "access-form").evaluate((form) => form.requestSubmit());
    assert.deepEqual(sentBy(s, before), [guarded("/access")], "the page sends the change again");
    await isOperable(s.page);
    await shot(s.page, "14-access-unknown");

    await click(s, "access-reload");
    await seesNo(s, "access-page-error");
    await setMode("fast");
    await click(s, "confirm-access");
    await says(s, "access-page-notice", "Access saved", CHANGE);
    await runs(third, "mode fast, key set");
  },

  async "A deployment whose answer is lost is not sent again"() {
    await isCurrent(s);
    await click(s, "deploy-project");
    await at(s, "app-package").setInputFiles(upload);
    await says(s, "deploy-archive", "2 files");
    const lost = s.lose("POST", appApi("/replace"), { content: upload.buffer });
    const before = s.requests.length;
    // The page looks at once what the server has, and that fails too.
    const unread = s.fail("GET", appApi("/deployments"), 500);
    await click(s, "deploy-submit");
    await says(s, "deploy-unconfirmed", `not confirmed whether ${APP} was deployed`, CHANGE);
    lost.end();
    await says(s, "deploy-unconfirmed-problem", "can't be reached");
    await says(s, "deploy-unconfirmed-read-problem", "the test answers 500");
    unread.end();
    const made = (await live()).version;
    assert(made > third, "the server has not made the version, so this proves nothing");
    // It is no refusal, and without an outcome there is nothing that I could have reviewed.
    await counts(s, ["deploy-failure", "deploy-success", "deploy-unconfirmed-outcome"], 0);
    for (const id of ["deploy-submit", "deploy-unconfirmed-accept", "app-package"]) await isOff(s, id);
    // As with the Enter key, which needs no button.
    await at(s, "deploy-form").evaluate((form) => form.requestSubmit());

    // The history waits for changes under way and the list of apps does not, so the list has to be read after it.
    const history = s.hold("GET", appApi("/deployments"));
    await click(s, "deploy-unconfirmed-check");
    await history.arrived();
    await sees(s, "deploy-unconfirmed-reading");
    for (const id of ["deploy-unconfirmed-check", "deploy-unconfirmed-accept", "deploy-submit"]) await isOff(s, id);
    const list = s.hold("GET", "/api/apps");
    history.release();
    await list.arrived();
    await sees(s, "deploy-unconfirmed-reading");
    await counts(s, ["deploy-unconfirmed-outcome"], 0);
    await isOff(s, "deploy-unconfirmed-accept");
    list.release();

    await sees(s, "deploy-unconfirmed-outcome");
    await says(s, "deploy-unconfirmed-before", `Version ${third} was live`);
    await says(s, "deploy-unconfirmed-history", `Version ${made} (live)`);
    await says(s, "deploy-unconfirmed-app", `Version ${made}, running`);
    await counts(s, ["deploy-unconfirmed-read-problem", "deploy-unconfirmed-store"], 0);
    // To have read it is not enough: I have to say that I have reviewed it.
    await isOff(s, "deploy-submit");
    await isOperable(s.page);
    await shot(s.page, "14-unconfirmed");

    // Leaving the page is no review either.
    await click(s, "tab-overview");
    await sees(s, "overview-page");
    await click(s, "deploy-project");
    await sees(s, "deploy-unconfirmed");
    for (const id of ["deploy-submit", "deploy-unconfirmed-accept", "app-package"]) await isOff(s, id);
    await click(s, "deploy-unconfirmed-check");
    await says(s, "deploy-unconfirmed-history", `Version ${made} (live)`);
    await click(s, "deploy-unconfirmed-accept");
    await seesNo(s, "deploy-unconfirmed");
    await at(s, "app-package").setInputFiles(upload);
    await says(s, "deploy-archive", "2 files");
    assert(await at(s, "deploy-submit").isEnabled(), "another deployment is not possible after the review");

    // It was possible, and is not wanted: the version is there.
    await click(s, "tab-deployments");
    await sees(s, `history-row-${made}`);
    await says(s, "project-version", `Version ${made}`, CHANGE);
    assert.deepEqual(sentBy(s, before), [appApi("/replace")], "the page sends the deployment again");
    // Unlike its number, its answer is that of the version before, so the release comes upon the same app as without this scenario.
    third = made;
    await runs(third, "mode fast, key set");
  },

  async "A release waits for me"() {
    s.expect("GET", appApi("/source"), 404); // so says the server that an app has no source
    await opens(s, "releases");
    await says(s, "release-source-name", "No source yet");
    await counts(s, ["sync-release", "promote-release"], 0);
    await at(s, "release-source-repository").fill(REPOSITORY);
    await at(s, "release-source-asset").fill(ASSET);
    await click(s, "save-source");
    await says(s, "releases-page-notice", "The source is saved");
    await sees(s, "release-candidate-none");

    const wrong = s.push("v0.9.0", Buffer.from("no archive"));
    s.expect("POST", guarded("/sync"), 422);
    await click(s, "sync-release");
    await sees(s, "releases-problem");
    assert.equal(await at(s, "releases-problem").getAttribute("data-problem"), "bad_archive");
    await sees(s, "release-candidate-none");
    wrong.end();

    const right = s.push(TAG, release);
    await click(s, "sync-release");
    await says(s, "release-candidate-tag", TAG, CHANGE);
    right.end();
    await says(s, "releases-page-notice", `${TAG} has arrived`);
    await seesNo(s, "releases-problem");
    await says(s, "release-candidate-sha256-text", createHash("sha256").update(release).digest("hex"));
    await sees(s, "release-candidate-grants-neocloud-http");
    await sees(s, "release-candidate-hold-new-source");
    await sees(s, "release-candidate-hold-manual");

    await click(s, "preview-release");
    await says(s, "preview-body", RELEASED, CHANGE);
    await says(s, "preview-status", "answered 200");
    await runs(third, "mode fast, key set");
    await isOperable(s.page);
    await shot(s.page, "15-release");
  },

  async "An older server is not asked for more than it can do safely"() {
    // Without these two, the older operations could replace an app, or send a test to the live version.
    const other = await open({ mask: ["POST /api/apps/{app}/create", "POST /api/apps/{app}/invoke-isolated"] });
    await other.page.goto(CONSOLE);
    await connect(other);
    await sees(other, `project-${APP}`);
    await counts(other, ["create-project", "nav-new"], 0);
    await click(other, `project-${APP}`);
    await sees(other, "deploy-project");
    // A new version is as safe as ever, because that needs neither of the two.
    await opensEditor(other);
    await at(other, "app-code").fill(script("never sent"));
    assert(await at(other, "deploy-submit").isEnabled(), "a new version cannot be deployed");
    await click(other, "tab-invoke");
    await sees(other, "invoke-isolated-unsupported");
    assert.equal(await at(other, "invoke-version").locator("option").count(), 1, "a version is offered that cannot be tested apart");
    await isOperable(other.page);
    await goes(other, "#/new");
    await says(other, "section-unsupported", "cannot create a project without the risk of replacing one");
    await counts(other, ["deploy-form"], 0);
    assert.deepEqual(sentBy(other), []);
    await other.settle();
    await other.close();
    sessions.pop();
  },

  async "A server that cannot replace safely is sent no new version"() {
    const other = await open({ mask: ["POST /api/apps/{app}/replace"] });
    await other.page.goto(CONSOLE);
    await connect(other);
    await click(other, `project-${APP}`);
    await sees(other, "overview-page");
    await counts(other, ["deploy-project"], 0);
    await goes(other, `#/p/${APP}/deploy`);
    await sees(other, "section-unsupported");
    await counts(other, ["deploy-form"], 0);
    // To create an app is as safe as ever.
    await goes(other, "#/new");
    await at(other, "app-name").fill(OTHER);
    assert(await at(other, "deploy-submit").isEnabled(), "a new app cannot be created");
    assert.deepEqual(sentBy(other), []);
    await other.settle();
    await other.close();
    sessions.pop();

    // This one has the operation, and does not say what is live.
    const blind = await open({ hidesRevisions: true });
    await blind.page.goto(CONSOLE);
    await connect(blind);
    await sees(blind, `project-${APP}`);
    await goes(blind, `#/p/${APP}/deploy`);
    await says(blind, "deploy-outdated", "not known yet what is live");
    await at(blind, "app-code").fill(script("never sent"));
    await isOff(blind, "deploy-submit");
    await click(blind, "deploy-outdated-reread");
    await says(blind, "deploy-outdated-problem", "did not identify the live version");
    await isOff(blind, "deploy-submit");
    await at(blind, "deploy-form").evaluate((form) => form.requestSubmit());
    await isOperable(blind.page);
    // The same goes for every other change.
    await click(blind, "remove-project");
    await sees(blind, "remove-outdated");
    await isOff(blind, "confirm-remove");
    await click(blind, "cancel-remove");
    await seesNo(blind, "remove-dialog");
    for (const [tab, note, ids] of [
      ["deployments", "history-unidentified", ["rollback-1"]],
      ["access", "access-unidentified", ["grant-neocloud-http", "access-name", "save-access"]],
      ["releases", "releases-unidentified", ["save-source", "sync-release", "promote-release"]],
      ["invoke", "invoke-unidentified", ["invoke-submit"]],
    ]) {
      await click(blind, `tab-${tab}`);
      await sees(blind, note);
      for (const id of ids) await isOff(blind, id);
      await isOperable(blind.page);
    }
    assert.deepEqual(sentBy(blind), [], "the page sends a change without a revision");
    await blind.settle();
    await blind.close();
    sessions.pop();
  },

  async "A server that cannot check what I have seen is sent no change"() {
    const other = await open({ mask: GUARDED });
    await other.page.goto(CONSOLE);
    await connect(other);
    await click(other, `project-${APP}`);
    await sees(other, "deploy-project"); // which the server does check
    await counts(other, ["remove-project"], 0);

    await click(other, "tab-deployments");
    await sees(other, "history-row-1");
    await counts(other, ["rollback-1"], 0);

    await click(other, "tab-access");
    await sees(other, "access-read-only");
    await isOff(other, "grant-neocloud-http");
    await counts(other, ["access-form", "save-access"], 0);

    await click(other, "tab-releases");
    await says(other, "release-candidate-tag", TAG);
    await sees(other, "preview-release"); // which changes nothing
    await sees(other, "releases-unguarded");
    await counts(other, ["save-source", "sync-release", "promote-release"], 0);
    await isOperable(other.page);

    // A version that is not live can still be tested apart.
    await goes(other, `#/p/${APP}/invoke`);
    await sees(other, "invoke-live-unsupported");
    await isOff(other, "invoke-submit");
    await at(other, "invoke-form").evaluate((form) => form.requestSubmit());
    await at(other, "invoke-version").selectOption("1");
    assert(await at(other, "invoke-submit").isEnabled(), "version 1 cannot be tested apart");

    assert.deepEqual(sentBy(other), []);
    await other.settle();
    await other.close();
    sessions.pop();
  },

  async "What the server cannot do is not offered"() {
    const { operations } = (await api("GET", "/api/capabilities")).body;
    const changes = operations.filter((operation) => !operation.startsWith("GET "));
    const other = await open({ mask: [...changes, "GET /api/apps/{app}/logs"] });
    await other.page.goto(CONSOLE);
    await connect(other);
    await sees(other, `project-${APP}`);
    await counts(other, ["create-project", "nav-new", `project-card-${APP}-logs`], 0);

    await click(other, `project-${APP}`);
    await sees(other, "overview-page");
    await counts(other, ["tab-overview", "tab-code", "tab-deployments", "tab-releases", "tab-access"], 1);
    await counts(other, ["deploy-project", "remove-project", "tab-logs", "tab-invoke"], 0);

    await click(other, "tab-deployments");
    await sees(other, "history-row-1");
    await counts(other, ["rollback-1", "rollback-2"], 0);

    await click(other, "tab-access");
    await sees(other, "access-read-only");
    await isOff(other, "grant-neocloud-http");
    await counts(other, ["access-form", "save-access", "access-remove-MODE"], 0);

    await click(other, "tab-releases");
    await says(other, "release-candidate-tag", TAG);
    await counts(other, ["save-source", "sync-release", "preview-release", "promote-release"], 0);
    await isOperable(other.page);
    await shot(other.page, "16-read-only");

    for (const page of ["logs", "invoke", "deploy"]) {
      await goes(other, `#/p/${APP}/${page}`);
      await sees(other, "section-unsupported");
      await counts(other, [`${page}-page`, "deploy-form"], 0);
    }
    await goes(other, "#/new");
    await says(other, "section-unsupported", "cannot create a project");

    // A server from before there were releases.
    other.mask.push("GET /api/apps/{app}/source");
    await click(other, "disconnect");
    await connect(other);
    await click(other, `project-${APP}`);
    await sees(other, "overview-page");
    await counts(other, ["tab-releases"], 0);
    await goes(other, `#/p/${APP}/releases`);
    await sees(other, "section-unsupported");
    await counts(other, ["releases-page"], 0);

    assert.deepEqual(other.requests.filter((request) => request.method !== "GET"), []);
    await other.settle();
    await other.close();
    sessions.pop();
  },

  async "I promote the release"() {
    await click(s, "promote-release");
    await says(s, "promote-source", `${REPOSITORY} · ${ASSET}`);
    await sees(s, "promote-grants-neocloud-http");
    await isOff(s, "confirm-promote");
    await at(s, "promote-grants-accept").check();
    await isOperable(s.page);
    await shot(s.page, "17-promote");
    await click(s, "confirm-promote");
    await says(s, "releases-page-notice", `${TAG} is live now`, CHANGE);
    await says(s, "release-source-live", `${TAG} is live`);
    await sees(s, "release-candidate-none");
    fourth = (await live()).version;
    assert(fourth > third, `version ${fourth} is no new one`);
    await says(s, "project-version", `Version ${fourth}`);
    await runs(fourth, RELEASED);
    const source = (await api("GET", appApi("/source"))).body;
    assert.deepEqual([source.live, source.candidate, source.problem], [TAG, null, null]);
  },

  async "I roll back"() {
    await opens(s, "deployments");
    const broken = s.fail("POST", guarded("/rollback"), 500);
    await click(s, "rollback-1");
    await says(s, "rollback-dialog-title", "to version 1?");
    await click(s, "confirm-rollback");
    await says(s, "deployments-page-error", "was not confirmed");
    broken.end();
    await runs(fourth, RELEASED);

    const rolling = s.hold("POST", guarded("/rollback"));
    await click(s, "rollback-1");
    await isOperable(s.page);
    await shot(s.page, "18-rollback");
    await click(s, "confirm-rollback");
    await rolling.arrived();
    await says(s, "confirm-rollback", "Rolling back…");
    await isOff(s, "confirm-rollback");
    rolling.release();
    await says(s, "deployments-page-notice", "Version 1 is live again", CHANGE);
    await says(s, "project-version", /^Version 1$/);
    assert.equal(await at(s, "history-row-1").getAttribute("data-live"), "true");
    await sees(s, `rollback-${fourth}`);
    await runs(1, EXAMPLE_ANSWER);

    await click(s, "tab-logs");
    await says(s, "logs-list", "rolled_back");
    await click(s, "tab-releases");
    await says(s, "release-source-updates", "updates paused");
  },

  async "A version that goes live before its test gets no test"() {
    await opens(s, "invoke");
    await at(s, "invoke-version").selectOption(String(fourth));
    const testing = s.hold("POST", appApi("/invoke-isolated"));
    const before = s.requests.length;
    await click(s, "invoke-submit");
    await testing.arrived();
    // The page must not see the other version before the answer, since that would start its form anew.
    const polling = s.hold("GET", "/api/apps");
    assert.equal((await api("POST", appApi("/rollback"), { version: fourth })).status, 200);
    s.expect("POST", appApi("/invoke-isolated"), 409);
    testing.release();
    await says(s, "invoke-error", "version is live", CHANGE);
    await counts(s, ["invoke-result"], 0);
    assert.deepEqual(sentBy(s, before), [appApi("/invoke-isolated")], "the page sends the test to the live version instead");
    assert.equal((await api("POST", appApi("/rollback"), { version: 1 })).status, 200);
    polling.release();
    await runs(1, EXAMPLE_ANSWER);
  },

  async "The pages fit on a phone"() {
    await s.page.setViewportSize({ width: 390, height: 844 });
    for (const [tab, content] of [
      ["overview", "overview-version"], ["code", "code-files"], ["deployments", "history-table"], ["releases", "release-source"],
      ["access", "access-cards"], ["logs", "logs-list"], ["invoke", "invoke-form"],
    ]) {
      await click(s, `tab-${tab}`);
      await sees(s, content);
      assert.equal(await at(s, `tab-${tab}`).getAttribute("aria-current"), "page");
      const width = await s.page.evaluate(() => document.documentElement.scrollWidth);
      assert(width <= 390, `${tab} is ${width} pixels wide`);
      await isOperable(s.page);
      await shot(s.page, `19-phone-${tab}`);
    }
    await s.page.setViewportSize({ width: 1280, height: 900 });
  },

  async "I remove the app"() {
    const revision = await isCurrent(s);
    const before = s.requests.length;
    const broken = s.fail("DELETE", guarded(), 500);
    await click(s, "remove-project");
    await says(s, "remove-dialog", `Remove ${APP}?`);
    await isOperable(s.page);
    await shot(s.page, "20-remove");
    await click(s, "confirm-remove");
    await says(s, "remove-error", "was not confirmed");
    broken.end();
    await runs(1, EXAMPLE_ANSWER);

    const removing = s.hold("DELETE", guarded());
    await click(s, "confirm-remove");
    await removing.arrived();
    await says(s, "confirm-remove", "Removing…");
    await isOff(s, "confirm-remove");
    removing.release();
    await says(s, "projects-notice", `${APP} is removed`, CHANGE);
    await sees(s, "projects-empty");
    await counts(s, [`project-${APP}`, "remove-dialog"], 0);
    const sent = { method: "DELETE", where: guarded(), revision };
    assert.deepEqual(changesBy(s, before), [sent, sent]);
    assert.equal((await api("GET", appApi())).status, 404);
    assert.equal((await answer()).status, 404);
    ours.delete(APP);
  },

  async "I create an app that names its modules in long brackets"() {
    await click(s, "create-project");
    await at(s, "app-name").fill(OTHER);
    await at(s, "app-code").fill(LONG_BRACKETS);
    const modules = ["@neocloud/env", "@neocloud/http"];
    await says(s, "deploy-impact", modules[0]);
    const shown = (await at(s, "deploy-impact").innerText()).match(/@neocloud\/[\w-]+/g);
    assert.deepEqual(shown.sort(), modules, "the page shows other modules than the script requires");
    ours.add(OTHER);
    await click(s, "deploy-submit");
    await says(s, "project-notice", `Version 1 of ${OTHER} is deployed`, CHANGE);
    const { requested, granted } = (await api("GET", appApi("/access", OTHER))).body;
    assert.deepEqual([requested.sort(), granted.sort()], [modules, modules], "the manifest has other modules than the page has shown");
    await runs(1, "long brackets, mode nil, texts true", OTHER);

    await opens(s, "invoke", OTHER);
    await invoke(s);
    await says(s, "invoke-status", /^200$/);
    await says(s, "invoke-response", "long brackets, mode nil, texts true");
  },

  async "A new version never brings back an app that was removed"() {
    const revision = await opensEditor(s, OTHER);
    await at(s, "app-code").fill(script("Hello from a removed app"));
    const replacing = s.hold("POST", appApi("/replace", OTHER));
    const before = s.requests.length;
    await click(s, "deploy-submit");
    await replacing.arrived();
    // The page must not see that the app is gone before the answer, since that would close its form.
    const polling = s.hold("GET", "/api/apps");
    assert.equal((await api("DELETE", appApi("", OTHER))).status, 204);
    s.expect("POST", appApi("/replace", OTHER), 409);
    replacing.release();
    await sees(s, "deploy-failure", CHANGE);
    await counts(s, ["deploy-success", "deploy-unconfirmed"], 0);
    assert.deepEqual(changesBy(s, before), [{ method: "POST", where: appApi("/replace", OTHER), revision }], "the page tries something else after the refusal");
    assert.equal((await api("GET", appApi("", OTHER))).status, 404, "the app is back");
    assert.equal((await answer(OTHER)).status, 404);
    await shot(s.page, "21-removed-meanwhile");

    polling.release();
    await polls(s);
    await sees(s, "project-missing");
    await goes(s, "#/");
    await sees(s, "projects-empty");
  },

  async "A new version never replaces another app that has got the name"() {
    /** What I have entered is still there, and is not sent. */
    const isStopped = async () => {
      await sees(s, "deploy-outdated");
      assert.equal(await at(s, "app-code").inputValue(), source, "the form has started anew");
      await isOff(s, "deploy-submit");
      await at(s, "deploy-form").evaluate((form) => form.requestSubmit());
    };
    /** Only this makes the form be for the app that is there now. */
    const goesOn = async () => {
      await click(s, "deploy-outdated-reread");
      await seesNo(s, "deploy-outdated");
      assert(await at(s, "deploy-submit").isEnabled(), "a new version cannot be deployed after I have asked for what is live");
    };
    const source = script("Hello from the form");
    await creates(packageOf(OTHER, "Hello from the first app"));
    const first = await opensEditor(s, OTHER);
    await at(s, "app-code").fill(source);
    const before = s.requests.length;

    // The page gets to know of the second app before I deploy. It never sees the moment without an app, which would close its form.
    const polling = s.hold("GET", "/api/apps");
    await polls(s);
    await polling.arrived();
    await recreates(packageOf(OTHER, "Hello from the second app"));
    polling.release();
    const second = await isCurrent(s, OTHER);
    assert.notEqual(second, first, "another app has the same revision");
    await isStopped();
    await isOperable(s.page);
    await shot(s.page, "22-recreated-meanwhile");
    assert.deepEqual(changesBy(s, before), [], "the page sends a new version for an app that I have not seen");
    await goesOn();

    // The third one comes while my new version is on its way to the second, so only the server can tell.
    const replacing = s.hold("POST", appApi("/replace", OTHER));
    await click(s, "deploy-submit");
    await replacing.arrived();
    await recreates(packageOf(OTHER, "Hello from the third app"));
    const third = await revisionOf(OTHER);
    assert.equal(new Set([first, second, third]).size, 3, "another app has the same revision");
    s.expect("POST", appApi("/replace", OTHER), 409);
    replacing.release();
    await sees(s, "deploy-failure", CHANGE);
    await counts(s, ["deploy-success", "deploy-unconfirmed"], 0);
    await isStopped();
    const sent = (revision) => ({ method: "POST", where: appApi("/replace", OTHER), revision });
    assert.deepEqual(changesBy(s, before), [sent(second)], "the page has to name what I have seen, and to send it once");
    await runs(1, "Hello from the third app", OTHER);

    await goesOn();
    await click(s, "deploy-submit");
    await says(s, "project-notice", `Version 2 of ${OTHER} is deployed`, CHANGE);
    assert.deepEqual(changesBy(s, before), [sent(second), sent(third)]);
    await runs(2, "Hello from the form", OTHER);

    await goes(s, "#/");
    await sees(s, `project-${OTHER}`);
    await removes();
    await click(s, "projects-refresh");
    await sees(s, "projects-empty");
  },

  async "A removal never removes another app that has got the name"() {
    /** Only this makes the question be about the app that is there now, and it still needs my confirmation. */
    const asksAgain = async () => {
      await sees(s, "remove-outdated");
      await isOff(s, "confirm-remove");
      await click(s, "remove-reread");
      await seesNo(s, "remove-outdated");
      assert(await at(s, "confirm-remove").isEnabled(), "the app cannot be removed after I have asked for what is live");
    };
    await creates(packageOf(OTHER, "Hello from the first app"));
    const first = await opensAnew(s, "overview", OTHER);
    const before = s.requests.length;
    await click(s, "remove-project");
    await sees(s, "remove-dialog");

    // The page gets to know of the second app while it asks me about the first. It never sees the moment without an app, which would close the dialog.
    const polling = s.hold("GET", "/api/apps");
    await polls(s);
    await polling.arrived();
    await recreates(packageOf(OTHER, "Hello from the second app"));
    polling.release();
    const second = await isCurrent(s, OTHER);
    assert.notEqual(second, first, "another app has the same revision");
    await sees(s, "remove-outdated");
    await isOperable(s.page);
    await shot(s.page, "23-removal-outdated");
    await asksAgain();
    assert.deepEqual(changesBy(s, before), [], "the page removes an app that I was not asked about");

    // The third one comes while the removal of the second is on its way, so only the server can tell.
    await isTooLate(s, "DELETE", guarded("", OTHER), () => click(s, "confirm-remove"), () => recreates(packageOf(OTHER, "Hello from the third app")));
    await says(s, "remove-error", "Nothing was removed", CHANGE);
    await runs(1, "Hello from the third app", OTHER);
    const sent = (revision) => ({ method: "DELETE", where: guarded("", OTHER), revision });
    assert.deepEqual(changesBy(s, before), [sent(second)], "the page has to name the app that I was asked about, and to send it once");

    const third = await revisionOf(OTHER);
    await asksAgain();
    await click(s, "confirm-remove");
    await says(s, "projects-notice", `${OTHER} is removed`, CHANGE);
    assert.deepEqual(changesBy(s, before), [sent(second), sent(third)]);
    assert.equal((await api("GET", appApi("", OTHER))).status, 404);
    ours.delete(OTHER);
    await sees(s, "projects-empty");
  },

  async "An access change never reaches what I have not reviewed"() {
    const where = guarded("/access", OTHER);
    await creates(configurable);
    const first = await opensAnew(s, "access", OTHER);
    await sees(s, "access-values-empty");
    await stages(s, "MODE", "plain", "fast");
    await stages(s, "API_KEY", "secret", SECRET);
    const before = s.requests.length;
    await saveAccess(s);
    await isTooLate(s, "POST", where, () => click(s, "confirm-access"), () => recreates(configurable));
    await says(s, "access-page-error", "Nothing has changed", CHANGE);
    // What was meant for the first app is not kept for the second one.
    for (const name of ["MODE", "API_KEY"]) await seesNo(s, `access-row-${name}`);
    await keepsNoSecrets(s.page);
    await runs(1, "mode nil, key not set", OTHER);
    assert.deepEqual((await api("GET", appApi("/access", OTHER))).body.settings, {});
    const sent = (revision) => ({ method: "POST", where, revision });
    assert.deepEqual(changesBy(s, before), [sent(first)], "the page has to name what I have reviewed, and to send it once");

    // The same app and version, with another access.
    const second = await opensAnew(s, "access", OTHER);
    await sees(s, "access-values-empty");
    await stages(s, "MODE", "plain", "mine");
    await saveAccess(s);
    await isTooLate(s, "POST", where, () => click(s, "confirm-access"), () => changes("/access", { settings: { MODE: "theirs" } }));
    await says(s, "access-page-error", "Nothing has changed", CHANGE);
    await runs(1, "mode theirs, key not set", OTHER);
    assert.deepEqual(changesBy(s, before), [sent(first), sent(second)]);
    await isOperable(s.page);
    await shot(s.page, "24-access-refused");

    const third = await opensAnew(s, "access", OTHER);
    await click(s, "access-replace-MODE");
    await stages(s, "MODE", "plain", "mine");
    await saveAccess(s);
    await click(s, "confirm-access");
    await says(s, "access-page-notice", "Access saved", CHANGE);
    await runs(1, "mode mine, key not set", OTHER);
    assert.deepEqual(changesBy(s, before), [sent(first), sent(second), sent(third)]);
    await removes();
  },

  async "A release source never goes to another app, and never takes a free name"() {
    const where = guarded("/source", OTHER);
    const fills = async () => {
      await says(s, "release-source-name", "No source yet");
      await at(s, "release-source-repository").fill(REPOSITORY);
      await at(s, "release-source-asset").fill(ASSET);
    };
    const save = () => click(s, "save-source");
    const hasNoSource = async () => assert.equal((await api("GET", appApi("/source", OTHER))).status, 404, `${OTHER} has the source that was refused`);

    await creates(packageOf(OTHER, "Hello from the first app"));
    s.expect("GET", appApi("/source", OTHER), 404); // so says the server that an app has no source
    const first = await opensAnew(s, "releases", OTHER);
    const before = s.requests.length;
    await fills();
    await isTooLate(s, "POST", where, save, () => recreates(packageOf(OTHER, "Hello from the second app")));
    await sees(s, "releases-page-error", CHANGE);
    await hasNoSource();
    await runs(1, "Hello from the second app", OTHER);
    const sent = (revision) => ({ method: "POST", where, revision });
    assert.deepEqual(changesBy(s, before), [sent(first)], "the page has to name what I have seen, and to send it once");

    // I have to look at the second app before I can give it a source, and have to enter that again.
    await isOff(s, "save-source");
    await isOff(s, "release-source-repository");
    await at(s, "release-source-form").evaluate((form) => form.requestSubmit());
    const second = await revisionOf(OTHER);
    await click(s, "releases-reload");
    await sees(s, "release-source-dropped");
    await seesNo(s, "releases-page-error");
    assert.equal(await at(s, "release-source-repository").inputValue(), "", "what I entered for the first app is there for the second one");
    await fills();
    await isTooLate(s, "POST", where, save, removes);
    // The page is free to look for itself, and then the form is gone with the app.
    const end = Date.now() + CHANGE;
    while (!(await at(s, "project-missing").isVisible())) {
      assert(Date.now() < end, "the page does not see that the app is gone");
      await polls(s);
      await s.page.waitForTimeout(100);
    }
    assert.deepEqual(changesBy(s, before), [sent(first), sent(second)]);
    await hasNoSource();
    // A source alone would already take the name.
    await creates(packageOf(OTHER, "Hello from the third app"));
    await hasNoSource();

    const third = await opensAnew(s, "releases", OTHER);
    await fills();
    await save();
    await says(s, "releases-page-notice", "The source is saved", CHANGE);
    assert.equal((await api("GET", appApi("/source", OTHER))).body.repository, REPOSITORY);
    assert.notEqual(await revisionOf(OTHER), third, "another source has the same revision");
    assert.deepEqual(changesBy(s, before), [sent(first), sent(second), sent(third)]);
    await removes();
  },

  async "A promotion, a rollback and a test request are only for what I have seen"() {
    const packages = (who) => [1, 2].map((version) => packageOf(OTHER, `Hello from version ${version} of the ${who} app`));
    await creates(...packages("first"));
    await followsReleases();

    // The release and its source are still the ones that I have reviewed. What the app may use is not.
    const promoted = await opensAnew(s, "releases", OTHER);
    const before = s.requests.length;
    await click(s, "promote-release");
    await at(s, "promote-grants-accept").check();
    await isTooLate(s, "POST", guarded("/promote", OTHER), () => click(s, "confirm-promote"), () => changes("/access", { settings: { MODE: "theirs" } }));
    await sees(s, "releases-page-error", CHANGE);
    await runs(2, "Hello from version 2 of the first app", OTHER);
    assert.equal((await api("GET", appApi("/source", OTHER))).body.candidate?.tag, TAG, "the release does not wait any more");

    // The server refuses this before it would fetch anything.
    const synced = await opensAnew(s, "releases", OTHER);
    await isTooLate(s, "POST", guarded("/sync", OTHER), () => click(s, "sync-release"), () => changes("/source", sourceOf({ pinned: TAG })));
    await sees(s, "releases-page-error", CHANGE);
    const { pinned, problem } = (await api("GET", appApi("/source", OTHER))).body;
    assert.deepEqual([pinned, problem], [TAG, null], "the sync has changed the source");

    // The other app has both versions too.
    const rolledBack = await opensAnew(s, "deployments", OTHER);
    await click(s, "rollback-1");
    await says(s, "rollback-dialog-title", "to version 1?");
    await isTooLate(s, "POST", guarded("/rollback", OTHER), () => click(s, "confirm-rollback"), () => recreates(...packages("second")));
    await says(s, "deployments-page-error", "Nothing has changed", CHANGE);
    await runs(2, "Hello from version 2 of the second app", OTHER);

    const tested = await opensAnew(s, "invoke", OTHER);
    await isTooLate(s, "POST", guarded("/invoke", OTHER), () => click(s, "invoke-submit"), () => recreates(...packages("third")));
    await says(s, "invoke-error", "The app did not get it", CHANGE);
    await counts(s, ["invoke-result"], 0);
    await sees(s, "invoke-outdated");
    await isOff(s, "invoke-submit");
    await at(s, "invoke-form").evaluate((form) => form.requestSubmit());
    await isOperable(s.page);
    await runs(2, "Hello from version 2 of the third app", OTHER);

    const now = await revisionOf(OTHER);
    await click(s, "invoke-outdated-reread");
    await seesNo(s, "invoke-outdated");
    await invoke(s);
    await says(s, "invoke-response", "Hello from version 2 of the third app");

    const sent = (rest, revision) => ({ method: "POST", where: guarded(rest, OTHER), revision });
    const expected = [sent("/promote", promoted), sent("/sync", synced), sent("/rollback", rolledBack), sent("/invoke", tested), sent("/invoke", now)];
    assert.deepEqual(changesBy(s, before), expected, "the page has to name what I have seen, and to send each once");
    await removes();
  },

  async "The code of an app is not shown for another one that has got the name"() {
    const textOf = (who) => `Hello from the ${who} app`;
    const where = appApi("/deployments/1", OTHER);
    await creates(packageOf(OTHER, textOf("first")));
    const first = await opensAnew(s, "code", OTHER);
    await sees(s, "code-files");
    await viewsCode(s, script(textOf("first")));
    await pollsAgain(s);
    await counts(s, ["code-source"], 1); // nothing has changed, so it stays

    // The page never sees the moment without an app, which would close the code.
    const polling = s.hold("GET", "/api/apps");
    await polls(s);
    await polling.arrived();
    await recreates(packageOf(OTHER, textOf("second")));
    const before = s.requests.length;
    const reading = s.hold("GET", where);
    polling.release();
    await reading.arrived();
    for (const id of ["code-source", "code-files", "code-detail"]) await seesNo(s, id);
    await sees(s, "code-loading");
    reading.release();
    await sees(s, "code-files");
    assert.notEqual(await isCurrent(s, OTHER), first, "another app has the same revision");

    const { files } = (await api("GET", where)).body;
    const shown = await at(s, "code-file").evaluateAll((rows) => rows.map((row) => ({ path: row.dataset.path, bytes: Number(row.dataset.bytes) })));
    assert.deepEqual(shown, files, "the page shows the files of the first app");
    await counts(s, ["code-source", "code-source-loading"], 0);
    const reads = s.requests.slice(before).map((request) => request.where).filter((path) => path.startsWith(appApi("/", OTHER)));
    assert.deepEqual(reads.sort(), [appApi("/deployments", OTHER), where], "the page has to read the versions and the files once, and no source by itself");
    await viewsCode(s, script(textOf("second")));
    await goes(s, "#/");
    await removes();
  },

  async "The history is read again only when something has changed"() {
    const where = appApi("/deployments", OTHER);
    await creates(packageOf(OTHER, "Hello from version 1"));
    const first = await opensAnew(s, "deployments", OTHER);
    await sees(s, "history-row-1");
    const before = s.requests.length;
    const reads = () => s.requests.slice(before).filter((request) => request.where === where).length;
    await pollsAgain(s);
    assert.equal(reads(), 0, "the page reads the history again although nothing has changed");

    // The same app and version, under another revision.
    const reading = s.hold("GET", where);
    await changes("/access", { settings: { MODE: "theirs" } });
    assert.notEqual(await isCurrent(s, OTHER), first, "another access has the same revision");
    await reading.arrived();
    reading.release();
    await pollsAgain(s);
    assert.equal(reads(), 1, "the page has to read the history once for the new revision");

    const refreshing = s.hold("GET", where);
    await click(s, "refresh-deployments");
    await refreshing.arrived();
    refreshing.release();
    await says(s, "refresh-deployments", /^\s*Refresh\s*$/);
    assert.equal(reads(), 2, "the page has to read the history once when I ask for it");
    await goes(s, "#/");
    await removes();
  },

  async "The server refuses each guarded change of what has changed since"() {
    const { operations } = (await api("GET", "/api/capabilities")).body;
    for (const operation of GUARDED) assert(operations.includes(operation), `the server does not name ${operation}`);

    const wants = { "x-neocloud-revisions": "1" };
    /** What the server tells of the access and the source, each of which has to name what is live. */
    const reads = async () => {
      const revision = await revisionOf(OTHER);
      const answers = {};
      for (const rest of ["/access", "/source"]) {
        const { status, body } = await api("GET", appApi(rest, OTHER), undefined, wants);
        assert.deepEqual([status, body.revision], [200, revision], `${rest} has another revision than the list`);
        const { revision: _, ...plain } = body;
        assert.deepEqual((await api("GET", appApi(rest, OTHER))).body, plain, `${rest} is not as before for who does not ask for the revision`);
        answers[rest] = plain;
      }
      return { revision, answers };
    };

    await creates(packageOf(OTHER, "Hello from version 1"), packageOf(OTHER, "Hello from version 2"));
    const revisions = [await revisionOf(OTHER)];
    const { tag, sha256, requested_grants: grant } = await followsReleases();
    revisions.push(await revisionOf(OTHER));
    await changes("/access", { settings: { MODE: "theirs" } });
    const now = await reads();
    revisions.push(now.revision);
    assert.equal(new Set(revisions).size, revisions.length, "a change of the source or the access leaves the revision as it was");
    const seen = revisions[1];

    // Each of these would do something to what is live now, so it is the revision that is refused. They are in an order in which they then all do.
    const requests = [
      ["POST", "/access", { settings: { MODE: "mine" } }],
      ["POST", "/promote", { repository: REPOSITORY, asset: ASSET, tag, sha256, grant }],
      ["POST", "/rollback", { version: 1 }],
      ["POST", "/sync"],
      ["POST", "/source", sourceOf({ automatic: true })],
      ["POST", "/invoke", { method: "GET", path: "/" }],
      ["DELETE", ""],
    ];
    assert.equal(requests.length, GUARDED.length);
    for (const [method, rest, body] of requests) {
      const what = `${method} ${guarded(rest, OTHER)}`;
      for (const headers of [{}, { "x-neocloud-revision": "" }, { "x-neocloud-revision": `${now.revision}0` }]) {
        assert.equal((await api(method, guarded(rest, OTHER), body, headers)).status, 400, `${what} with ${JSON.stringify(headers)}`);
      }
      const refused = await api(method, guarded(rest, OTHER), body, { "x-neocloud-revision": seen });
      assert.deepEqual([refused.status, refused.body?.code, typeof refused.body?.error], [409, "stale_revision", "string"], what);
    }
    assert.deepEqual(await reads(), now, "something has changed after all");
    await runs(2, "Hello from version 2", OTHER);

    let current = now.revision;
    for (const [method, rest, body] of requests) {
      if (rest === "/sync") {
        // This would fetch from GitHub, which this run must not need. A release that a CI sends is another change that nobody has seen.
        await changes(pushTo("v1.1.0"), packageOf(OTHER, "Hello from the next release"));
        const revision = await revisionOf(OTHER);
        assert.notEqual(revision, current, "a release that arrives leaves the revision as it was");
        current = revision;
        continue;
      }
      const what = `${method} ${guarded(rest, OTHER)}`;
      const made = await api(method, guarded(rest, OTHER), body, { "x-neocloud-revision": current });
      assert.equal(made.status, method === "DELETE" ? 204 : 200, `${what} answers ${JSON.stringify(made.body)}`);
      if (method === "DELETE") break;
      const revision = await revisionOf(OTHER);
      // A test request changes nothing. A rollback has the answer that it always had.
      if (rest === "/invoke") assert.equal(revision, current, "a test request makes another revision");
      else assert.notEqual(revision, current, `${what} leaves the revision as it was`);
      if (!["/invoke", "/rollback"].includes(rest)) assert.equal(made.body.revision, revision, `${what} does not say what is live now`);
      current = revision;
    }
    assert.equal((await api("GET", appApi("", OTHER))).status, 404);
    ours.delete(OTHER);
    await goes(s, "#/");
    await click(s, "projects-refresh");
    await sees(s, "projects-empty");
  },

  async "A token that is no longer valid ends the session"() {
    const expired = s.fail("GET", "/api/apps", 401);
    await click(s, "projects-refresh");
    await says(s, "connect-error", "no longer accepts this token");
    await counts(s, ["console-shell"], 0);
    assert.equal(await at(s, "connect-token").inputValue(), "");
    expired.end();
  },
};

// ---- The run

/** Removes the apps of this run, and nothing else. If one cannot be removed, the other still is. */
async function cleanUp() {
  const problems = [];
  for (const app of [...ours]) {
    try {
      const { status } = await api("DELETE", appApi("", app));
      assert([204, 404].includes(status), `the server answers ${status}`);
      ours.delete(app);
    } catch (error) {
      problems.push(`${app} could not be removed: ${error.message}`);
    }
  }
  assert.equal(problems.length, 0, problems.join("; "));
}

async function main() {
  assert(TOKEN, "set NEOCLOUD_API_TOKEN to the token of the server");
  const feature = readFileSync(path.join(root, "features", "045-embedded-console.feature"), "utf8");
  const titles = [...feature.matchAll(/^\s*Scenario: (.+?)\s*$/gm)].map((match) => match[1]);
  assert.deepEqual(Object.keys(scenarios), titles, "the feature and this script have other scenarios, or another order");

  browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_CHROMIUM || undefined, args: ["--no-sandbox"] });
  const began = Date.now();
  for (const title of titles) {
    const start = Date.now();
    try {
      await scenarios[title]();
      await s.settle();
    } catch (error) {
      console.error(`FAILED  ${title}`);
      const page = sessions.at(-1)?.page;
      // A picture that could show the token is not made.
      if (page) await shot(page, "failed").catch((problem) => console.error(redact(`        no picture: ${problem.message}`)));
      throw error;
    }
    console.log(`ok      ${title} (${Date.now() - start} ms)`);
  }
  console.log(`${titles.length} scenarios in ${((Date.now() - began) / 1000).toFixed(1)} s`);
}

for (const [signal, code] of [["SIGINT", 130], ["SIGTERM", 143]]) {
  process.once(signal, () => void cleanUp().catch((error) => console.error(redact(error.message))).finally(() => process.exit(code)));
}

try {
  await main();
} catch (error) {
  // Playwright's messages have what was typed into a field.
  console.error(redact(error.stack ?? error));
  process.exitCode = 1;
} finally {
  await browser?.close();
  await cleanUp().catch((error) => {
    console.error(redact(`cleaning up failed: ${error.message}`));
    process.exitCode = 1;
  });
}
