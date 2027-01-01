import i18n from "@/i18n";
import { INFO_NODE_EXCLUDE_FILTER, isInfoNode } from "@/lib/infoNodes";
import type {
  BuiltinTarget,
  Egress,
  GroupTargetRef,
  LocalizedDiagnostic,
  OverrideFileV2,
  Policy,
  PolicyTopology,
  ProxyGroup,
  ProxyNode,
  Rule,
  Scheduler,
  ShadowedBinding,
  ProfileGroupRef,
  TargetRef,
} from "@/types/vanta";

export { INFO_NODE_EXCLUDE_FILTER };

export const BUILTIN_TARGETS: readonly BuiltinTarget[] = [
  "DIRECT",
  "REJECT",
  "REJECT-DROP",
  "PASS",
  "COMPATIBLE",
  "GLOBAL",
];

export const COMMON_BUILTIN_TARGETS: readonly BuiltinTarget[] = [
  "DIRECT",
  "REJECT",
  "REJECT-DROP",
  "PASS",
];

const MAX_POLICY_NAME_CHARS = 128;

export function isBuiltinTarget(name: string): name is BuiltinTarget {
  const upper = name.trim().toUpperCase();
  return (BUILTIN_TARGETS as readonly string[]).includes(upper);
}

export function normalizeBuiltinTarget(name: string): BuiltinTarget | null {
  const upper = name.trim().toUpperCase();
  return (BUILTIN_TARGETS as readonly string[]).includes(upper) ? (upper as BuiltinTarget) : null;
}

/** Stable canonical key for any profile group or policy target reference. */
export function groupTargetRefKey(ref: GroupTargetRef): string {
  switch (ref.kind) {
    case "mainGroup":
      return "main";
    case "policy":
      return `pol:${ref.id}`;
    case "profileDefault":
      return `pd:${ref.profileId}`;
    case "profileGroup":
      return `pg:${ref.profileId}:${ref.group.trim()}`;
  }
}

/**
 * Order rules to match Rust `compile()`: enabled policy rules (grouped by policy priority order),
 * then independent rules, then rules targeting disabled or missing policies. `MATCH`/`FINAL`
 * rules keep their original position relative to the other rules so priority grouping never
 * moves a trailing catch-all ahead of other rules.
 */
export function orderRulesByEffectivePriority(
  rules: readonly Rule[],
  policies: readonly Policy[]
): Rule[] {
  const enabledPolicyIds = new Set(policies.filter((p) => p.enabled).map((p) => p.id));
  const byPolicy = new Map<string, Rule[]>();
  const independent: Rule[] = [];
  const orphanPolicy: Rule[] = [];
  const matchRules: Array<{ rule: Rule; nonMatchBefore: number }> = [];
  let nonMatchCount = 0;

  for (const rule of rules) {
    if (isMatchCondition(rule.condition)) {
      matchRules.push({ rule, nonMatchBefore: nonMatchCount });
      continue;
    }
    nonMatchCount += 1;
    if (rule.target.kind !== "policy") {
      independent.push(rule);
      continue;
    }
    if (!enabledPolicyIds.has(rule.target.id)) {
      orphanPolicy.push(rule);
      continue;
    }
    const list = byPolicy.get(rule.target.id) ?? [];
    list.push(rule);
    byPolicy.set(rule.target.id, list);
  }

  const ordered: Rule[] = [];
  for (const policy of policies) {
    if (!policy.enabled) continue;
    const list = byPolicy.get(policy.id);
    if (list) ordered.push(...list);
  }
  ordered.push(...independent, ...orphanPolicy);
  if (matchRules.length === 0) return ordered;
  const merged: Rule[] = [];
  let matchIndex = 0;
  for (let nonMatchIndex = 0; nonMatchIndex <= ordered.length; nonMatchIndex += 1) {
    while (
      matchIndex < matchRules.length &&
      matchRules[matchIndex].nonMatchBefore <= nonMatchIndex
    ) {
      merged.push(matchRules[matchIndex].rule);
      matchIndex += 1;
    }
    if (nonMatchIndex < ordered.length) merged.push(ordered[nonMatchIndex]);
  }
  return merged;
}

/** Canonical key for matching a rule condition + modifiers pair (mirrors Rust compiler). */
export function normalizeRuleBindingKey(
  condition: string,
  modifiers: readonly string[] = []
): string {
  const trimmed = condition.trim();
  const commaIdx = trimmed.indexOf(",");
  const normalizedCondition =
    commaIdx >= 0
      ? `${trimmed.slice(0, commaIdx).trim().toUpperCase()},${trimmed.slice(commaIdx + 1).trim()}`
      : trimmed.toUpperCase();
  const normMods = modifiers.map((m) => m.trim().toLowerCase()).filter(Boolean);
  return `${normalizedCondition}\x1f${normMods.join(",")}`;
}

export interface PolicyPriorityOwner {
  policyId: string;
  policyName: string;
  /** 1-based rank in `overrides.policies`. */
  rank: number;
}

export interface LocalShadowingResult {
  shadowedByPolicyId: Map<string, ShadowedBinding[]>;
  groupOwnerByTarget: Map<string, PolicyPriorityOwner>;
  ruleOwnerByKey: Map<string, PolicyPriorityOwner>;
  customRuleOwnerByKey: Map<string, PolicyPriorityOwner>;
  fullyShadowedIds: Set<string>;
}

type PreviewRegexResult =
  | { status: "ok"; regex: RegExp | null }
  | { status: "unpreviewable" }
  | { status: "invalid"; reason: string };

