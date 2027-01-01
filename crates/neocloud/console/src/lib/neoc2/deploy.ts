/** What `POST /api/apps/{app}/deployments` takes: a `.tar.gz` of the app's folder. The server decides what is valid. This only builds and previews. */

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

/** The `@neocloud` modules that a script requires by a literal name, outside comments and texts. The server refuses those it does not have. */
export function requestedApis(source: string): string[] {
  const tokens = /--\[(=*)\[[\s\S]*?\]\1\]|--[^\n]*|\brequire\s*\(?\s*(["'])(@neocloud\/[\w-]+)\2|\[(=*)\[[\s\S]*?\]\4\]|"(?:\\[\s\S]|[^"\\\n])*"|'(?:\\[\s\S]|[^'\\\n])*'/g;
  const found = [...source.matchAll(tokens)].flatMap((match) => match[3] ?? []);
  return [...new Set(found)].sort();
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
