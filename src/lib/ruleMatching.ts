import { describeTargetLabel, reverseLookupChainTarget } from "@/lib/policyModel";
import type {
  ConnectionItem,
  Policy,
  PolicyTopology,
  Rule,
  RuleTestMatch,
  RuleTestResult,
  TargetRef,
} from "@/types/vanta";
import { parse as parseTld } from "tldts";
import { describeCondition, describeRuleLine, splitTopLevel } from "@/lib/ruleRuntime";

export type RuleCandidateKind =
  | "domainSuffix"
  | "rootDomain"
  | "domain"
  | "processPath"
  | "process"
  | "destinationIp"
  | "sourceIp";

export interface RuleCandidate {
  kind: RuleCandidateKind;
  type: string;
  payload: string;
}

export interface RulePreflight {
  /** 1-based position of the new rule in the compiled plan, when it becomes the match. */
  expectedPosition: number | null;
  /** Earlier rule that would consume traffic before the new rule, when detectable. */
  shadowedBy: RuleTestMatch | null;
  /** True when an unsupported rule (GEOIP / RULE-SET / PROCESS-…) precedes the result. */
  approximate: boolean;
  skippedUnsupported: number;
  /** False when the probe input cannot decide whether the rule takes effect. */
  verifiable: boolean;
}

export type RuleConditionError = "unsupportedChars" | "invalidCidr" | "invalidDomain";

function normalizeRuleType(type: string): string {
  let normalized = type
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]/g, "");
  if (normalized === "final") normalized = "match";
  if (normalized === "ipcidr6") normalized = "ipcidr";
  if (normalized === "srcipcidr6") normalized = "srcipcidr";
  return normalized;
}

function normalizePayload(payload: string): string {
  return payload.trim().replace(/\s+/g, " ");
}

/** Strip a trailing `:port` from an address as formatted by the connection snapshot. */
export function stripHostPort(value: string): string {
  const trimmed = value.trim();
  if (!trimmed) return "";
  if (trimmed.startsWith("[")) {
    const end = trimmed.indexOf("]");
    return end > 0 ? trimmed.slice(1, end) : trimmed;
  }
  const lastColon = trimmed.lastIndexOf(":");
  if (lastColon > 0 && trimmed.indexOf(":") === lastColon) {
    const port = trimmed.slice(lastColon + 1);
    if (/^\d+$/.test(port)) return trimmed.slice(0, lastColon);
  }
  return trimmed;
}

/** Effective root domain (eTLD+1) when it differs from the given host. */
export function rootDomainOf(host: string): string | undefined {
  const trimmed = stripHostPort(host).toLowerCase();
  if (!isDomainName(trimmed)) return undefined;
  const parsed = parseTld(trimmed, { allowPrivateDomains: true });
  if (!parsed.domain || (!parsed.isIcann && !parsed.isPrivate)) return undefined;
  return parsed.domain === trimmed ? undefined : parsed.domain;
}

export function isIPv4(value: string): boolean {
  const parts = value.split(".");
  if (parts.length !== 4) return false;
  return parts.every((part) => /^\d{1,3}$/.test(part) && Number(part) <= 255);
}

function countIPv6SideHextets(parts: readonly string[], allowTrailingIPv4: boolean): number | null {
  let count = 0;
  for (let i = 0; i < parts.length; i++) {
    const part = parts[i];
    if (!part) return null;
    if (part.includes(".")) {
      if (!allowTrailingIPv4 || i !== parts.length - 1 || !isIPv4(part)) return null;
      count += 2;
    } else {
      if (!/^[0-9a-f]{1,4}$/i.test(part)) return null;
      count += 1;
    }
  }
  return count;
}

export function isIPv6(value: string): boolean {
  const bare = value.split("%")[0];
  if (!bare || !bare.includes(":")) return false;
  if (!/^[0-9a-f:.]+$/i.test(bare)) return false;
  if (bare.includes(":::")) return false;
  if (bare.startsWith(":") && !bare.startsWith("::")) return false;
  if (bare.endsWith(":") && !bare.endsWith("::")) return false;
  const halves = bare.split("::");
  if (halves.length > 2) return false;
  const hasCompression = halves.length === 2;
  const leftParts = halves[0] ? halves[0].split(":") : [];
  const rightParts = hasCompression && halves[1] ? halves[1].split(":") : [];
  const leftCount = countIPv6SideHextets(leftParts, !hasCompression);
  if (leftCount === null) return false;
  const rightCount = countIPv6SideHextets(rightParts, hasCompression);
  if (rightCount === null) return false;
  const totalHextets = leftCount + rightCount;
  return hasCompression ? totalHextets <= 7 : totalHextets === 8;
}

