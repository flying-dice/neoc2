import { type App, ApiError, type PanelProps } from "./api";

/** What `POST /api/apps/{app}/create` and `/deployments` take: a `.tar.gz` of the app's folder. The server decides what is valid. This only builds and previews. */

/** Makes a new app, and answers 409 if the name is taken. Without it, no new app is offered: a deployment would replace one of that name. */
export const CREATE = "POST /api/apps/{app}/create";

/** A deployment that was sent, until the server confirms or refuses it, or an operator has looked at what it did. */
export type Unconfirmed = {
  name: string;
  isNew: boolean;
  /** The version that was live when it was sent. */
  before?: number;
  /** Why its outcome is unknown. Without it, no answer has arrived so far. */
  problem?: string;
  /** The server could not save, so what it shows can differ from what is kept. */
  isStoreFailure?: boolean;
};

export type Version = { version: number; live: boolean; deployed_at: string };
/** What the server says after a deployment that it did not confirm. */
export type Outcome = { versions: Version[]; app?: App };

const isObject = (value: unknown): value is Record<string, unknown> => typeof value === "object" && value !== null;
const isVersionNumber = (value: unknown) => Number.isSafeInteger(value) && Number(value) > 0;

export const isApp = (value: unknown): value is App =>
  isObject(value) && typeof value.name === "string" && typeof value.path === "string" && typeof value.state === "string" && isVersionNumber(value.version);

const isVersion = (value: unknown): value is Version =>
  isObject(value) && isVersionNumber(value.version) && typeof value.live === "boolean" && typeof value.deployed_at === "string";

export async function readApps(api: PanelProps["api"]): Promise<App[]> {
  const answer = await api<{ apps: unknown }>("/api/apps");
  if (!Array.isArray(answer?.apps) || !answer.apps.every(isApp)) throw new Error("The server sent a list of apps that this console can't read.");
  return answer.apps;
}

/** Reads the history first, because it waits for changes under way, and only then the list of apps, which does not. */
export async function readOutcome(api: PanelProps["api"], name: string): Promise<Outcome> {
  let versions: Version[] = [];
  try {
    const answer = await api<{ deployments: unknown }>(`/api/apps/${encodeURIComponent(name)}/deployments`);
    if (!Array.isArray(answer?.deployments) || !answer.deployments.every(isVersion)) throw new Error("The server sent a history that this console can't read.");
    versions = answer.deployments;
  } catch (error) {
    // That there is no such app is an answer too.
    if (!(error instanceof ApiError && error.status === 404 && error.code !== "unsupported")) throw error;
  }
  return { versions, app: (await readApps(api)).find((app) => app.name === name) };
}

/** What `neocloud init` writes. */
export const EXAMPLE = `local http = require("@neocloud/http")

http.on_request(function()
	return "Hello from NeoCloud"
end)
`;

export const MAIN = "main.luau";
export const MANIFEST = "neocloud.json";
/** The largest body that the server takes. */
export const MOST_BYTES = 8 * 1024 * 1024;
/** The most that the server unpacks. */
const MOST_UNPACKED = 64 * 1024 * 1024;
const BLOCK = 512;

type Bytes = Uint8Array<ArrayBuffer>;

/** What is wrong with the name of an app, as the server sees it. */
export function nameProblem(name: string): string | undefined {
  if (/^[a-z0-9](?:[a-z0-9-]{0,46}[a-z0-9])?$/.test(name)) return undefined;
  return "Use 1 to 48 lowercase letters, digits and hyphens, with no hyphen at the start or end.";
}

/** Where a text in quotes that goes on at `at` stops: at its closing quote, at the `{` of an expression in backticks, or at the end of the line or source if it is not closed. */
function endOfText(source: string, at: number, quote: string): number {
  for (; at < source.length; at++) {
    const char = source[at];
    if (char === quote || char === "\n" || char === "\r" || (char === "{" && quote === "`")) return at;
    if (char !== "\\") continue;
    at++;
    if (source[at] === "\r" && source[at + 1] === "\n") at++;
    // The brace of `\u{40}` starts no expression.
    else if (source[at] === "u" && source[at + 1] === "{") at++;
    else if (source[at] === "z") while (/[\t-\r ]/.test(source[at + 1] ?? "")) at++;
  }
  return source.length;
}

/** What a text in quotes says, as far as the name of a module can: what else an escape can stand for becomes a character that no name has. */
function unescaped(text: string): string {
  return text.replace(/\\(?:x([\da-fA-F]{2})|u\{0*([\da-fA-F]{1,2})\}|(\d{1,3})|z[\t-\r ]*|([\s\S]))/g, (escape, hex?: string, point?: string, decimal?: string, char?: string) => {
    if (hex ?? point) return String.fromCharCode(parseInt((hex ?? point)!, 16));
    if (decimal) return String.fromCharCode(Number(decimal));
    if (char === undefined) return "";
    return /[abfnrtv]/.test(char) ? "\0" : char;
  });
}

