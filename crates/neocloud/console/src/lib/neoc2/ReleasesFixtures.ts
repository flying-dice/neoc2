import type { PanelProps } from "./api";
import type { PreviewAnswer, ReleaseSource } from "./ReleasesSource";

/** For the stories of the Releases panel only: an API in memory that answers as `docs/neocloud-releases.md` says. */

export const operations = ["GET /source", "POST /source", "POST /sync", "POST /preview", "POST /promote"].map((operation) => operation.replace(" ", " /api/apps/{app}"));

export const waiting: ReleaseSource = {
  repository: "flying-dice/shop",
  asset: "shop.tar.gz",
  pinned: null,
  automatic: false,
  paused: false,
  live: "v1.0.0",
  candidate: {
    tag: "v1.1.0",
    sha256: "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
    approved: false,
    requested_grants: ["@neocloud/http", "@neocloud/kv"],
    new_grants: ["@neocloud/kv"],
    held_for: ["manual", "more_grants"],
  },
  problem: null,
};

const answered: Omit<PreviewAnswer, "tag" | "sha256"> = {
  outcome: "answered",
  status: 200,
  headers: { "content-type": "text/html" },
  body: "<h1>Shop</h1>\n<p>Pears and apples</p>",
  binary: false,
  truncated: false,
};

export type Options = {
  source?: ReleaseSource | null;
  /** Sees each change that is sent, with its decoded body. */
  onchange?: (path: string, body: unknown) => void;
  /** The operation that fails, such as `POST /promote`, and how. */
  failing?: { operation: string; message: string };
  /** The operation that never answers. */
  hanging?: string;
  can?: string[];
};

export function panel({ source = waiting, onchange, failing, hanging, can = operations }: Options = {}): PanelProps {
  let now = source;
  const fail = (message: string, status: number) => Object.assign(new Error(message), { status });
  async function answer(path: string, init?: RequestInit): Promise<unknown> {
    const operation = `${init?.method ?? "GET"} ${path.slice(path.lastIndexOf("/"))}`;
    const body = typeof init?.body === "string" ? JSON.parse(init.body) : undefined;
    if (init?.method === "POST") onchange?.(path, body);
    if (operation === hanging) return new Promise(() => {});
    if (operation === failing?.operation) throw fail(failing.message, 422);
    if (operation === "POST /source") {
      const { resume, ...fields } = body;
      const isSame = now?.repository === fields.repository && now?.asset === fields.asset;
      const kept = isSame && now ? now : { ...waiting, live: null, candidate: null };
      const candidate = fields.pinned && kept.candidate?.tag !== fields.pinned ? null : kept.candidate;
      return (now = { ...kept, ...fields, candidate, paused: !resume && (now?.paused ?? false) });
    }
    if (!now) throw fail("the app has no source of releases", 404);
    if (operation === "POST /sync") return (now = { ...now, candidate: now.candidate ?? waiting.candidate, problem: null });
    if (operation === "POST /preview") return { ...answered, tag: now.candidate?.tag, sha256: now.candidate?.sha256 };
    if (operation === "POST /promote") return (now = { ...now, live: body.tag, candidate: null, paused: false, problem: null });
    return now;
  }
  return {
    app: { name: "shop", path: "/apps/shop/", state: "running", version: 3 },
    api: <T>(path: string, init?: RequestInit) => answer(path, init) as Promise<T>,
    can: (operation) => can.includes(operation),
    refresh: async () => {},
  };
}
