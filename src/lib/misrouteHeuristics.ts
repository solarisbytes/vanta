import { orderRulesByEffectivePriority } from "@/lib/policyModel";
import { isIPv4, isIPv6, stripHostPort, validateRuleCondition } from "@/lib/ruleMatching";
import { describeCondition } from "@/lib/ruleRuntime";
import type { ConnectionItem, Policy, Rule } from "@/types/vanta";

export type MisrouteKind = "domestic-via-match" | "domestic-via-proxy" | "private-via-proxy";

export type MisrouteSeverity = "warn" | "info";

export interface MisrouteFinding {
  id: string;
  kind: MisrouteKind;
  severity: MisrouteSeverity;
  rootHost: string;
  sampleHost: string;
  matchedRule: string;
  egressChain: string;
  connectionCount: number;
  suggestedCondition: string;
  suggestedModifiers: string[];
  alreadyCoveredInDraft: boolean;
  shadowedByPolicyId?: string | null;
}

const CN_MULTI_LEVEL_SUFFIXES = new Set([
  "com.cn",
  "net.cn",
  "org.cn",
  "gov.cn",
  "edu.cn",
  "ac.cn",
]);

const PRIVATE_HOSTNAME_SUFFIXES = ["home.arpa", "local", "lan", "internal"] as const;

const DOMESTIC_ROOT_DOMAINS = new Set([
  "jd.com",
  "taobao.com",
  "tmall.com",
  "alipay.com",
  "alicdn.com",
  "meituan.com",
  "dianping.com",
  "pinduoduo.com",
  "qq.com",
  "wechat.com",
  "weixin.com",
  "bilibili.com",
  "baidu.com",
  "163.com",
  "126.com",
  "weibo.com",
  "zhihu.com",
  "douyin.com",
  "bytedance.com",
  "xiaohongshu.com",
  "ctrip.com",
  "ele.me",
  "amap.com",
  "dingtalk.com",
  "mi.com",
  "huawei.com",
  "iqiyi.com",
  "youku.com",
  "douban.com",
  "cmbchina.com",
  "ccb.com",
  "abchina.com",
  "bankcomm.com",
  "psbc.com",
  "unionpay.com",
  "95516.com",
  "sf-express.com",
  "aliyun.com",
  "tencent.com",
]);

const DIRECT_OR_REJECT_TARGETS = new Set(["DIRECT", "REJECT", "REJECT-DROP", "PASS", "COMPATIBLE"]);

function normalizeHost(host: string): string {
  const stripped = stripHostPort(host).toLowerCase();
  return stripped.replace(/\.+$/, "");
}

function parseIPv4ToUint32(value: string): number | null {
  if (!isIPv4(value)) return null;
  const parts = value.split(".").map(Number);
  return ((parts[0] << 24) | (parts[1] << 16) | (parts[2] << 8) | parts[3]) >>> 0;
}

function parseIPv6Side(side: string, allowTrailingIPv4: boolean): number[] | null {
  if (!side) return [];
  const parts = side.split(":");
  const groups: number[] = [];
  for (let i = 0; i < parts.length; i++) {
    const part = parts[i];
    if (!part) return null;
    if (part.includes(".")) {
      if (!allowTrailingIPv4 || i !== parts.length - 1) return null;
      const ipv4 = parseIPv4ToUint32(part);
      if (ipv4 === null) return null;
      groups.push((ipv4 >>> 16) & 0xffff, ipv4 & 0xffff);
      continue;
    }
    if (!/^[0-9a-f]{1,4}$/i.test(part)) return null;
    groups.push(parseInt(part, 16));
  }
  return groups;
}

