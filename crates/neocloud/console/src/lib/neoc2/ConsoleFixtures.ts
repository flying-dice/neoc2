import type { App, Transport } from "./api";

/** For the console's stories only: a server in memory that answers as docs/neocloud-api.md says. No network. */

/** What the stories sign in with. The server in memory takes no other token. */
export const STORY_TOKEN = "story-token";

const operations = [
  "GET /api/health", "GET /api/capabilities", "GET /api/apps", "GET /api/apps/{app}", "DELETE /api/apps/{app}", "POST /api/apps/{app}/create", "POST /api/apps/{app}/replace",
  "GET /api/apps/{app}/deployments", "POST /api/apps/{app}/deployments", "GET /api/apps/{app}/deployments/{version}",
  "POST /api/apps/{app}/rollback", "GET /api/apps/{app}/logs", "POST /api/apps/{app}/invoke", "POST /api/apps/{app}/invoke-isolated",
  "GET /api/apps/{app}/access", "POST /api/apps/{app}/access", "GET /api/apps/{app}/source", "POST /api/apps/{app}/source",
  "POST /api/apps/{app}/sync", "POST /api/apps/{app}/preview", "POST /api/apps/{app}/promote",
  "DELETE /api/apps/{app}/guarded", "POST /api/apps/{app}/guarded/access", "POST /api/apps/{app}/guarded/source", "POST /api/apps/{app}/guarded/sync",
  "POST /api/apps/{app}/guarded/promote", "POST /api/apps/{app}/guarded/rollback", "POST /api/apps/{app}/guarded/invoke",
];

const app = (name: string, state: string, version: number): App => ({ name, path: `/apps/${name}/`, state, version });
const apps = [app("guestbook", "running", 7), app("invoices", "failed", 3), app("shop", "running", 12), app("status-page", "starting", 1)];

export type Options = {
  apps?: App[];
  /** `GET /api/apps` never answers. */
  isLoading?: boolean;
  /** `GET /api/apps` fails with this text. */
  listProblem?: string;
  isDatabaseDown?: boolean;
  /** The operations that the server has. */
  can?: string[];
  /** The text that a removal is refused with. */
  removalProblem?: string;
  /** Each deployment is made, and its answer never arrives. */
  losesDeployments?: boolean;
  /** The server takes the token for its capabilities and for nothing after. */
  isExpired?: boolean;
};

