import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { OverrideFileV2, PolicyWorkspace } from "@/types/vanta";
import { useAppStore } from "@/stores/useAppStore";
import { RulesPage } from "./Rules";

const workspace: PolicyWorkspace = {
  topology: {
    mainGroup: "PROXY",
    sources: [],
    syntheticGroups: [{ name: "PROXY", kind: "primary" }],
    groupNames: ["PROXY"],
    validTargets: ["PROXY", "DIRECT", "REJECT"],
    staticNodes: ["US-01"],
    hasProxyProviders: false,
    proxyProviderKeys: [],
    groupMembers: {},
    profileRulesByTarget: {},
  },
  diagnostics: [],
  summaries: [],
  claimedGroups: {},
};

const initialOverrides: OverrideFileV2 = {
  version: 2,
  policies: [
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
  ],
  rules: [
    {
      id: "r-pol",
      condition: "DOMAIN-SUFFIX,openai.com",
      target: { kind: "policy", id: "pol-ai" },
      modifiers: [],
      enabled: true,
    },
    {
      id: "r-dir",
      condition: "DOMAIN-SUFFIX,local.test",
      target: { kind: "builtin", name: "DIRECT" },
      modifiers: [],
      enabled: true,
    },
  ],
};

beforeEach(() => {
  useAppStore.setState({
    activePage: "rules",
    coreRunning: true,
    rules: [],
    groups: [{ name: "PROXY", type: "Selector", now: "DIRECT", all: ["DIRECT"] }],
    policySaved: initialOverrides,
    policyDraft: initialOverrides,
    policyWorkspace: workspace,
    policyWorkspaceLoading: false,
    policyWorkspaceError: null,
    policyLastApplyDiagnostics: null,
    policyLastRuntimeError: null,
    policyExternalConflict: false,
    overridesHydrated: true,
    overridesLoadError: null,
    selectedPolicyId: null,
    openPolicy: vi.fn((id?: string | null) => {
      useAppStore.setState({ activePage: "policies", selectedPolicyId: id ?? null });
    }),
  });
});

describe("RulesPage v2 integration", () => {
  it("renders policy-owned rules read-only with deep link to policy and keeps non-policy rules editable", async () => {
    const user = userEvent.setup();
    render(<RulesPage />);

    // Switch to My Rules tab if needed.
    const myRulesTab = screen.queryByRole("tab", { name: /我的规则/ });
    if (myRulesTab) await user.click(myRulesTab);

    expect(screen.getByText("DOMAIN-SUFFIX,openai.com")).toBeTruthy();
    expect(screen.getByText("DOMAIN-SUFFIX,local.test")).toBeTruthy();

    // Policy-owned rule has goToPolicy button and no delete button for itself.
    expect(screen.getAllByRole("button", { name: "前往策略" })).toHaveLength(1);
    expect(screen.getAllByRole("button", { name: "编辑" })).toHaveLength(1);
    expect(screen.getAllByRole("button", { name: "删除" })).toHaveLength(1);

    // Cross-boundary reordering (policy rule vs. independent rule) is disabled because
    // the compiler always emits enabled policy rules ahead of independent rules.
    const moveDownButtons = screen.getAllByRole("button", { name: "下移" });
    expect((moveDownButtons[0] as HTMLButtonElement).disabled).toBe(true);
    expect((moveDownButtons[1] as HTMLButtonElement).disabled).toBe(true);

    // Deep-link to owning policy.
    await user.click(screen.getByRole("button", { name: "前往策略" }));
    expect(useAppStore.getState().openPolicy).toHaveBeenCalledWith("pol-ai");
  });

  it("reorders rules within the same independent boundary", async () => {
    const user = userEvent.setup();
    const twoIndependent: OverrideFileV2 = {
      ...initialOverrides,
      rules: [
        ...initialOverrides.rules,
        {
          id: "r-dir-2",
          condition: "DOMAIN-SUFFIX,second.test",
          target: { kind: "builtin", name: "REJECT" },
          modifiers: [],
          enabled: true,
        },
      ],
    };
    useAppStore.setState({ policySaved: twoIndependent, policyDraft: twoIndependent });
    render(<RulesPage />);

    const moveDownButtons = screen.getAllByRole("button", { name: "下移" });
    await user.click(moveDownButtons[1]);
    expect(useAppStore.getState().policyDraft.rules.map((r) => r.id)).toEqual([
      "r-pol",
      "r-dir-2",
      "r-dir",
    ]);
  });

  it("switches to the rule packs view from the rules segment control", async () => {
    const user = userEvent.setup();
    render(<RulesPage />);

    await user.click(screen.getByRole("radio", { name: "规则包" }));

    expect(await screen.findByText("暂无远程规则包")).toBeTruthy();
    expect(screen.getByRole("button", { name: "添加规则包" })).toBeTruthy();
    expect(screen.queryByText("DOMAIN-SUFFIX,openai.com")).toBeNull();
  });

  it("shows match-not-last warning when MATCH precedes another rule", async () => {
    const user = userEvent.setup();
    const withMatchFirst: OverrideFileV2 = {
      ...initialOverrides,
      rules: [
        {
          id: "r-match",
          condition: "MATCH",
          target: { kind: "mainGroup" },
          modifiers: [],
          enabled: true,
        },
        {
          id: "r-after",
          condition: "DOMAIN-SUFFIX,example.com",
          target: { kind: "builtin", name: "DIRECT" },
          modifiers: [],
          enabled: true,
        },
      ],
    };
    useAppStore.setState({
      policySaved: initialOverrides,
      policyDraft: withMatchFirst,
    });
    render(<RulesPage />);

    const myRulesTab = screen.queryByRole("tab", { name: /我的规则/ });
    if (myRulesTab) await user.click(myRulesTab);

    expect(screen.getByText(/MATCH\/FINAL 未放在最后/)).toBeTruthy();
  });
});
