import type { PanelProps } from "./api";
import { unmetAfter, type Access, type Change } from "./AccessChange";

/** As in docs/neocloud-api.md. */
const shop: Access = {
  name: "shop",
  version: 3,
  state: "running",
  requested: ["@neocloud/env", "@neocloud/http"],
  granted: ["@neocloud/env", "@neocloud/http", "@neocloud/kv"],
  unmet: [],
  unused: ["@neocloud/kv"],
  settings: { API_KEY: "secret", MODE: "plain" },
  pending: false,
  problem: null,
};

type Options = {
  access?: Partial<Access>;
  /** What the server cannot do. */
  without?: string[];
  load?: "never" | "fails";
  /** How the server answers a change. `unsure` is a broken connection, and `unavailable` a proxy's 503 for a change that the server has made. */
  change?: "never" | "refused" | "unsure" | "unavailable";
  /** Another app is deployed under the name after the first look. */
  redeployed?: boolean;
  /** Another version goes live after the first look. The panel then asks the shell to refresh, which calls this. */
  next?: () => void;
  /** Somebody else withdraws a grant after the first look. */
  changed?: boolean;
};

/** The changes that the stories have sent, for their play functions. */
export const sent: Change[] = [];

const refusal = (status: number, message: string) => Object.assign(new Error(message), { status });

/** The props of the panel on a server in memory that follows the rules of the real one. */
export function panel({ access: first, without = [], load, change: answer, redeployed = false, next, changed = false }: Options = {}): PanelProps {
  let access: Access = { ...shop, ...first };
  let looks = 0;
  sent.length = 0;
  const respond = async (path: string, init?: RequestInit): Promise<unknown> => {
    if (path === "/api/apps/shop/deployments") {
      const time = redeployed && looks > 1 ? "2026-12-31T10:00:00Z" : "2026-12-29T04:47:06Z";
      return { deployments: [{ version: access.version, live: true, live_at: time, deployed_at: time }] };
    }
    if (path !== "/api/apps/shop/access") throw refusal(404, `this server has no \`${path}\``);
    if (init?.method !== "POST") {
      looks += 1;
      if (load === "never") return new Promise(() => {});
      if (load === "fails") throw refusal(500, "the database of the server fails");
      if (next && looks === 2) access = { ...access, version: access.version + 1 };
      if (changed && looks === 2) access = { ...access, granted: access.requested, unused: [] };
      return access;
    }
    const change = JSON.parse(String(init.body)) as Change;
    sent.push(change);
    if (answer === "never") return new Promise(() => {});
    if (answer === "refused") throw refusal(422, "secrets need NEOCLOUD_SECRET_KEY");
    if (answer === "unsure") throw new Error("The connection to the server broke.");
    const unmet = unmetAfter(access, change);
    const granted = [...new Set([...access.granted, ...(change.grant ?? [])])].filter((name) => !change.withdraw?.includes(name)).sort();
    const settings = { ...access.settings };
    for (const [kind, values] of [["plain", change.settings], ["secret", change.secrets]] as const) {
      for (const [name, value] of Object.entries(values ?? {})) {
        if (value === null) delete settings[name];
        else settings[name] = kind;
      }
    }
    access = {
      ...access,
      granted,
      unmet,
      unused: granted.filter((name) => !access.requested.includes(name)),
      settings,
      state: unmet.length > 0 ? "failed" : "running",
      problem: unmet.length > 0 ? `the app needs a grant for ${unmet.map((name) => `\`${name}\``).join(", ")}` : null,
    };
    if (answer === "unavailable") throw refusal(503, "The server can't be reached right now.");
    return access;
  };
  return {
    app: { name: "shop", path: "/apps/shop/", state: access.state, version: access.version },
    api: <T>(path: string, init?: RequestInit) => respond(path, init) as Promise<T>,
    can: (operation) => !without.includes(operation),
    refresh: async () => next?.(),
  };
}