/**
 * The `@neocloud` modules that a script requires by a literal name, outside comments and texts. The server refuses those it does not have.
 * Reads the source once from start to end, as Luau's lexer does. A field or method that is called `require` is another function.
 */
export function requestedApis(source: string): string[] {
  const found = new Set<string>();
  const tokens = /--|["'`{}]|\[=*\[?|[A-Za-z_]\w*|\d[\w.]*|\.{2,3}|::|\S/g;
  const longBracket = /\[(=*)\[/y;
  const lineEnd = /[\r\n]|$/g;
  /** For each open `{`, whether it is that of an expression in backticks. */
  const braces: boolean[] = [];
  /** Whether only `require`, parentheses and comments came before. */
  let isArgument = false;
  /** The last token that was no comment. */
  let previous = "";
  /** A name right after a parenthesis, until the next token shows that nothing is joined to it. */
  let pending: string | undefined;

  /** Moves past a long bracket with this many `=` and gives its content, if it is closed. */
  const readLong = (from: number, level: number): string | undefined => {
    const end = source.indexOf(`]${"=".repeat(level)}]`, from);
    tokens.lastIndex = end < 0 ? source.length : end + level + 2;
    return end < 0 ? undefined : source.slice(from, end);
  };
  /** Moves past a text in quotes, or a part of one in backticks, and gives its content, if it ends here. */
  const readText = (from: number, quote: string): string | undefined => {
    const end = endOfText(source, from, quote);
    tokens.lastIndex = end + 1;
    if (source[end] === "{") braces.push(true);
    return source[end] === quote ? source.slice(from, end) : undefined;
  };

  for (let match = tokens.exec(source); match; match = tokens.exec(source)) {
    const token = match[0];
    const from = tokens.lastIndex;
    if (token === "--") {
      longBracket.lastIndex = from;
      const opening = longBracket.exec(source);
      if (opening) {
        readLong(longBracket.lastIndex, opening[1].length);
      } else {
        lineEnd.lastIndex = from;
        tokens.lastIndex = lineEnd.exec(source)?.index ?? source.length;
      }
      continue;
    }

    if (pending !== undefined && token !== "..") found.add(pending);
    pending = undefined;

    let name: string | undefined;
    if (token === '"' || token === "'" || token === "`") {
      const text = readText(from, token);
      if (isArgument && text !== undefined) name = unescaped(text);
    } else if (token.length > 1 && token.startsWith("[") && token.endsWith("[")) {
      // Luau leaves out a line break right after the opening bracket.
      const text = readLong(from, token.length - 2);
      if (isArgument) name = text?.replace(/^\r?\n/, "");
    } else if (token === "{") {
      braces.push(false);
    } else if (token === "}" && braces.pop()) {
      readText(from, "`");
    }
    if (name !== undefined && /^@neocloud\/[\w-]+$/.test(name)) {
      if (previous === "(") pending = name;
      else found.add(name);
    }
    isArgument = (token === "require" && previous !== "." && previous !== ":") || (isArgument && token === "(");
    previous = token;
  }
  if (pending !== undefined) found.add(pending);
  return [...found].sort();
}

/** One ustar entry: an ordinary file with no owner and no time, so that the same source gives the same archive. */
function entry(path: string, content: Bytes): Bytes[] {
  const header = new Uint8Array(BLOCK);
  const put = (text: string, at: number) => header.set(new TextEncoder().encode(text), at);
  const octal = (value: number, digits: number) => value.toString(8).padStart(digits, "0") + "\0";
  put(path, 0);
  put(octal(0o644, 7), 100);
  put(octal(0, 7), 108);
  put(octal(0, 7), 116);
  put(octal(content.length, 11), 124);
  put(octal(0, 11), 136);
  // The checksum counts itself as spaces.
  put(" ".repeat(8), 148);
  put("0", 156);
  put("ustar\0" + "00", 257);
  put(octal(header.reduce((sum, byte) => sum + byte, 0), 6) + " ", 148);
  return [header, content, new Uint8Array((BLOCK - (content.length % BLOCK)) % BLOCK)];
}

/** An app of one script, with a manifest that requests exactly the modules it requires. */
export async function packSource(app: string, source: string): Promise<Blob> {
  const encode = (text: string): Bytes => new TextEncoder().encode(text);
  const manifest = JSON.stringify({ app, apis: requestedApis(source) }, null, 2) + "\n";
  const tar = new Blob([...entry(MAIN, encode(source)), ...entry(MANIFEST, encode(manifest)), new Uint8Array(2 * BLOCK)]);
  const packed = await new Response(tar.stream().pipeThrough(new CompressionStream("gzip"))).blob();
  const archive = new Blob([packed], { type: "application/gzip" });
  if (new TextEncoder().encode(source).length > MOST_BYTES || archive.size > MOST_BYTES) throw new Error("The source is larger than 8 MiB.");
  return archive;
}

/** What an operator should know about an archive before deploying it. */
export type Preview = {
  /** Whether all of it could be read here. If not, the server still can. */
  complete: boolean;
  files: number;
  hasMain: boolean;
  manifest?: { app?: string; version?: string; requests: string[] };
};

export type Package = { name: string; archive: Blob; preview: Preview };

/** Reads a chosen `.tar.gz` once, so that what is previewed is what is deployed. */
export async function readPackage(file: File): Promise<Package> {
  if (!/\.(tar\.gz|tgz)$/i.test(file.name)) throw new Error("Choose a .tar.gz archive of the app's folder, or a .luau file.");
  if (file.size > MOST_BYTES) throw new Error("The archive is larger than 8 MiB, the most that the server takes.");
  const content = new Uint8Array(await file.arrayBuffer());
  if (content[0] !== 0x1f || content[1] !== 0x8b) throw new Error("This file is not gzip-compressed. Create it with tar -czf.");
  return { name: file.name, archive: new Blob([content], { type: "application/gzip" }), preview: await preview(content) };
}

/** Reads a chosen `.luau` file as text. */
export async function readSource(file: File): Promise<string> {
  if (file.size > MOST_BYTES) throw new Error("The file is larger than 8 MiB, the most that the server takes.");
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(await file.arrayBuffer());
  } catch {
    throw new Error("This file is not UTF-8 text.");
  }
}

async function preview(archive: Bytes): Promise<Preview> {
  const unread: Preview = { complete: false, files: 0, hasMain: false };
  let tar: Bytes;
  try {
    tar = await unpack(archive);
  } catch {
    // The server takes some that browsers do not, such as several gzip members.
    return unread;
  }
  const found: Preview = { ...unread };
  let manifest: Bytes | undefined;
  for (let at = 0; at + BLOCK <= tar.length; ) {
    const header = tar.subarray(at, at + BLOCK);
    if (header.every((byte) => byte === 0)) {
      found.complete = true;
      break;
    }
    const text = (from: number, length: number) => new TextDecoder().decode(header.subarray(from, from + length)).replace(/\0[\s\S]*$/, "");
    const digits = text(124, 12).trim();
    const size = parseInt(digits, 8);
    const from = at + BLOCK;
    if (!/^[0-7]+$/.test(digits) || from + size > tar.length) return unread;
    const kind = text(156, 1);
    if (kind === "" || kind === "0") {
      found.files++;
      const prefix = text(257, 6) === "ustar" && header[262] === 0 ? text(345, 155) : "";
      const path = `${prefix}/${text(0, 100)}`.split("/").filter((part) => part !== "" && part !== ".").join("/");
      if (path === MAIN) found.hasMain = true;
      if (path === MANIFEST) manifest = tar.subarray(from, from + size);
    }
    at = from + Math.ceil(size / BLOCK) * BLOCK;
  }
  if (manifest) found.manifest = readManifest(manifest);
  return found;
}

async function unpack(archive: Bytes): Promise<Bytes> {
  const reader = new Blob([archive]).stream().pipeThrough(new DecompressionStream("gzip")).getReader();
  const parts: Bytes[] = [];
  let size = 0;
  for (let part = await reader.read(); !part.done; part = await reader.read()) {
    size += part.value.length;
    if (size > MOST_UNPACKED) {
      await reader.cancel();
      throw new Error("too large");
    }
    parts.push(part.value);
  }
  return new Uint8Array(await new Blob(parts).arrayBuffer());
}

function readManifest(content: Bytes): Preview["manifest"] {
  let fields: unknown;
  try {
    fields = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(content));
  } catch {
    throw new Error(`${MANIFEST} in this archive is not valid JSON.`);
  }
  if (typeof fields !== "object" || fields === null || Array.isArray(fields)) throw new Error(`${MANIFEST} in this archive is not a JSON object.`);
  const { app, version, apis, resource_allowlist } = fields as Record<string, unknown>;
  const texts = (value: unknown) => (Array.isArray(value) ? value.filter((item) => typeof item === "string") : []);
  // `neocloud:http` is `@neocloud/http`.
  const requests = [...texts(apis).map((api) => api.replace(/^neocloud:/, "@neocloud/")), ...texts(resource_allowlist)];
  return {
    app: typeof app === "string" ? app : undefined,
    version: typeof version === "string" ? version : undefined,
    requests: [...new Set(requests)].sort(),
  };
}
