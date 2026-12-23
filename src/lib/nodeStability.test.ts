import { describe, expect, it } from "vitest";
import {
  buildNodeComparison,
  computeStabilityScore,
  filterNodesByGroup,
  isLowConfidenceNode,
  listAvailableHealthGroups,
  MAX_COMPARED_NODES,
  MIN_RANKED_SAMPLES,
  rankNodesForLeaderboard,
  resolveSwitchableGroupForNode,
  type NodeHealthOverviewMode,
} from "./nodeStability";
import type { NodeHealthNode, ProxyGroup } from "@/types/vanta";

function makeNode(node: string, overrides: Partial<NodeHealthNode> = {}): NodeHealthNode {
  return {
    node,
    sampleCount: 10,
    successRate: 1,
    lastDelayMs: 80,
    p95DelayMs: 80,
    jitterMs: 5,
    lastOkAt: 1_700_000_000_000,
    consecutiveFailures: 0,
    groups: [{ group: "Proxy", sampleCount: 10, successRate: 1 }],
    ...overrides,
  };
}

function makeGroup(name: string, type: string, all: string[], now = all[0] ?? ""): ProxyGroup {
  return { name, type, all, now };
}

describe("nodeStability constants and types", () => {
  it("exports expected thresholds and mode union", () => {
    expect(MIN_RANKED_SAMPLES).toBe(3);
    expect(MAX_COMPARED_NODES).toBe(4);
    const modes: NodeHealthOverviewMode[] = ["issues", "leaderboard", "compare"];
    expect(modes).toHaveLength(3);
  });
});

