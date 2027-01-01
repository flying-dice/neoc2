/** An app as `GET /api/apps` lists it. `state` is `running`, `starting` or `failed`; show one that is not known as it is. */
export type App = {
  name: string;
  path: string;
  state: string;
  version: number;
  /** Names what is live now, and only that: an app that was removed and made again has another. Only the list has it, and not from every server. */
  revision?: string;
};

/** Asks the list of apps for their revisions. */
const REVISIONS_HEADER = "X-NeoCloud-Revisions";
/** Says which revision a replacement is for. */
export const REVISION_HEADER = "X-NeoCloud-Revision";

/** What every project panel gets from the shell. */
export type PanelProps = {
  app: App;
  /** Takes a path from `/api/` on, and brings the token. Gives the decoded JSON, or `undefined` for 204. Throws an {@link ApiError}. */
  api: <T>(path: string, init?: RequestInit) => Promise<T>;
  /** Whether the server has an operation, named as in its capabilities: `GET /api/apps/{app}/logs`. */
  can: (operation: string) => boolean;
  refresh: () => Promise<void>;
};

/** `GET /api/health`. */
export type Health = { status: string; database: string; apps: Record<string, number> };

/** Replaces `fetch`, in stories and tests. */
export type Transport = (path: string, init: RequestInit) => Promise<Response>;

/** A refusal or a failure. `message` can be shown; `status` is 0 if no answer arrived. */
export class ApiError extends Error {
  override name = "ApiError";
  constructor(message: string, readonly status = 0, readonly code?: string) {
    super(message);
  }
}

export const messageOf = (error: unknown) => (error instanceof Error ? error.message : String(error));

const isObject = (value: unknown): value is Record<string, unknown> => typeof value === "object" && value !== null;

const textOf = (status: number) =>
  status === 401 ? "The server does not accept this token."
    : status === 413 ? "The request is too large for the server."
      : status >= 502 && status <= 504 ? "The server can't be reached right now."
        : `The server answered with status ${status}.`;

export type Connection = { request: PanelProps["api"]; end: () => void };

/**
 * One signed-in connection. The token lives only in this closure: never in state, storage, a URL or a message.
 * Once it has ended, its requests stop, and later ones are refused, also if somebody has signed in again since.
 */
export function connect(token: string, onunauthorized: () => void, transport: Transport = (path, init) => fetch(path, init)): Connection {
  const session = new AbortController();

  async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
    if (session.signal.aborted) throw new ApiError("You are disconnected.");
    const url = new URL(path, window.location.origin);
    if (!path.startsWith("/api/") || url.origin !== window.location.origin || !url.pathname.startsWith("/api/")) {
      throw new ApiError("The console only talks to the API of its own server.");
    }

    const headers = new Headers(init.headers);
    headers.set("authorization", `Bearer ${token}`);
    if (url.pathname === "/api/apps" && (init.method ?? "GET").toUpperCase() === "GET") headers.set(REVISIONS_HEADER, "1");
    if (typeof init.body === "string" && !headers.has("content-type")) headers.set("content-type", "application/json");

    let response: Response;
    let text: string;
    try {
      response = await transport(path, {
        ...init,
        headers,
        cache: "no-store",
        redirect: "error",
        referrerPolicy: "no-referrer",
        signal: init.signal ? AbortSignal.any([init.signal, session.signal]) : session.signal,
      });
      text = await response.text();
    } catch (error) {
      if (session.signal.aborted) throw new ApiError("You are disconnected.");
      if (init.signal?.aborted) throw error;
      throw new ApiError("No answer from the server.", 0);
    }
    if (session.signal.aborted) throw new ApiError("You are disconnected.");

    let answer: unknown;
    let isJson = true;
    try { answer = JSON.parse(text); } catch { isJson = false; }

    if (!response.ok) {
      const refusal = isObject(answer) ? answer : {};
      const message = typeof refusal.error === "string" && refusal.error ? refusal.error : textOf(response.status);
      if (response.status === 401) onunauthorized();
      throw new ApiError(message, response.status, typeof refusal.code === "string" ? refusal.code : undefined);
    }
    if (response.status === 204) return undefined as T;
    if (!isJson) throw new ApiError("The answer is not from the NeoCloud API. Something between this browser and the server may have replaced it.", 0);
    return answer as T;
  }

  return { request, end: () => session.abort() };
}
