import { GUARDED } from "./api";

/** What the server answers for one app. See docs/neocloud-api.md. Later servers can add fields and values. */
export type Section = "overview" | "code" | "deployments" | "logs" | "invoke";

export type Location = { file: string; line: number };

export type LogEntry = {
  id: number;
  at: string;
  level: string;
  event: string;
  version: number | null;
  message: string;
  reason?: string;
  location?: Location;
};

export type AppDetail = { name: string; path: string; state: string; version: number; problem: LogEntry | null };

export type Deployment = { version: number; live: boolean; deployed_at: string; live_at: string | null };

/** The files are only listed here, with their sizes. The source of scripts is an operation of its own. */
export type DeploymentDetail = Deployment & {
  entry: string;
  /** `null` for an app without a manifest. */
  apis: string[] | null;
  files: { path: string; bytes: number }[];
};

export type InvokeAnswer = {
  outcome: string;
  version: number;
  live: boolean;
  status?: number;
  headers?: Record<string, string>;
  body?: string;
  binary?: boolean;
  truncated?: boolean;
  /** The app has values from an operator, so the server gives only the status. */
  redacted?: boolean;
  problem?: { message: string; reason?: string; location?: Location };
};

/** As `GET /api/capabilities` names them, for `can`. */
export const OPERATIONS = {
  app: "GET /api/apps/{app}",
  deployments: "GET /api/apps/{app}/deployments",
  deployment: "GET /api/apps/{app}/deployments/{version}",
  rollback: GUARDED.rollback,
  logs: "GET /api/apps/{app}/logs",
  /** Only for the live version, and only while that is the one that was reviewed. */
  invoke: GUARDED.invoke,
  /** Never reaches the live version: the server refuses it if the version has become that. */
  invokeIsolated: "POST /api/apps/{app}/invoke-isolated",
} as const;

export const pathOf = (app: string) => `/api/apps/${encodeURIComponent(app)}`;

export const messageOf = (error: unknown) => (error instanceof Error && error.message ? error.message : "The request failed.");

/** Whether the server has refused a change, so that it made none. Otherwise nobody knows, such as after a 500 or a broken connection. */
export function isRefusal(error: unknown): boolean {
  const status = error instanceof Error && "status" in error ? Number(error.status) : 0;
  return status >= 400 && status < 500;
}

/** Unix seconds of a time of the API, for `$lib/format`. */
export function seconds(at: string | null | undefined): number | undefined {
  const parsed = at ? Date.parse(at) : Number.NaN;
  return Number.isNaN(parsed) ? undefined : parsed / 1000;
}

export function when(at: string | null | undefined): string {
  const parsed = seconds(at);
  return parsed === undefined ? (at ?? "—") : new Date(parsed * 1000).toLocaleString();
}

/** Exact below 1 KiB, where the shared format would say "0.0 KiB". */
export function size(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  return bytes < 1024 * 1024 ? `${(bytes / 1024).toFixed(1)} KiB` : `${(bytes / 1024 / 1024).toFixed(1)} MiB`;
}
