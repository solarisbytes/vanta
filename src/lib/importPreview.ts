export const NODE_SCHEMES = ["ss", "vmess", "vless", "trojan", "hysteria2", "hy2", "tuic"] as const;

export const NODE_URI_RE = /^(ss|vmess|vless|trojan|hysteria2|hy2|tuic):\/\//i;
export const REMOTE_URL_RE = /^https?:\/\//i;
export const CLASH_LINK_RE = /^clash:\/\//i;
export const CLASH_YAML_SECTION_RE =
  /^(proxies|proxy-groups|rules|proxy-providers|rule-providers):/m;

const BASE64_RE = /^[A-Za-z0-9+/=_-]+$/;

export interface NodeListSummary {
  nodeCount: number;
  protocolCounts: Record<string, number>;
}

export function decodeBase64Lines(text: string): string[] {
  const compact = text.replace(/\s+/g, "");
  if (compact.length < 8 || !BASE64_RE.test(compact)) return [];
  try {
    const normalized = compact.replace(/-/g, "+").replace(/_/g, "/");
    const padded = normalized.padEnd(Math.ceil(normalized.length / 4) * 4, "=");
    return atob(padded)
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter(Boolean);
  } catch {
    return [];
  }
}

/** Returns null when any line is not a supported node URI. */
export function summarizeNodeLines(lines: string[]): NodeListSummary | null {
  if (lines.length === 0) return null;
  const protocolCounts: Record<string, number> = {};
  for (const line of lines) {
    const lower = line.trim().toLowerCase();
    const scheme = NODE_SCHEMES.find((candidate) => lower.startsWith(`${candidate}://`));
    if (!scheme) return null;
    protocolCounts[scheme] = (protocolCounts[scheme] ?? 0) + 1;
  }
  return { nodeCount: lines.length, protocolCounts };
}

/** Detect a Base64-encoded node list synchronously (used to intercept paste). */
export function looksLikeBase64NodeList(text: string): boolean {
  if (text.replace(/\s+/g, "").length < 16) return false;
  return summarizeNodeLines(decodeBase64Lines(text)) !== null;
}