function parseIPv6ToBigInt(value: string): bigint | null {
  const bare = value.split("%")[0];
  if (
    !bare ||
    bare.includes(":::") ||
    (bare.startsWith(":") && !bare.startsWith("::")) ||
    (bare.endsWith(":") && !bare.endsWith("::")) ||
    !isIPv6(bare)
  ) {
    return null;
  }
  const halves = bare.split("::");
  if (halves.length > 2) return null;
  const hasCompression = halves.length === 2;
  const left = parseIPv6Side(halves[0], !hasCompression);
  const right = hasCompression ? parseIPv6Side(halves[1], true) : [];
  if (!left || !right) return null;
  const missing = hasCompression ? 8 - (left.length + right.length) : 0;
  if (
    (hasCompression && missing < 1) ||
    missing < 0 ||
    left.length + missing + right.length !== 8
  ) {
    return null;
  }
  const full = [...left, ...Array<number>(missing).fill(0), ...right];
  let acc = 0n;
  for (const hextet of full) {
    acc = (acc << 16n) | BigInt(hextet);
  }
  return acc;
}

function isPrivateIPv4Uint32(ip: number): boolean {
  const a = (ip >>> 24) & 0xff;
  const b = (ip >>> 16) & 0xff;
  if (a === 10 || a === 127) return true;
  if (a === 172 && b >= 16 && b <= 31) return true;
  if (a === 192 && b === 168) return true;
  if (a === 100 && b >= 64 && b <= 127) return true;
  if (a === 169 && b === 254) return true;
  return false;
}

function isPrivateIPv6BigInt(ip: bigint): boolean {
  if (ip === 1n) return true;
  const firstHextet = Number((ip >> 112n) & 0xffffn);
  if ((firstHextet & 0xffc0) === 0xfe80) return true;
  if ((firstHextet & 0xfe00) === 0xfc00) return true;
  if (ip >> 32n === 0xffffn) {
    return isPrivateIPv4Uint32(Number(ip & 0xffffffffn));
  }
  return false;
}

function matchPrivateHostnameSuffix(host: string): string | null {
  if (host === "localhost" || host.endsWith(".localhost")) return "localhost";
  for (const suffix of PRIVATE_HOSTNAME_SUFFIXES) {
    if (host === suffix || host.endsWith(`.${suffix}`)) return suffix;
  }
  return null;
}

function domainMatchesSuffix(domain: string, suffix: string): boolean {
  const cleanSuffix = suffix.replace(/^\.+/, "").replace(/\.+$/, "").toLowerCase();
  if (!cleanSuffix) return false;
  return domain === cleanSuffix || domain.endsWith(`.${cleanSuffix}`);
}

function hasUnsafeHostChars(host: string): boolean {
  if (/[\s,]/.test(host)) return true;
  for (let i = 0; i < host.length; i++) {
    const code = host.charCodeAt(i);
    if (code < 0x20 || code === 0x7f) return true;
  }
  return false;
}

function isValidNonIpHost(host: string, rootHost: string): boolean {
  if (!host || !rootHost || hasUnsafeHostChars(host)) return false;
  return (
    validateRuleCondition("DOMAIN-SUFFIX", host, "DIRECT") === null &&
    validateRuleCondition("DOMAIN-SUFFIX", rootHost, "DIRECT") === null
  );
}

function parseCidrParts(
  cidr: string,
  maxPrefix: number
): { address: string; prefix: number } | null {
  const [address, prefixRaw, ...rest] = cidr.split("/");
  if (!address || !prefixRaw || rest.length > 0 || !/^\d+$/.test(prefixRaw)) return null;
  const prefix = Number(prefixRaw);
  if (prefix < 0 || prefix > maxPrefix) return null;
  return { address, prefix };
}

function cidrContainsIPv4(cidr: string, targetIp: number): boolean {
  const parsed = parseCidrParts(cidr, 32);
  if (!parsed) return false;
  const network = parseIPv4ToUint32(parsed.address);
  if (network === null) return false;
  if (parsed.prefix === 0) return true;
  const mask = (0xffffffff << (32 - parsed.prefix)) >>> 0;
  return (network & mask) >>> 0 === (targetIp & mask) >>> 0;
}

function cidrContainsIPv6(cidr: string, targetIp: bigint): boolean {
  const parsed = parseCidrParts(cidr, 128);
  if (!parsed) return false;
  const network = parseIPv6ToBigInt(parsed.address);
  if (network === null) return false;
  if (parsed.prefix === 0) return true;
  const shift = BigInt(128 - parsed.prefix);
  return network >> shift === targetIp >> shift;
}

