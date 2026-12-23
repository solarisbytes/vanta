import { describe, expect, it } from "vitest";
import { isInfoNode } from "@/lib/infoNodes";
import {
  collectInheritedGroupRules,
  collectRuntimePreviewNodes,
  computePolicyShadowing,
  egressToRegex,
  INFO_NODE_EXCLUDE_FILTER,
  matchesEgress,
  matchesTokens,
  normalizeRuleBindingKey,
  normalizeTokens,
  orderRulesByEffectivePriority,
  reverseLookupChainTarget,
  validateDraftLocally,
} from "./policyModel";
import type { OverrideFileV2, Policy, PolicyTopology } from "@/types/vanta";

const baseTopology: PolicyTopology = {
  mainGroup: "PROXY",
  sources: [
    {
      profileId: "p1",
      label: "机场A",
      mode: "full",
      exitGroup: "节点选择",
      groups: [
        { original: "节点选择", resolved: "节点选择" },
        { original: "流媒体", resolved: "流媒体" },
      ],
      proxies: ["HK-01", "US-01"],
    },
    {
      profileId: "p2",
      label: "机场B",
      mode: "full",
      exitGroup: "节点选择 @机场B",
      groups: [{ original: "流媒体", resolved: "流媒体 @机场B" }],
      proxies: ["JP-01"],
    },
  ],
  syntheticGroups: [{ name: "PROXY", kind: "primary" }],
  groupNames: ["PROXY", "节点选择", "流媒体", "节点选择 @机场B", "流媒体 @机场B"],
  validTargets: [
    "PROXY",
    "DIRECT",
    "REJECT",
    "节点选择",
    "流媒体",
    "节点选择 @机场B",
    "流媒体 @机场B",
  ],
  staticNodes: ["HK-01", "US-01", "剩余流量：100GB", "JP-01"],
  hasProxyProviders: false,
  proxyProviderKeys: [],
  groupMembers: {},
  profileRulesByTarget: {},
};

const samplePolicies: Policy[] = [
  {
    id: "pol-ai",
    name: "AI 精选",
    enabled: true,
    egress: { kind: "filter", include: ["US"], exclude: [] },
    scheduler: { kind: "select" },
    mergedGroups: [],
    matchedRules: [],
    placements: [],
  },
  {
    id: "pol-off",
    name: "已停用策略",
    enabled: false,
    egress: { kind: "filter", include: ["JP"], exclude: [] },
    scheduler: { kind: "select" },
    mergedGroups: [],
    matchedRules: [],
    placements: [],
  },
];