export function serverInMemory(options: Options = {}): Transport {
  let now = options.apps ?? apps;
  const supported = options.can ?? operations;
  /** A new one each time that something goes live or its access changes, and never one from before. */
  let made = 0;
  const nextRevision = () => (++made).toString(16).padStart(32, "0");
  const revisions = new Map(now.map((one) => [one.name, nextRevision()]));
  const json = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
  const refuse = (status: number, error: string, code?: string) => json({ error, code }, status);

  return async (path, init) => {
    const method = init.method ?? "GET";
    const { pathname } = new URL(path, "http://story.invalid");
    const token = new Headers(init.headers).get("authorization");
    if (token !== `Bearer ${STORY_TOKEN}` || (options.isExpired && pathname !== "/api/capabilities")) return refuse(401, "this needs the token of the server");

    if (pathname === "/api/capabilities") return json({ operations: supported, server_version: "0.3.0", limits: { upload_bytes: 8 << 20, log_entries: 100, test_request_bytes: 1 << 20, test_answer_bytes: 256 << 10 } });
    if (pathname === "/api/health") {
      const count = (state: string) => now.filter((one) => one.state === state).length;
      const down = options.isDatabaseDown;
      return json({ status: down ? "degraded" : "ok", database: down ? "failed" : "ok", apps: { running: count("running"), starting: count("starting"), failed: count("failed") } });
    }
    if (pathname === "/api/apps") {
      if (options.isLoading) return new Promise<Response>(() => {});
      const isAsked = new Headers(init.headers).get("x-neocloud-revisions") === "1" && supported.includes("POST /api/apps/{app}/replace");
      return options.listProblem ? refuse(500, options.listProblem) : json({ apps: isAsked ? now.map((one) => ({ ...one, revision: revisions.get(one.name) })) : now });
    }

    const [, name, guarded, rest = ""] = /^\/api\/apps\/([^/]+)(\/guarded(?=\/|$))?(\/.*)?$/.exec(pathname) ?? [];
    const found = now.find((one) => one.name === name);
    if (guarded) {
      if (!supported.includes(`${method} /api/apps/{app}/guarded${rest}`)) return refuse(404, `this server has no \`${pathname}\``);
      const revision = new Headers(init.headers).get("x-neocloud-revision") ?? "";
      if (!/^[0-9a-f]{32}$/.test(revision)) return refuse(400, "a guarded request has to name the revision that it is for");
      if (!found || revisions.get(found.name) !== revision) return refuse(409, `\`${name}\` is not what it was: nothing has changed`, "stale_revision");
    }
    if (method === "POST" && (rest === "/deployments" || rest === "/create" || rest === "/replace") && name) {
      if (rest === "/create" && found) return refuse(409, `the name \`${name}\` is taken: nothing has changed`);
      if (rest === "/replace") {
        const revision = new Headers(init.headers).get("x-neocloud-revision") ?? "";
        if (!/^[0-9a-f]{32}$/.test(revision)) return refuse(400, "a replacement has to name the revision that it replaces");
        if (!found || revisions.get(name) !== revision) return refuse(409, `\`${name}\` is not what it was: nothing has changed`);
      }
      const deployed = app(name, "running", (found?.version ?? 0) + 1);
      revisions.set(name, nextRevision());
      now = [...now.filter((one) => one !== found), deployed].sort((a, b) => a.name.localeCompare(b.name));
      if (options.losesDeployments) throw new TypeError("Failed to fetch");
      return json(deployed, 201);
    }
    if (!found) return refuse(404, `there is no app \`${name}\``);
    const at = "2026-12-29T04:47:06Z";
    const problem = found.state === "failed" ? { id: 4, at, level: "error", event: "start_failed", version: found.version, message: "the app did not start: an error ended `main.luau`", reason: "script_error", location: { file: "main.luau", line: 14 } } : null;
    const versionOf = (version: number) => ({ version, live: version === found.version, deployed_at: at, live_at: at });

    if (method === "DELETE") {
      if (options.removalProblem) return refuse(500, options.removalProblem);
      now = now.filter((one) => one !== found);
      revisions.delete(found.name);
      return new Response(null, { status: 204 });
    }
    if (rest === "") return json({ ...found, problem });
    if (rest === "/deployments") return json({ deployments: Array.from({ length: found.version }, (_, i) => versionOf(found.version - i)) });
    if (rest.startsWith("/deployments/")) {
      return json({ ...versionOf(Number(rest.slice("/deployments/".length))), entry: "main.luau", apis: ["@neocloud/http", "@neocloud/kv"], files: [{ path: "main.luau", bytes: 1834 }, { path: "neocloud.json", bytes: 212 }] });
    }
    if (rest === "/rollback") {
      const { version } = JSON.parse(String(init.body)) as { version: number };
      const back = { ...found, version, state: "running" };
      now = now.map((one) => (one === found ? back : one));
      revisions.set(found.name, nextRevision());
      return json(back);
    }
    if (rest === "/logs") {
      return json({ logs: [...(problem ? [problem] : []), { id: 3, at, level: "info", event: "deployed", version: found.version, message: `version ${found.version} is live` }] });
    }
    if (rest === "/access") {
      if (method === "POST") revisions.set(found.name, nextRevision());
      const isAsked = Boolean(guarded) || (method === "GET" && new Headers(init.headers).get("x-neocloud-revisions") === "1" && supported.includes("POST /api/apps/{app}/guarded/access"));
      return json({ ...(isAsked && { revision: revisions.get(found.name) }), name, version: found.version, state: found.state, requested: ["@neocloud/http", "@neocloud/kv"], granted: ["@neocloud/http", "@neocloud/kv"], unmet: [], unused: [], settings: { MODE: "plain", API_KEY: "secret" }, pending: false, problem: null });
    }
    if (rest === "/invoke") return json({ outcome: "answered", version: found.version, live: true, status: 200, headers: { "content-type": "text/plain" }, body: "hello", binary: false, truncated: false });
    if (rest === "/invoke-isolated") {
      const { version } = JSON.parse(String(init.body)) as { version?: number };
      if (!version) return refuse(400, "an isolated test has to name its `version`");
      if (version === found.version) return refuse(409, "this version is live, so it cannot be tested in isolation");
      return json({ outcome: "answered", version, live: false, status: 200, headers: { "content-type": "text/plain" }, body: "hello", binary: false, truncated: false });
    }
    if (rest === "/source" && method === "GET") return refuse(404, `\`${name}\` follows no releases`);
    return refuse(409, "the server in memory of this story does not do that");
  };
}

/** A server from before the guarded operations. It has the older ones, which the console does not use. */
export const unguardedOperations = operations.filter((operation) => !operation.includes("/guarded"));
/** A server without releases, access, test requests and the safe creation of an app too. It can still replace one safely. */
export const olderOperations = unguardedOperations.filter((operation) => !/create|access|source|sync|preview|promote|invoke/.test(operation));
/** A server from before the safe replacement of an app too. */
export const oldestOperations = olderOperations.filter((operation) => !operation.endsWith("/replace"));
