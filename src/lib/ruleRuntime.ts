import {
  resolveCompiledTargetName as resolvePolicyCompiledTargetName,
  resolveProfileGroupName,
  resolveTargetRefName,
} from "@/lib/policyModel";
import type {
  PlannedRule,
  Policy,
  PolicyTopology,
  RuleItem,
  RuleSource,
  RuleWorkspace,
  ProfileGroupRef,
  TargetRef,
} from "@/types/vanta";

export type RuntimeRuleSource = RuleSource | "unknown";

export interface RuntimeRuleRow {
  runtime: RuleItem;

  source: RuntimeRuleSource;
  planRuleId: string | null;
}

export interface RuntimeAlignment {
  rows: RuntimeRuleRow[];
  matched: number;
  unknown: number;
  missing: number;
  converged: boolean;
}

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

export function splitTopLevel(line: string): string[] {
  const parts: string[] = [];
  let depth = 0;
  let start = 0;
  for (let i = 0; i < line.length; i++) {
    const char = line[i];
    if (char === "(") depth++;
    else if (char === ")") depth = Math.max(0, depth - 1);
    else if (char === "," && depth === 0) {
      parts.push(line.slice(start, i).trim());
      start = i + 1;
    }
  }
  parts.push(line.slice(start).trim());
  return parts;
}

export function describeRuleLine(line: string): {
  type: string;
  payload: string;
  target: string;
} {
  const parts = splitTopLevel(line.trim());
  const type = parts[0] ?? "";
  if (normalizeRuleType(type) === "match") {
    return { type, payload: "", target: parts[1] ?? "" };
  }
  return {
    type,
    payload: parts[1] ?? "",
    target: parts[2] ?? "",
  };
}

/** Render a compiled Mihomo rule line from its structured parts. */
export function renderRuleLine(
  condition: string,
  target: string,
  modifiers: string[] = []
): string {
  const parts = [condition.trim(), target.trim(), ...modifiers.map((m) => m.trim())];
  return parts.filter((part) => part.length > 0).join(",");
}

/** Parse a structured condition (`TYPE,payload` or `MATCH`) into its type and payload. */
export function describeCondition(condition: string): { type: string; payload: string } {
  const parts = splitTopLevel(condition.trim());
  const type = parts[0] ?? "";
  if (normalizeRuleType(type) === "match") return { type, payload: "" };
  return { type, payload: parts[1] ?? "" };
}

/** Resolve a structured target to its compiled Mihomo target name. */
export function resolveTargetName(
  target: TargetRef | null | undefined,
  topology?: PolicyTopology | null,
  policies: readonly Policy[] = []
): string {
  return resolveTargetRefName(target, topology, policies);
}

/** Resolve a profile group reference to the final composed group name. */
export function resolveGroupRefName(
  groupRef: ProfileGroupRef | null | undefined,
  topology?: PolicyTopology | null
): string {
  return resolveProfileGroupName(groupRef, topology);
}

/**
 * Resolve a structured target strictly to its compiled Mihomo target name.
 * Returns `""` when the reference cannot be resolved or points to a disabled policy.
 */
export function resolveCompiledTargetName(
  target: TargetRef | null | undefined,
  topology?: PolicyTopology | null,
  policies: readonly Policy[] = []
): string {
  return resolvePolicyCompiledTargetName(target, topology, policies);
}

/** Profile rule count in the compiled plan, excluding NodesOnly-only raw rules. */
export function effectiveProfileRuleCount(
  workspace: RuleWorkspace | null | undefined
): number | null {
  if (!workspace || workspace.expectedRulesError) return null;
  return workspace.expectedRules.filter((rule) => rule.source === "profile").length;
}

/**
 * Friendly display name for a composed group: synthetic per-source buckets show
 * the source label, renamed source groups show `<source> · <original name>`.
 */
export function describeGroupName(name: string, topology?: PolicyTopology | null): string {
  if (!topology || !name) return name;
  const synthetic = topology.syntheticGroups.find((group) => group.name === name);
  if (synthetic) {
    return synthetic.kind === "dedicated" && synthetic.label ? synthetic.label : name;
  }
  for (const source of topology.sources) {
    const hit = source.groups.find((group) => group.resolved === name);
    if (!hit) continue;
    return hit.resolved === hit.original ? name : `${source.label} · ${hit.original}`;
  }
  return name;
}