describe("policyModel tokens & info-node parity", () => {
  it("normalizes tokens by trimming, dropping empties, and preserving first-seen order", () => {
    expect(normalizeTokens(["  HK  ", "", "US", "HK", "   ", "JP "])).toEqual(["HK", "US", "JP"]);
  });

  it("matches tokens case-insensitively with OR semantics", () => {
    expect(matchesTokens("Hong Kong 01", ["sg", "kong"])).toBe(true);
    expect(matchesTokens("sg.node", ["SG"])).toBe(true);
    expect(matchesTokens("sgXnode", ["sg."])).toBe(false);
    expect(matchesTokens("US-01", [])).toBe(false);
  });

  it("keeps info-node detection aligned with Rust INFO_NODE_EXCLUDE_FILTER", () => {
    expect(INFO_NODE_EXCLUDE_FILTER).toBe(
      "(?i)(剩余|到期|过期|官网|套餐|重置|已用流量|可用流量|总流量|流量统计|流量不足|流量用尽|发放新流量|流量\\s*(?:[:：]|\\d)|expire|website|official|traffic\\s*(?:left|remain|reset|used|limit|stat|[:：]|\\d)|(?:left|remain(?:ing)?|used|total)\\s*traffic)"
    );
    const samples = [
      ["剩余流量：100G", true],
      ["剩余 143.07 GB · 01-01 发放新流量 | 其中 43.40 GB 于 01-01 到期", true],
      ["流量：100GB", true],
      ["套餐到期：2026-01-01", true],
      ["官网 https://example.com", true],
      ["Traffic expire soon", true],
      ["Traffic: 50GB", true],
      ["Remaining Traffic 20G", true],
      ["中国香港-HK-1-流量倍率:0.7", false],
      ["荷兰-NL-4-流量倍率:0.1", false],
      ["爱沙尼亚-EE-1-流量倍率:0.2", false],
      ["HK-01 IEPL", false],
      ["US-Premium-02", false],
      ["JP-Tokyo-01", false],
    ] as const;

    const rustBody = INFO_NODE_EXCLUDE_FILTER.replace(/^\(\?i\)/, "");
    const rustRegex = new RegExp(rustBody, "i");
    for (const [name, expected] of samples) {
      expect(isInfoNode(name)).toBe(expected);
      expect(rustRegex.test(name)).toBe(expected);
    }
  });

  it("evaluates filter egress excluding info nodes and applying include/exclude tokens", () => {
    const nodes = ["HK-01", "HK-Game", "US-01", "剩余流量：50G", "hk-02", "HK-01"];
    expect(matchesEgress({ kind: "filter", include: ["HK"], exclude: ["game"] }, nodes)).toEqual([
      "HK-01",
      "hk-02",
    ]);
    expect(matchesEgress({ kind: "filter", include: [], exclude: [] }, nodes)).toEqual([
      "HK-01",
      "HK-Game",
      "US-01",
      "hk-02",
    ]);
  });

  it("evaluates manual egress with deduplication and enabled policy lookup", () => {
    const policyMap = new Map(samplePolicies.map((p) => [p.id, p]));
    expect(
      matchesEgress(
        {
          kind: "manual",
          nodes: [
            { kind: "node", name: "HK-01" },
            { kind: "node", name: " HK-01 " },
            { kind: "policy", id: "pol-ai" },
            { kind: "policy", id: "pol-off" },
          ],
        },
        [],
        policyMap
      )
    ).toEqual(["HK-01", "AI 精选"]);
  });

  it("keeps info nodes in filter matches when filtering is disabled", () => {
    expect(
      matchesEgress(
        { kind: "filter", include: ["剩余"], exclude: [] },
        ["剩余流量：100GB", "HK-01"],
        undefined,
        false
      )
    ).toEqual(["剩余流量：100GB"]);
  });
});

describe("egressToRegex", () => {
  it("omits filter when empty and always excludes info nodes", () => {
    expect(egressToRegex({ kind: "filter", include: [], exclude: [] })).toEqual({
      excludeFilter: `(?:${INFO_NODE_EXCLUDE_FILTER})`,
    });
  });

  it("escapes regex metacharacters in multi-token lists", () => {
    expect(
      egressToRegex({
        kind: "filter",
        include: ["sg.node", "a+b", "  hk  ", "hk"],
        exclude: ["(beta)"],
      })
    ).toEqual({
      filter: "(?i)(?:sg\\.node|a\\+b|hk)",
      excludeFilter: `(?:${INFO_NODE_EXCLUDE_FILTER})|(?:(?i)(?:\\(beta\\)))`,
    });
  });

  it("wraps both token regexes and custom regex escape hatches in non-capturing groups", () => {
    expect(
      egressToRegex({
        kind: "filter",
        include: ["US"],
        exclude: ["倍率"],
        customFilter: "IPLC|IEPL",
        customExclude: "维护|测试",
      })
    ).toEqual({
      filter: "(?:(?i)(?:US))|(?:IPLC|IEPL)",
      excludeFilter: `(?:${INFO_NODE_EXCLUDE_FILTER})|(?:(?i)(?:倍率))|(?:维护|测试)`,
    });
  });

  it("omits the built-in info-node exclusion when filtering is disabled", () => {
    expect(egressToRegex({ kind: "filter", include: [], exclude: [] }, false)).toEqual({
      excludeFilter: "",
    });
    expect(egressToRegex({ kind: "filter", include: [], exclude: ["测试"] }, false)).toEqual({
      excludeFilter: "(?:(?i)(?:测试))",
    });
  });
});

