import { describe, expect, it } from "vitest";
import type { Policy, PolicyTopology } from "@/types/vanta";
import { describeGroupName, resolveGroupRefName, resolveTargetName } from "./ruleRuntime";

const topology: PolicyTopology = {
  mainGroup: "PROXY",
  sources: [
    {
      profileId: "p1",
      label: "机场A",
      mode: "full",
      exitGroup: "节点选择",
      groups: [{ original: "流媒体", resolved: "流媒体" }],
      proxies: ["HK 01"],
    },
    {
      profileId: "p2",
      label: "机场B",
      mode: "full",
      exitGroup: "节点选择 @机场B",
      groups: [{ original: "流媒体", resolved: "流媒体 @机场B" }],
      proxies: ["JP 01"],
    },
  ],
  groupNames: ["PROXY", "节点选择", "流媒体", "节点选择 @机场B", "流媒体 @机场B"],
  validTargets: ["PROXY", "DIRECT", "节点选择", "流媒体"],
  syntheticGroups: [{ name: "PROXY", kind: "primary" }],
  staticNodes: ["HK 01", "JP 01"],
  hasProxyProviders: false,
  proxyProviderKeys: [],
  groupMembers: {},
  subscriptionRulesByTarget: {},
};

const policies: Policy[] = [
  {
    id: "g1",
    name: "精选",
    enabled: true,
    egress: { kind: "filter", include: [], exclude: [] },
    scheduler: { kind: "select" },
    mergedGroups: [],
    matchedRules: [],
    placements: [],
  },
];

describe("resolveTargetName", () => {
  it("does not fall back to the main group when a profile is missing", () => {
    expect(resolveTargetName({ kind: "profileDefault", profileId: "gone" }, topology)).toBe("");
    expect(resolveGroupRefName({ kind: "profileDefault", profileId: "gone" }, topology)).toBe("");
  });

  it("resolves existing profile defaults and groups", () => {
    expect(resolveTargetName({ kind: "profileDefault", profileId: "p2" }, topology)).toBe(
      "节点选择 @机场B"
    );
    expect(
      resolveTargetName({ kind: "profileGroup", profileId: "p2", group: "流媒体" }, topology)
    ).toBe("流媒体 @机场B");
    expect(resolveTargetName({ kind: "policy", id: "g1" }, topology, policies)).toBe("精选");
  });
});

describe("describeGroupName", () => {
  it("keeps plain names for non-renamed groups and prefixes renamed ones", () => {
    expect(describeGroupName("流媒体", topology)).toBe("流媒体");
    expect(describeGroupName("流媒体 @机场B", topology)).toBe("机场B · 流媒体");
  });
});
