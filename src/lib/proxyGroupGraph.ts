import type { ProxyGroup, ProxyMode, RuleItem } from "@/types/vanta";

export interface ProxyGroupGraph {
  /** Rule-targeted groups in display order. */
  entryNames: string[];

  /** All groups reachable from rule targets (entries + referenced subgroups) in display order. */
  reachableNames: string[];
  /** Direct child policy groups referenced by each group's member list. */
  childNamesByGroup: Record<string, string[]>;
  /** Groups unreachable from any rule target through policy-group membership. */
  orphanNames: string[];
  /** Number of rules that target each entry group directly. */
  ruleCountByGroup: Record<string, number>;
}

export interface EffectiveRoute {
  /** Selected group names followed by the final leaf (the leaf is last). */
  path: string[];
  /** The terminal node actually receiving traffic, or null when nothing is selected. */
  leaf: string | null;
}

/**
 * Resolve the effective route of an entry group by following its `now` field.
 * Follows the `now` chain until a leaf node or a repeated group is reached.
 */
export function resolveEffectiveRoute(
  entryName: string,
  groupsByName: ReadonlyMap<string, ProxyGroup>
): EffectiveRoute | null {
  const entry = groupsByName.get(entryName);
  if (!entry) return null;

  const path: string[] = [entry.name];
  const seen = new Set(path);
  let cursor = entry.now?.trim();

  while (cursor) {
    if (seen.has(cursor)) break;
    path.push(cursor);
    seen.add(cursor);
    const nested = groupsByName.get(cursor);
    if (!nested) break;
    cursor = nested.now?.trim();
  }

  return {
    path,
    leaf: path.length > 1 ? path[path.length - 1] : null,
  };
}

/**
 * Identify the default egress group for the active proxy mode.
 *
 * - `rule`: target of the final enabled `MATCH`/`FINAL` rule (if it names a policy group),
 *   falling back to the first rule entry group, then the first group overall.
 * - `global`: `GLOBAL` (or the first group if `GLOBAL` is absent).
 * - `direct`: `null`.
 */
export function resolveDefaultEntryGroup(
  groups: ProxyGroup[],
  rules: Pick<RuleItem, "type" | "proxy" | "extra">[],
  mode: ProxyMode = "rule"
): string | null {
  if (mode === "direct" || groups.length === 0) return null;
  const byName = new Map(groups.map((group) => [group.name, group]));

  if (mode === "global") {
    if (byName.has("GLOBAL")) return "GLOBAL";
    return groups[0]?.name ?? null;
  }

  for (let i = rules.length - 1; i >= 0; i -= 1) {
    const rule = rules[i];
    if (rule.extra?.disabled) continue;
    const ruleType = rule.type?.trim().toUpperCase();
    if (ruleType !== "MATCH" && ruleType !== "FINAL") continue;
    const target = rule.proxy?.trim();
    if (target && byName.has(target)) return target;
    break;
  }

  for (const rule of rules) {
    if (rule.extra?.disabled) continue;
    const target = rule.proxy?.trim();
    if (target && byName.has(target)) return target;
  }

  return groups[0]?.name ?? null;
}

/**
 * Build the routing hierarchy for the proxies page.
 *
 * Rule mode starts at rule targets and follows policy-group members. Global and
 * direct modes return the flat list because rules are not the active selector
 * there (global uses GLOBAL's member list; direct uses no group at all).
 */
export function buildProxyGroupGraph(
  groups: ProxyGroup[],
  rules: Pick<RuleItem, "proxy">[],
  mode: ProxyMode
): ProxyGroupGraph {
  const byName = new Map(groups.map((group) => [group.name, group]));
  const childMap = new Map<string, string[]>();
  for (const group of groups) {
    const seen = new Set<string>();
    const children: string[] = [];
    for (const rawMember of group.all) {
      const member = rawMember.trim();
      if (!member || member === group.name || seen.has(member) || !byName.has(member)) {
        continue;
      }
      seen.add(member);
      children.push(member);
    }
    childMap.set(group.name, children);
  }
  const childNamesByGroup = Object.fromEntries(childMap);
  const allNames = groups.map((group) => group.name);

  const flat: ProxyGroupGraph = {
    entryNames: allNames,
    reachableNames: allNames,
    childNamesByGroup,
    orphanNames: [],
    ruleCountByGroup: {},
  };
  if (mode !== "rule") return flat;

  const ruleCountByGroup: Record<string, number> = {};
  for (const rule of rules) {
    const target = rule.proxy?.trim();
    if (!target || !byName.has(target)) continue;
    ruleCountByGroup[target] = (ruleCountByGroup[target] ?? 0) + 1;
  }

  const entryNames = allNames.filter((name) => (ruleCountByGroup[name] ?? 0) > 0);
  const reachable = reachableGroupNames(entryNames, childMap);

  return {
    entryNames,
    reachableNames: allNames.filter((name) => reachable.has(name)),
    childNamesByGroup,
    orphanNames: allNames.filter((name) => !reachable.has(name)),
    ruleCountByGroup,
  };
}

/** Collect every group reachable from `starts` through membership edges. */
export function reachableGroupNames(
  starts: Iterable<string>,
  childrenByGroup: ReadonlyMap<string, Iterable<string>>
): Set<string> {
  const reachable = new Set<string>();
  const stack = [...starts];
  while (stack.length > 0) {
    const current = stack.pop()!;
    if (reachable.has(current)) continue;
    reachable.add(current);
    for (const child of childrenByGroup.get(current) ?? []) {
      if (!reachable.has(child)) stack.push(child);
    }
  }
  return reachable;
}
