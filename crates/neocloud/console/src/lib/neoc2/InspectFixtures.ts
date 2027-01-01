import { REVISION_HEADER, type App, type PanelProps } from "./api";
import { CODE_OPERATION } from "./CodeViewer.svelte";
import { OPERATIONS, type Deployment, type DeploymentDetail, type InvokeAnswer, type LogEntry } from "./InspectTypes";

/** A server for stories only, with the answers of docs/neocloud-api.md. Nothing of the console itself imports this. */
export type Scenario = {
  state?: string;
  logs?: LogEntry[];
  problem?: LogEntry | null;
  answer?: InvokeAnswer;
  deployments?: Deployment[];
  /** The modules that every version requests, instead of its own. */
  apis?: string[];
  /** Operations that answer with this refusal, such as `{ "GET /api/apps/{app}/logs": "..." }`. */
  refusals?: Record<string, string>;
  /** Somebody else makes the app again, with the same version, just before the first guarded request arrives. */
  recreated?: boolean;
  /** Operations that this server does not have. */
  without?: string[];
  /** Nothing is ever answered. */
  hangs?: boolean;
};

const DEPLOYMENTS: Deployment[] = [
  { version: 3, live: true, deployed_at: "2026-12-29T14:47:06Z", live_at: "2026-12-29T14:47:06Z" },
  { version: 2, live: false, deployed_at: "2026-12-28T09:12:40Z", live_at: "2026-12-28T09:12:40Z" },
  { version: 1, live: false, deployed_at: "2026-12-27T16:03:11Z", live_at: "2026-12-27T16:03:11Z" },
];

const ORDERS = 'local kv = require("@neocloud/kv")\n\nreturn { all = function() return kv.get("orders") or {} end }\n';
const MAIN = 'local http = require("@neocloud/http")\nlocal orders = require("./lib/orders")\n\nhttp.on_request(function() return http.json({ orders = orders.all() }) end)\n';
/** The scripts of each version, which the server gives as they were deployed. */
const SOURCES: Record<number, { path: string; source: string }[]> = {
  3: [{ path: "lib/orders.luau", source: ORDERS }, { path: "main.luau", source: MAIN }],
  2: [{ path: "main.luau", source: 'require("@neocloud/http").on_request(function() return "two" end)\n' }],
  1: [{ path: "main.luau", source: 'require("@lute/net/server").serve(function() return "one" end)\n' }],
};
/** Of these it gives only the sizes. */
const OTHERS: Record<number, DeploymentDetail["files"]> = {
  3: [{ path: "neocloud.json", bytes: 142 }, { path: "public/site.css", bytes: 18230 }],
  2: [{ path: "neocloud.json", bytes: 118 }],
  1: [],
};
const filesOf = (version: number) => [...SOURCES[version].map(({ path, source }) => ({ path, bytes: source.length })), ...OTHERS[version]];
const APIS: Record<number, string[] | null> = { 3: ["@neocloud/http", "@neocloud/kv"], 2: ["@neocloud/http"], 1: null };

export const LOGS: LogEntry[] = [
  { id: 6, at: "2026-12-29T15:20:31Z", level: "error", event: "app_error", version: 3, message: "the app failed while it ran: a script raised an error", reason: "script_error", location: { file: "lib/orders.luau", line: 41 } },
  { id: 5, at: "2026-12-29T15:02:18Z", level: "warn", event: "app_warning", version: 3, message: "the app gave a warning, which is on the output of the server" },
  { id: 4, at: "2026-12-29T14:47:06Z", level: "info", event: "deployed", version: 3, message: "the version was deployed and is live" },
  { id: 3, at: "2026-12-29T14:40:52Z", level: "error", event: "deployment_failed", version: null, message: "the deployment failed: a script raised an error", reason: "script_error", location: { file: "main.luau", line: 1 } },
  { id: 2, at: "2026-12-28T09:12:40Z", level: "info", event: "deployed", version: 2, message: "the version was deployed and is live" },
];