/** Normalize a host and extract its root domain, preserving IPv4/IPv6 literals unchanged. */
export function extractRootDomain(host: string): string {
  const normalized = normalizeHost(host);
  if (!normalized) return "";
  if (isIPv4(normalized) || isIPv6(normalized)) return normalized;
  const labels = normalized.split(".").filter(Boolean);
  if (labels.length <= 2) return normalized;
  const lastTwo = `${labels[labels.length - 2]}.${labels[labels.length - 1]}`;
  if (CN_MULTI_LEVEL_SUFFIXES.has(lastTwo)) {
    return labels.slice(-3).join(".");
  }
  return labels.slice(-2).join(".");
}

/** Return true when `host` is an RFC1918/CGNAT/loopback/link-local/ULA IP or private local hostname. */
export function isPrivateOrLocalHost(host: string): boolean {
  const normalized = normalizeHost(host);
  if (!normalized) return false;
  const ipv4 = parseIPv4ToUint32(normalized);
  if (ipv4 !== null) return isPrivateIPv4Uint32(ipv4);
  const ipv6 = parseIPv6ToBigInt(normalized);
  if (ipv6 !== null) return isPrivateIPv6BigInt(ipv6);
  return matchPrivateHostnameSuffix(normalized) !== null;
}

/** Return true when `host` resolves to a `.cn` domain or curated major Chinese domestic root domain. */
export function isDomesticHost(host: string): boolean {
  const normalized = normalizeHost(host);
  if (!normalized) return false;
  if (isIPv4(normalized) || isIPv6(normalized)) return false;
  if (matchPrivateHostnameSuffix(normalized) !== null) return false;
  if (normalized.endsWith(".cn") && normalized.length > 3) return true;
  return DOMESTIC_ROOT_DOMAINS.has(extractRootDomain(normalized));
}

/** Return true when the connection chain is empty or routes through a direct/reject builtin. */
export function isDirectOrRejectChain(chains: readonly string[]): boolean {
  if (chains.length === 0) return true;
  return chains.some((hop) => DIRECT_OR_REJECT_TARGETS.has(hop.trim().toUpperCase()));
}

interface CompiledRuleEntry {
  type: string;
  payload: string;
  target: Rule["target"];
}

function buildActiveOrderedRules(
  draftRules: readonly Rule[],
  policies: readonly Policy[]
): { rules: CompiledRuleEntry[]; enabledPolicyIds: Set<string> } {
  const enabledPolicyIds = new Set(policies.filter((p) => p.enabled).map((p) => p.id));
  const activeDraftRules = draftRules.filter(
    (rule) =>
      rule.enabled &&
      (rule.target.kind !== "policy" ||
        policies.length === 0 ||
        enabledPolicyIds.has(rule.target.id))
  );
  const ordered = orderRulesByEffectivePriority(activeDraftRules, policies);
  const rules: CompiledRuleEntry[] = [];
  for (const rule of ordered) {
    const condition = rule.condition.trim();
    if (!condition || condition.startsWith("#")) continue;
    const { type, payload } = describeCondition(condition);
    const upperType = type.trim().toUpperCase();
    if (!upperType) continue;
    rules.push({
      type: upperType,
      payload: payload.trim().toLowerCase(),
      target: rule.target,
    });
  }
  return { rules, enabledPolicyIds };
}