describe("computeStabilityScore", () => {
  it("returns 0 for zero samples or zero success rate", () => {
    expect(computeStabilityScore(makeNode("empty", { sampleCount: 0 }))).toBe(0);
    expect(computeStabilityScore(makeNode("negative-samples", { sampleCount: -5 }))).toBe(0);
    expect(computeStabilityScore(makeNode("zero-rate", { successRate: 0 }))).toBe(0);
    expect(computeStabilityScore(makeNode("negative-rate", { successRate: -0.2 }))).toBe(0);
  });

  it("scores an ideal node at 100", () => {
    const ideal = makeNode("HK-01", {
      sampleCount: 20,
      successRate: 1,
      p95DelayMs: 80,
      jitterMs: 5,
      consecutiveFailures: 0,
    });
    expect(computeStabilityScore(ideal)).toBe(100);
  });

  it("interpolates latency and jitter linearly and awards single-sample neutral jitter", () => {
    const latencyMid = makeNode("mid-latency", {
      sampleCount: 10,
      successRate: 1,
      p95DelayMs: 550,
      jitterMs: 10,
      consecutiveFailures: 0,
    });
    expect(computeStabilityScore(latencyMid)).toBe(88);

    const latencyWorst = makeNode("slow-latency", {
      sampleCount: 10,
      successRate: 1,
      p95DelayMs: 1000,
      jitterMs: 10,
      consecutiveFailures: 0,
    });
    expect(computeStabilityScore(latencyWorst)).toBe(75);

    const jitterMid = makeNode("mid-jitter", {
      sampleCount: 10,
      successRate: 1,
      p95DelayMs: 100,
      jitterMs: 105,
      consecutiveFailures: 0,
    });
    expect(computeStabilityScore(jitterMid)).toBe(93);

    const jitterZero = makeNode("zero-jitter", {
      sampleCount: 10,
      successRate: 1,
      p95DelayMs: 100,
      jitterMs: 0,
      consecutiveFailures: 0,
    });
    expect(computeStabilityScore(jitterZero)).toBe(100);

    const singleSampleNullJitter = makeNode("single-sample", {
      sampleCount: 1,
      successRate: 1,
      p95DelayMs: 80,
      jitterMs: null,
      consecutiveFailures: 0,
    });
    expect(computeStabilityScore(singleSampleNullJitter)).toBe(93);

    const multiSampleNullJitter = makeNode("multi-null-jitter", {
      sampleCount: 5,
      successRate: 1,
      p95DelayMs: 80,
      jitterMs: null,
      consecutiveFailures: 0,
    });
    expect(computeStabilityScore(multiSampleNullJitter)).toBe(85);
  });

  it("penalizes latency, jitter, and consecutive failures monotonically and caps failure penalty at 40", () => {
    const latencies = [80, 100, 250, 550, 850, 1000, 1500].map((p95DelayMs) =>
      computeStabilityScore(makeNode(`lat-${p95DelayMs}`, { p95DelayMs, jitterMs: 5 }))
    );
    for (let i = 1; i < latencies.length; i += 1) {
      expect(latencies[i]).toBeLessThanOrEqual(latencies[i - 1]);
    }
    expect(latencies[0]).toBe(100);
    expect(latencies[latencies.length - 1]).toBe(75);

    const jitters = [0, 10, 50, 105, 160, 200, 400].map((jitterMs) =>
      computeStabilityScore(makeNode(`jit-${jitterMs}`, { p95DelayMs: 80, jitterMs }))
    );
    for (let i = 1; i < jitters.length; i += 1) {
      expect(jitters[i]).toBeLessThanOrEqual(jitters[i - 1]);
    }
    expect(jitters[0]).toBe(100);
    expect(jitters[jitters.length - 1]).toBe(85);

    expect(computeStabilityScore(makeNode("f0", { consecutiveFailures: 0 }))).toBe(100);
    expect(computeStabilityScore(makeNode("f1", { consecutiveFailures: 1 }))).toBe(85);
    expect(computeStabilityScore(makeNode("f2", { consecutiveFailures: 2 }))).toBe(70);
    expect(computeStabilityScore(makeNode("f3", { consecutiveFailures: 3 }))).toBe(60);
    expect(computeStabilityScore(makeNode("f10", { consecutiveFailures: 10 }))).toBe(60);
  });

  it("clamps NaN, Infinity, negative, and out-of-range inputs cleanly to 0..100", () => {
    expect(computeStabilityScore(makeNode("nan-rate", { successRate: Number.NaN }))).toBe(0);
    expect(
      computeStabilityScore(makeNode("inf-rate", { successRate: Number.POSITIVE_INFINITY }))
    ).toBe(0);
    expect(computeStabilityScore(makeNode("nan-samples", { sampleCount: Number.NaN }))).toBe(0);
    expect(
      computeStabilityScore(
        makeNode("over-rate", {
          successRate: 2.5,
          p95DelayMs: 50,
          jitterMs: 2,
          consecutiveFailures: -3,
        })
      )
    ).toBe(100);
    expect(
      computeStabilityScore(
        makeNode("bad-latency-jitter", {
          successRate: 1,
          p95DelayMs: Number.NaN,
          jitterMs: Number.POSITIVE_INFINITY,
          consecutiveFailures: Number.NaN,
        })
      )
    ).toBe(60);
    expect(
      computeStabilityScore(
        makeNode("negative-latency-jitter", {
          successRate: 1,
          p95DelayMs: -10,
          jitterMs: -5,
          consecutiveFailures: Number.POSITIVE_INFINITY,
        })
      )
    ).toBe(20);
    expect(
      computeStabilityScore(
        makeNode("floor-clamp", {
          successRate: 0.1,
          p95DelayMs: null,
          jitterMs: null,
          consecutiveFailures: 5,
        })
      )
    ).toBe(0);
  });
});

describe("isLowConfidenceNode", () => {
  it("flags nodes with fewer than MIN_RANKED_SAMPLES or non-finite counts", () => {
    expect(isLowConfidenceNode(makeNode("n0", { sampleCount: 0 }))).toBe(true);
    expect(isLowConfidenceNode(makeNode("n1", { sampleCount: 1 }))).toBe(true);
    expect(isLowConfidenceNode(makeNode("n2", { sampleCount: 2 }))).toBe(true);
    expect(isLowConfidenceNode(makeNode("n3", { sampleCount: 3 }))).toBe(false);
    expect(isLowConfidenceNode(makeNode("nNan", { sampleCount: Number.NaN }))).toBe(true);
  });
});

