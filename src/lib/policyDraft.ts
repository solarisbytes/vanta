import { groupTargetRefKey, normalizeRuleBindingKey, normalizeTokens } from "@/lib/policyModel";
import type {
  Egress,
  OverrideFileV2,
  Placement,
  Policy,
  Rule,
  Scheduler,
  ProfileGroupRef,
  ProfileRuleBinding,
} from "@/types/vanta";

export const EMPTY_OVERRIDES_V2: OverrideFileV2 = {
  version: 2,
  policies: [],
  rules: [],
};

function randomSuffix(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID().replace(/-/g, "").slice(0, 12);
  }
  return `${Date.now().toString(36)}${Math.random().toString(36).slice(2, 8)}`.slice(0, 12);
}

export function createPolicyId(): string {
  return `pol-${randomSuffix()}`;
}

export function createRuleId(): string {
  return `rule-${randomSuffix()}`;
}

function normalizeEgress(egress: Egress): Egress {
  if (egress.kind === "filter") {
    const customFilter = egress.customFilter?.trim() || undefined;
    const customExclude = egress.customExclude?.trim() || undefined;
    return {
      kind: "filter",
      include: normalizeTokens(egress.include),
      exclude: normalizeTokens(egress.exclude),
      ...(customFilter ? { customFilter } : {}),
      ...(customExclude ? { customExclude } : {}),
    };
  }
  const seen = new Set<string>();
  const nodes = egress.nodes.filter((ref) => {
    const key = ref.kind === "node" ? `n:${ref.name.trim()}` : `p:${ref.id}`;
    if (ref.kind === "node" && !ref.name.trim()) return false;
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
  return {
    kind: "manual",
    nodes: nodes.map((ref) =>
      ref.kind === "node" ? { kind: "node", name: ref.name.trim() } : ref
    ),
  };
}

function normalizeScheduler(scheduler: Scheduler): Scheduler {
  if (scheduler.kind === "select") return { kind: "select" };
  const url = scheduler.url?.trim() || undefined;
  if (scheduler.kind === "url-test") {
    return {
      kind: "url-test",
      interval: scheduler.interval,
      tolerance: scheduler.tolerance,
      ...(url ? { url } : {}),
    };
  }
  return {
    kind: scheduler.kind,
    interval: scheduler.interval,
    ...(url ? { url } : {}),
  };
}

function dedupeMergedGroups(groups: readonly ProfileGroupRef[]): ProfileGroupRef[] {
  const seen = new Set<string>();
  const out: ProfileGroupRef[] = [];
  for (const ref of groups) {
    const key = groupTargetRefKey(ref);
    if (seen.has(key)) continue;
    seen.add(key);
    if (ref.kind === "profileGroup") {
      out.push({ kind: "profileGroup", profileId: ref.profileId, group: ref.group.trim() });
    } else {
      out.push(ref);
    }
  }
  return out;
}

function dedupeMatchedRules(bindings: readonly ProfileRuleBinding[]): ProfileRuleBinding[] {
  const seen = new Set<string>();
  const out: ProfileRuleBinding[] = [];
  for (const binding of bindings) {
    const condition = binding.condition.trim();
    if (!condition) continue;
    const modifiers = (binding.modifiers ?? []).map((m) => m.trim()).filter(Boolean);
    const key = normalizeRuleBindingKey(condition, modifiers);
    if (seen.has(key)) continue;
    seen.add(key);
    out.push({ condition, modifiers });
  }
  return out;
}

function dedupePlacements(placements: readonly Placement[]): Placement[] {
  const seen = new Set<string>();
  const out: Placement[] = [];
  for (const pl of placements) {
    const key = groupTargetRefKey(pl.parent);
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(pl);
  }
  return out;
}

type LegacyPolicyWire = Policy & {
  alias?: ProfileGroupRef | null;
  placement?: Placement | null;
};

function coalesceArray<T>(items: unknown, legacySingle: T | null | undefined): T[] {
  if (Array.isArray(items) && items.length > 0) return items as T[];
  return legacySingle ? [legacySingle] : [];
}

function normalizePolicy(policy: LegacyPolicyWire): Policy {
  const mergedGroups = dedupeMergedGroups(coalesceArray(policy.mergedGroups, policy.alias));
  const rawMatched = Array.isArray(policy.matchedRules) ? policy.matchedRules : [];
  const matchedRules = dedupeMatchedRules(rawMatched);
  const placements = dedupePlacements(coalesceArray(policy.placements, policy.placement));
  return {
    id: policy.id,
    name: policy.name,
    enabled: Boolean(policy.enabled),
    egress: normalizeEgress(policy.egress),
    scheduler: normalizeScheduler(policy.scheduler),
    mergedGroups,
    matchedRules,
    placements,
  };
}

function normalizeRule(rule: Rule): Rule {
  const note = rule.note?.trim() || undefined;
  const modifiers = (rule.modifiers ?? []).map((m) => m.trim()).filter(Boolean);
  return {
    id: rule.id,
    condition: rule.condition,
    target: rule.target,
    modifiers,
    enabled: Boolean(rule.enabled),
    ...(note ? { note } : {}),
  };
}

export function canonicalizeOverrides(overrides: OverrideFileV2): OverrideFileV2 {
  return {
    version: 2,
    policies: overrides.policies.map(normalizePolicy),
    rules: overrides.rules.map(normalizeRule),
  };
}

function stableStringify(value: unknown): string {
  if (value === null || value === undefined) return "null";
  if (typeof value !== "object") return JSON.stringify(value);
  if (Array.isArray(value)) {
    return `[${value.map((item) => stableStringify(item)).join(",")}]`;
  }
  const obj = value as Record<string, unknown>;
  const keys = Object.keys(obj)
    .filter((k) => obj[k] !== undefined)
    .sort();
  return `{${keys.map((k) => `${JSON.stringify(k)}:${stableStringify(obj[k])}`).join(",")}}`;
}

export function draftFingerprint(overrides: OverrideFileV2): string {
  return stableStringify(canonicalizeOverrides(overrides));
}

export function canonicalEqual(a: OverrideFileV2, b: OverrideFileV2): boolean {
  return draftFingerprint(a) === draftFingerprint(b);
}

function ruleSignature(rule: Rule): string {
  return stableStringify({
    condition: rule.condition,
    target: rule.target,
    modifiers: rule.modifiers ?? [],
    enabled: rule.enabled,
    note: rule.note ?? "",
  });
}

/** Number of rules that differ between two drafts (added, removed or edited). */
export function countRuleChanges(a: OverrideFileV2, b: OverrideFileV2): number {
  if (canonicalEqual(a, b)) return 0;
  const signaturesA = new Map(a.rules.map((rule) => [rule.id, ruleSignature(rule)]));
  const signaturesB = new Map(b.rules.map((rule) => [rule.id, ruleSignature(rule)]));
  let count = 0;
  for (const [id, signature] of signaturesB) {
    const previous = signaturesA.get(id);
    if (previous === undefined || previous !== signature) count += 1;
  }
  for (const id of signaturesA.keys()) {
    if (!signaturesB.has(id)) count += 1;
  }
  return count;
}

export interface PolicyReferrers {
  rules: Rule[];
  placementPolicies: Policy[];
  manualPolicies: Policy[];
  wouldBecomeEmptyPolicyIds: string[];
}

/** Collect every rule and policy edge that references `policyId`. */
export function findPolicyReferrers(draft: OverrideFileV2, policyId: string): PolicyReferrers {
  const rules = draft.rules.filter(
    (rule) => rule.target.kind === "policy" && rule.target.id === policyId
  );
  const placementPolicies = draft.policies.filter(
    (policy) =>
      policy.id !== policyId &&
      (policy.placements ?? []).some(
        (pl) => pl.parent.kind === "policy" && pl.parent.id === policyId
      )
  );
  const manualPolicies = draft.policies.filter(
    (policy) =>
      policy.id !== policyId &&
      policy.egress.kind === "manual" &&
      policy.egress.nodes.some((n) => n.kind === "policy" && n.id === policyId)
  );
  const wouldBecomeEmptyPolicyIds = manualPolicies
    .filter((policy) => {
      if (policy.egress.kind !== "manual") return false;
      const remaining = policy.egress.nodes.filter(
        (n) => !(n.kind === "policy" && n.id === policyId)
      );
      return remaining.length === 0;
    })
    .map((policy) => policy.id);

  return { rules, placementPolicies, manualPolicies, wouldBecomeEmptyPolicyIds };
}

export type PolicyDraftCommand =
  | { type: "createPolicy"; policy: Policy }
  | { type: "updatePolicy"; id: string; patch: Partial<Omit<Policy, "id">> }
  | { type: "togglePolicy"; id: string; enabled: boolean }
  | { type: "movePolicy"; id: string; delta: -1 | 1 }
  | { type: "reorderPolicies"; ids: string[] }
  | { type: "deletePolicy"; id: string }
  | { type: "addRule"; rule: Rule; prepend?: boolean }
  | { type: "addRules"; rules: Rule[]; prepend?: boolean }
  | { type: "updateRule"; id: string; patch: Partial<Omit<Rule, "id">> }
  | { type: "toggleRule"; id: string; enabled: boolean }
  | { type: "deleteRule"; id: string }
  | { type: "moveRule"; id: string; delta: -1 | 1 }
  | { type: "reorderRules"; rules: Rule[] };

/** Pure reducer applying a single command to the shared v2 overrides draft. */
export function applyDraftCommand(draft: OverrideFileV2, cmd: PolicyDraftCommand): OverrideFileV2 {
  switch (cmd.type) {
    case "createPolicy":
      return {
        version: 2,
        policies: [normalizePolicy(cmd.policy), ...draft.policies],
        rules: draft.rules,
      };
    case "updatePolicy":
      return {
        version: 2,
        policies: draft.policies.map((p) =>
          p.id === cmd.id ? normalizePolicy({ ...p, ...cmd.patch, id: p.id }) : p
        ),
        rules: draft.rules,
      };
    case "togglePolicy":
      return {
        version: 2,
        policies: draft.policies.map((p) => (p.id === cmd.id ? { ...p, enabled: cmd.enabled } : p)),
        rules: draft.rules,
      };
    case "movePolicy": {
      const idx = draft.policies.findIndex((p) => p.id === cmd.id);
      if (idx < 0) return draft;
      const target = idx + cmd.delta;
      if (target < 0 || target >= draft.policies.length) return draft;
      const next = [...draft.policies];
      const [moved] = next.splice(idx, 1);
      next.splice(target, 0, moved);
      return { version: 2, policies: next, rules: draft.rules };
    }
    case "reorderPolicies": {
      const byId = new Map(draft.policies.map((p) => [p.id, p]));
      const ordered: Policy[] = [];
      for (const id of cmd.ids) {
        const found = byId.get(id);
        if (found) {
          ordered.push(found);
          byId.delete(id);
        }
      }
      for (const leftover of byId.values()) ordered.push(leftover);
      return { version: 2, policies: ordered, rules: draft.rules };
    }
    case "deletePolicy": {
      const policies = draft.policies
        .filter((p) => p.id !== cmd.id)
        .map((p) => {
          let next = p;
          if (
            (p.placements ?? []).some(
              (pl) => pl.parent.kind === "policy" && pl.parent.id === cmd.id
            )
          ) {
            next = {
              ...next,
              placements: (p.placements ?? []).filter(
                (pl) => !(pl.parent.kind === "policy" && pl.parent.id === cmd.id)
              ),
            };
          }
          if (
            next.egress.kind === "manual" &&
            next.egress.nodes.some((n) => n.kind === "policy" && n.id === cmd.id)
          ) {
            next = {
              ...next,
              egress: {
                kind: "manual",
                nodes: next.egress.nodes.filter((n) => !(n.kind === "policy" && n.id === cmd.id)),
              },
            };
          }
          return normalizePolicy(next);
        });
      const rules = draft.rules.filter(
        (rule) => !(rule.target.kind === "policy" && rule.target.id === cmd.id)
      );
      return { version: 2, policies, rules };
    }
    case "addRule": {
      const normalized = normalizeRule(cmd.rule);
      const prepend = cmd.prepend ?? true;
      return {
        version: 2,
        policies: draft.policies,
        rules: prepend ? [normalized, ...draft.rules] : [...draft.rules, normalized],
      };
    }
    case "addRules": {
      if (cmd.rules.length === 0) return draft;
      const normalized = cmd.rules.map(normalizeRule);
      const prepend = cmd.prepend ?? true;
      return {
        version: 2,
        policies: draft.policies,
        rules: prepend ? [...normalized, ...draft.rules] : [...draft.rules, ...normalized],
      };
    }
    case "updateRule":
      return {
        version: 2,
        policies: draft.policies,
        rules: draft.rules.map((rule) =>
          rule.id === cmd.id ? normalizeRule({ ...rule, ...cmd.patch, id: rule.id }) : rule
        ),
      };
    case "toggleRule":
      return {
        version: 2,
        policies: draft.policies,
        rules: draft.rules.map((rule) =>
          rule.id === cmd.id ? { ...rule, enabled: cmd.enabled } : rule
        ),
      };
    case "deleteRule":
      return {
        version: 2,
        policies: draft.policies,
        rules: draft.rules.filter((rule) => rule.id !== cmd.id),
      };
    case "moveRule": {
      const idx = draft.rules.findIndex((rule) => rule.id === cmd.id);
      if (idx < 0) return draft;
      const target = idx + cmd.delta;
      if (target < 0 || target >= draft.rules.length) return draft;
      const next = [...draft.rules];
      const [moved] = next.splice(idx, 1);
      next.splice(target, 0, moved);
      return { version: 2, policies: draft.policies, rules: next };
    }
    case "reorderRules":
      return {
        version: 2,
        policies: draft.policies,
        rules: cmd.rules.map(normalizeRule),
      };
  }
}