function findFirstMatchingRule(
  host: string,
  activeRules: readonly CompiledRuleEntry[]
): CompiledRuleEntry | null {
  const ipv4 = parseIPv4ToUint32(host);
  const ipv6 = ipv4 === null ? parseIPv6ToBigInt(host) : null;

  for (const rule of activeRules) {
    if (rule.type === "MATCH" || rule.type === "FINAL") {
      return rule;
    }

    if (ipv4 !== null) {
      if (
        (rule.type === "IP-CIDR" || rule.type === "IP-CIDR6") &&
        cidrContainsIPv4(rule.payload, ipv4)
      ) {
        return rule;
      }
      continue;
    }

    if (ipv6 !== null) {
      if (
        (rule.type === "IP-CIDR6" || rule.type === "IP-CIDR") &&
        cidrContainsIPv6(rule.payload, ipv6)
      ) {
        return rule;
      }
      continue;
    }

    if (rule.type === "DOMAIN") {
      const targetDomain = rule.payload.replace(/\.+$/, "");
      if (targetDomain && targetDomain === host) return rule;
    } else if (rule.type === "DOMAIN-SUFFIX") {
      if (domainMatchesSuffix(host, rule.payload)) return rule;
    }
  }

  return null;
}

function evaluateBucketCoverage(
  hostCounts: ReadonlyMap<string, number>,
  activeRules: readonly CompiledRuleEntry[],
  enabledPolicyIds: ReadonlySet<string>
): { alreadyCoveredInDraft: boolean; shadowedByPolicyId: string | null } {
  if (hostCounts.size === 0) {
    return { alreadyCoveredInDraft: false, shadowedByPolicyId: null };
  }

  let allDirect = true;
  let shadowedByPolicyId: string | null = null;

  for (const host of hostCounts.keys()) {
    const firstMatch = findFirstMatchingRule(host, activeRules);
    if (!firstMatch) {
      allDirect = false;
      continue;
    }
    if (firstMatch.target.kind === "builtin" && firstMatch.target.name === "DIRECT") {
      continue;
    }
    allDirect = false;
    if (
      shadowedByPolicyId === null &&
      firstMatch.target.kind === "policy" &&
      enabledPolicyIds.has(firstMatch.target.id)
    ) {
      shadowedByPolicyId = firstMatch.target.id;
    }
  }

  return {
    alreadyCoveredInDraft: allDirect,
    shadowedByPolicyId: allDirect ? null : shadowedByPolicyId,
  };
}

function formatMatchedRule(rule: string, rulePayload: string): string {
  const trimmedRule = rule.trim();
  const upper = trimmedRule.toUpperCase();
  const trimmedPayload = rulePayload.trim();
  if (!trimmedRule) return "MATCH";
  if (trimmedPayload && upper !== "MATCH" && upper !== "FINAL") {
    return `${trimmedRule},${trimmedPayload}`;
  }
  return trimmedRule;
}

interface MisrouteBucket {
  id: string;
  kind: MisrouteKind;
  severity: MisrouteSeverity;
  rootHost: string;
  matchedRule: string;
  egressChain: string;
  connectionCount: number;
  suggestedCondition: string;
  suggestedModifiers: string[];
  hostCounts: Map<string, number>;
}

function selectSampleHost(hostCounts: Map<string, number>): string {
  let bestHost = "";
  let bestCount = -1;
  for (const [host, count] of hostCounts) {
    if (count > bestCount) {
      bestHost = host;
      bestCount = count;
    }
  }
  return bestHost;
}

const SEVERITY_RANK: Readonly<Record<MisrouteSeverity, number>> = {
  warn: 0,
  info: 1,
};

interface ClassifiedMisroute {
  kind: MisrouteKind;
  severity: MisrouteSeverity;
  rootHost: string;
  suggestedCondition: string;
  suggestedModifiers: string[];
}