describe("filterNodesByGroup & listAvailableHealthGroups", () => {
  const nodes: NodeHealthNode[] = [
    makeNode("HK-01", {
      groups: [
        { group: "Proxy", sampleCount: 8, successRate: 1 },
        { group: "manual", sampleCount: 2, successRate: 1 },
      ],
    }),
    makeNode("JP-01", {
      groups: [
        { group: "Streaming", sampleCount: 6, successRate: 1 },
        { group: "Auto", sampleCount: 4, successRate: 1 },
      ],
    }),
    makeNode("US-01", {
      groups: [
        { group: "", sampleCount: 1, successRate: 1 },
        { group: "   ", sampleCount: 1, successRate: 1 },
        { group: "manual", sampleCount: 3, successRate: 1 },
      ],
    }),
  ];

  it("returns a shallow copy for empty groupName and filters exact matches including literal 'all'", () => {
    const emptyResult = filterNodesByGroup(nodes, "");
    expect(emptyResult).toEqual(nodes);
    expect(emptyResult).not.toBe(nodes);

    expect(filterNodesByGroup(nodes, "Proxy").map((n) => n.node)).toEqual(["HK-01"]);
    expect(filterNodesByGroup(nodes, "manual").map((n) => n.node)).toEqual(["HK-01", "US-01"]);
    expect(filterNodesByGroup(nodes, "Missing")).toEqual([]);
    expect(filterNodesByGroup(nodes, "all")).toEqual([]);

    const literalAllNode = makeNode("SG-01", {
      groups: [{ group: "all", sampleCount: 5, successRate: 1 }],
    });
    const withLiteralAll = [...nodes, literalAllNode];
    expect(filterNodesByGroup(withLiteralAll, "all").map((n) => n.node)).toEqual(["SG-01"]);
    expect(listAvailableHealthGroups(withLiteralAll)).toContain("all");
  });

  it("lists distinct non-empty groups alphabetically with 'manual' last", () => {
    expect(listAvailableHealthGroups(nodes)).toEqual(["Auto", "Proxy", "Streaming", "manual"]);
    expect(listAvailableHealthGroups([])).toEqual([]);
    expect(
      listAvailableHealthGroups([
        makeNode("ManualOnly", { groups: [{ group: "manual", sampleCount: 2, successRate: 1 }] }),
      ])
    ).toEqual(["manual"]);
  });
});