function expectedSignature(line: string): string | null {
  const parts = splitTopLevel(line.trim());
  if (parts.length < 2) return null;
  const type = normalizeRuleType(parts[0]);
  if (!type) return null;
  if (type === "match") {
    return `${type}|${parts[1]}`;
  }
  if (parts.length < 3) return null;
  return `${type}|${normalizePayload(parts[1])}|${parts[2]}`;
}

function runtimeSignature(rule: RuleItem): string {
  const type = normalizeRuleType(rule.type);
  if (type === "match") {
    return `${type}|${rule.proxy}`;
  }
  return `${type}|${normalizePayload(rule.payload)}|${rule.proxy}`;
}

function positions(signatures: Array<string | null>): Map<string, number[]> {
  const map = new Map<string, number[]>();
  signatures.forEach((signature, index) => {
    if (!signature) return;
    const list = map.get(signature);
    if (list) list.push(index);
    else map.set(signature, [index]);
  });
  return map;
}

function nextPosition(
  map: Map<string, number[]>,
  signature: string | null,
  from: number
): number | null {
  if (!signature) return null;
  const list = map.get(signature);
  if (!list) return null;
  let low = 0;
  let high = list.length;
  while (low < high) {
    const mid = (low + high) >> 1;
    if (list[mid] < from) low = mid + 1;
    else high = mid;
  }
  return low < list.length ? list[low] : null;
}

/**
 * Match observed runtime rules to the compiled plan in order. Matching is
 * intentionally conservative: a rule is attributed only when its canonical
 * type/payload/target signature matches an expected rule.
 */
export function alignRuntimeRules(expected: PlannedRule[], runtime: RuleItem[]): RuntimeAlignment {
  const expectedSignatures = expected.map((rule) => expectedSignature(rule.line));
  const runtimeSignatures = runtime.map(runtimeSignature);
  const expectedPositions = positions(expectedSignatures);
  const runtimePositions = positions(runtimeSignatures);

  const rows: RuntimeRuleRow[] = [];
  let expectedIndex = 0;
  let runtimeIndex = 0;
  let matched = 0;
  let unknown = 0;

  while (runtimeIndex < runtime.length) {
    const expectedSignatureAtCursor = expectedSignatures[expectedIndex] ?? null;
    const runtimeSignatureAtCursor = runtimeSignatures[runtimeIndex];

    if (expectedIndex < expected.length && expectedSignatureAtCursor === runtimeSignatureAtCursor) {
      const planned = expected[expectedIndex];
      rows.push({
        runtime: runtime[runtimeIndex],
        source: planned.source,
        planRuleId: planned.id,
      });
      matched++;
      expectedIndex++;
      runtimeIndex++;
      continue;
    }

    const nextExpected = nextPosition(
      expectedPositions,
      runtimeSignatureAtCursor,
      expectedIndex + 1
    );
    const nextRuntime = nextPosition(runtimePositions, expectedSignatureAtCursor, runtimeIndex + 1);

    // Prefer explaining the current runtime entry as an unexpected rule on a
    // tie; skipping an expected rule is only safe when the runtime jumps ahead.
    if (
      nextExpected !== null &&
      (nextRuntime === null || nextExpected - expectedIndex < nextRuntime - runtimeIndex)
    ) {
      expectedIndex = nextExpected;
      continue;
    }

    rows.push({
      runtime: runtime[runtimeIndex],
      source: "unknown",
      planRuleId: null,
    });
    unknown++;
    runtimeIndex++;
  }

  const missing = expected.length - matched;
  return {
    rows,
    matched,
    unknown,
    missing,
    converged: matched === expected.length && unknown === 0 && missing === 0,
  };
}

export function isRuleSet(rule: Pick<RuleItem, "type">): boolean {
  return normalizeRuleType(rule.type) === "ruleset";
}

export function targetVariant(target: string): "success" | "danger" | "accent" {
  if (target === "DIRECT") return "success";
  if (target === "REJECT") return "danger";
  return "accent";
}
