export interface ConnectionLogDetails {
  kind: "connection";
  network: string;
  source: string;
  destination: string;
  ruleType: string;
  rulePayload: string;
  chains: string[];
}

export interface DnsLogDetails {
  kind: "dns";
  domain: string;
  address: string;
  elapsedMs: number | null;
  cached: boolean;
}

export type LogDetails = ConnectionLogDetails | DnsLogDetails;

const CONNECTION_RE =
  /^\[([A-Za-z0-9]+)\]\s+(\S+)\s+-->\s+(\S+)\s+match\s+([A-Za-z0-9_-]+)(?:\(([^)]*)\))?\s+using\s+(.+)$/i;

const DNS_RE = /^\[DNS\]\s+(resolve|cache hit)\s+(\S+)\s+-+>\s+(\S+)(?:\s+\((\d+)\s*ms\))?$/i;

const TAG_RE = /^\[([A-Za-z][A-Za-z0-9_-]*)\]/;

/** Splits a mihomo chain string (`Group[Node]`) into ordered chain entries. */
function parseChains(raw: string): string[] {
  const chains: string[] = [];
  let current = "";
  for (const char of raw.trim()) {
    if (char === "[" || char === "]") {
      if (current.trim()) chains.push(current.trim());
      current = "";
    } else {
      current += char;
    }
  }
  if (current.trim()) chains.push(current.trim());
  return chains;
}

/** Extracts structured fields from the common mihomo log payload shapes. */
export function parseLogDetails(payload: string): LogDetails | null {
  const trimmed = payload.trim();

  const connection = CONNECTION_RE.exec(trimmed);
  if (connection) {
    return {
      kind: "connection",
      network: connection[1].toUpperCase(),
      source: connection[2],
      destination: connection[3],
      ruleType: connection[4],
      rulePayload: connection[5] ?? "",
      chains: parseChains(connection[6]),
    };
  }

  const dns = DNS_RE.exec(trimmed);
  if (dns) {
    return {
      kind: "dns",
      cached: dns[1].toLowerCase() === "cache hit",
      domain: dns[2],
      address: dns[3],
      elapsedMs: dns[4] ? Number(dns[4]) : null,
    };
  }

  return null;
}

/** Leading `[TAG]` marker of a mihomo log line (`TCP`, `DNS`, `URLTest`, …). */
export function logSourceTag(payload: string): string | null {
  const match = TAG_RE.exec(payload.trim());
  return match ? match[1] : null;
}

export interface KeyValuePair {
  key: string;
  value: string;
}

const KEY_VALUE_RE =
  /(?:^|\s)([A-Za-z_][A-Za-z0-9_.-]*)=(?:"((?:[^"\\]|\\.)*)"|'((?:[^'\\]|\\.)*)'|([^\s]*))/g;

/** Extracts `key=value` pairs (or a JSON object) from a log payload. */
export function parseKeyValuePairs(payload: string): KeyValuePair[] {
  const trimmed = payload.trim();
  if (trimmed.startsWith("{") && trimmed.endsWith("}")) {
    try {
      const parsed: unknown = JSON.parse(trimmed);
      if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
        const entries = Object.entries(parsed as Record<string, unknown>);
        if (entries.length > 0) {
          return entries.map(([key, value]) => ({
            key,
            value: typeof value === "string" ? value : JSON.stringify(value),
          }));
        }
      }
    } catch {
      // Fall through to the plain key=value scanner.
    }
  }

  const pairs: KeyValuePair[] = [];
  for (const match of trimmed.matchAll(KEY_VALUE_RE)) {
    const quoted = match[2] ?? match[3];
    const value = quoted !== undefined ? quoted.replace(/\\(["'\\])/g, "$1") : (match[4] ?? "");
    pairs.push({ key: match[1], value });
  }
  return pairs;
}
