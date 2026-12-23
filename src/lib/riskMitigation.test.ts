import { describe, expect, it } from "vitest";
import {
  assessExitRisk,
  assessNodeRisk,
  matchDatacenterProvider,
  selectSwitchCandidates,
} from "./riskMitigation";
import { MIN_RANKED_SAMPLES, type RankedNodeHealth } from "./nodeStability";
import type { DiagnosticEgressIpStage, NodeHealthNode } from "@/types/vanta";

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

function makeEgress(overrides: Partial<DiagnosticEgressIpStage> = {}): DiagnosticEgressIpStage {
  return {
    ip: "203.0.113.10",
    asn: 13335,
    asnOrg: "CLOUDFLARENET",
    asnDbAvailable: true,
    endpoint: "https://api.ipify.org",
    error: null,
    ...overrides,
  };
}

describe("assessNodeRisk", () => {
  it("returns unknown for insufficient or non-finite samples and never suggests switching", () => {
    const few = assessNodeRisk(makeNode("few", { sampleCount: 2 }));
    expect(few.severity).toBe("unknown");
    expect(few.suggestSwitch).toBe(false);
    expect(few.reasons).toEqual([
      {
        code: "insufficient-samples",
        severity: "unknown",
        params: { count: 2, min: MIN_RANKED_SAMPLES },
      },
    ]);

    const nan = assessNodeRisk(makeNode("nan", { sampleCount: Number.NaN }));
    expect(nan.severity).toBe("unknown");
    expect(nan.suggestSwitch).toBe(false);
    expect(nan.reasons[0].params).toEqual({ count: 0, min: MIN_RANKED_SAMPLES });

    const negative = assessNodeRisk(makeNode("neg", { sampleCount: -4 }));
    expect(negative.severity).toBe("unknown");
    expect(negative.reasons[0].params).toEqual({ count: 0, min: MIN_RANKED_SAMPLES });

    const infinite = assessNodeRisk(makeNode("inf", { sampleCount: Number.POSITIVE_INFINITY }));
    expect(infinite.severity).toBe("unknown");
    expect(infinite.reasons[0].params).toEqual({ count: 0, min: MIN_RANKED_SAMPLES });
  });

  it("marks healthy confident nodes low risk with no switch suggestion", () => {
    const result = assessNodeRisk(makeNode("healthy"));
    expect(result).toEqual({
      severity: "low",
      reasons: [{ code: "healthy", severity: "low" }],
      suggestSwitch: false,
    });
  });

  it("distinguishes one failure from repeated failures", () => {
    const one = assessNodeRisk(makeNode("one", { consecutiveFailures: 1 }));
    expect(one.severity).toBe("medium");
    expect(one.suggestSwitch).toBe(true);
    expect(one.reasons).toEqual([
      { code: "consecutive-failures", severity: "medium", params: { count: 1 } },
    ]);

    const two = assessNodeRisk(makeNode("two", { consecutiveFailures: 2 }));
    expect(two.severity).toBe("high");
    expect(two.suggestSwitch).toBe(true);
    expect(two.reasons).toEqual([
      { code: "consecutive-failures", severity: "high", params: { count: 2 } },
    ]);
  });

  it("applies success rate thresholds at 0.7 and 0.9", () => {
    const low = assessNodeRisk(makeNode("low", { successRate: 0.65 }));
    expect(low.severity).toBe("high");
    expect(low.reasons).toEqual([
      { code: "low-success-rate", severity: "high", params: { percent: 65 } },
    ]);

    const medium = assessNodeRisk(makeNode("medium", { successRate: 0.85 }));
    expect(medium.severity).toBe("medium");
    expect(medium.suggestSwitch).toBe(true);
    expect(medium.reasons).toEqual([
      { code: "low-success-rate", severity: "medium", params: { percent: 85 } },
    ]);

    const healthy = assessNodeRisk(makeNode("ok", { successRate: 0.95 }));
    expect(healthy.severity).toBe("low");
    expect(healthy.reasons).toEqual([{ code: "healthy", severity: "low" }]);

    expect(assessNodeRisk(makeNode("edge-70", { successRate: 0.7 })).severity).toBe("medium");
    expect(assessNodeRisk(makeNode("edge-90", { successRate: 0.9 })).severity).toBe("low");
  });

  it("flags p95 and jitter at their inclusive boundaries", () => {
    const p95At = assessNodeRisk(makeNode("p95", { p95DelayMs: 1000 }));
    expect(p95At.severity).toBe("medium");
    expect(p95At.reasons).toEqual([{ code: "high-p95", severity: "medium", params: { ms: 1000 } }]);

    const p95Below = assessNodeRisk(makeNode("p95-below", { p95DelayMs: 999 }));
    expect(p95Below.severity).toBe("low");

    const jitterAt = assessNodeRisk(makeNode("jitter", { jitterMs: 150 }));
    expect(jitterAt.severity).toBe("medium");
    expect(jitterAt.reasons).toEqual([
      { code: "high-jitter", severity: "medium", params: { ms: 150 } },
    ]);

    const jitterBelow = assessNodeRisk(makeNode("jitter-below", { jitterMs: 149 }));
    expect(jitterBelow.severity).toBe("low");
  });

  it("aggregates multiple reasons and picks the highest severity", () => {
    const high = assessNodeRisk(
      makeNode("combined-high", {
        consecutiveFailures: 2,
        successRate: 0.65,
        p95DelayMs: 1200,
        jitterMs: 200,
      })
    );
    expect(high.severity).toBe("high");
    expect(high.suggestSwitch).toBe(true);
    expect(high.reasons.map((r) => r.code)).toEqual([
      "consecutive-failures",
      "low-success-rate",
      "high-p95",
      "high-jitter",
    ]);

    const medium = assessNodeRisk(
      makeNode("combined-medium", {
        consecutiveFailures: 1,
        successRate: 0.85,
        p95DelayMs: 1000,
        jitterMs: 150,
      })
    );
    expect(medium.severity).toBe("medium");
    expect(medium.suggestSwitch).toBe(true);
    expect(medium.reasons).toHaveLength(4);
  });

  it("handles defensive non-finite and negative values", () => {
    const nanRate = assessNodeRisk(makeNode("nan-rate", { successRate: Number.NaN }));
    expect(nanRate.severity).toBe("high");
    expect(nanRate.reasons).toEqual([
      { code: "low-success-rate", severity: "high", params: { percent: 0 } },
    ]);

    const nanFailures = assessNodeRisk(
      makeNode("nan-failures", { consecutiveFailures: Number.NaN })
    );
    expect(nanFailures.severity).toBe("low");

    const negativeFailures = assessNodeRisk(makeNode("neg-failures", { consecutiveFailures: -3 }));
    expect(negativeFailures.severity).toBe("low");

    const fractionalFailures = assessNodeRisk(
      makeNode("frac-failures", { consecutiveFailures: 2.9 })
    );
    expect(fractionalFailures.reasons).toEqual([
      { code: "consecutive-failures", severity: "high", params: { count: 2 } },
    ]);

    const badTiming = assessNodeRisk(
      makeNode("bad-timing", {
        p95DelayMs: Number.POSITIVE_INFINITY,
        jitterMs: Number.NaN,
      })
    );
    expect(badTiming.severity).toBe("low");

    const negativeTiming = assessNodeRisk(
      makeNode("neg-timing", { p95DelayMs: -10, jitterMs: -5 })
    );
    expect(negativeTiming.severity).toBe("low");

    const clampedRate = assessNodeRisk(makeNode("clamped", { successRate: 2.5 }));
    expect(clampedRate.severity).toBe("low");
  });
});

