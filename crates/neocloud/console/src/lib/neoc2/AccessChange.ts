/** What `GET` and `POST /api/apps/{app}/access` answer. The server names settings and secrets, and never tells their values. */
export type Access = {
  name: string;
  version: number;
  state: string;
  requested: string[];
  granted: string[];
  unmet: string[];
  unused: string[];
  settings: Record<string, Kind>;
  pending: boolean;
  problem: string | null;
};
export type Kind = "plain" | "secret";

/** A value that waits to be saved. `remove` clears it, and then the app has what its manifest says. */
export type Staged = { name: string; action: Kind; value: string } | { name: string; action: "remove" };

/** The body of a change. What it leaves out stays as it is, so it only has differences. */
export type Change = {
  grant?: string[];
  withdraw?: string[];
  settings?: Record<string, string | null>;
  secrets?: Record<string, string | null>;
};

export type Version = { version: number; live: boolean; deployed_at: string };

/** An access as an operator has reviewed it. `deployedAt` tells an app from another one that was deployed under its name since. */
export type Reviewed = { access: Access; deployedAt: string | undefined };

export const ENV = "@neocloud/env";
export const MOST_VALUES = 64;
/** In bytes of UTF-8. */
export const LONGEST_VALUE = 4096;

/** All that an operator can grant, from docs/neocloud-api.md. The server has no list of it, and refuses what it does not know. */
const CAPABILITIES: Record<string, string> = {
  "@neocloud/env": "Read its variables, and the settings and secrets below.",
  "@neocloud/http": "Answer HTTP requests.",
  "@neocloud/json": "Read and write JSON.",
  "@neocloud/kv": "Keep keys and values of its own.",
  "@neocloud/log": "Write warnings to the log.",
  "@neocloud/sql": "Query and change its own database.",
  "@neocloud/unicode": "Compare and split Unicode text.",
  "@neocloud/url": "Parse URLs.",
  "@neocloud/uuid": "Make random UUIDs.",
  "kv://apps/registry": "Use the registry that apps share, which the desktop shows.",
  legacy: "Run without a manifest, as a program for Lute's server.",
};

export type Capability = { name: string; summary: string };

/** Those that are known here, and any other one that the server names. */
export function capabilitiesOf(access: Access): Capability[] {
  const names = new Set([...access.requested, ...access.granted, ...Object.keys(CAPABILITIES)]);
  return [...names].map((name) => ({ name, summary: CAPABILITIES[name] ?? "A capability of this server." }));
}

/** Why the server would refuse this value, or `undefined`. */
export function problemOf(name: string, kind: Kind, value: string, settings: Record<string, Kind>): string | undefined {
  if (!/^[A-Za-z_][A-Za-z0-9_]{0,63}$/.test(name)) return "A name has up to 64 English letters, digits and _, and no digit first.";
  if (kind === "plain" && Object.hasOwn(settings, name) && settings[name] === "secret") {
    return `${name} is a secret. Remove it and save, then add it as a plain setting.`;
  }
  if (new TextEncoder().encode(value).length > LONGEST_VALUE) return "A value has up to 4 KiB.";
  return undefined;
}

/** How many settings and secrets the app has after the change. */
export function countAfter(settings: Record<string, Kind>, staged: Staged[]): number {
  const names = new Set(Object.keys(settings));
  for (const { name, action } of staged) {
    if (action === "remove") names.delete(name);
    else names.add(name);
  }
  return names.size;
}

/** Only what differs from the reviewed access. `wanted` has the capabilities that the operator has switched. */
export function changeOf(access: Access, wanted: Record<string, boolean>, staged: Staged[]): Change {
  const granted = new Set(access.granted);
  const switched = Object.entries(wanted).filter(([name, on]) => on !== granted.has(name));
  const grant = switched.filter(([, on]) => on).map(([name]) => name);
  const withdraw = switched.filter(([, on]) => !on).map(([name]) => name);
  // From entries, so that a name such as `__proto__` is a name like any other.
  const settings = staged.flatMap((s): [string, string | null][] =>
    s.action === "plain" ? [[s.name, s.value]] : s.action === "remove" ? [[s.name, null]] : []);
  const secrets = staged.flatMap((s): [string, string | null][] => (s.action === "secret" ? [[s.name, s.value]] : []));
  return {
    ...(grant.length > 0 && { grant }),
    ...(withdraw.length > 0 && { withdraw }),
    ...(settings.length > 0 && { settings: Object.fromEntries(settings) }),
    ...(secrets.length > 0 && { secrets: Object.fromEntries(secrets) }),
  };
}

/** What the live version asks for and would not get, so that it stops. */
export function unmetAfter(access: Access, change: Change): string[] {
  const granted = new Set([...access.granted, ...(change.grant ?? [])]);
  for (const name of change.withdraw ?? []) granted.delete(name);
  return access.requested.filter((name) => !granted.has(name));
}

export const isSameApp = (one: Reviewed, other: Reviewed): boolean =>
  one.access.version === other.access.version && one.deployedAt === other.deployedAt;

/** Whether what was reviewed is still so. New values under the same names cannot be seen, because the server does not tell them. */
export function isSameAccess(one: Reviewed, other: Reviewed): boolean {
  const facts = ({ access }: Reviewed) =>
    JSON.stringify([[...access.requested].sort(), [...access.granted].sort(), Object.entries(access.settings).sort(([a], [b]) => (a < b ? -1 : 1))]);
  return isSameApp(one, other) && facts(one) === facts(other);
}

/**
 * With these, the server has changed nothing. After anything else, such as a 500 or a broken connection, nobody can know.
 * That includes 503: the server refuses with it, but a proxy can also answer it after it has passed the change on, and nothing tells the two apart.
 */
const REFUSED = new Set([400, 401, 403, 404, 405, 408, 409, 413, 422]);
export function isRefusal(error: unknown): boolean {
  const status = error instanceof Error && "status" in error ? error.status : undefined;
  return typeof status === "number" && REFUSED.has(status);
}
