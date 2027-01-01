import { ApiError, REVISION_HEADER, type PanelProps } from "./api";
import type { PreviewAnswer, ReleaseSource } from "./ReleasesSource";

/** For the stories of the Releases panel only: an API in memory that answers as `docs/neocloud-releases.md` says. */

export const operations = ["GET /source", "POST /guarded/source", "POST /guarded/sync", "POST /preview", "POST /guarded/promote"].map((operation) => operation.replace(" ", " /api/apps/{app}"));

/** The revision of the app in memory: 1 at first, and one more with each change. */
export const revisionAt = (count: number) => count.toString(16).padStart(32, "0");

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
  /** Someone else makes this of the app just before the first change arrives. */
  meanwhile?: { source: ReleaseSource | null };
  /** Sees each POST that is sent, with its decoded body and the revision that it is for. */
  onchange?: (path: string, body: unknown, revision: string | null) => void;
  /** The operation that fails, such as `POST /guarded/promote`, and how. */
  failing?: { operation: string; message: string };
  /** The operation that never answers. */
  hanging?: string;
  can?: string[];
};

export function panel({ source = waiting, meanwhile, onchange, failing, hanging, can = operations }: Options = {}): PanelProps {
  let now = source;
  let other = meanwhile;
  let changes = 1;
  let version = 3;
  const fail = (message: string, status: number, code?: string) => new ApiError(message, status, code);
  function change(next: ReleaseSource | null) {
    now = next;
    changes += 1;
    return { ...now, revision: revisionAt(changes) };
  }
  async function answer(path: string, init?: RequestInit): Promise<unknown> {
    const operation = `${init?.method ?? "GET"} ${path.replace("/api/apps/shop", "")}`;
    const body = typeof init?.body === "string" ? JSON.parse(init.body) : undefined;
    const revision = new Headers(init?.headers).get(REVISION_HEADER);
    if (init?.method === "POST") onchange?.(path, body, revision);
    if (operation === hanging) return new Promise(() => {});
    if (operation === failing?.operation) throw fail(failing.message, 422);
    if (operation.startsWith("POST /guarded/")) {
      if (other) change(other.source);
      other = undefined;
      if (!revision) throw fail("the revision is missing", 400);
      if (revision !== revisionAt(changes)) throw fail("`shop` is not what it was: nothing has changed.", 409, "stale_revision");
    }
    if (operation === "POST /guarded/source") {
      const { resume, ...fields } = body;
      const isSame = now?.repository === fields.repository && now?.asset === fields.asset;
      const kept = isSame && now ? now : { ...waiting, live: null, candidate: null };
      const candidate = fields.pinned && kept.candidate?.tag !== fields.pinned ? null : kept.candidate;
      return change({ ...kept, ...fields, candidate, paused: !resume && (now?.paused ?? false) });
    }
    if (!now) throw fail("the app has no source of releases", 404);
    if (operation === "POST /guarded/sync") return change({ ...now, candidate: now.candidate ?? waiting.candidate, problem: null });
    if (operation === "POST /preview") return { ...answered, tag: now.candidate?.tag, sha256: now.candidate?.sha256 };
    if (operation === "POST /guarded/promote") {
      version += 1;
      return change({ ...now, live: body.tag, candidate: null, paused: false, problem: null });
    }
    return { ...now, revision: revisionAt(changes) };
  }
  return {
    // What the list of apps says at the time that it is read.
    app: { name: "shop", path: "/apps/shop/", state: "running", get version() { return version; }, get revision() { return revisionAt(changes); } },
    api: <T>(path: string, init?: RequestInit) => answer(path, init) as Promise<T>,
    can: (operation) => can.includes(operation),
    refresh: async () => {},
  };
}