describe("matchDatacenterProvider", () => {
  it("matches common hosting providers case-insensitively", () => {
    expect(matchDatacenterProvider("AMAZON-02 - Amazon.com, Inc.")).toBe("AWS");
    expect(matchDatacenterProvider("GOOGLE-CLOUD-PLATFORM")).toBe("Google Cloud");
    expect(matchDatacenterProvider("DigitalOcean, LLC")).toBe("DigitalOcean");
    expect(matchDatacenterProvider("Hetzner Online GmbH")).toBe("Hetzner");
    expect(matchDatacenterProvider("OVH SAS")).toBe("OVH");
    expect(matchDatacenterProvider("Linode, LLC")).toBe("Linode");
    expect(matchDatacenterProvider("Cloudflare, Inc.")).toBe("Cloudflare");
    expect(matchDatacenterProvider("M247 Europe SRL")).toBe("M247");
    expect(matchDatacenterProvider("Alibaba Cloud LLC")).toBe("Alibaba Cloud");
    expect(matchDatacenterProvider("Tencent Building")).toBe("Tencent Cloud");
  });

  it("guards residential/ISP strings even when a provider keyword appears", () => {
    expect(matchDatacenterProvider("Google Fiber Inc.")).toBeNull();
    expect(matchDatacenterProvider("Amazon Cable Holdings")).toBeNull();
    expect(matchDatacenterProvider("Telecom Broadband Mobile")).toBeNull();
    expect(matchDatacenterProvider("Comcast Cable Communications")).toBeNull();
  });

  it("returns null for unknown or blank organizations", () => {
    expect(matchDatacenterProvider("Local Residential Network")).toBeNull();
    expect(matchDatacenterProvider("Some Regional ISP")).toBeNull();
    expect(matchDatacenterProvider("")).toBeNull();
    expect(matchDatacenterProvider("   ")).toBeNull();
  });
});