describe("rankNodesForLeaderboard", () => {
  it("ranks confident healthy nodes ahead of low-confidence lucky nodes and active failures", () => {
    const lucky = makeNode("Lucky-1x", {
      sampleCount: 1,
      successRate: 1,
      p95DelayMs: 20,
      jitterMs: 1,
      consecutiveFailures: 0,
    });
    const stable = makeNode("Stable-20x", {
      sampleCount: 20,
      successRate: 1,
      p95DelayMs: 90,
      jitterMs: 8,
      consecutiveFailures: 0,
    });
    const slowHealthy = makeNode("Slow-Healthy", {
      sampleCount: 10,
      successRate: 0.7,
      p95DelayMs: 900,
      jitterMs: 180,
      consecutiveFailures: 0,
    });
    const failing = makeNode("Failing-Now", {
      sampleCount: 20,
      successRate: 0.95,
      p95DelayMs: 60,
      jitterMs: 5,
      consecutiveFailures: 1,
    });

    const input = Object.freeze([lucky, failing, slowHealthy, stable]);
    const ranked = rankNodesForLeaderboard(input);

    expect(ranked.map((entry) => entry.node.node)).toEqual([
      "Stable-20x",
      "Slow-Healthy",
      "Failing-Now",
      "Lucky-1x",
    ]);
    expect(ranked.map((entry) => entry.rank)).toEqual([1, 2, 3, 4]);
    expect(ranked[0].lowConfidence).toBe(false);
    expect(ranked[3].lowConfidence).toBe(true);
    expect(input[0].node).toBe("Lucky-1x");
  });

  it("breaks ties deterministically by score, successRate, p95, jitter, sampleCount, and name", () => {
    const tieP95Fast = makeNode("Z-FastP95", {
      sampleCount: 10,
      successRate: 1,
      p95DelayMs: 60,
      jitterMs: 5,
    });
    const tieP95Slow = makeNode("A-SlowP95", {
      sampleCount: 10,
      successRate: 1,
      p95DelayMs: 90,
      jitterMs: 5,
    });
    const tieJitterLow = makeNode("Z-LowJitter", {
      sampleCount: 10,
      successRate: 1,
      p95DelayMs: 90,
      jitterMs: 2,
    });
    const tieMoreSamples = makeNode("Z-MoreSamples", {
      sampleCount: 25,
      successRate: 1,
      p95DelayMs: 90,
      jitterMs: 5,
    });
    const tieAlphaFirst = makeNode("A-Alpha", {
      sampleCount: 10,
      successRate: 1,
      p95DelayMs: 90,
      jitterMs: 5,
    });
    const tieAlphaSecond = makeNode("B-Alpha", {
      sampleCount: 10,
      successRate: 1,
      p95DelayMs: 90,
      jitterMs: 5,
    });

    const ranked = rankNodesForLeaderboard([
      tieAlphaSecond,
      tieP95Slow,
      tieMoreSamples,
      tieAlphaFirst,
      tieJitterLow,
      tieP95Fast,
    ]);

    expect(ranked.map((e) => e.node.node)).toEqual([
      "Z-FastP95",
      "Z-LowJitter",
      "Z-MoreSamples",
      "A-Alpha",
      "A-SlowP95",
      "B-Alpha",
    ]);
  });

  it("treats null/zero p95 and null jitter as +Infinity during tie-breaking", () => {
    const withMetrics = makeNode("Has-Metrics", {
      sampleCount: 10,
      successRate: 0.5,
      p95DelayMs: 1200,
      jitterMs: 300,
    });
    const nullP95 = makeNode("Null-P95", {
      sampleCount: 10,
      successRate: 0.5,
      p95DelayMs: null,
      jitterMs: 300,
    });
    const zeroP95 = makeNode("Zero-P95", {
      sampleCount: 10,
      successRate: 0.5,
      p95DelayMs: 0,
      jitterMs: 300,
    });
    const nullJitter = makeNode("Null-Jitter", {
      sampleCount: 10,
      successRate: 0.5,
      p95DelayMs: 1200,
      jitterMs: null,
    });

    const ranked = rankNodesForLeaderboard([zeroP95, nullJitter, nullP95, withMetrics]);
    expect(ranked.map((e) => e.node.node)).toEqual([
      "Has-Metrics",
      "Null-Jitter",
      "Null-P95",
      "Zero-P95",
    ]);
  });
});