describe("collectRuntimePreviewNodes", () => {
  it("uses runtime nodes when core is running, excluding groups, builtins, non-leaf types, and info nodes in static order", () => {
    const result = collectRuntimePreviewNodes(
      true,
      {
        COMPATIBLE: { name: "COMPATIBLE", type: "Compatible", udp: false, delay: null },
        DIRECT: { name: "DIRECT", type: "Direct", udp: false, delay: null },
        GLOBAL: { name: "GLOBAL", type: "Selector", udp: false, delay: null },
        PASS: { name: "PASS", type: "Pass", udp: false, delay: null },
        "PASS-RULE": { name: "PASS-RULE", type: "PassRule", udp: false, delay: null },
        REJECT: { name: "REJECT", type: "Reject", udp: false, delay: null },
        "REJECT-DROP": { name: "REJECT-DROP", type: "RejectDrop", udp: false, delay: null },
        "JP-01": { name: "JP-01", type: "Trojan", udp: true, delay: 60 },
        "HK-01": { name: "HK-01", type: "Shadowsocks", udp: true, delay: 40 },
        "Provider-SG": { name: "Provider-SG", type: "VMess", udp: true, delay: 80 },
        PROXY: { name: "PROXY", type: "Selector", udp: false, delay: null },
        "剩余流量：100GB": {
          name: "剩余流量：100GB",
          type: "Shadowsocks",
          udp: false,
          delay: null,
        },
        "Custom Group": { name: "Custom Group", type: "Selector", udp: false, delay: null },
      },
      [{ name: "Custom Group", type: "Selector", now: "HK-01", all: ["HK-01"] }],
      baseTopology
    );
    expect(result).toEqual(["HK-01", "JP-01", "Provider-SG"]);
  });

  it("falls back to topology staticNodes when runtime only exposes built-in or group proxies", () => {
    const result = collectRuntimePreviewNodes(
      true,
      {
        COMPATIBLE: { name: "COMPATIBLE", type: "Compatible", udp: false, delay: null },
        DIRECT: { name: "DIRECT", type: "Direct", udp: false, delay: null },
        GLOBAL: { name: "GLOBAL", type: "Selector", udp: false, delay: null },
        PASS: { name: "PASS", type: "Pass", udp: false, delay: null },
        "PASS-RULE": { name: "PASS-RULE", type: "PassRule", udp: false, delay: null },
        REJECT: { name: "REJECT", type: "Reject", udp: false, delay: null },
        "REJECT-DROP": { name: "REJECT-DROP", type: "RejectDrop", udp: false, delay: null },
      },
      [],
      baseTopology
    );
    expect(result).toEqual(["HK-01", "US-01", "JP-01"]);
  });

  it("falls back to topology staticNodes when offline, excluding info nodes", () => {
    expect(collectRuntimePreviewNodes(false, {}, [], baseTopology)).toEqual([
      "HK-01",
      "US-01",
      "JP-01",
    ]);
  });

  it("keeps info nodes when filtering is disabled", () => {
    expect(collectRuntimePreviewNodes(false, {}, [], baseTopology, false)).toEqual([
      "HK-01",
      "US-01",
      "剩余流量：100GB",
      "JP-01",
    ]);
  });
});

describe("collectInheritedGroupRules", () => {
  it("walks ancestor groups in groupMembers (including multi-level nesting and cycles)", () => {
    const nestedTopology: PolicyTopology = {
      ...baseTopology,
      groupMembers: {
        Proxy: ["Regional", "Auto"],
        Regional: ["Auto"],
        CycleA: ["CycleB"],
        CycleB: ["CycleA"],
      },
      profileRulesByTarget: {
        Proxy: [
          { condition: "DOMAIN-SUFFIX,google.com", modifiers: [] },
          { condition: "MATCH", modifiers: [] },
        ],
        Regional: [{ condition: "DOMAIN-SUFFIX,netflix.com", modifiers: [] }],
      },
    };

    const res = collectInheritedGroupRules("Auto", nestedTopology);
    expect(res.viaGroups).toEqual(["Proxy", "Regional"]);
    expect(res.rules).toEqual([
      { condition: "DOMAIN-SUFFIX,google.com", modifiers: [], viaGroup: "Proxy" },
      { condition: "MATCH", modifiers: [], viaGroup: "Proxy" },
      { condition: "DOMAIN-SUFFIX,netflix.com", modifiers: [], viaGroup: "Regional" },
    ]);

    expect(collectInheritedGroupRules("CycleA", nestedTopology)).toEqual({
      viaGroups: [],
      rules: [],
    });
  });
});

