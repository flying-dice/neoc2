/** The same list as in crates/neocloud/src/invoke.rs. Checked here too, so that no credentials are sent just to be refused. */
const REFUSED = new Set([
  "authorization", "connection", "content-length", "cookie", "cookie2", "expect", "forwarded", "host", "keep-alive",
  "proxy-authenticate", "proxy-authorization", "proxy-connection", "set-cookie", "te", "trailer", "transfer-encoding",
  "upgrade", "via", "x-real-ip",
]);

/** Headers from lines such as `Accept: text/html`. Throws with what to correct, without the value of any header. */
export function readHeaders(text: string): Record<string, string> {
  const headers = new Map<string, string>();
  for (const [index, line] of text.split("\n").entries()) {
    if (line.trim() === "") continue;
    const colon = line.indexOf(":");
    const name = line.slice(0, Math.max(colon, 0)).trim().toLowerCase();
    if (!/^[!#$%&'*+\-.^_`|~0-9a-z]+$/.test(name)) throw new Error(`Line ${index + 1} of the headers has to look like "Name: value".`);
    if (REFUSED.has(name) || name.startsWith("x-forwarded-")) throw new Error(`A test request cannot have the header "${name}".`);
    if (headers.has(name)) throw new Error(`The header "${name}" is there twice.`);
    headers.set(name, line.slice(colon + 1).trim());
  }
  return Object.fromEntries(headers);
}