// RE2 features that JS either misparses (e.g. `\p{...}` without the `u` flag) or does not
// support the same way; defer these to the authoritative Rust compiler instead of guessing.
const UNPREVIEWABLE_RE2_PATTERN = /\\[pP]\{|\\[1-9]|\(\?[=!<]/;

/** Compile a Rust/RE2 regex for local preview, translating leading inline flags like `(?i)`. */
function compilePreviewRegex(raw: string): PreviewRegexResult {
  if (!raw) return { status: "ok", regex: null };
  if (UNPREVIEWABLE_RE2_PATTERN.test(raw)) return { status: "unpreviewable" };
  let body = raw;
  let flags = "";
  const leadingFlag = body.match(/^\(\?([ims]+)\)/);
  if (leadingFlag) {
    flags = leadingFlag[1];
    body = body.slice(leadingFlag[0].length);
  }
  try {
    return { status: "ok", regex: new RegExp(body, flags) };
  } catch (err) {
    // Mid-pattern RE2 inline flags (e.g. `(?i:...)`, `(?-i)`, `(?U)`) are valid in Rust/Mihomo
    // even though JS RegExp rejects them; defer authoritative check to the backend compiler.
    if (/\(\?[imsU-]+(?::|\))/.test(raw)) {
      return { status: "unpreviewable" };
    }
    return { status: "invalid", reason: String(err) };
  }
}

function hasValidPolicyPlacement(
  policy: Policy,
  validPolicyIds: ReadonlySet<string>,
  topology: PolicyTopology | null | undefined,
  topoGroupSet: ReadonlySet<string>
): boolean {
  return (policy.placements ?? []).some((pl) => {
    if (pl.parent.kind === "policy") {
      return pl.parent.id !== policy.id && validPolicyIds.has(pl.parent.id);
    }
    if (!topology) return true;
    const resolved = resolveProfileGroupName(pl.parent, topology);
    return Boolean(resolved && topoGroupSet.has(resolved));
  });
}

const MAX_U32 = 0xffff_ffff;

const profileRuleKeysByTopology = new WeakMap<PolicyTopology, Set<string>>();

function profileRuleBindingKeys(topology: PolicyTopology): Set<string> {
  const cached = profileRuleKeysByTopology.get(topology);
  if (cached) return cached;
  const keys = new Set<string>();
  for (const entries of Object.values(topology.profileRulesByTarget)) {
    for (const entry of entries) {
      keys.add(normalizeRuleBindingKey(entry.condition, entry.modifiers));
    }
  }
  profileRuleKeysByTopology.set(topology, keys);
  return keys;
}

/**
 * Pure mirror of the Rust priority-order shadowing analysis (top-most enabled policy wins).
 */
export function computePolicyShadowing(
  overrides: OverrideFileV2,
  topology: PolicyTopology | null | undefined
): LocalShadowingResult {
  const shadowedByPolicyId = new Map<string, ShadowedBinding[]>();
  const groupOwnerByTarget = new Map<string, PolicyPriorityOwner>();
  const ruleOwnerByKey = new Map<string, PolicyPriorityOwner>();
  const customRuleOwnerByKey = new Map<string, PolicyPriorityOwner>();
  const topoGroupSet = new Set(topology?.groupNames ?? []);
  const topoStaticNodeSet = new Set(topology?.staticNodes ?? []);
  const availableProfileRuleKeys = topology ? profileRuleBindingKeys(topology) : new Set<string>();

  const pushShadowed = (policyId: string, binding: ShadowedBinding) => {
    const list = shadowedByPolicyId.get(policyId) ?? [];
    list.push(binding);
    shadowedByPolicyId.set(policyId, list);
  };

  const validEnabledIds = new Set<string>();
  const seenNames = new Set<string>();
  for (const p of overrides.policies) {
    if (!p.enabled) continue;
    const name = p.name.trim();
    if (
      !name ||
      [...name].length > MAX_POLICY_NAME_CHARS ||
      /[,\r\n]/.test(name) ||
      isBuiltinTarget(name) ||
      seenNames.has(name) ||
      topoGroupSet.has(name) ||
      topoStaticNodeSet.has(name)
    ) {
      continue;
    }
    seenNames.add(name);
    validEnabledIds.add(p.id);
  }

  const rulesByPolicyId = new Map<string, Rule[]>();
  const independentRules: Rule[] = [];
  for (const rule of overrides.rules) {
    if (!rule.enabled) continue;
    if (rule.target.kind === "policy") {
      if (validEnabledIds.has(rule.target.id)) {
        const list = rulesByPolicyId.get(rule.target.id);
        if (list) list.push(rule);
        else rulesByPolicyId.set(rule.target.id, [rule]);
      }
    } else {
      independentRules.push(rule);
    }
  }

  const effectiveGroupsCount = new Map<string, number>();
  const effectiveMatchedCount = new Map<string, number>();
  const effectiveCustomCount = new Map<string, number>();
  const totalCustomCount = new Map<string, number>();
  const referencedByPolicies = new Set<string>();
  const activeMatchedBindings = new Map<
    string,
    Array<{ key: string; cond: string; inTopology: boolean }>
  >();
  const activeMergedTargets = new Map<string, string[]>();

  for (let idx = 0; idx < overrides.policies.length; idx++) {
    const p = overrides.policies[idx];
    if (!validEnabledIds.has(p.id)) continue;
    const rank = idx + 1;
    const policyName = p.name.trim() || p.id;

    if (p.egress.kind === "manual") {
      for (const n of p.egress.nodes) {
        if (n.kind === "policy" && n.id !== p.id && validEnabledIds.has(n.id)) {
          referencedByPolicies.add(n.id);
        }
      }
    }

    // Single-rule bindings within this policy are evaluated before group merges of the same policy
    // so both levels strictly follow top-to-bottom First-Match-Wins order.
    const seenMatched = new Set<string>();
    for (const binding of p.matchedRules ?? []) {
      const cond = binding.condition.trim();
      if (!cond || cond.startsWith("#") || isSubRuleCondition(cond)) continue;
      const key = normalizeRuleBindingKey(cond, binding.modifiers);
      if (seenMatched.has(key)) continue;
      seenMatched.add(key);
      const existing = ruleOwnerByKey.get(key);
      if (existing && existing.policyId !== p.id) {
        pushShadowed(p.id, {
          kind: "matchedRule",
          label: cond,
          shadowedByPolicyId: existing.policyId,
          shadowedByPolicyName: existing.policyName,
        });
      } else if (!existing) {
        ruleOwnerByKey.set(key, { policyId: p.id, policyName, rank });
        const inTopology = !topology || availableProfileRuleKeys.has(key);
        if (inTopology) {
          effectiveMatchedCount.set(p.id, (effectiveMatchedCount.get(p.id) ?? 0) + 1);
        }
        const list = activeMatchedBindings.get(p.id) ?? [];
        list.push({ key, cond, inTopology });
        activeMatchedBindings.set(p.id, list);
      }
    }

    const seenGroups = new Set<string>();
    for (const ref of p.mergedGroups ?? []) {
      const target = resolveProfileGroupName(ref, topology);
      if (!target || (topology && !topoGroupSet.has(target))) continue;
      if (seenGroups.has(target)) continue;
      seenGroups.add(target);
      const existing = groupOwnerByTarget.get(target);
      if (existing && existing.policyId !== p.id) {
        pushShadowed(p.id, {
          kind: "mergedGroup",
          label: target,
          shadowedByPolicyId: existing.policyId,
          shadowedByPolicyName: existing.policyName,
        });
      } else if (!existing) {
        groupOwnerByTarget.set(target, { policyId: p.id, policyName, rank });
        effectiveGroupsCount.set(p.id, (effectiveGroupsCount.get(p.id) ?? 0) + 1);
        const list = activeMergedTargets.get(p.id) ?? [];
        list.push(target);
        activeMergedTargets.set(p.id, list);
        // Claim every rule in this profile group so lower-priority matchedRules are shadowed.
        const groupEntries = topology?.profileRulesByTarget[target];
        if (groupEntries) {
          for (const entry of groupEntries) {
            const key = normalizeRuleBindingKey(entry.condition, entry.modifiers);
            if (!ruleOwnerByKey.has(key)) {
              ruleOwnerByKey.set(key, { policyId: p.id, policyName, rank });
            }
          }
        }
      }
    }

    for (const rule of rulesByPolicyId.get(p.id) ?? []) {
      const cond = rule.condition.trim();
      if (!cond || cond.startsWith("#") || isSubRuleCondition(cond)) continue;
      totalCustomCount.set(p.id, (totalCustomCount.get(p.id) ?? 0) + 1);
      const key = normalizeRuleBindingKey(cond, rule.modifiers);
      const existing = customRuleOwnerByKey.get(key);
      if (existing && existing.policyId !== p.id) {
        pushShadowed(p.id, {
          kind: "customRule",
          label: cond,
          shadowedByPolicyId: existing.policyId,
          shadowedByPolicyName: existing.policyName,
        });
      } else if (!existing) {
        customRuleOwnerByKey.set(key, { policyId: p.id, policyName, rank });
        effectiveCustomCount.set(p.id, (effectiveCustomCount.get(p.id) ?? 0) + 1);
      }
    }
  }

  for (const rule of independentRules) {
    const cond = rule.condition.trim();
    if (!cond || cond.startsWith("#") || isSubRuleCondition(cond)) continue;
    const key = normalizeRuleBindingKey(cond, rule.modifiers);
    if (!customRuleOwnerByKey.has(key)) {
      customRuleOwnerByKey.set(key, {
        policyId: "",
        policyName: describeTargetLabel(rule.target, topology, overrides.policies),
        rank: 0,
      });
    }
  }

  // Cross-layer shadowing: custom rules precede rewritten profile rules.
  for (const [policyId, bindings] of activeMatchedBindings.entries()) {
    for (const { key, cond, inTopology } of bindings) {
      const customWinner = customRuleOwnerByKey.get(key);
      if (customWinner && customWinner.policyId !== policyId) {
        pushShadowed(policyId, {
          kind: "matchedRule",
          label: cond,
          shadowedByPolicyId: customWinner.policyId,
          shadowedByPolicyName: customWinner.policyName,
        });
        if (inTopology) {
          effectiveMatchedCount.set(
            policyId,
            Math.max(0, (effectiveMatchedCount.get(policyId) ?? 0) - 1)
          );
        }
      }
    }
  }

  for (const [policyId, targets] of activeMergedTargets.entries()) {
    for (const target of targets) {
      const entries = topology?.profileRulesByTarget[target];
      if (!entries || entries.length === 0) continue;
      let firstWinner: PolicyPriorityOwner | null = null;
      const allShadowed = entries.every((entry) => {
        const key = normalizeRuleBindingKey(entry.condition, entry.modifiers);
        const winner = customRuleOwnerByKey.get(key);
        if (winner && winner.policyId !== policyId) {
          if (!firstWinner) firstWinner = winner;
          return true;
        }
        return false;
      });
      if (allShadowed && firstWinner) {
        const winner: PolicyPriorityOwner = firstWinner;
        pushShadowed(policyId, {
          kind: "mergedGroup",
          label: target,
          shadowedByPolicyId: winner.policyId,
          shadowedByPolicyName: winner.policyName,
        });
        effectiveGroupsCount.set(
          policyId,
          Math.max(0, (effectiveGroupsCount.get(policyId) ?? 0) - 1)
        );
      }
    }
  }

  const fullyShadowedIds = new Set<string>();
  for (const p of overrides.policies) {
    if (!validEnabledIds.has(p.id)) continue;
    const configured =
      (totalCustomCount.get(p.id) ?? 0) +
      (p.matchedRules?.length ?? 0) +
      (p.mergedGroups?.length ?? 0);
    const effective =
      (effectiveCustomCount.get(p.id) ?? 0) +
      (effectiveMatchedCount.get(p.id) ?? 0) +
      (effectiveGroupsCount.get(p.id) ?? 0);
    const hasPlacementOrRef =
      hasValidPolicyPlacement(p, validEnabledIds, topology, topoGroupSet) ||
      referencedByPolicies.has(p.id);
    if (
      configured > 0 &&
      effective === 0 &&
      (shadowedByPolicyId.get(p.id)?.length ?? 0) > 0 &&
      !hasPlacementOrRef
    ) {
      fullyShadowedIds.add(p.id);
    }
  }

  return {
    shadowedByPolicyId,
    groupOwnerByTarget,
    ruleOwnerByKey,
    customRuleOwnerByKey,
    fullyShadowedIds,
  };
}

/** Trim tokens, discard empty items, and deduplicate preserving first-seen order. */
export function normalizeTokens(tokens: readonly string[]): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const token of tokens) {
    const trimmed = token.trim();
    if (trimmed && !seen.has(trimmed)) {
      seen.add(trimmed);
      out.push(trimmed);
    }
  }
  return out;
}

