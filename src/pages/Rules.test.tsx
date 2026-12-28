import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ConnectionItem, OverrideFileV2, PolicyWorkspace, RuleItem } from "@/types/vanta";
import { useAppStore } from "@/stores/useAppStore";
import { RulesPage } from "./Rules";

const rulesDataOverride = vi.hoisted(() => ({
  current: null as null | ReturnType<typeof import("@/components/rules/useRulesData").useRulesData>,
}));

vi.mock("@/components/rules/useRulesData", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/components/rules/useRulesData")>();
  return {
    ...actual,
    useRulesData: () => {
      const actualData = actual.useRulesData();
      return rulesDataOverride.current ?? actualData;
    },
  };
});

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
  rulesDataOverride.current = null;
  useAppStore.setState({
    activePage: "rules",
    coreRunning: true,
    mode: "rule",
    rules: [],
    connections: [],
    findProcessMode: "strict",
    targetDiagnostics: { open: false, target: "", probeNode: null },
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
    openTargetDiagnostics: vi.fn((target?: string, probeNode?: string | null) => {
      useAppStore.setState({
        targetDiagnostics: { open: true, target: target ?? "", probeNode: probeNode ?? null },
      });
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

  it("switches to the remote rules view from the rules segment control", async () => {
    const user = userEvent.setup();
    render(<RulesPage />);

    await user.click(screen.getByRole("radio", { name: "远程规则" }));

    expect(await screen.findByText("暂无远程规则")).toBeTruthy();
    expect(screen.getByRole("button", { name: "添加远程规则" })).toBeTruthy();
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

  it("opens rule templates drawer, adds rules to pending draft, and reveals the unsaved Apply bar", async () => {
    const user = userEvent.setup();
    render(<RulesPage />);

    await user.click(screen.getByRole("button", { name: "场景模板" }));
    const dialog = screen.getByRole("dialog", { name: "规则场景模板" });
    const appleHeading = within(dialog).getByText("Apple 中国 CDN 直连");
    const appleRow = appleHeading.closest("div.group") as HTMLElement;
    await user.click(within(appleRow).getByRole("button", { name: "添加" }));

    expect(screen.queryByRole("dialog", { name: "规则场景模板" })).toBeNull();
    expect(screen.getByRole("button", { name: "保存并应用" })).toBeTruthy();
    expect(
      useAppStore
        .getState()
        .policyDraft.rules.some((rule) => rule.condition === "DOMAIN-SUFFIX,aaplimg.com")
    ).toBe(true);
  });

  it("opens misroute drawer from MyRulesEditor and RuntimeRules, adds direct rule, and closes drawer before target diagnostics", async () => {
    const user = userEvent.setup();
    const misroutedConn: ConnectionItem = {
      id: "conn-1",
      host: "item.jd.com",
      destinationIP: "1.2.3.4",
      sourceIP: "127.0.0.1",
      network: "tcp",
      type: "HTTPS",
      chains: ["PROXY", "US-01"],
      rule: "MATCH",
      rulePayload: "",
      upload: 0,
      download: 0,
      uploadSpeed: 0,
      downloadSpeed: 0,
      startTime: Date.now(),
    };
    const runtimeRules: RuleItem[] = [
      { id: 0, type: "MATCH", payload: "", proxy: "PROXY", extra: { hitCount: 3 } },
    ];
    useAppStore.setState({ connections: [misroutedConn], rules: runtimeRules });
    render(<RulesPage />);

    const misrouteTrigger = screen.getByRole("button", { name: /误伤诊断/ });
    expect(within(misrouteTrigger).getByText("1")).toBeTruthy();
    await user.click(misrouteTrigger);

    const drawer = screen.getByRole("dialog", { name: "误伤诊断" });
    expect(within(drawer).getByText("jd.com")).toBeTruthy();
    await user.click(within(drawer).getByRole("button", { name: "添加直连" }));
    expect(
      useAppStore
        .getState()
        .policyDraft.rules.some(
          (rule) =>
            rule.condition === "DOMAIN-SUFFIX,jd.com" &&
            rule.target.kind === "builtin" &&
            rule.target.name === "DIRECT"
        )
    ).toBe(true);

    await user.click(within(drawer).getByRole("button", { name: "诊断" }));
    expect(screen.queryByRole("dialog", { name: "误伤诊断" })).toBeNull();
    expect(useAppStore.getState().openTargetDiagnostics).toHaveBeenCalledWith("item.jd.com");

    await user.click(screen.getByRole("radio", { name: "生效规则" }));
    await user.click(await screen.findByRole("button", { name: "排查误伤" }));
    expect(screen.getByRole("dialog", { name: "误伤诊断" })).toBeTruthy();
  });

  it("pins the bottom save bar while dirty and switches tabs", async () => {
    const user = userEvent.setup();
    const dirtyDraft: OverrideFileV2 = {
      ...initialOverrides,
      rules: [
        ...initialOverrides.rules,
        {
          id: "r-new",
          condition: "DOMAIN-SUFFIX,new.test",
          target: { kind: "builtin", name: "DIRECT" },
          modifiers: [],
          enabled: true,
        },
      ],
    };
    useAppStore.setState({ policySaved: initialOverrides, policyDraft: dirtyDraft });
    render(<RulesPage />);

    expect(screen.queryByRole("navigation", { name: "规则匹配顺序" })).toBeNull();
    expect(screen.getByText("有 1 条未保存的更改，运行时仍使用已保存的规则。")).toBeTruthy();

    await user.click(screen.getByRole("radio", { name: "订阅规则" }));
    expect(screen.getByRole("radio", { name: "订阅规则" }).getAttribute("aria-checked")).toBe(
      "true"
    );
  });

  it("surfaces expected-rule composition errors once on tabs without their own alert", async () => {
    const user = userEvent.setup();
    rulesDataOverride.current = {
      workspace: {
        data: {
          profileId: null,
          profileName: null,
          profileUpdatedAt: 0,
          profileRules: [],
          expectedRules: [],
          expectedRulesError: "compose failed",
        },
        loading: false,
        error: null,
      },
      runtime: {
        rules: [],
        providers: [],
        fetchedAt: Date.now(),
        providerFetchedAt: null,
        loading: false,
        error: null,
        providerError: null,
      },
      refreshWorkspace: vi.fn(),
      refreshRuntime: vi.fn(),
    };
    render(<RulesPage />);

    const message = "无法核验规则来源：compose failed";
    expect(screen.getAllByText(message)).toHaveLength(1);

    await user.click(screen.getByRole("radio", { name: "订阅规则" }));
    expect(screen.queryByText(message)).toBeNull();

    await user.click(screen.getByRole("radio", { name: "生效规则" }));
    expect(screen.getAllByText(message)).toHaveLength(1);
  });

  it("hides diagnostics and the save bar when there is nothing to fix or save", () => {
    render(<RulesPage />);

    expect(screen.queryByRole("button", { name: /误伤诊断/ })).toBeNull();
    expect(screen.queryByRole("button", { name: "保存并应用" })).toBeNull();
    expect(screen.queryByText(/未保存的更改/)).toBeNull();
  });

  it("explains the match order in the empty state and links to the templates", async () => {
    const user = userEvent.setup();
    useAppStore.setState({
      policySaved: { ...initialOverrides, rules: [] },
      policyDraft: { ...initialOverrides, rules: [] },
    });
    render(<RulesPage />);

    expect(screen.getByText("还没有自定义规则")).toBeTruthy();
    expect(screen.getByText("自定义规则排在订阅规则之前，优先匹配。")).toBeTruthy();

    await user.click(screen.getByRole("button", { name: /从场景模板开始/ }));
    expect(screen.getByRole("dialog", { name: "规则场景模板" })).toBeTruthy();
  });

  it("renders a shared column header for the rule list", () => {
    render(<RulesPage />);

    expect(screen.getByText("规则")).toBeTruthy();
    expect(screen.getByText("策略")).toBeTruthy();
  });

  it("opens app split routing drawer and adds a manual process rule into draft", async () => {
    const user = userEvent.setup();
    render(<RulesPage />);

    await user.click(screen.getByRole("button", { name: "按应用分流" }));
    const drawer = screen.getByRole("dialog", { name: "按应用分流" });

    await user.type(within(drawer).getByLabelText("进程名"), "Discord");
    await user.click(within(drawer).getByRole("button", { name: "添加" }));

    expect(
      useAppStore
        .getState()
        .policyDraft.rules.some((rule) => rule.condition === "PROCESS-NAME,Discord")
    ).toBe(true);
    expect(screen.getByRole("button", { name: "保存并应用" })).toBeTruthy();
  });

  it("surfaces policy-shadowed misroutes with policy deep-link that closes the drawer", async () => {
    const user = userEvent.setup();
    const policyOwnedJd: OverrideFileV2 = {
      ...initialOverrides,
      rules: [
        ...initialOverrides.rules,
        {
          id: "r-pol-jd",
          condition: "DOMAIN-SUFFIX,jd.com",
          target: { kind: "policy", id: "pol-ai" },
          modifiers: [],
          enabled: true,
        },
      ],
    };
    const shadowedConn: ConnectionItem = {
      id: "conn-shadowed",
      host: "item.jd.com",
      destinationIP: "1.2.3.4",
      sourceIP: "127.0.0.1",
      network: "tcp",
      type: "HTTPS",
      chains: ["AI 专用", "US-01"],
      rule: "DOMAIN-SUFFIX",
      rulePayload: "jd.com",
      upload: 0,
      download: 0,
      uploadSpeed: 0,
      downloadSpeed: 0,
      startTime: Date.now(),
    };
    useAppStore.setState({
      policySaved: policyOwnedJd,
      policyDraft: policyOwnedJd,
      connections: [shadowedConn],
    });
    render(<RulesPage />);

    await user.click(screen.getByRole("button", { name: /误伤诊断/ }));
    const drawer = screen.getByRole("dialog", { name: "误伤诊断" });
    expect(within(drawer).getByText("由策略「AI 专用」控制")).toBeTruthy();
    expect(within(drawer).queryByRole("button", { name: "添加直连" })).toBeNull();

    await user.click(within(drawer).getByRole("button", { name: "查看策略" }));
    expect(screen.queryByRole("dialog", { name: "误伤诊断" })).toBeNull();
    expect(useAppStore.getState().openPolicy).toHaveBeenCalledWith("pol-ai");
  });
});