function isIP(value: string): boolean {
  return isIPv4(value) || isIPv6(value);
}

function isDomainName(value: string): boolean {
  if (!value || isIP(value)) return false;
  return /^[a-z0-9](?:[a-z0-9_-]*[a-z0-9])?(?:\.[a-z0-9](?:[a-z0-9_-]*[a-z0-9])?)*$/i.test(value);
}

export function composeRuleLine(
  type: string,
  payload: string,
  target: string,
  extra?: string
): string {
  const base = `${type.trim()},${payload.trim()},${target.trim()}`;
  const suffix = extra?.trim();
  return suffix ? `${base},${suffix}` : base;
}

function hasUnsupportedChars(value: string, allowNestedCommas: boolean): boolean {
  if (/[\r\n]/u.test(value)) return true;
  if (!value.includes(",")) return false;
  if (!allowNestedCommas) return true;
  let depth = 0;
  for (const ch of value) {
    if (ch === "(") depth += 1;
    else if (ch === ")") depth = Math.max(0, depth - 1);
    else if (ch === "," && depth === 0) return true;
  }
  return false;
}

/** Validate the quick-builder inputs before they reach `mihomo -t`. */
export function validateRuleCondition(
  type: string,
  payload: string,
  target: string,
  extra?: string
): RuleConditionError | null {
  const normalizedType = normalizeRuleType(type);
  // Logical rules (AND/OR/NOT) carry nested conditions such as ((DOMAIN,a),(NETWORK,UDP))
  // where commas inside parentheses are part of the syntax.
  const allowNestedCommas = ["and", "or", "not"].includes(normalizedType);
  if (hasUnsupportedChars(payload, allowNestedCommas) || /[\r\n,]/u.test(target)) {
    return "unsupportedChars";
  }
  if (/[\r\n]/u.test(extra ?? "")) return "unsupportedChars";
  const value = payload.trim();
  if (!value) return null;
  if (normalizedType === "ipcidr" || normalizedType === "srcipcidr") {
    const [address, prefix, ...rest] = value.split("/");
    if (!address || !prefix || rest.length > 0) return "invalidCidr";
    if (!isIP(address) || !/^\d+$/.test(prefix)) return "invalidCidr";
    const max = isIPv4(address) ? 32 : 128;
    if (Number(prefix) < 0 || Number(prefix) > max) return "invalidCidr";
    return null;
  }
  if (
    normalizedType === "domain" ||
    normalizedType === "domainsuffix" ||
    normalizedType === "domainkeyword"
  ) {
    if (normalizedType !== "domainkeyword" && !isDomainName(value)) return "invalidDomain";
    if (/\s/.test(value)) return "invalidDomain";
    return null;
  }
  return null;
}

function ipRuleCondition(
  address: string,
  options?: { source?: boolean }
): { type: string; payload: string } | null {
  const source = options?.source ?? false;
  if (isIPv4(address)) {
    return { type: source ? "SRC-IP-CIDR" : "IP-CIDR", payload: `${address}/32` };
  }
  if (isIPv6(address)) {
    return { type: source ? "SRC-IP-CIDR6" : "IP-CIDR6", payload: `${address}/128` };
  }
  return null;
}

/** Rule condition derived from a single host/address value (used for field entries). */
export function hostRuleCondition(
  value: string,
  options?: { source?: boolean }
): { type: string; payload: string } | null {
  const host = stripHostPort(value);
  if (!host) return null;
  const ipRule = ipRuleCondition(host, options);
  if (ipRule) return ipRule;
  if (!options?.source && isDomainName(host)) {
    return { type: "DOMAIN-SUFFIX", payload: host };
  }
  return null;
}

/** Rule condition derived from the connection's process metadata. */
export function processRuleCondition(
  connection: Pick<ConnectionItem, "process" | "processPath">
): { type: string; payload: string } | null {
  const path = connection.processPath?.trim();
  if (path) return { type: "PROCESS-PATH", payload: path };
  const name = connection.process?.trim();
  if (name) return { type: "PROCESS-NAME", payload: name };
  return null;
}