describe("RE2 custom regex & cross-layer shadowing parity", () => {
  it("accepts RE2 inline (?i) flags in validateDraftLocally while rejecting malformed syntax", () => {
    const validRe2: OverrideFileV2 = {
      version: 2,
      policies: [
        {
          id: "pol-re200001",
          name: "RE2Valid",
          enabled: true,
          egress: {
            kind: "filter",
            include: [],
            exclude: [],
            customFilter: "(?i)(HK|US)",
          },
          scheduler: { kind: "url-test", interval: 600, tolerance: 150 },
          mergedGroups: [],
          matchedRules: [],
          placements: [],
        },
      ],
      rules: [],
    };
    const validDiags = validateDraftLocally(validRe2, baseTopology);
    expect(validDiags.filter((d) => d.severity === "error")).toEqual([]);

    const broken: OverrideFileV2 = {
      ...validRe2,
      policies: [
        {
          ...validRe2.policies[0],
          egress: { kind: "filter", include: [], exclude: [], customFilter: "[unclosed" },
        },
      ],
    };
    const brokenDiags = validateDraftLocally(broken, baseTopology);
    expect(brokenDiags.some((d) => d.code === "custom-regex-invalid")).toBe(true);
  });

  it("reports cross-layer shadowing when a custom rule overrides a higher policy's matchedRules", () => {
    const draft: OverrideFileV2 = {
      version: 2,
      policies: [
        {
          id: "pol-top00001",
          name: "TopMatched",
          enabled: true,
          egress: { kind: "filter", include: ["HK"], exclude: [] },
          scheduler: { kind: "select" },
          mergedGroups: [],
          matchedRules: [{ condition: "DOMAIN-SUFFIX,openai.com", modifiers: [] }],
          placements: [],
        },
        {
          id: "pol-low00002",
          name: "LowCustom",
          enabled: true,
          egress: { kind: "filter", include: ["US"], exclude: [] },
          scheduler: { kind: "select" },
          mergedGroups: [],
          matchedRules: [],
          placements: [],
        },
      ],
      rules: [
        {
          id: "rule-low00001",
          condition: "DOMAIN-SUFFIX,openai.com",
          target: { kind: "policy", id: "pol-low00002" },
          modifiers: [],
          enabled: true,
        },
      ],
    };
    const res = validateDraftLocally(draft, baseTopology);
    expect(res.filter((d) => d.severity === "error")).toEqual([]);
    const shadowing = computePolicyShadowing(draft, baseTopology);
    expect(shadowing.shadowedByPolicyId.get("pol-top00001")).toEqual([
      {
        kind: "matchedRule",
        label: "DOMAIN-SUFFIX,openai.com",
        shadowedByPolicyId: "pol-low00002",
        shadowedByPolicyName: "LowCustom",
      },
    ]);
  });
});

describe("reverseLookupChainTarget", () => {
  it("prefers enabled policies over groups and builtins, then mainGroup, profileGroup, profileDefault, builtin, and fallback", () => {
    expect(reverseLookupChainTarget(["HK-01", "AI 精选"], baseTopology, samplePolicies)).toEqual({
      kind: "policy",
      id: "pol-ai",
    });
    expect(reverseLookupChainTarget(["已停用策略"], baseTopology, samplePolicies)).toEqual({
      kind: "mainGroup",
    });
    expect(reverseLookupChainTarget(["HK-01", "PROXY"], baseTopology, samplePolicies)).toEqual({
      kind: "mainGroup",
    });
    expect(
      reverseLookupChainTarget(["JP-01", "流媒体 @机场B"], baseTopology, samplePolicies)
    ).toEqual({
      kind: "profileGroup",
      profileId: "p2",
      group: "流媒体",
    });
    expect(
      reverseLookupChainTarget(["JP-01", "节点选择 @机场B"], baseTopology, samplePolicies)
    ).toEqual({
      kind: "profileDefault",
      profileId: "p2",
    });
    expect(reverseLookupChainTarget(["DIRECT"], baseTopology, samplePolicies)).toEqual({
      kind: "builtin",
      name: "DIRECT",
    });
    expect(reverseLookupChainTarget(["UNKNOWN-NODE"], baseTopology, samplePolicies)).toEqual({
      kind: "mainGroup",
    });
  });
});

