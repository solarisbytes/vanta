import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { RULE_TEMPLATE_BY_ID } from "@/lib/ruleTemplates";
import type { Policy, PolicyTopology, Rule } from "@/types/vanta";
import { RuleTemplatesDrawer } from "./RuleTemplatesDrawer";

const topologyWithMainGroup: PolicyTopology = {
  mainGroup: "PROXY",
  sources: [
    {
      profileId: "p1",
      label: "Main Sub",
      mode: "full",
      exitGroup: "SubExit",
      groups: [{ original: "US-Auto", resolved: "US-Auto" }],
      proxies: [],
    },
  ],
  syntheticGroups: [{ name: "PROXY", kind: "primary" }],
  groupNames: ["PROXY", "SubExit", "US-Auto"],
  validTargets: ["PROXY", "SubExit", "US-Auto", "DIRECT", "REJECT"],
  staticNodes: ["US-01"],
  hasProxyProviders: false,
  proxyProviderKeys: [],
  groupMembers: {},
  profileRulesByTarget: {},
};

const samplePolicies: Policy[] = [
  {
    id: "pol-ai",
    name: "AI 专用",
    enabled: true,
    egress: { kind: "filter", include: ["US"], exclude: [] },
    scheduler: { kind: "select" },
    mergedGroups: [],
    matchedRules: [],
    placements: [],
  },
];

function rowForTemplate(title: string): HTMLElement {
  const heading = screen.getByText(title);
  const row = heading.closest("div.group");
  if (!row) throw new Error(`Row not found for ${title}`);
  return row as HTMLElement;
}

