import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { Policy, PolicyTopology } from "@/types/vanta";
import { RuleTargetSelect } from "./RuleTargetSelect";

const topology: PolicyTopology = {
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
      proxies: ["HK 01"],
    },
    {
      profileId: "p2",
      label: "机场B",
      mode: "full",
      exitGroup: "节点选择 @机场B",
      groups: [
        { original: "节点选择", resolved: "节点选择 @机场B" },
        { original: "流媒体", resolved: "流媒体 @机场B" },
      ],
      proxies: ["JP 01"],
    },
  ],
  groupNames: ["PROXY", "节点选择", "流媒体", "节点选择 @机场B", "流媒体 @机场B", "AI 精选"],
  validTargets: [
    "PROXY",
    "DIRECT",
    "REJECT",
    "节点选择",
    "流媒体",
    "节点选择 @机场B",
    "流媒体 @机场B",
    "AI 精选",
  ],
  syntheticGroups: [{ name: "PROXY", kind: "primary" }],
  staticNodes: ["HK 01", "JP 01"],
  hasProxyProviders: false,
  proxyProviderKeys: [],
  groupMembers: {},
  subscriptionRulesByTarget: {},
};

const policies: Policy[] = [
  {
    id: "g-ai",
    name: "AI 精选",
    enabled: true,
    egress: { kind: "filter", include: [], exclude: [] },
    scheduler: { kind: "select" },
    mergedGroups: [],
    matchedRules: [],
    placements: [],
  },
];

function optionValues(select: HTMLSelectElement): string[] {
  return [...select.options].map((option) => option.value);
}

describe("RuleTargetSelect", () => {
  it("offers fixed targets, per-subscription exits, subscription groups and custom groups", () => {
    render(
      <RuleTargetSelect
        value={{ kind: "mainGroup" }}
        onChange={vi.fn()}
        topology={topology}
        policies={policies}
      />
    );
    const select = screen.getByRole("combobox") as HTMLSelectElement;
    const values = optionValues(select);
    expect(values).toContain(JSON.stringify({ kind: "mainGroup" }));
    expect(values).toContain(JSON.stringify({ kind: "builtin", name: "DIRECT" }));
    expect(values).toContain(JSON.stringify({ kind: "profileDefault", profileId: "p2" }));
    expect(values).toContain(
      JSON.stringify({ kind: "profileGroup", profileId: "p2", group: "流媒体" })
    );
    expect(values).toContain(JSON.stringify({ kind: "policy", id: "g-ai" }));
    expect(select.value).toBe(JSON.stringify({ kind: "mainGroup" }));
    expect(screen.getByText("PROXY")).toBeTruthy();
  });

  it("filters non-group targets when groupsOnly is true", () => {
    render(
      <RuleTargetSelect
        value={{ kind: "mainGroup" }}
        onChange={vi.fn()}
        topology={topology}
        policies={policies}
        groupsOnly
      />
    );
    const select = screen.getByRole("combobox") as HTMLSelectElement;
    const values = optionValues(select);
    expect(values).toContain(JSON.stringify({ kind: "mainGroup" }));
    expect(values).not.toContain(JSON.stringify({ kind: "builtin", name: "DIRECT" }));
    expect(values).toContain(JSON.stringify({ kind: "policy", id: "g-ai" }));
  });

  it("keeps unknown values selectable and shows an unresolved hint", () => {
    const brokenTarget = { kind: "profileGroup", profileId: "gone", group: "x" } as const;
    render(
      <RuleTargetSelect
        value={brokenTarget}
        onChange={vi.fn()}
        topology={topology}
        policies={policies}
      />
    );
    const select = screen.getByRole("combobox") as HTMLSelectElement;
    expect(select.value).toBe(JSON.stringify(brokenTarget));
    expect(screen.getByText(/目标无法解析/)).toBeTruthy();
  });
});