function escapeRegexLiteral(input: string): string {
  return input.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/** Case-insensitive substring match against any normalized token (OR semantics). */
export function matchesTokens(name: string, tokens: readonly string[]): boolean {
  if (tokens.length === 0) return false;
  const lower = name.toLowerCase();
  return tokens.some((tok) => lower.includes(tok.toLowerCase()));
}

/**
 * Pure client-side mirror of Rust `filter::evaluate_filter_egress` (token conditions only).
 * Custom regexes (`customFilter` / `customExclude`) are not evaluated on the client.
 */
export function matchesEgress(
  egress: Egress,
  nodeNames: readonly string[],
  policyMap?: ReadonlyMap<string, Policy>,
  excludeInfoNodes = true
): string[] {
  if (egress.kind === "manual") {
    const seen = new Set<string>();
    const out: string[] = [];
    for (const ref of egress.nodes) {
      if (ref.kind === "node") {
        const trimmed = ref.name.trim();
        if (trimmed && !seen.has(trimmed)) {
          seen.add(trimmed);
          out.push(trimmed);
        }
      } else {
        const pol = policyMap?.get(ref.id);
        if (pol && pol.enabled && pol.name.trim() && !seen.has(pol.name.trim())) {
          seen.add(pol.name.trim());
          out.push(pol.name.trim());
        }
      }
    }
    return out;
  }

  const include = normalizeTokens(egress.include);
  const exclude = normalizeTokens(egress.exclude);
  const seen = new Set<string>();
  const out: string[] = [];

  for (const raw of nodeNames) {
    const name = raw.trim();
    if (!name || (excludeInfoNodes && isInfoNode(name)) || seen.has(name)) continue;
    if (include.length > 0 && !matchesTokens(name, include)) continue;
    if (exclude.length > 0 && matchesTokens(name, exclude)) continue;
    seen.add(name);
    out.push(name);
  }
  return out;
}

function tokenAlternationRegex(tokens: readonly string[]): string | null {
  if (tokens.length === 0) return null;
  return `(?i)(?:${tokens.map(escapeRegexLiteral).join("|")})`;
}

/** Generate the exact Mihomo `filter` / `exclude-filter` regex pair matching Rust `core/policy/filter.rs`. */
export function egressToRegex(
  egress: Extract<Egress, { kind: "filter" }>,
  excludeInfoNodes = true
): {
  filter?: string;
  excludeFilter: string;
} {
  const include = normalizeTokens(egress.include);
  const exclude = normalizeTokens(egress.exclude);
  const customFilter = egress.customFilter?.trim() || null;
  const customExclude = egress.customExclude?.trim() || null;

  const includeTok = tokenAlternationRegex(include);
  let filter: string | undefined;
  if (includeTok && customFilter) {
    filter = `(?:${includeTok})|(?:${customFilter})`;
  } else if (includeTok) {
    filter = includeTok;
  } else if (customFilter) {
    filter = customFilter;
  }

  const excludeParts: string[] = excludeInfoNodes ? [`(?:${INFO_NODE_EXCLUDE_FILTER})`] : [];
  const excludeTok = tokenAlternationRegex(exclude);
  if (excludeTok) excludeParts.push(`(?:${excludeTok})`);
  if (customExclude) excludeParts.push(`(?:${customExclude})`);

  return {
    ...(filter ? { filter } : {}),
    excludeFilter: excludeParts.join("|"),
  };
}

/** Mihomo built-in / non-leaf outbound types exposed by `GET /proxies`. */
const NON_LEAF_RUNTIME_PROXY_TYPES = new Set([
  "direct",
  "reject",
  "rejectdrop",
  "pass",
  "passrule",
  "compatible",
  "dns",
  "selector",
  "urltest",
  "fallback",
  "loadbalance",
  "relay",
  "smart",
]);

/** Mihomo built-in proxy names (including `PASS-RULE`) that are never profile nodes. */
const RUNTIME_BUILTIN_PROXY_NAMES = new Set<string>([...BUILTIN_TARGETS, "PASS-RULE"]);

export function isRuntimeBuiltinOrGroupNode(
  name: string,
  node: ProxyNode | undefined,
  groupSet: ReadonlySet<string>
): boolean {
  const trimmed = name.trim();
  if (!trimmed) return true;
  if (groupSet.has(trimmed)) return true;
  if (RUNTIME_BUILTIN_PROXY_NAMES.has(trimmed.toUpperCase())) return true;
  const nodeType = node?.type?.trim().toLowerCase();
  if (nodeType && NON_LEAF_RUNTIME_PROXY_TYPES.has(nodeType)) return true;
  return false;
}

/**
 * Collect previewable leaf node names:
 * - When core is running and runtime `nodes` contains leaf nodes: keep those leaf nodes
 *   (excluding group names, built-in targets including `PASS-RULE`, non-leaf Mihomo types,
 *   and info nodes), preserving `topology.staticNodes` order before runtime-only nodes.
 * - Otherwise (core stopped or runtime has only built-in/group entries) fall back to
 *   `topology.staticNodes`, excluding info nodes.
 */
export function collectRuntimePreviewNodes(
  coreRunning: boolean,
  runtimeNodes: Record<string, ProxyNode>,
  runtimeGroups: readonly ProxyGroup[],
  topology: PolicyTopology | null | undefined,
  excludeInfoNodes = true
): string[] {
  if (coreRunning && Object.keys(runtimeNodes).length > 0) {
    const groupSet = new Set<string>(runtimeGroups.map((g) => g.name.trim()));
    if (topology) {
      for (const name of topology.groupNames) groupSet.add(name.trim());
    }
    const runtimeLeaves = new Set<string>();
    const runtimeLeafOrder: string[] = [];
    for (const [raw, node] of Object.entries(runtimeNodes)) {
      const name = raw.trim();
      if (
        isRuntimeBuiltinOrGroupNode(name, node, groupSet) ||
        (excludeInfoNodes && isInfoNode(name))
      )
        continue;
      if (!runtimeLeaves.has(name)) {
        runtimeLeaves.add(name);
        runtimeLeafOrder.push(name);
      }
    }
    if (runtimeLeafOrder.length > 0) {
      const seen = new Set<string>();
      const ordered: string[] = [];
      for (const raw of topology?.staticNodes ?? []) {
        const name = raw.trim();
        if (!name || !runtimeLeaves.has(name) || seen.has(name)) continue;
        seen.add(name);
        ordered.push(name);
      }
      for (const name of runtimeLeafOrder) {
        if (seen.has(name)) continue;
        seen.add(name);
        ordered.push(name);
      }
      return ordered;
    }
  }

  const seen = new Set<string>();
  const out: string[] = [];
  for (const raw of topology?.staticNodes ?? []) {
    const name = raw.trim();
    if (!name || (excludeInfoNodes && isInfoNode(name)) || seen.has(name)) continue;
    seen.add(name);
    out.push(name);
  }
  return out;
}

export interface InheritedGroupRule {
  condition: string;
  modifiers: string[];
  viaGroup: string;
}

export interface InheritedGroupRules {
  /** Ancestor group names (BFS order) that contain this group and carry profile rules. */
  viaGroups: string[];
  /** Deduplicated profile rules inherited from ancestor groups. */
  rules: InheritedGroupRule[];
}

/** Build reverse member -> parent-groups index once per topology snapshot. */
export function buildParentsByMemberMap(
  topology: PolicyTopology | null | undefined
): Map<string, string[]> {
  const parentsByMember = new Map<string, string[]>();
  if (!topology) return parentsByMember;
  for (const [parent, members] of Object.entries(topology.groupMembers)) {
    const parentName = parent.trim();
    if (!parentName) continue;
    for (const rawMember of members) {
      const member = rawMember.trim();
      if (!member) continue;
      const list = parentsByMember.get(member);
      if (list) list.push(parentName);
      else parentsByMember.set(member, [parentName]);
    }
  }
  return parentsByMember;
}

/**
 * Walk `topology.groupMembers` upward from a nested profile group (e.g. `Auto` inside `Proxy`)
 * to collect rules defined on ancestor groups that route traffic into it.
 */
export function collectInheritedGroupRules(
  groupName: string,
  topology: PolicyTopology | null | undefined,
  prebuiltParentsByMember?: ReadonlyMap<string, readonly string[]>
): InheritedGroupRules {
  const target = groupName.trim();
  if (!target || !topology) return { viaGroups: [], rules: [] };

  const parentsByMember = prebuiltParentsByMember ?? buildParentsByMemberMap(topology);

  const visited = new Set<string>([target]);
  const queue: string[] = [target];
  const viaGroups: string[] = [];
  const seenVia = new Set<string>();
  const rules: InheritedGroupRule[] = [];
  const seenRuleKeys = new Set<string>();

  while (queue.length > 0) {
    const current = queue.shift()!;
    const parents = parentsByMember.get(current) ?? [];
    for (const parent of parents) {
      if (visited.has(parent)) continue;
      visited.add(parent);
      queue.push(parent);

      const entries = topology.profileRulesByTarget[parent] ?? [];
      if (entries.length === 0) continue;
      if (!seenVia.has(parent)) {
        seenVia.add(parent);
        viaGroups.push(parent);
      }
      for (const entry of entries) {
        const key = normalizeRuleBindingKey(entry.condition, entry.modifiers);
        if (seenRuleKeys.has(key)) continue;
        seenRuleKeys.add(key);
        rules.push({
          condition: entry.condition,
          modifiers: entry.modifiers,
          viaGroup: parent,
        });
      }
    }
  }

  return { viaGroups, rules };
}

export function resolveProfileGroupName(
  ref: ProfileGroupRef | null | undefined,
  topology: PolicyTopology | null | undefined
): string {
  if (!ref || !topology) return "";
  switch (ref.kind) {
    case "mainGroup":
      return topology.mainGroup;
    case "profileDefault": {
      const source = topology.sources.find((s) => s.profileId === ref.profileId);
      if (!source) return "";
      return source.exitGroup ?? topology.mainGroup;
    }
    case "profileGroup": {
      const source = topology.sources.find((s) => s.profileId === ref.profileId);
      if (!source || source.mode !== "full") return "";
      const want = ref.group.trim();
      return source.groups.find((g) => g.original === want)?.resolved ?? "";
    }
  }
}

export function resolveGroupTargetName(
  ref: GroupTargetRef | null | undefined,
  topology: PolicyTopology | null | undefined,
  policies: readonly Policy[] = []
): string {
  if (!ref) return "";
  if (ref.kind === "policy") {
    const policy = policies.find((p) => p.id === ref.id);
    return policy ? policy.name.trim() : "";
  }
  return resolveProfileGroupName(ref, topology);
}

export function resolveTargetRefName(
  target: TargetRef | null | undefined,
  topology: PolicyTopology | null | undefined,
  policies: readonly Policy[] = []
): string {
  if (!target) return "";
  if (target.kind === "builtin") return target.name;
  return resolveGroupTargetName(target, topology, policies);
}

export function resolveCompiledTargetName(
  target: TargetRef | null | undefined,
  topology: PolicyTopology | null | undefined,
  policies: readonly Policy[] = []
): string {
  if (!target) return "";
  if (target.kind === "policy") {
    const policy = policies.find((p) => p.id === target.id && p.enabled);
    return policy ? policy.name.trim() : "";
  }
  return resolveTargetRefName(target, topology, policies);
}

/**
 * Reverse-lookup a runtime `conn.chains` array into a legal v2 `TargetRef`.
 * Order: enabled/draft policies -> profileGroup -> profileDefault -> mainGroup -> builtin -> fallback mainGroup.
 */
export function reverseLookupChainTarget(
  chains: readonly string[],
  topology: PolicyTopology | null | undefined,
  policies: readonly Policy[] = []
): TargetRef {
  for (let i = chains.length - 1; i >= 0; i -= 1) {
    const raw = chains[i]?.trim();
    if (!raw) continue;

    const pol = policies.find((p) => p.enabled && p.name.trim() === raw);
    if (pol) return { kind: "policy", id: pol.id };

    if (topology) {
      if (raw === topology.mainGroup) {
        return { kind: "mainGroup" };
      }
      for (const source of topology.sources) {
        if (source.mode === "full") {
          const groupHit = source.groups.find((g) => g.resolved === raw || g.original === raw);
          if (groupHit) {
            return {
              kind: "profileGroup",
              profileId: source.profileId,
              group: groupHit.original,
            };
          }
        }
        if (source.exitGroup === raw) {
          return { kind: "profileDefault", profileId: source.profileId };
        }
      }
    }

    const builtin = normalizeBuiltinTarget(raw);
    if (builtin) return { kind: "builtin", name: builtin };
  }

  return { kind: "mainGroup" };
}

export function validateOptionalHttpUrl(raw: string | null | undefined): boolean {
  const trimmed = raw?.trim();
  if (!trimmed) return true;
  try {
    const parsed = new URL(trimmed);
    return (
      (parsed.protocol === "http:" || parsed.protocol === "https:") && Boolean(parsed.hostname)
    );
  } catch {
    return false;
  }
}

export function isMatchCondition(condition: string): boolean {
  const first = condition.trim().split(",")[0]?.trim().toUpperCase() ?? "";
  return first === "MATCH" || first === "FINAL";
}

export function schedulerSummaryLabel(scheduler: Scheduler): string {
  switch (scheduler.kind) {
    case "select":
      return i18n.t("policies.scheduler.select");
    case "url-test":
      return i18n.t("policies.scheduler.urlTest");
    case "fallback":
      return i18n.t("policies.scheduler.fallback");
    case "load-balance":
      return i18n.t("policies.scheduler.loadBalance");
  }
}

const POLICY_ID_PATTERN = /^pol-[A-Za-z0-9_-]{8,64}$/;
const RULE_ID_PATTERN = /^rule-[A-Za-z0-9_-]{8,64}$/;

function isSubRuleCondition(condition: string): boolean {
  const first = condition.split(",")[0]?.trim().toUpperCase() ?? "";
  if (first === "SUB-RULE") return true;
  if (first === "AND" || first === "OR" || first === "NOT") {
    const compact = condition.replace(/\s+/g, "").toUpperCase();
    return compact.includes("(SUB-RULE,") || compact.includes(",SUB-RULE,");
  }
  return false;
}

function validateEntityIds(draft: OverrideFileV2, diags: LocalizedDiagnostic[]): void {
  const validate = (
    kind: "policy" | "rule",
    pattern: RegExp,
    entities: ReadonlyArray<{ id: string }>
  ) => {
    const seen = new Set<string>();
    for (const entity of entities) {
      const owner = { kind, id: entity.id };
      if (!pattern.test(entity.id)) {
        diags.push({
          code: "entity-id-invalid",
          severity: "error",
          owner,
          field: "id",
          params: { id: entity.id },
          message: i18n.t("policies.validation.entityIdInvalid", { id: entity.id }),
        });
      }
      if (seen.has(entity.id)) {
        diags.push({
          code: "entity-id-duplicate",
          severity: "error",
          owner,
          field: "id",
          params: { id: entity.id },
          message: i18n.t("policies.validation.entityIdDuplicate", { id: entity.id }),
        });
      } else {
        seen.add(entity.id);
      }
    }
  };
  validate("policy", POLICY_ID_PATTERN, draft.policies);
  validate("rule", RULE_ID_PATTERN, draft.rules);
}

function matchesFilterStaticNodes(
  egress: Extract<Egress, { kind: "filter" }>,
  staticNodes: readonly string[],
  customFilterRe: RegExp | null,
  customExcludeRe: RegExp | null,
  excludeInfoNodes: boolean
): boolean {
  const include = normalizeTokens(egress.include);
  const exclude = normalizeTokens(egress.exclude);
  const hasIncludeCriteria = include.length > 0 || Boolean(egress.customFilter?.trim());
  return staticNodes.some((raw) => {
    const name = raw.trim();
    if (!name || (excludeInfoNodes && isInfoNode(name))) return false;
    const included =
      !hasIncludeCriteria || matchesTokens(name, include) || Boolean(customFilterRe?.test(name));
    if (!included) return false;
    const excluded = matchesTokens(name, exclude) || Boolean(customExcludeRe?.test(name));
    return !excluded;
  });
}

/** Mirror Rust `detect_policy_cycles`: report cycles over composed groups, policy egress
 * members, and placements, attributing each closing edge to the declaring policy. */
function detectLocalPolicyCycles(
  enabledById: ReadonlyMap<string, Policy>,
  topology: PolicyTopology | null | undefined,
  staticNodeSet: ReadonlySet<string>,
  diags: LocalizedDiagnostic[]
): void {
  if (enabledById.size === 0) return;
  const topoGroupSet = new Set(topology?.groupNames ?? []);
  const policyNameById = new Map<string, string>();
  for (const [id, policy] of enabledById) {
    const name = policy.name.trim();
    if (name) policyNameById.set(name, id);
  }

  const adj = new Map<string, string[]>();
  const edgesFrom = (name: string): string[] => {
    const existing = adj.get(name);
    if (existing) return existing;
    const created: string[] = [];
    adj.set(name, created);
    return created;
  };

  for (const [groupName, members] of Object.entries(topology?.groupMembers ?? {})) {
    const edges = edgesFrom(groupName);
    for (const member of members) edges.push(member);
  }

  const compiledProxiesByName = new Map<string, string[]>();
  for (const policy of enabledById.values()) {
    const policyName = policy.name.trim();
    if (!policyName) continue;
    const proxies: string[] = [];
    if (policy.egress.kind === "manual") {
      for (const ref of policy.egress.nodes) {
        if (ref.kind === "node") {
          const trimmed = ref.name.trim();
          if (trimmed && staticNodeSet.has(trimmed)) proxies.push(trimmed);
          continue;
        }
        if (ref.id === policy.id) continue;
        const childName = enabledById.get(ref.id)?.name.trim();
        if (childName) proxies.push(childName);
      }
    }
    compiledProxiesByName.set(policyName, proxies);
    edgesFrom(policyName).push(...proxies);
  }

  for (const policy of enabledById.values()) {
    const policyName = policy.name.trim();
    if (!policyName) continue;
    const seenParents = new Set<string>();
    for (const placement of policy.placements ?? []) {
      let parentName = "";
      if (placement.parent.kind === "policy") {
        if (placement.parent.id === policy.id) continue;
        parentName = enabledById.get(placement.parent.id)?.name.trim() ?? "";
      } else if (topology) {
        const resolved = resolveProfileGroupName(placement.parent, topology);
        if (resolved && topoGroupSet.has(resolved)) parentName = resolved;
      }
      if (!parentName || parentName === policyName || seenParents.has(parentName)) continue;
      seenParents.add(parentName);
      edgesFrom(parentName).push(policyName);
    }
  }

  const color = new Map<string, 0 | 1 | 2>();
  const stack: string[] = [];
  const reported = new Set<string>();

  const visit = (node: string) => {
    color.set(node, 1);
    stack.push(node);
    for (const next of adj.get(node) ?? []) {
      if (!adj.has(next)) continue;
      const state = color.get(next) ?? 0;
      if (state === 0) {
        visit(next);
      } else if (state === 1) {
        const pos = stack.indexOf(next);
        if (pos < 0) continue;
        const cycleNodes = stack.slice(pos);
        if (cycleNodes.length === 1 && cycleNodes[0] === next) continue;
        const isEgressEdge = (compiledProxiesByName.get(node) ?? []).includes(next);
        const preferred = isEgressEdge ? [node, next] : [next, node];
        const ownerName =
          preferred.find((candidate) => policyNameById.has(candidate)) ??
          cycleNodes.find((candidate) => policyNameById.has(candidate));
        if (!ownerName) continue;
        const ownerId = policyNameById.get(ownerName)!;
        const path = [...cycleNodes, next];
        const key = `${ownerId}:${path.join("->")}`;
        if (reported.has(key)) continue;
        reported.add(key);
        const cycle = path.join(" -> ");
        diags.push({
          code: "policy-cycle",
          severity: "error",
          owner: { kind: "policy", id: ownerId },
          field: isEgressEdge ? "egress.nodes" : "placements",
          params: { cycle },
          message: i18n.t("policies.validation.policyCyclePath", { cycle }),
        });
      }
    }
    stack.pop();
    color.set(node, 2);
  };

  for (const node of adj.keys()) {
    if ((color.get(node) ?? 0) === 0) visit(node);
  }
}

/**
 * Pure client-side mirror of compiler validations for instant dirty-state badges.
 * Authoritative validation still happens on `apply_overrides`.
 */
export function validateDraftLocally(
  draft: OverrideFileV2,
  topology: PolicyTopology | null | undefined,
  precomputedShadowing?: LocalShadowingResult,
  excludeInfoNodes = true
): LocalizedDiagnostic[] {
  const diags: LocalizedDiagnostic[] = [];
  const staticNodeSet = new Set(topology?.staticNodes ?? []);
  const topoGroupSet = new Set(topology?.groupNames ?? []);
  const hasProviders = Boolean(topology?.hasProxyProviders);

  const policyById = new Map<string, Policy>();
  const enabledNames = new Set<string>();
  const enabledById = new Map<string, Policy>();
  const disabledIds = new Set<string>();

  validateEntityIds(draft, diags);

  for (const p of draft.policies) {
    policyById.set(p.id, p);
    if (!p.enabled) {
      disabledIds.add(p.id);
      continue;
    }
    const name = p.name.trim();
    if (!name) {
      diags.push({
        code: "policy-name-empty",
        severity: "error",
        owner: { kind: "policy", id: p.id },
        field: "name",
        params: {},
        message: i18n.t("policies.validation.nameEmpty"),
      });
      continue;
    }
    if ([...name].length > MAX_POLICY_NAME_CHARS || /[,\r\n]/.test(name) || isBuiltinTarget(name)) {
      diags.push({
        code: "policy-name-invalid",
        severity: "error",
        owner: { kind: "policy", id: p.id },
        field: "name",
        params: { name },
        message: i18n.t("policies.validation.nameInvalid", { name }),
      });
    } else if (enabledNames.has(name)) {
      diags.push({
        code: "policy-name-duplicate",
        severity: "error",
        owner: { kind: "policy", id: p.id },
        field: "name",
        params: { name },
        message: i18n.t("policies.validation.nameDuplicate", { name }),
      });
    } else if (topoGroupSet.has(name)) {
      enabledNames.add(name);
      diags.push({
        code: "policy-name-collision",
        severity: "error",
        owner: { kind: "policy", id: p.id },
        field: "name",
        params: { name },
        message: i18n.t("policies.validation.nameCollision", { name }),
      });
    } else if (staticNodeSet.has(name)) {
      enabledNames.add(name);
      diags.push({
        code: "policy-name-node-collision",
        severity: "error",
        owner: { kind: "policy", id: p.id },
        field: "name",
        params: { name },
        message: i18n.t("policies.validation.nameNodeCollision", { name }),
      });
    } else {
      enabledNames.add(name);
      enabledById.set(p.id, p);
    }
  }

  const policiesWithDisabledRef = new Set<string>();
  const referencedByPolicies = new Set<string>();
  const shadowing = precomputedShadowing ?? computePolicyShadowing(draft, topology);

  for (const p of enabledById.values()) {
    if (topology) {
      for (const groupRef of p.mergedGroups ?? []) {
        const target = resolveProfileGroupName(groupRef, topology);
        if (!target || !topoGroupSet.has(target)) {
          diags.push({
            code: "alias-target-missing",
            severity: "error",
            owner: { kind: "policy", id: p.id },
            field: "mergedGroups",
            params: {},
            message: i18n.t("policies.validation.aliasTargetMissing"),
          });
        }
      }
    }

    for (const binding of p.matchedRules ?? []) {
      const condition = binding.condition.trim();
      if (!condition || condition.startsWith("#") || isSubRuleCondition(condition)) {
        diags.push({
          code: "rule-condition-invalid",
          severity: "error",
          owner: { kind: "policy", id: p.id },
          field: "matchedRules",
          params: { condition },
          message: i18n.t("policies.validation.ruleConditionInvalid", { condition }),
        });
      }
    }

    if (p.scheduler.kind !== "select") {
      const intervalOk =
        Number.isInteger(p.scheduler.interval) &&
        p.scheduler.interval > 0 &&
        p.scheduler.interval <= MAX_U32;
      const toleranceOk =
        p.scheduler.kind !== "url-test" ||
        (Number.isInteger(p.scheduler.tolerance) &&
          p.scheduler.tolerance >= 0 &&
          p.scheduler.tolerance <= MAX_U32);
      if (!intervalOk || !toleranceOk) {
        diags.push({
          code: "scheduler-params-invalid",
          severity: "error",
          owner: { kind: "policy", id: p.id },
          field: "scheduler",
          params: {},
          message: i18n.t("policies.validation.schedulerInvalid"),
        });
      } else if (!validateOptionalHttpUrl(p.scheduler.url)) {
        diags.push({
          code: "scheduler-params-invalid",
          severity: "error",
          owner: { kind: "policy", id: p.id },
          field: "scheduler",
          params: {},
          message: i18n.t("policies.validation.schedulerUrlInvalid"),
        });
      }
    }

    if (p.egress.kind === "filter") {
      const filterCompiled = compilePreviewRegex(p.egress.customFilter?.trim() || "");
      const excludeCompiled = compilePreviewRegex(p.egress.customExclude?.trim() || "");
      if (filterCompiled.status === "invalid") {
        diags.push({
          code: "custom-regex-invalid",
          severity: "error",
          owner: { kind: "policy", id: p.id },
          field: "egress.customFilter",
          params: { reason: filterCompiled.reason },
          message: i18n.t("policies.validation.customRegexInvalid", {
            reason: filterCompiled.reason,
          }),
        });
      }
      if (excludeCompiled.status === "invalid") {
        diags.push({
          code: "custom-regex-invalid",
          severity: "error",
          owner: { kind: "policy", id: p.id },
          field: "egress.customExclude",
          params: { reason: excludeCompiled.reason },
          message: i18n.t("policies.validation.customRegexInvalid", {
            reason: excludeCompiled.reason,
          }),
        });
      }
      if (
        topology &&
        filterCompiled.status === "ok" &&
        excludeCompiled.status === "ok" &&
        !hasProviders
      ) {
        const matched = matchesFilterStaticNodes(
          p.egress,
          topology.staticNodes,
          filterCompiled.regex,
          excludeCompiled.regex,
          excludeInfoNodes
        );
        if (!matched) {
          diags.push({
            code: "filter-egress-empty",
            severity: "error",
            owner: { kind: "policy", id: p.id },
            field: "egress.include",
            params: {},
            message: i18n.t("policies.validation.filterEmpty"),
          });
        }
      }
    } else {
      let validCount = 0;
      for (const nodeRef of p.egress.nodes) {
        if (nodeRef.kind === "node") {
          const trimmed = nodeRef.name.trim();
          if (topology && (!trimmed || !staticNodeSet.has(trimmed))) {
            diags.push({
              code: "node-ref-missing",
              severity: "error",
              owner: { kind: "policy", id: p.id },
              field: "egress.nodes",
              params: { name: trimmed },
              message: i18n.t("policies.validation.nodeRefMissing", { name: trimmed }),
            });
          } else {
            validCount += 1;
          }
        } else if (nodeRef.id === p.id) {
          diags.push({
            code: "policy-cycle",
            severity: "error",
            owner: { kind: "policy", id: p.id },
            field: "egress.nodes",
            params: {},
            message: i18n.t("policies.validation.policyCycle"),
          });
        } else if (disabledIds.has(nodeRef.id)) {
          const refName = policyById.get(nodeRef.id)?.name.trim() || nodeRef.id;
          diags.push({
            code: "policy-disabled-referenced",
            severity: "warning",
            owner: { kind: "policy", id: p.id },
            field: "egress.nodes",
            params: { name: refName },
            message: i18n.t("policies.validation.disabledReferenced", { name: refName }),
          });
          policiesWithDisabledRef.add(p.id);
        } else if (enabledById.has(nodeRef.id)) {
          referencedByPolicies.add(nodeRef.id);
          validCount += 1;
        } else {
          diags.push({
            code: "node-ref-missing",
            severity: "error",
            owner: { kind: "policy", id: p.id },
            field: "egress.nodes",
            params: { name: nodeRef.id },
            message: i18n.t("policies.validation.nodeRefMissing", { name: nodeRef.id }),
          });
        }
      }
      if (validCount === 0) {
        diags.push({
          code: "manual-egress-empty",
          severity: "error",
          owner: { kind: "policy", id: p.id },
          field: "egress.nodes",
          params: {},
          message: i18n.t("policies.validation.manualEmpty"),
        });
      }
    }

    for (const pl of p.placements ?? []) {
      const parent = pl.parent;
      if (parent.kind === "policy") {
        if (parent.id === p.id) {
          diags.push({
            code: "placement-parent-self",
            severity: "error",
            owner: { kind: "policy", id: p.id },
            field: "placements",
            params: {},
            message: i18n.t("policies.validation.placementSelf"),
          });
        } else if (disabledIds.has(parent.id)) {
          const refName = policyById.get(parent.id)?.name.trim() || parent.id;
          diags.push({
            code: "policy-disabled-referenced",
            severity: "warning",
            owner: { kind: "policy", id: p.id },
            field: "placements",
            params: { name: refName },
            message: i18n.t("policies.validation.disabledReferenced", { name: refName }),
          });
          policiesWithDisabledRef.add(p.id);
        } else {
          const parentPol = enabledById.get(parent.id);
          if (!parentPol) {
            diags.push({
              code: "placement-parent-missing",
              severity: "error",
              owner: { kind: "policy", id: p.id },
              field: "placements",
              params: {},
              message: i18n.t("policies.validation.placementMissing"),
            });
          } else if (
            parentPol.egress.kind === "manual" &&
            parentPol.egress.nodes.some((n) => n.kind === "policy" && n.id === p.id)
          ) {
            diags.push({
              code: "placement-duplicate-member",
              severity: "warning",
              owner: { kind: "policy", id: p.id },
              field: "placements",
              params: { parent: parentPol.name },
              message: i18n.t("policies.validation.placementDuplicate", {
                parent: parentPol.name,
              }),
            });
          }
        }
      } else if (topology) {
        const resolved = resolveProfileGroupName(parent, topology);
        if (!resolved || !topoGroupSet.has(resolved)) {
          diags.push({
            code: "placement-parent-missing",
            severity: "error",
            owner: { kind: "policy", id: p.id },
            field: "placements",
            params: {},
            message: i18n.t("policies.validation.placementMissing"),
          });
        }
      }
    }
  }

  detectLocalPolicyCycles(enabledById, topology, staticNodeSet, diags);

  const enabledRules = orderRulesByEffectivePriority(
    draft.rules.filter((r) => r.enabled),
    draft.policies.filter((p) => enabledById.has(p.id))
  );
  const lastEnabledRuleId = enabledRules[enabledRules.length - 1]?.id;
  const policiesWithRules = new Set<string>();

  for (const rule of enabledRules) {
    const condition = rule.condition.trim();
    if (!condition || condition.startsWith("#") || isSubRuleCondition(condition)) {
      diags.push({
        code: "rule-condition-invalid",
        severity: "error",
        owner: { kind: "rule", id: rule.id },
        field: "condition",
        params: { condition },
        message: i18n.t("policies.validation.ruleConditionInvalid", { condition }),
      });
      continue;
    }
    if (isMatchCondition(condition) && rule.id !== lastEnabledRuleId) {
      diags.push({
        code: "rule-match-not-last",
        severity: "warning",
        owner: { kind: "rule", id: rule.id },
        field: "condition",
        params: {},
        message: i18n.t("policies.validation.matchNotLast"),
      });
    }
    if (rule.target.kind === "policy") {
      if (disabledIds.has(rule.target.id)) {
        const refName = policyById.get(rule.target.id)?.name.trim() || rule.target.id;
        diags.push({
          code: "policy-disabled-referenced",
          severity: "warning",
          owner: { kind: "rule", id: rule.id },
          field: "target",
          params: { name: refName },
          message: i18n.t("policies.validation.disabledReferenced", { name: refName }),
        });
      } else if (enabledById.has(rule.target.id)) {
        policiesWithRules.add(rule.target.id);
      } else {
        diags.push({
          code: "rule-target-missing",
          severity: "error",
          owner: { kind: "rule", id: rule.id },
          field: "target",
          params: {},
          message: i18n.t("policies.validation.ruleTargetMissing"),
        });
      }
    } else if (topology && rule.target.kind !== "builtin") {
      const resolved = resolveProfileGroupName(rule.target, topology);
      if (!resolved) {
        diags.push({
          code: "rule-target-missing",
          severity: "error",
          owner: { kind: "rule", id: rule.id },
          field: "target",
          params: {},
          message: i18n.t("policies.validation.ruleTargetMissing"),
        });
      }
    }
  }

  const enabledIdSet = new Set(enabledById.keys());
  for (const p of enabledById.values()) {
    const hasIncoming =
      policiesWithRules.has(p.id) ||
      (p.mergedGroups?.length ?? 0) > 0 ||
      (p.matchedRules?.length ?? 0) > 0 ||
      hasValidPolicyPlacement(p, enabledIdSet, topology, topoGroupSet) ||
      referencedByPolicies.has(p.id);
    if (
      !hasIncoming &&
      !policiesWithDisabledRef.has(p.id) &&
      !shadowing.fullyShadowedIds.has(p.id)
    ) {
      diags.push({
        code: "policy-unused",
        severity: "warning",
        owner: { kind: "policy", id: p.id },
        field: null,
        params: {},
        message: i18n.t("policies.validation.unused"),
      });
    }
  }

  return diags;
}

export function describeTargetLabel(
  target: TargetRef,
  topology: PolicyTopology | null | undefined,
  policies: readonly Policy[] = []
): string {
  if (target.kind === "policy") {
    const p = policies.find((item) => item.id === target.id);
    return p?.name || target.id;
  }
  if (target.kind === "builtin") return target.name;
  const resolved = resolveProfileGroupName(target, topology);
  if (resolved) return resolved;
  if (target.kind === "mainGroup") return topology?.mainGroup || "PROXY";
  if (target.kind === "profileDefault") {
    return (
      topology?.sources.find((s) => s.profileId === target.profileId)?.label ?? target.profileId
    );
  }
  return target.group;
}