describe("buildNodeComparison", () => {
  const nodeA = makeNode("HK-01", {
    sampleCount: 20,
    successRate: 1,
    p95DelayMs: 70,
    jitterMs: 4,
    consecutiveFailures: 0,
  });
  const nodeB = makeNode("JP-01", {
    sampleCount: 15,
    successRate: 0.9,
    p95DelayMs: 140,
    jitterMs: 25,
    consecutiveFailures: 1,
  });
  const nodeC = makeNode("SG-01", {
    sampleCount: 12,
    successRate: 0.95,
    p95DelayMs: 110,
    jitterMs: 12,
    consecutiveFailures: 0,
  });
  const nodeD = makeNode("US-01", {
    sampleCount: 8,
    successRate: 0.85,
    p95DelayMs: 220,
    jitterMs: 40,
    consecutiveFailures: 2,
  });
  const nodeE = makeNode("DE-01", {
    sampleCount: 8,
    successRate: 0.8,
    p95DelayMs: 260,
    jitterMs: 50,
    consecutiveFailures: 0,
  });

  const pool = [nodeA, nodeB, nodeC, nodeD, nodeE];

  it("preserves selection order, deduplicates, skips missing names, caps at MAX_COMPARED_NODES, and attaches leaderboard rank", () => {
    const result = buildNodeComparison(
      ["US-01", "Missing-Node", "HK-01", "US-01", "JP-01", "SG-01", "DE-01"],
      pool
    );

    expect(result.entries).toHaveLength(MAX_COMPARED_NODES);
    expect(result.entries.map((entry) => entry.node.node)).toEqual([
      "US-01",
      "HK-01",
      "JP-01",
      "SG-01",
    ]);

    const leaderboardRanks = new Map(
      rankNodesForLeaderboard(pool).map((entry) => [entry.node.node, entry.rank])
    );
    for (const entry of result.entries) {
      expect(entry.rank).toBe(leaderboardRanks.get(entry.node.node));
    }

    expect(result.winners).toEqual({
      score: 100,
      successRate: 1,
      p95DelayMs: 70,
      jitterMs: 4,
      consecutiveFailures: null,
    });
  });

  it("returns all-null winners when fewer than 2 resolved entries exist", () => {
    const empty = buildNodeComparison([], pool);
    expect(empty.entries).toEqual([]);
    expect(empty.winners).toEqual({
      score: null,
      successRate: null,
      p95DelayMs: null,
      jitterMs: null,
      consecutiveFailures: null,
    });

    const single = buildNodeComparison(["HK-01", "HK-01", "Missing"], pool);
    expect(single.entries).toHaveLength(1);
    expect(single.winners).toEqual({
      score: null,
      successRate: null,
      p95DelayMs: null,
      jitterMs: null,
      consecutiveFailures: null,
    });
  });

  it("suppresses winner highlights on ties and handles null/invalid p95 and jitter cleanly", () => {
    const twin1 = makeNode("Twin-1", {
      sampleCount: 10,
      successRate: 0.9,
      p95DelayMs: 120,
      jitterMs: 15,
      consecutiveFailures: 0,
    });
    const twin2 = makeNode("Twin-2", {
      sampleCount: 10,
      successRate: 0.9,
      p95DelayMs: 120,
      jitterMs: 15,
      consecutiveFailures: 0,
    });
    const tied = buildNodeComparison(["Twin-1", "Twin-2"], [twin1, twin2]);
    expect(tied.winners).toEqual({
      score: null,
      successRate: null,
      p95DelayMs: null,
      jitterMs: null,
      consecutiveFailures: null,
    });

    const partialValid = makeNode("Has-Timing", {
      sampleCount: 10,
      successRate: 0.9,
      p95DelayMs: 150,
      jitterMs: 0,
      consecutiveFailures: 0,
    });
    const partialNull = makeNode("No-Timing", {
      sampleCount: 10,
      successRate: 0.9,
      p95DelayMs: null,
      jitterMs: null,
      consecutiveFailures: 0,
    });
    const partialResult = buildNodeComparison(
      ["Has-Timing", "No-Timing"],
      [partialValid, partialNull]
    );
    expect(partialResult.winners.p95DelayMs).toBe(150);
    expect(partialResult.winners.jitterMs).toBe(0);
    expect(partialResult.winners.successRate).toBeNull();
    expect(partialResult.winners.consecutiveFailures).toBeNull();
    expect(partialResult.winners.score).toBe(partialResult.entries[0].score);

    const bothNullA = makeNode("Null-A", {
      sampleCount: 10,
      successRate: 0.5,
      p95DelayMs: null,
      jitterMs: null,
      consecutiveFailures: 0,
    });
    const bothNullB = makeNode("Null-B", {
      sampleCount: 10,
      successRate: 0.5,
      p95DelayMs: 0,
      jitterMs: null,
      consecutiveFailures: 0,
    });
    const bothNullResult = buildNodeComparison(["Null-A", "Null-B"], [bothNullA, bothNullB]);
    expect(bothNullResult.winners.p95DelayMs).toBeNull();
    expect(bothNullResult.winners.jitterMs).toBeNull();
  });

  it("suppresses tied extremes even when another compared entry is null or invalid", () => {
    const p95A = makeNode("P95-A", { successRate: 0.9, p95DelayMs: 120, jitterMs: 5 });
    const p95B = makeNode("P95-B", { successRate: 0.9, p95DelayMs: 120, jitterMs: 8 });
    const p95Null = makeNode("P95-Null", {
      successRate: 0.9,
      p95DelayMs: null,
      jitterMs: 12,
    });
    const p95Result = buildNodeComparison(["P95-A", "P95-B", "P95-Null"], [p95A, p95B, p95Null]);
    expect(p95Result.winners.p95DelayMs).toBeNull();

    const jitterNull = makeNode("Jitter-Null", {
      successRate: 0.9,
      p95DelayMs: 90,
      jitterMs: null,
    });
    const jitterA = makeNode("Jitter-A", {
      successRate: 0.9,
      p95DelayMs: 110,
      jitterMs: 150,
    });
    const jitterB = makeNode("Jitter-B", {
      successRate: 0.9,
      p95DelayMs: 130,
      jitterMs: 150,
    });
    const jitterResult = buildNodeComparison(
      ["Jitter-Null", "Jitter-A", "Jitter-B"],
      [jitterNull, jitterA, jitterB]
    );
    expect(jitterResult.winners.jitterMs).toBeNull();

    const rateA = makeNode("Rate-A", { successRate: 1, p95DelayMs: 80, jitterMs: 5 });
    const rateB = makeNode("Rate-B", { successRate: 1, p95DelayMs: 90, jitterMs: 6 });
    const rateNaN = makeNode("Rate-NaN", {
      successRate: Number.NaN,
      p95DelayMs: 100,
      jitterMs: 7,
    });
    const rateResult = buildNodeComparison(
      ["Rate-A", "Rate-B", "Rate-NaN"],
      [rateA, rateB, rateNaN]
    );
    expect(rateResult.winners.successRate).toBeNull();
  });
});

