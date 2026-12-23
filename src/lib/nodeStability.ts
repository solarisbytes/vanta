import type { NodeHealthNode, ProxyGroup } from "@/types/vanta";

export const MIN_RANKED_SAMPLES = 3;
export const MAX_COMPARED_NODES = 4;

export type NodeHealthOverviewMode = "issues" | "leaderboard" | "compare";

export interface RankedNodeHealth {
  node: NodeHealthNode;
  score: number;
  lowConfidence: boolean;
  rank: number;
}

export interface ComparisonWinners {
  score: number | null;
  successRate: number | null;
  p95DelayMs: number | null;
  jitterMs: number | null;
  consecutiveFailures: number | null;
}

export interface NodeComparisonData {
  entries: RankedNodeHealth[];
  winners: ComparisonWinners;
}

const RELIABILITY_MAX_POINTS = 60;
const LATENCY_MAX_POINTS = 25;
const LATENCY_BEST_MS = 100;
const LATENCY_WORST_MS = 1000;
const JITTER_MAX_POINTS = 15;
const JITTER_BEST_MS = 10;
const JITTER_WORST_MS = 200;
const JITTER_SINGLE_SAMPLE_NEUTRAL = 7.5;
const FAILURE_PENALTY_PER_STREAK = 15;
const FAILURE_PENALTY_MAX = 40;

const EMPTY_WINNERS: ComparisonWinners = {
  score: null,
  successRate: null,
  p95DelayMs: null,
  jitterMs: null,
  consecutiveFailures: null,
};

function normalizeConsecutiveFailures(value: number): number {
  if (Number.isNaN(value)) return 0;
  return Math.max(0, value);
}

function normalizePositiveLatency(value: number | null): number {
  if (value === null || !Number.isFinite(value) || value <= 0) {
    return Number.POSITIVE_INFINITY;
  }
  return value;
}

function normalizeNonNegativeJitter(value: number | null): number {
  if (value === null || !Number.isFinite(value) || value < 0) {
    return Number.POSITIVE_INFINITY;
  }
  return value;
}

function normalizeDescendingMetric(value: number): number {
  return Number.isFinite(value) ? value : Number.NEGATIVE_INFINITY;
}

function pickUniqueWinner(
  values: readonly (number | null)[],
  isValid: (value: number) => boolean,
  isBetter: (candidate: number, winner: number) => boolean
): number | null {
  let winner: number | null = null;
  let winnerCount = 0;

  for (const value of values) {
    if (value === null || !Number.isFinite(value) || !isValid(value)) continue;
    if (winner === null || isBetter(value, winner)) {
      winner = value;
      winnerCount = 1;
    } else if (value === winner) {
      winnerCount += 1;
    }
  }

  if (winner === null || winnerCount > 1) return null;
  return winner;
}

function pickMaxWinner(values: readonly number[]): number | null {
  return pickUniqueWinner(
    values,
    () => true,
    (candidate, winner) => candidate > winner
  );
}

function pickMinValidWinner(
  values: readonly (number | null)[],
  isValid: (value: number) => boolean
): number | null {
  return pickUniqueWinner(values, isValid, (candidate, winner) => candidate < winner);
}

function interpolatePoints(value: number, best: number, worst: number, maxPoints: number): number {
  if (value <= best) return maxPoints;
  if (value >= worst) return 0;
  return maxPoints * (1 - (value - best) / (worst - best));
}

function latencyPoints(p95DelayMs: number | null): number {
  if (p95DelayMs === null || !Number.isFinite(p95DelayMs) || p95DelayMs <= 0) return 0;
  return interpolatePoints(p95DelayMs, LATENCY_BEST_MS, LATENCY_WORST_MS, LATENCY_MAX_POINTS);
}

function jitterPoints(node: NodeHealthNode, rate: number): number {
  const jitterMs = node.jitterMs;
  if (jitterMs !== null && Number.isFinite(jitterMs) && jitterMs >= 0) {
    return interpolatePoints(jitterMs, JITTER_BEST_MS, JITTER_WORST_MS, JITTER_MAX_POINTS);
  }
  if (jitterMs === null && node.sampleCount === 1 && rate > 0) {
    return JITTER_SINGLE_SAMPLE_NEUTRAL;
  }
  return 0;
}

function compareDescending(a: number, b: number): number {
  if (a === b) return 0;
  return a > b ? -1 : 1;
}

function compareAscending(a: number, b: number): number {
  if (a === b) return 0;
  return a < b ? -1 : 1;
}

function compareRankedNodes(a: RankedNodeHealth, b: RankedNodeHealth): number {
  if (a.lowConfidence !== b.lowConfidence) return a.lowConfidence ? 1 : -1;

  const aFailing = normalizeConsecutiveFailures(a.node.consecutiveFailures) > 0;
  const bFailing = normalizeConsecutiveFailures(b.node.consecutiveFailures) > 0;
  if (aFailing !== bFailing) return aFailing ? 1 : -1;

  const byScore = compareDescending(a.score, b.score);
  if (byScore !== 0) return byScore;

  const bySuccessRate = compareDescending(
    normalizeDescendingMetric(a.node.successRate),
    normalizeDescendingMetric(b.node.successRate)
  );
  if (bySuccessRate !== 0) return bySuccessRate;

  const byP95 = compareAscending(
    normalizePositiveLatency(a.node.p95DelayMs),
    normalizePositiveLatency(b.node.p95DelayMs)
  );
  if (byP95 !== 0) return byP95;

  const byJitter = compareAscending(
    normalizeNonNegativeJitter(a.node.jitterMs),
    normalizeNonNegativeJitter(b.node.jitterMs)
  );
  if (byJitter !== 0) return byJitter;

  const bySampleCount = compareDescending(
    normalizeDescendingMetric(a.node.sampleCount),
    normalizeDescendingMetric(b.node.sampleCount)
  );
  if (bySampleCount !== 0) return bySampleCount;

  return a.node.node.localeCompare(b.node.node);
}

