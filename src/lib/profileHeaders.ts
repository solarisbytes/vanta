/** Parse `Header-Name: value` lines into a header map. */
export function parseHeaderLines(text: string): Record<string, string> {
  const headers: Record<string, string> = {};
  for (const rawLine of text.split(/\r?\n/)) {
    const line = rawLine.trim();
    if (!line || line.startsWith("#")) continue;
    const separator = line.indexOf(":");
    if (separator <= 0) continue;
    const name = line.slice(0, separator).trim();
    const value = line.slice(separator + 1).trim();
    if (name) headers[name] = value;
  }
  return headers;
}

/** Format a header map as editable `Header-Name: value` lines. */
export function formatHeaderLines(headers?: Record<string, string> | null): string {
  if (!headers) return "";
  return Object.entries(headers)
    .map(([name, value]) => `${name}: ${value}`)
    .join("\n");
}

/** Extract `User-Agent` (case-insensitive) separately from all other custom headers. */
export function splitUserAgentHeader(headers?: Record<string, string> | null): {
  userAgent: string;
  otherHeadersText: string;
} {
  if (!headers) return { userAgent: "", otherHeadersText: "" };
  let userAgent = "";
  const rest: Record<string, string> = {};
  for (const [key, value] of Object.entries(headers)) {
    if (key.toLowerCase() === "user-agent") {
      userAgent = value;
    } else {
      rest[key] = value;
    }
  }
  return { userAgent, otherHeadersText: formatHeaderLines(rest) };
}

/** Combine custom headers text with an optional dedicated `User-Agent` field. */
export function mergeUserAgentHeader(
  otherHeadersText: string,
  userAgent: string
): Record<string, string> {
  const merged = parseHeaderLines(otherHeadersText);
  for (const key of Object.keys(merged)) {
    if (key.toLowerCase() === "user-agent") {
      delete merged[key];
    }
  }
  const trimmedUa = userAgent.trim();
  if (trimmedUa) {
    merged["User-Agent"] = trimmedUa;
  }
  return merged;
}