/** Facts from one live connection that can be turned into a rule. */
export function buildRuleCandidates(connection: ConnectionItem): RuleCandidate[] {
  const candidates: RuleCandidate[] = [];
  const seen = new Set<string>();
  const push = (kind: RuleCandidateKind, type: string, payload: string) => {
    const value = payload.trim();
    if (!value) return;
    const key = `${normalizeRuleType(type)}|${value.toLowerCase()}`;
    if (seen.has(key)) return;
    seen.add(key);
    candidates.push({ kind, type, payload: value });
  };

  const pushIp = (kind: RuleCandidateKind, address: string, source = false) => {
    const ipRule = ipRuleCondition(stripHostPort(address), { source });
    if (ipRule) push(kind, ipRule.type, ipRule.payload);
  };

  const host = stripHostPort(connection.host);
  if (isDomainName(host)) {
    push("domainSuffix", "DOMAIN-SUFFIX", host);
    const root = rootDomainOf(host);
    if (root) push("rootDomain", "DOMAIN-SUFFIX", root);
    push("domain", "DOMAIN", host);
  } else {
    pushIp("destinationIp", host);
  }

  const processPath = connection.processPath?.trim();
  if (processPath) push("processPath", "PROCESS-PATH", processPath);
  const process = connection.process?.trim();
  if (process) push("process", "PROCESS-NAME", process);

  pushIp("destinationIp", connection.destinationIP);
  pushIp("sourceIp", connection.sourceIP, true);

  return candidates;
}

export interface RuleDraftInput {
  condition: string;
  target: TargetRef;
  modifiers: string[];
}

/** Parse a raw Mihomo rule line into the structured model using topology + policy lookup. */
export function parseRuleLine(
  line: string,
  topology?: PolicyTopology | null,
  policies: readonly Policy[] = []
): (RuleDraftInput & { targetName: string }) | null {
  const trimmed = line.trim();
  if (!trimmed || trimmed.startsWith("#")) return null;
  const parts = splitTopLevel(trimmed);
  const type = parts[0]?.toUpperCase() ?? "";
  if (!type) return null;
  if (type === "MATCH" || type === "FINAL") {
    const targetName = parts[1]?.trim();
    if (!targetName) return null;
    return {
      condition: type,
      target: reverseLookupChainTarget([targetName], topology, policies),
      targetName,
      modifiers: parts.slice(2).filter(Boolean),
    };
  }
  if (parts.length < 3 || !parts[1] || !parts[2]) return null;
  const targetName = parts[2].trim();
  return {
    condition: `${parts[0]},${parts[1]}`,
    target: reverseLookupChainTarget([targetName], topology, policies),
    targetName,
    modifiers: parts.slice(3).filter(Boolean),
  };
}

/** Parse a raw rule line directly into a structured override draft. */
export function parseRuleLineDraft(
  line: string,
  topology?: PolicyTopology | null,
  policies: readonly Policy[] = []
): RuleDraftInput | null {
  const parsed = parseRuleLine(line, topology, policies);
  if (!parsed) return null;
  return { condition: parsed.condition, target: parsed.target, modifiers: parsed.modifiers };
}

export function conditionFromParts(type: string, payload: string): string {
  const normalizedType = type.trim().toUpperCase();
  const value = payload.trim();
  if (normalizedType === "MATCH" || normalizedType === "FINAL") return normalizedType;
  return `${normalizedType},${value}`;
}

export function ruleTargetLabel(
  target: TargetRef,
  topology?: PolicyTopology | null,
  policies: readonly Policy[] = []
): string {
  return describeTargetLabel(target, topology, policies);
}

/**
 * Find an existing override rule with the same type and payload so the dialog can
 * modify it in place instead of appending a duplicate.
 */
export function findMatchingOverrideRule(
  rules: Rule[],
  type: string,
  payload: string
): Rule | null {
  const normalizedType = normalizeRuleType(type);
  for (const rule of rules) {
    const condition = rule.condition?.trim();
    if (!condition || condition.startsWith("#")) continue;
    const parsed = describeCondition(condition);
    if (normalizeRuleType(parsed.type) !== normalizedType) continue;
    const left = normalizePayload(parsed.payload);
    const right = normalizePayload(payload);
    const equal = normalizedType.startsWith("domain")
      ? left.toLowerCase() === right.toLowerCase()
      : left === right;
    if (equal) return rule;
  }
  return null;
}

export function findTargetInLine(line: string): string {
  return describeRuleLine(line.trim()).target;
}

/** Replace an existing draft rule or append a new one (new rules sort after existing overrides). */
export function buildDraftRules(
  rules: Rule[],
  draft: RuleDraftInput,
  options: { replaceId?: string; newId: string; note?: string; preserveEnabled?: boolean }
): Rule[] {
  const modifiers = draft.modifiers.map((item) => item.trim()).filter(Boolean);
  if (options.replaceId) {
    let found = false;
    const next = rules.map((rule) => {
      if (rule.id !== options.replaceId) return rule;
      found = true;
      return {
        ...rule,
        condition: draft.condition.trim(),
        target: draft.target,
        modifiers,
        enabled: options.preserveEnabled ? rule.enabled : true,
        ...(options.note !== undefined ? { note: options.note.trim() || undefined } : {}),
      };
    });
    if (found) return next;
  }
  const note = options.note?.trim() || undefined;
  return [
    ...rules,
    {
      id: options.newId,
      condition: draft.condition.trim(),
      target: draft.target,
      modifiers,
      enabled: true,
      ...(note ? { note } : {}),
    },
  ];
}