describe("assessExitRisk", () => {
  it("returns unknown when exit is unavailable due to error or missing IP", () => {
    expect(assessExitRisk(makeEgress({ error: "timeout" }))).toEqual({
      severity: "unknown",
      reasons: [{ code: "exit-unavailable", severity: "unknown" }],
      isDatacenter: false,
    });
    expect(assessExitRisk(makeEgress({ ip: null }))).toEqual({
      severity: "unknown",
      reasons: [{ code: "exit-unavailable", severity: "unknown" }],
      isDatacenter: false,
    });
    expect(assessExitRisk(makeEgress({ ip: "" }))).toEqual({
      severity: "unknown",
      reasons: [{ code: "exit-unavailable", severity: "unknown" }],
      isDatacenter: false,
    });
  });

  it("distinguishes missing ASN with and without the local database", () => {
    expect(assessExitRisk(makeEgress({ asn: null, asnDbAvailable: false, asnOrg: null }))).toEqual({
      severity: "unknown",
      reasons: [{ code: "asn-unavailable", severity: "unknown" }],
      isDatacenter: false,
    });
    expect(assessExitRisk(makeEgress({ asn: null, asnDbAvailable: true, asnOrg: null }))).toEqual({
      severity: "unknown",
      reasons: [{ code: "asn-not-found", severity: "unknown" }],
      isDatacenter: false,
    });
  });

  it("returns unknown when ASN exists but organization is missing or blank", () => {
    expect(assessExitRisk(makeEgress({ asnOrg: null }))).toEqual({
      severity: "unknown",
      reasons: [{ code: "asn-unavailable", severity: "unknown" }],
      isDatacenter: false,
    });
    expect(assessExitRisk(makeEgress({ asnOrg: "   " }))).toEqual({
      severity: "unknown",
      reasons: [{ code: "asn-unavailable", severity: "unknown" }],
      isDatacenter: false,
    });
  });

  it("flags datacenter ASNs as medium risk", () => {
    expect(
      assessExitRisk(
        makeEgress({
          asn: 16509,
          asnOrg: "AMAZON-02 - Amazon.com, Inc.",
          asnDbAvailable: true,
        })
      )
    ).toEqual({
      severity: "medium",
      reasons: [
        {
          code: "datacenter-asn",
          severity: "medium",
          params: { provider: "AWS", asn: 16509 },
        },
      ],
      isDatacenter: true,
    });
  });

  it("treats residential or unmatched orgs as low risk", () => {
    expect(
      assessExitRisk(
        makeEgress({
          asn: 7922,
          asnOrg: "Comcast Cable Communications, LLC",
          asnDbAvailable: true,
        })
      )
    ).toEqual({
      severity: "low",
      reasons: [
        {
          code: "residential-or-other",
          severity: "low",
          params: { asn: 7922 },
        },
      ],
      isDatacenter: false,
    });
  });
});