const ANSWER: InvokeAnswer = {
  outcome: "answered", version: 3, live: true, status: 200, binary: false, truncated: false,
  headers: { "content-type": "application/json", "set-cookie": "[redacted]" },
  body: '{"orders":[{"id":17,"item":"pears"}]}',
};

const wait = (ms: number, signal?: AbortSignal | null) =>
  new Promise<void>((resolve, reject) => {
    const timer = setTimeout(resolve, ms);
    signal?.addEventListener("abort", () => { clearTimeout(timer); reject(new DOMException("The request was stopped.", "AbortError")); });
  });

/** One app `shop` on a server of its own. A rollback changes what it says from then on. */
export function server(scenario: Scenario): { app: () => App } & Pick<PanelProps, "api" | "can"> {
  let deployments = (scenario.deployments ?? DEPLOYMENTS).map((version) => ({ ...version }));
  let state = scenario.state ?? "running";
  const live = () => deployments.find((version) => version.live)?.version ?? 1;
  let made = 1;
  let isRecreated = false;
  const revision = () => made.toString(16).padStart(32, "0");
  const app = (): App => ({ name: "shop", path: "/apps/shop/", state, version: live(), revision: revision() });

  function guard(init?: RequestInit) {
    if (scenario.recreated && !isRecreated) {
      isRecreated = true;
      made += 1;
    }
    const named = new Headers(init?.headers).get(REVISION_HEADER);
    if (!named) throw Object.assign(new Error("a guarded request has to name the revision that it is for"), { status: 400 });
    if (named !== revision()) throw Object.assign(new Error("`shop` is not what it was: nothing has changed"), { status: 409, code: "stale_revision" });
  }

  function answer(operation: string, version: number, body: { version?: number; method?: string }): unknown {
    switch (operation) {
      case OPERATIONS.app: return { ...app(), problem: scenario.problem ?? null };
      case OPERATIONS.deployments: return { deployments };
      case OPERATIONS.deployment: {
        const found = deployments.find((kept) => kept.version === version);
        if (!found) throw new Error(`there is no version ${version} of \`shop\``);
        return { ...found, entry: "main.luau", apis: scenario.apis ?? APIS[version], files: filesOf(version) };
      }
      case CODE_OPERATION: return { files: SOURCES[version] };
      case OPERATIONS.logs: return { logs: scenario.logs ?? LOGS };
      case OPERATIONS.rollback:
        deployments = deployments.map((kept) => ({ ...kept, live: kept.version === body.version, live_at: kept.version === body.version ? new Date().toISOString() : kept.live_at }));
        state = "running";
        made += 1;
        return app();
      case OPERATIONS.invoke:
        // The real server takes one, but the console must not send it: that version can have become live.
        if (body.version !== undefined) throw new Error("the console sent a chosen version to `invoke`");
        return { ...(scenario.answer ?? ANSWER), version: live(), live: true };
      case OPERATIONS.invokeIsolated:
        if (body.version === undefined) throw Object.assign(new Error("`version` is missing"), { status: 400 });
        if (body.version === live()) throw Object.assign(new Error(`version ${body.version} is live`), { status: 409 });
        return { ...(scenario.answer ?? ANSWER), version: body.version, live: false };
      default: throw new Error(`this server has no \`${operation}\``);
    }
  }

  return {
    app,
    can: (operation) => !scenario.without?.includes(operation),
    async api<T>(path: string, init?: RequestInit): Promise<T> {
      if (scenario.hangs) await new Promise((_, reject) => init?.signal?.addEventListener("abort", () => reject(new Error("stopped"))));
      await wait(50, init?.signal);
      const version = Number(/\/deployments\/(\d+)/.exec(path)?.[1]);
      const operation = `${init?.method ?? "GET"} ${path.replace("/apps/shop", "/apps/{app}").replace(/\/deployments\/\d+/, "/deployments/{version}")}`;
      const refusal = scenario.refusals?.[operation];
      if (refusal) throw Object.assign(new Error(refusal), { status: 409 });
      if (operation.includes("/guarded/")) guard(init);
      return answer(operation, version, typeof init?.body === "string" ? JSON.parse(init.body) : {}) as T;
    },
  };
}
