// Packs the built console for the `neocloud` binary: `bun run build`, then `node scripts/pack.mjs`.
// It writes dist/ to ../console.tar.gz, which is checked in, so that Rust builds need neither Node nor Bun.
// With `--check` it writes nothing, and fails if the archive is not what dist/ gives.
//
// The same dist/ always gives the same tar: sorted names, and no times, owners or modes of this computer.
// `--check` compares that tar and not the compressed bytes, which can differ between versions of zlib.
import { existsSync, readFileSync, readdirSync, renameSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { gunzipSync, gzipSync } from "node:zlib";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const dist = path.join(root, "dist");
const archive = path.join(root, "..", "console.tar.gz");
const BASE = "/console/";
const INDEX = "index.html";

const TEXTS = [".html", ".css", ".js", ".svg", ".json", ".webmanifest", ".txt"];
/** Everything else is refused, so that nothing gets into the binary by accident. `src/console.rs` serves these. */
const KINDS = [...TEXTS, ".woff2", ".woff", ".png", ".webp", ".ico"];
const LARGEST = 8 << 20;

function fail(problem) {
  console.error(`pack: ${problem}`);
  process.exit(1);
}

function readDist() {
  if (!existsSync(path.join(dist, INDEX))) fail("there is no dist/index.html: run `bun run build` first");
  const files = new Map();
  for (const entry of readdirSync(dist, { recursive: true, withFileTypes: true })) {
    if (entry.isDirectory()) continue;
    const file = path.join(entry.parentPath, entry.name);
    const name = path.relative(dist, file).split(path.sep).join("/");
    if (!entry.isFile()) fail(`${name} is no plain file`);
    files.set(name, readFileSync(file));
  }
  return files;
}

const isText = (name) => TEXTS.includes(path.extname(name));

/** The files that the page leads to. Others, such as source maps and images that nothing shows, stay out. */
function reachable(files) {
  const used = new Set([INDEX]);
  // A set also gives what is added to it during the loop.
  for (const name of used) {
    if (!isText(name)) continue;
    const text = files.get(name).toString("utf8");
    for (const other of files.keys()) {
      // Names in assets/ have a hash, and chunks refer to each other without the folder.
      const reference = other.startsWith("assets/") ? path.posix.basename(other) : BASE + other;
      if (!other.endsWith(".map") && text.includes(reference)) used.add(other);
    }
  }
  return [...used].sort((a, b) => (a < b ? -1 : 1));
}

function check(name, content) {
  if (!KINDS.includes(path.extname(name))) fail(`${name}: this kind of file is not served`);
  if (!/^[A-Za-z0-9_-][A-Za-z0-9._-]*(\/[A-Za-z0-9_-][A-Za-z0-9._-]*)*$/.test(name)) fail(`${name}: this is no plain name`);
  if (Buffer.byteLength(name) > 100) fail(`${name}: the name is too long`);
  if (!isText(name)) return;
  const text = content.toString("utf8");
  const wrong = [
    ["has a path of the computer that built it", [root, root.split(path.sep).join("/"), "/node_modules/", "file:///"]],
    ["names a source map", ["sourceMappingURL="]],
  ];
  for (const [problem, parts] of wrong) {
    const found = parts.find((part) => text.includes(part));
    if (found) fail(`${name} ${problem}: ${found}`);
  }
  // Links to other sites are fine. What the browser would load by itself is not, because the console works offline.
  const remote = [
    /<(?:script|img|source|iframe)\b[^>]*\ssrc=["']?(?:https?:)?\/\/[^"'\s>]*/i,
    /<link\b[^>]*\shref=["']?(?:https?:)?\/\/[^"'\s>]*/i,
    /url\(\s*["']?(?:https?:)?\/\/[^)]*/i,
    /@import\s*["'](?:https?:)?\/\/[^"']*/i,
    /\b(?:from|import)\s*\(?\s*["'`]https?:\/\/[^"'`]*/,
  ];
  for (const pattern of remote) {
    const found = pattern.exec(text);
    if (found) fail(`${name} loads something from another server: ${found[0].slice(0, 120)}`);
  }
}

/** One file of a tar, in the format `ustar`. */
function tarEntry(name, content) {
  const header = Buffer.alloc(512);
  const octal = (value, length) => value.toString(8).padStart(length - 1, "0") + "\0";
  header.write(name, 0);
  header.write(octal(0o644, 8), 100);
  header.write(octal(0, 8), 108);
  header.write(octal(0, 8), 116);
  header.write(octal(content.length, 12), 124);
  header.write(octal(0, 12), 136);
  header.write(" ".repeat(8), 148);
  header.write("0", 156);
  header.write("ustar\x0000", 257, "latin1");
  const sum = header.reduce((total, byte) => total + byte, 0);
  header.write(`${sum.toString(8).padStart(6, "0")}\0 `, 148);
  const padding = Buffer.alloc((512 - (content.length % 512)) % 512);
  return Buffer.concat([header, content, padding]);
}

const args = process.argv.slice(2);
if (args.some((arg) => arg !== "--check")) fail("usage: node scripts/pack.mjs [--check]");

const files = readDist();
const names = reachable(files);
for (const name of names) check(name, files.get(name));
const left = [...files.keys()].filter((name) => !names.includes(name));
if (left.length > 0) console.log(`pack: nothing refers to these, so they stay out: ${left.join(", ")}`);

const tar = Buffer.concat([...names.map((name) => tarEntry(name, files.get(name))), Buffer.alloc(1024)]);
if (tar.length > LARGEST) fail(`the console has ${tar.length} bytes, and ${LARGEST} are the most`);

if (args.includes("--check")) {
  if (!existsSync(archive)) fail("crates/neocloud/console.tar.gz is missing: run `node scripts/pack.mjs`");
  let packed;
  try { packed = gunzipSync(readFileSync(archive)); } catch (error) { fail(`the archive is damaged: ${error.message}`); }
  if (!packed.equals(tar)) fail("crates/neocloud/console.tar.gz is not what dist/ gives: run `node scripts/pack.mjs`, and commit it");
  console.log(`pack: the archive has the ${names.length} files of dist/`);
} else {
  const packed = gzipSync(tar, { level: 9 });
  // The system that compressed it, which Node writes here. 255 stands for unknown.
  packed[9] = 255;
  // In one step, so that a build at the same time never reads half of it.
  writeFileSync(`${archive}.new`, packed);
  renameSync(`${archive}.new`, archive);
  console.log(`pack: ${names.length} files, ${tar.length} bytes, ${packed.length} compressed`);
}