describe("selectSwitchCandidates", () => {
  const healthyFast = makeNode("Healthy-Fast", {
    sampleCount: 20,
    successRate: 1,
    p95DelayMs: 60,
    jitterMs: 4,
  });
  const healthyMid = makeNode("Healthy-Mid", {
    sampleCount: 15,
    successRate: 0.95,
    p95DelayMs: 120,
    jitterMs: 20,
  });
  const healthySlow = makeNode("Healthy-Slow", {
    sampleCount: 12,
    successRate: 0.92,
    p95DelayMs: 300,
    jitterMs: 40,
  });
  const healthyFourth = makeNode("Healthy-Fourth", {
    sampleCount: 12,
    successRate: 0.92,
    p95DelayMs: 400,
    jitterMs: 50,
  });
  const lowConfidence = makeNode("Lucky", {
    sampleCount: 1,
    successRate: 1,
    p95DelayMs: 10,
    jitterMs: 1,
  });
  const mediumRisk = makeNode("Medium-Risk", {
    sampleCount: 20,
    successRate: 0.85,
    p95DelayMs: 60,
    jitterMs: 4,
  });
  const highRisk = makeNode("High-Risk", {
    sampleCount: 20,
    successRate: 0.5,
    p95DelayMs: 60,
    jitterMs: 4,
  });

  it("excludes current node, low-confidence, and non-low-risk nodes while preserving rank order", () => {
    const nodes = [healthySlow, lowConfidence, mediumRisk, healthyFast, highRisk, healthyMid];
    const candidates = selectSwitchCandidates("Healthy-Mid", nodes);
    expect(candidates.map((entry) => entry.node.node)).toEqual(["Healthy-Fast", "Healthy-Slow"]);
    expect(candidates.map((entry) => entry.rank)).toEqual([1, 4]);
  });

  it("defaults to at most 3 candidates and respects explicit limits", () => {
    const nodes = [healthyFast, healthyMid, healthySlow, healthyFourth];
    expect(selectSwitchCandidates(null, nodes)).toHaveLength(3);
    expect(selectSwitchCandidates(null, nodes, 2).map((e) => e.node.node)).toEqual([
      "Healthy-Fast",
      "Healthy-Mid",
    ]);
    expect(selectSwitchCandidates(null, nodes, 10)).toHaveLength(4);
    expect(selectSwitchCandidates(null, nodes, 0)).toHaveLength(1);
    expect(selectSwitchCandidates(null, nodes, -5)).toHaveLength(1);
  });

  it("handles empty input, null/empty current node, and all-ineligible input", () => {
    expect(selectSwitchCandidates(null, [])).toEqual([]);
    expect(selectSwitchCandidates("Any", [])).toEqual([]);
    expect(selectSwitchCandidates("", [healthyFast]).map((e) => e.node.node)).toEqual([
      "Healthy-Fast",
    ]);
    expect(selectSwitchCandidates(null, [lowConfidence, mediumRisk, highRisk])).toEqual([]);
  });

  it("applies the eligibility predicate before slicing to the limit and passes ranked entries", () => {
    const nodes = [healthyFast, healthyMid, healthySlow, healthyFourth];
    const seen: RankedNodeHealth[] = [];
    const candidates = selectSwitchCandidates(null, nodes, 1, (entry) => {
      seen.push(entry);
      return entry.node.node === "Healthy-Fourth";
    });

    expect(candidates.map((entry) => entry.node.node)).toEqual(["Healthy-Fourth"]);
    expect(seen.map((entry) => entry.node.node)).toEqual([
      "Healthy-Fast",
      "Healthy-Mid",
      "Healthy-Slow",
      "Healthy-Fourth",
    ]);
    expect(seen.every((entry) => typeof entry.score === "number" && entry.rank > 0)).toBe(true);
    expect(seen[0].lowConfidence).toBe(false);
  });

  it("keeps default behavior unchanged when no eligibility predicate is provided", () => {
    const nodes = [healthyFast, healthyMid, healthySlow, healthyFourth];
    expect(selectSwitchCandidates(null, nodes).map((entry) => entry.node.node)).toEqual([
      "Healthy-Fast",
      "Healthy-Mid",
      "Healthy-Slow",
    ]);
  });
});