describe("resolveSwitchableGroupForNode", () => {
  const groups: ProxyGroup[] = [
    makeGroup("Auto", "URLTest", ["HK-01", "JP-01"]),
    makeGroup("Fallback", "Fallback", ["HK-01", "US-01"]),
    makeGroup("Main", "Selector", ["HK-01", "JP-01"]),
    makeGroup("Streaming", "select", ["HK-01", "SG-01"]),
    makeGroup("LoadBal", "LoadBalance", ["SG-01", "DE-01"]),
  ];

  it("prefers preferredGroupName when it is switchable and contains the node", () => {
    expect(resolveSwitchableGroupForNode("HK-01", groups, "Streaming")).toBe("Streaming");
    expect(resolveSwitchableGroupForNode("HK-01", groups, "Main")).toBe("Main");
  });

  it("skips non-selector groups and falls back to the first matching selector group", () => {
    expect(resolveSwitchableGroupForNode("HK-01", groups, "Auto")).toBe("Main");
    expect(resolveSwitchableGroupForNode("HK-01", groups, "Fallback")).toBe("Main");
    expect(resolveSwitchableGroupForNode("HK-01", groups, "all")).toBe("Main");
    expect(resolveSwitchableGroupForNode("HK-01", groups, null)).toBe("Main");
    expect(resolveSwitchableGroupForNode("SG-01", groups, "Main")).toBe("Streaming");
  });

  it("returns null when no selector group contains the node or nodeName is empty", () => {
    expect(resolveSwitchableGroupForNode("US-01", groups)).toBeNull();
    expect(resolveSwitchableGroupForNode("DE-01", groups, "LoadBal")).toBeNull();
    expect(resolveSwitchableGroupForNode("", groups, "Main")).toBeNull();
    expect(resolveSwitchableGroupForNode("HK-01", [])).toBeNull();
  });
});