/** Convert a raw line into a draft rule (kept for connection-originated flows). */
export function buildDraftRulesFromLine(
  rules: Rule[],
  line: string,
  options: { replaceId?: string; newId: string; note?: string },
  topology?: PolicyTopology | null,
  policies: readonly Policy[] = []
): Rule[] {
  const draft = parseRuleLineDraft(line, topology, policies);
  if (!draft) return rules;
  return buildDraftRules(rules, draft, options);
}

const LOCALLY_EVALUABLE_TYPES = new Set([
  "domain",
  "domainsuffix",
  "domainkeyword",
  "domainwildcard",
  "ipcidr",
  "match",
]);

/** Whether the local matcher can evaluate this rule type at all. */
export function isLocallyEvaluableRule(type: string): boolean {
  return LOCALLY_EVALUABLE_TYPES.has(normalizeRuleType(type));
}

/** Host used for the live probe; `undefined` when the rule cannot be exercised by host. */
export function probeHostForRule(
  type: string,
  payload: string,
  fallbackHost?: string
): string | undefined {
  const normalized = normalizeRuleType(type);
  if (normalized === "domain" || normalized === "domainsuffix") {
    const value = payload.trim().replace(/^\./, "");
    return value || fallbackHost?.trim() || undefined;
  }
  if (normalized === "ipcidr") {
    const address = payload.split("/")[0]?.trim();
    return address || fallbackHost?.trim() || undefined;
  }
  if (normalized === "match") {
    const host = fallbackHost ? stripHostPort(fallbackHost) : "";
    return host || undefined;
  }
  return undefined;
}

export function evaluatePreflight(result: RuleTestResult, ownRuleId: string): RulePreflight {
  const ownPrefix = `custom:${ownRuleId}`;
  const matched = result.matched;
  if (matched && matched.ruleId === ownPrefix) {
    return {
      expectedPosition: matched.position,
      shadowedBy: null,
      approximate: result.approximate,
      skippedUnsupported: result.skippedUnsupported,
      verifiable: true,
    };
  }
  return {
    expectedPosition: null,
    shadowedBy: matched,
    approximate: result.approximate,
    skippedUnsupported: result.skippedUnsupported,
    verifiable: false,
  };
}

/**
 * Combine two local evaluations: the rule alone (to learn whether it matches the
 * probe input at all and whether guard rules intercept it) and the full draft
 * (to learn whether an earlier custom rule shadows it).
 */
export function combinePreflight(
  own: RuleTestResult,
  full: RuleTestResult,
  ownRuleId: string
): RulePreflight {
  const ownPrefix = `custom:${ownRuleId}`;
  const ownMatch = own.matched;
  if (!ownMatch || ownMatch.ruleId !== ownPrefix) {
    if (ownMatch && ownMatch.source === "guard") {
      return {
        expectedPosition: null,
        shadowedBy: ownMatch,
        approximate: own.approximate,
        skippedUnsupported: own.skippedUnsupported,
        verifiable: true,
      };
    }
    return {
      expectedPosition: null,
      shadowedBy: null,
      approximate: true,
      skippedUnsupported: Math.max(own.skippedUnsupported, full.skippedUnsupported),
      verifiable: false,
    };
  }
  const fullMatch = full.matched;
  if (!fullMatch) {
    return {
      expectedPosition: null,
      shadowedBy: null,
      approximate: true,
      skippedUnsupported: full.skippedUnsupported,
      verifiable: false,
    };
  }
  if (fullMatch.ruleId !== ownPrefix) {
    return {
      expectedPosition: null,
      shadowedBy: fullMatch,
      approximate: full.approximate,
      skippedUnsupported: full.skippedUnsupported,
      verifiable: true,
    };
  }
  return {
    expectedPosition: fullMatch.position,
    shadowedBy: null,
    approximate: full.approximate,
    skippedUnsupported: full.skippedUnsupported,
    verifiable: true,
  };
}

export function formatMatchedRule(match: {
  type: string;
  payload: string;
  target: string;
}): string {
  const payload = match.payload.trim();
  return payload ? `${match.type},${payload},${match.target}` : `${match.type},${match.target}`;
}