function isSwitchableGroup(group: ProxyGroup): boolean {
  const normalized = group.type.trim().toLowerCase();
  return normalized === "selector" || normalized === "select";
}

/**
 * Compute a deterministic 0-100 stability score from local health samples.
 */
export function computeStabilityScore(node: NodeHealthNode): number {
  if (
    !Number.isFinite(node.sampleCount) ||
    node.sampleCount <= 0 ||
    !Number.isFinite(node.successRate) ||
    node.successRate <= 0
  ) {
    return 0;
  }

  const rate = Math.max(0, Math.min(1, node.successRate));
  const reliability = rate * RELIABILITY_MAX_POINTS;
  const failurePenalty = Math.min(
    FAILURE_PENALTY_MAX,
    normalizeConsecutiveFailures(node.consecutiveFailures) * FAILURE_PENALTY_PER_STREAK
  );

  const raw =
    reliability + latencyPoints(node.p95DelayMs) + jitterPoints(node, rate) - failurePenalty;
  return Math.max(0, Math.min(100, Math.round(raw)));
}

/**
 * Return true when a node has fewer samples than required for confident ranking.
 */
export function isLowConfidenceNode(node: NodeHealthNode): boolean {
  return !Number.isFinite(node.sampleCount) || node.sampleCount < MIN_RANKED_SAMPLES;
}

/**
 * Filter health nodes to those observed in `groupName`, or return a shallow copy when empty.
 */
export function filterNodesByGroup(
  nodes: readonly NodeHealthNode[],
  groupName: string
): NodeHealthNode[] {
  if (!groupName) {
    return [...nodes];
  }
  return nodes.filter((node) => node.groups.some((entry) => entry.group === groupName));
}

/**
 * List distinct non-empty health group names sorted alphabetically with `"manual"` placed last.
 */
export function listAvailableHealthGroups(nodes: readonly NodeHealthNode[]): string[] {
  const seen = new Set<string>();
  for (const node of nodes) {
    for (const share of node.groups) {
      if (share.group.trim().length > 0) {
        seen.add(share.group);
      }
    }
  }

  return Array.from(seen).sort((a, b) => {
    if (a === "manual" && b !== "manual") return 1;
    if (b === "manual" && a !== "manual") return -1;
    return a.localeCompare(b);
  });
}

/**
 * Rank nodes best-first for the local stability leaderboard and assign 1-based ranks.
 */
export function rankNodesForLeaderboard(nodes: readonly NodeHealthNode[]): RankedNodeHealth[] {
  const ranked: RankedNodeHealth[] = nodes.map((node) => ({
    node,
    score: computeStabilityScore(node),
    lowConfidence: isLowConfidenceNode(node),
    rank: 0,
  }));

  ranked.sort(compareRankedNodes);

  return ranked.map((entry, index) => ({
    ...entry,
    rank: index + 1,
  }));
}

/**
 * Build side-by-side comparison data for up to `MAX_COMPARED_NODES` distinct nodes.
 * Winners are populated only when at least 2 entries are compared and values differ
 * so tied columns are not falsely highlighted.
 */
export function buildNodeComparison(
  selectedNames: readonly string[],
  nodes: readonly NodeHealthNode[]
): NodeComparisonData {
  const ranked = rankNodesForLeaderboard(nodes);
  const rankedByName = new Map<string, RankedNodeHealth>();
  for (const entry of ranked) {
    if (!rankedByName.has(entry.node.node)) {
      rankedByName.set(entry.node.node, entry);
    }
  }

  const seen = new Set<string>();
  const entries: RankedNodeHealth[] = [];
  for (const name of selectedNames) {
    if (entries.length >= MAX_COMPARED_NODES) break;
    if (seen.has(name)) continue;
    const match = rankedByName.get(name);
    if (!match) continue;
    seen.add(name);
    entries.push(match);
  }

  if (entries.length < 2) {
    return {
      entries,
      winners: { ...EMPTY_WINNERS },
    };
  }

  return {
    entries,
    winners: {
      score: pickMaxWinner(entries.map((entry) => entry.score)),
      successRate: pickMaxWinner(entries.map((entry) => entry.node.successRate)),
      p95DelayMs: pickMinValidWinner(
        entries.map((entry) => entry.node.p95DelayMs),
        (value) => value > 0
      ),
      jitterMs: pickMinValidWinner(
        entries.map((entry) => entry.node.jitterMs),
        (value) => value >= 0
      ),
      consecutiveFailures: pickMinValidWinner(
        entries.map((entry) => entry.node.consecutiveFailures),
        (value) => value >= 0
      ),
    },
  };
}

/**
 * Resolve a manual-switchable (`Selector` / `Select`) group containing `nodeName`,
 * preferring `preferredGroupName` when eligible.
 */
export function resolveSwitchableGroupForNode(
  nodeName: string,
  groups: readonly ProxyGroup[],
  preferredGroupName?: string | null
): string | null {
  if (!nodeName) return null;

  if (preferredGroupName) {
    const preferred = groups.find(
      (group) =>
        group.name === preferredGroupName &&
        isSwitchableGroup(group) &&
        group.all.includes(nodeName)
    );
    if (preferred) {
      return preferred.name;
    }
  }

  const fallback = groups.find((group) => isSwitchableGroup(group) && group.all.includes(nodeName));
  return fallback?.name ?? null;
}