describe("validateDraftLocally parity checks", () => {
  const basePolicy = (overrides: Partial<Policy> = {}): Policy => ({
    id: "pol-valid0001",
    name: "A",
    enabled: true,
    egress: { kind: "filter", include: ["HK"], exclude: [] },
    scheduler: { kind: "select" },
    mergedGroups: [],
    matchedRules: [],
    placements: [],
    ...overrides,
  });

  it("flags invalid and duplicate entity ids", () => {
    const draft: OverrideFileV2 = {
      version: 2,
      policies: [basePolicy(), basePolicy({ name: "B" })],
      rules: [
        {
          id: "r1",
          condition: "MATCH",
          target: { kind: "builtin", name: "DIRECT" },
          modifiers: [],
          enabled: true,
        },
      ],
    };
    const codes = validateDraftLocally(draft, baseTopology).map((d) => d.code);
    expect(codes).toContain("entity-id-duplicate");
    expect(codes).toContain("entity-id-invalid");
  });

  it("normalizes rule binding keys identically to Rust", () => {
    expect(
      normalizeRuleBindingKey("  domain-suffix,Example.COM  ", [" No-Resolve ", "no-resolve", ""])
    ).toBe("DOMAIN-SUFFIX,Example.COM\x1fno-resolve,no-resolve");
    expect(normalizeRuleBindingKey("MATCH", [])).toBe("MATCH\x1f");
    expect(normalizeRuleBindingKey("IP-CIDR,10.0.0.0/8", ["no-resolve"])).toBe(
      "IP-CIDR,10.0.0.0/8\x1fno-resolve"
    );
  });

  it("keeps MATCH/FINAL rules at their original relative position when grouping", () => {
    const policies = [
      {
        ...samplePolicies[0],
        id: "p1",
        name: "P1",
        enabled: true,
      },
      {
        ...samplePolicies[0],
        id: "p2",
        name: "P2",
        enabled: true,
      },
    ];
    const rule = (id: string, condition: string, target: string) => ({
      id,
      condition,
      target: { kind: "policy" as const, id: target },
      modifiers: [],
      enabled: true,
    });
    const trailingMatch = [
      rule("r-b", "DOMAIN-SUFFIX,b.example", "p2"),
      {
        ...rule("r-indep", "DOMAIN-SUFFIX,indep.example", "p1"),
        target: { kind: "builtin" as const, name: "DIRECT" as const },
      },
      rule("r-match", "MATCH", "p1"),
    ];
    expect(orderRulesByEffectivePriority(trailingMatch, policies).map((r) => r.id)).toEqual([
      "r-b",
      "r-indep",
      "r-match",
    ]);
    const leadingMatch = [rule("r-match", "MATCH", "p1"), ...trailingMatch.slice(0, 2)];
    expect(orderRulesByEffectivePriority(leadingMatch, policies).map((r) => r.id)).toEqual([
      "r-match",
      "r-b",
      "r-indep",
    ]);
  });

  it("detects multi-policy placement and egress cycles like the Rust compiler", () => {
    const base = (id: string, name: string, extra: Partial<Policy> = {}): Policy => ({
      id,
      name,
      enabled: true,
      egress: { kind: "filter", include: ["HK"], exclude: [] },
      scheduler: { kind: "select" },
      mergedGroups: [],
      matchedRules: [],
      placements: [],
      ...extra,
    });
    const placementCycle = validateDraftLocally(
      {
        version: 2,
        policies: [
          base("pol-a0000001", "CycleA", {
            placements: [
              {
                parent: { kind: "policy", id: "pol-b0000002" },
                position: { kind: "first" },
              },
            ],
          }),
          base("pol-b0000002", "CycleB", {
            placements: [
              {
                parent: { kind: "policy", id: "pol-a0000001" },
                position: { kind: "first" },
              },
            ],
          }),
        ],
        rules: [],
      },
      baseTopology
    );
    const placementDiag = placementCycle.find((d) => d.code === "policy-cycle");
    expect(placementDiag?.field).toBe("placements");
    expect(placementDiag?.owner).toEqual({ kind: "policy", id: "pol-a0000001" });
    expect(placementDiag?.params.cycle).toBe("CycleA -> CycleB -> CycleA");

    const egressCycle = validateDraftLocally(
      {
        version: 2,
        policies: [
          base("pol-c0000001", "EgressA", {
            egress: { kind: "manual", nodes: [{ kind: "policy", id: "pol-d0000002" }] },
          }),
          base("pol-d0000002", "EgressB", {
            egress: { kind: "manual", nodes: [{ kind: "policy", id: "pol-c0000001" }] },
          }),
        ],
        rules: [],
      },
      baseTopology
    );
    const egressDiag = egressCycle.find((d) => d.code === "policy-cycle");
    expect(egressDiag?.field).toBe("egress.nodes");
    expect(egressDiag?.owner).toEqual({ kind: "policy", id: "pol-d0000002" });
    expect(egressDiag?.params.cycle).toBe("EgressA -> EgressB -> EgressA");
  });

  it("does not treat a policy whose name collides with a static node as a shadowing owner", () => {
    const shadowing = computePolicyShadowing(
      {
        version: 2,
        policies: [
          {
            ...samplePolicies[0],
            id: "pol-invalid1",
            name: "HK-01",
            mergedGroups: [{ kind: "profileGroup", profileId: "p1", group: "流媒体" }],
          },
          {
            ...samplePolicies[0],
            id: "pol-valid001",
            name: "ValidOwner",
            mergedGroups: [{ kind: "profileGroup", profileId: "p1", group: "流媒体" }],
          },
        ],
        rules: [],
      },
      baseTopology
    );
    expect(shadowing.groupOwnerByTarget.get("流媒体")?.policyId).toBe("pol-valid001");
  });

  it("flags SUB-RULE conditions and invalid custom regexes", () => {
    const draft: OverrideFileV2 = {
      version: 2,
      policies: [
        basePolicy({
          egress: { kind: "filter", include: [], exclude: [], customFilter: "[" },
        }),
      ],
      rules: [
        {
          id: "rule-valid0001",
          condition: "SUB-RULE,sub1",
          target: { kind: "builtin", name: "DIRECT" },
          modifiers: [],
          enabled: true,
        },
      ],
    };
    const codes = validateDraftLocally(draft, baseTopology).map((d) => d.code);
    expect(codes).toContain("custom-regex-invalid");
    expect(codes).toContain("rule-condition-invalid");
  });

  it("mirrors filter-egress-empty with custom regexes against static nodes", () => {
    const empty = validateDraftLocally(
      {
        version: 2,
        policies: [
          basePolicy({
            egress: { kind: "filter", include: [], exclude: [], customFilter: "NO_MATCH_XYZ" },
          }),
        ],
        rules: [],
      },
      baseTopology
    );
    expect(empty.map((d) => d.code)).toContain("filter-egress-empty");

    const matched = validateDraftLocally(
      {
        version: 2,
        policies: [
          basePolicy({
            egress: { kind: "filter", include: [], exclude: [], customFilter: "HK" },
          }),
        ],
        rules: [],
      },
      baseTopology
    );
    expect(matched.map((d) => d.code)).not.toContain("filter-egress-empty");
  });

  it("allows filter egress matching only info nodes when filtering is disabled", () => {
    const draft: OverrideFileV2 = {
      version: 2,
      policies: [
        basePolicy({
          egress: { kind: "filter", include: ["剩余"], exclude: [] },
        }),
      ],
      rules: [],
    };
    const codes = validateDraftLocally(draft, baseTopology, undefined, false).map((d) => d.code);
    expect(codes).not.toContain("filter-egress-empty");
  });
});