function classifyMisrouteConnection(host: string, rule: string): ClassifiedMisroute | null {
  if (isPrivateOrLocalHost(host)) {
    if (isIPv4(host)) {
      return {
        kind: "private-via-proxy",
        severity: "warn",
        rootHost: host,
        suggestedCondition: `IP-CIDR,${host}/32`,
        suggestedModifiers: ["no-resolve"],
      };
    }
    if (isIPv6(host)) {
      const bareIp = host.split("%")[0];
      return {
        kind: "private-via-proxy",
        severity: "warn",
        rootHost: bareIp,
        suggestedCondition: `IP-CIDR6,${bareIp}/128`,
        suggestedModifiers: ["no-resolve"],
      };
    }
    const rootHost = matchPrivateHostnameSuffix(host) ?? host;
    if (!isValidNonIpHost(host, rootHost)) return null;
    return {
      kind: "private-via-proxy",
      severity: "warn",
      rootHost,
      suggestedCondition: `DOMAIN-SUFFIX,${rootHost}`,
      suggestedModifiers: [],
    };
  }

  if (!isDomesticHost(host)) return null;

  const rootHost = extractRootDomain(host);
  if (!isValidNonIpHost(host, rootHost)) return null;
  const ruleUpper = rule.trim().toUpperCase();
  const isFallback = ruleUpper === "" || ruleUpper === "MATCH" || ruleUpper === "FINAL";
  return {
    kind: isFallback ? "domestic-via-match" : "domestic-via-proxy",
    severity: isFallback ? "warn" : "info",
    rootHost,
    suggestedCondition: `DOMAIN-SUFFIX,${rootHost}`,
    suggestedModifiers: [],
  };
}

/** Analyze active connections against draft rules to detect local/domestic misroutes without network calls. */
export function analyzeMisroutes(
  connections: readonly ConnectionItem[],
  draftRules: readonly Rule[],
  policies: readonly Policy[] = []
): MisrouteFinding[] {
  const buckets = new Map<string, MisrouteBucket>();

  for (const conn of connections) {
    const host = normalizeHost(conn.host);
    if (!host || hasUnsafeHostChars(host)) continue;
    if (isDirectOrRejectChain(conn.chains)) continue;

    const classified = classifyMisrouteConnection(host, conn.rule);
    if (!classified) continue;

    const matchedRule = formatMatchedRule(conn.rule, conn.rulePayload);
    const egressChain = conn.chains[0]?.trim() || conn.chains.find((c) => c.trim())?.trim() || "";
    const id = `${classified.kind}|${classified.rootHost}|${matchedRule}|${egressChain}`;

    let bucket = buckets.get(id);
    if (!bucket) {
      bucket = {
        id,
        kind: classified.kind,
        severity: classified.severity,
        rootHost: classified.rootHost,
        matchedRule,
        egressChain,
        connectionCount: 0,
        suggestedCondition: classified.suggestedCondition,
        suggestedModifiers: classified.suggestedModifiers,
        hostCounts: new Map<string, number>(),
      };
      buckets.set(id, bucket);
    }

    bucket.connectionCount += 1;
    bucket.hostCounts.set(host, (bucket.hostCounts.get(host) ?? 0) + 1);
  }

  const { rules: activeRules, enabledPolicyIds } = buildActiveOrderedRules(draftRules, policies);
  const findings: MisrouteFinding[] = [];

  for (const bucket of buckets.values()) {
    const sampleHost = selectSampleHost(bucket.hostCounts);
    const coverage = evaluateBucketCoverage(bucket.hostCounts, activeRules, enabledPolicyIds);
    findings.push({
      id: bucket.id,
      kind: bucket.kind,
      severity: bucket.severity,
      rootHost: bucket.rootHost,
      sampleHost,
      matchedRule: bucket.matchedRule,
      egressChain: bucket.egressChain,
      connectionCount: bucket.connectionCount,
      suggestedCondition: bucket.suggestedCondition,
      suggestedModifiers: [...bucket.suggestedModifiers],
      alreadyCoveredInDraft: coverage.alreadyCoveredInDraft,
      shadowedByPolicyId: coverage.shadowedByPolicyId,
    });
  }

  findings.sort((a, b) => {
    if (a.alreadyCoveredInDraft !== b.alreadyCoveredInDraft) {
      return a.alreadyCoveredInDraft ? 1 : -1;
    }
    if (a.severity !== b.severity) {
      return SEVERITY_RANK[a.severity] - SEVERITY_RANK[b.severity];
    }
    if (a.connectionCount !== b.connectionCount) {
      return b.connectionCount - a.connectionCount;
    }
    const hostCmp = a.rootHost.localeCompare(b.rootHost);
    if (hostCmp !== 0) return hostCmp;
    return a.id.localeCompare(b.id);
  });

  return findings;
}