describe("RuleTemplatesDrawer", () => {
  it("renders direct and proxy template sections with new/covered preview counts and dispatches only un-duplicated rules", async () => {
    const user = userEvent.setup();
    const onApplyRules = vi.fn();
    const draftRules: Rule[] = [
      {
        id: "r-1",
        condition: "DOMAIN-SUFFIX,jd.com",
        target: { kind: "builtin", name: "DIRECT" },
        modifiers: [],
        enabled: true,
      },
      {
        id: "r-2",
        condition: "DOMAIN-SUFFIX,openai.com",
        target: { kind: "mainGroup" },
        modifiers: [],
        enabled: true,
      },
    ];

    render(
      <RuleTemplatesDrawer
        open
        draftRules={draftRules}
        topology={topologyWithMainGroup}
        policies={samplePolicies}
        onApplyRules={onApplyRules}
        onClose={vi.fn()}
      />
    );

    expect(screen.getByText("国内直连与防误伤")).toBeTruthy();
    expect(screen.getByText("场景代理")).toBeTruthy();

    const domesticRow = rowForTemplate("国内常用网站直连");
    const domesticTotal = RULE_TEMPLATE_BY_ID["domestic-direct"].entries.length;
    expect(within(domesticRow).getByText(`+${domesticTotal - 1} 条新增 · 1 条已覆盖`)).toBeTruthy();

    await user.click(within(domesticRow).getByRole("button", { name: "添加" }));
    expect(onApplyRules).toHaveBeenCalledTimes(1);
    const addedDirect = onApplyRules.mock.calls[0][0] as Rule[];
    expect(addedDirect).toHaveLength(domesticTotal - 1);
    expect(addedDirect.some((r) => r.condition === "DOMAIN-SUFFIX,jd.com")).toBe(false);
    expect(
      addedDirect.every((r) => r.target.kind === "builtin" && r.target.name === "DIRECT")
    ).toBe(true);

    const aiRow = rowForTemplate("AI 服务代理");
    const aiTotal = RULE_TEMPLATE_BY_ID["ai-proxy"].entries.length;
    expect(within(aiRow).getByText(`+${aiTotal - 1} 条新增 · 1 条已覆盖`)).toBeTruthy();

    await user.click(within(aiRow).getByRole("button", { name: "添加" }));
    expect(onApplyRules).toHaveBeenCalledTimes(2);
    const addedAi = onApplyRules.mock.calls[1][0] as Rule[];
    expect(addedAi).toHaveLength(aiTotal - 1);
    expect(addedAi.some((r) => r.condition === "DOMAIN-SUFFIX,openai.com")).toBe(false);
    expect(addedAi.every((r) => r.target.kind === "mainGroup")).toBe(true);
  });

  it("shows all-covered badge and disables add button when every rule in a template already exists", () => {
    const appleRules: Rule[] = RULE_TEMPLATE_BY_ID["apple-cn-direct"].entries.map((entry, idx) => ({
      id: `r-apple-${idx}`,
      condition: entry.condition,
      target: { kind: "builtin", name: "DIRECT" },
      modifiers: [],
      enabled: true,
    }));

    render(
      <RuleTemplatesDrawer
        open
        draftRules={appleRules}
        topology={topologyWithMainGroup}
        policies={samplePolicies}
        onApplyRules={vi.fn()}
        onClose={vi.fn()}
      />
    );

    const appleRow = rowForTemplate("Apple 中国 CDN 直连");
    expect(within(appleRow).getByText("全部已覆盖")).toBeTruthy();
    expect(
      (within(appleRow).getByRole("button", { name: "添加" }) as HTMLButtonElement).disabled
    ).toBe(true);
  });

  it("disables proxy templates and shows a warning when topology has no proxy target while keeping direct templates usable", async () => {
    const user = userEvent.setup();
    const onApplyRules = vi.fn();

    render(
      <RuleTemplatesDrawer
        open
        draftRules={[]}
        topology={null}
        policies={[]}
        onApplyRules={onApplyRules}
        onClose={vi.fn()}
      />
    );

    expect(
      screen.getByText("当前没有可用的代理策略组，无法添加代理模板；国内直连模板仍可正常添加。")
    ).toBeTruthy();

    const aiRow = rowForTemplate("AI 服务代理");
    const streamingRow = rowForTemplate("流媒体代理");
    const lanRow = rowForTemplate("局域网与私网直连");

    expect(
      (within(aiRow).getByRole("button", { name: "添加" }) as HTMLButtonElement).disabled
    ).toBe(true);
    expect(
      (within(streamingRow).getByRole("button", { name: "添加" }) as HTMLButtonElement).disabled
    ).toBe(true);
    expect(
      (within(lanRow).getByRole("button", { name: "添加" }) as HTMLButtonElement).disabled
    ).toBe(false);

    await user.click(within(lanRow).getByRole("button", { name: "添加" }));
    expect(onApplyRules).toHaveBeenCalledTimes(1);
    const lanRules = onApplyRules.mock.calls[0][0] as Rule[];
    expect(lanRules).toHaveLength(RULE_TEMPLATE_BY_ID["lan-direct"].entries.length);
  });

  it("falls back to first source profileDefault and allows switching proxy target to a custom policy", async () => {
    const user = userEvent.setup();
    const onApplyRules = vi.fn();
    const topologyWithoutMain: PolicyTopology = {
      ...topologyWithMainGroup,
      mainGroup: "",
      groupNames: ["SubExit", "US-Auto"],
      validTargets: ["SubExit", "US-Auto", "DIRECT", "REJECT"],
    };

    render(
      <RuleTemplatesDrawer
        open
        draftRules={[]}
        topology={topologyWithoutMain}
        policies={samplePolicies}
        onApplyRules={onApplyRules}
        onClose={vi.fn()}
      />
    );

    const streamingRow = rowForTemplate("流媒体代理");
    await user.click(within(streamingRow).getByRole("button", { name: "添加" }));
    const firstBatch = onApplyRules.mock.calls[0][0] as Rule[];
    expect(firstBatch[0].target).toEqual({ kind: "profileDefault", profileId: "p1" });

    const targetSelect = screen.getByLabelText("选择场景代理模板的目标策略");
    await user.selectOptions(targetSelect, JSON.stringify({ kind: "policy", id: "pol-ai" }));

    const aiRow = rowForTemplate("AI 服务代理");
    await user.click(within(aiRow).getByRole("button", { name: "添加" }));
    const secondBatch = onApplyRules.mock.calls[1][0] as Rule[];
    expect(secondBatch[0].target).toEqual({ kind: "policy", id: "pol-ai" });
  });

  it("falls back cleanly when a selected custom policy is disabled while the drawer stays open", async () => {
    const user = userEvent.setup();
    const onApplyRules = vi.fn();

    const { rerender } = render(
      <RuleTemplatesDrawer
        open
        draftRules={[]}
        topology={topologyWithMainGroup}
        policies={samplePolicies}
        onApplyRules={onApplyRules}
        onClose={vi.fn()}
      />
    );

    const targetSelect = screen.getByLabelText("选择场景代理模板的目标策略");
    await user.selectOptions(targetSelect, JSON.stringify({ kind: "policy", id: "pol-ai" }));

    const disabledPolicies: Policy[] = [{ ...samplePolicies[0], enabled: false }];
    rerender(
      <RuleTemplatesDrawer
        open
        draftRules={[]}
        topology={topologyWithMainGroup}
        policies={disabledPolicies}
        onApplyRules={onApplyRules}
        onClose={vi.fn()}
      />
    );

    const aiRow = rowForTemplate("AI 服务代理");
    await user.click(within(aiRow).getByRole("button", { name: "添加" }));
    const applied = onApplyRules.mock.calls[0][0] as Rule[];
    expect(applied[0].target).toEqual({ kind: "mainGroup" });

    rerender(
      <RuleTemplatesDrawer
        open
        draftRules={[]}
        topology={null}
        policies={disabledPolicies}
        onApplyRules={onApplyRules}
        onClose={vi.fn()}
      />
    );

    expect(
      screen.getByText("当前没有可用的代理策略组，无法添加代理模板；国内直连模板仍可正常添加。")
    ).toBeTruthy();
    expect(
      (
        within(rowForTemplate("AI 服务代理")).getByRole("button", {
          name: "添加",
        }) as HTMLButtonElement
      ).disabled
    ).toBe(true);
  });
});
