import { Fragment, type ReactNode } from "react";
import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { OverrideFileV2, PolicyWorkspace } from "@/types/vanta";

const { applyOverridesMock, dismissMigrationReportMock, getPolicyWorkspaceMock } = vi.hoisted(
  () => ({
    applyOverridesMock: vi.fn(),
    dismissMigrationReportMock: vi.fn(),
    getPolicyWorkspaceMock: vi.fn(),
  })
);

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return {
    ...actual,
    applyOverrides: applyOverridesMock,
    dismissMigrationReport: dismissMigrationReportMock,
    getPolicyWorkspace: getPolicyWorkspaceMock,
  };
});

vi.mock("@/components/ui", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/components/ui")>();
  return {
    ...actual,
    VirtualList: function MockVirtualList<T>({
      items,
      renderItem,
      empty,
    }: {
      items: T[];
      renderItem: (item: T, index: number) => ReactNode;
      empty?: ReactNode;
    }) {
      return (
        <div>
          {items.length === 0
            ? empty
            : items.map((item, index) => (
                <Fragment key={index}>{renderItem(item, index)}</Fragment>
              ))}
        </div>
      );
    },
  };
});

import { useAppStore } from "@/stores/useAppStore";
import { PoliciesPage } from "./Policies";

const baseWorkspace: PolicyWorkspace = {
  topology: {
    mainGroup: "PROXY",
    sources: [
      {
        profileId: "p1",
        label: "机场A",
        mode: "full",
        exitGroup: "节点选择",
        groups: [
          { original: "节点选择", resolved: "节点选择" },
          { original: "OpenAI", resolved: "OpenAI" },
          { original: "Claude", resolved: "Claude" },
        ],
        proxies: ["HK-01", "US-01"],
      },
    ],
    syntheticGroups: [{ name: "PROXY", kind: "primary" }],
    groupNames: ["PROXY", "节点选择", "OpenAI", "Claude"],
    validTargets: ["PROXY", "DIRECT", "REJECT", "节点选择", "OpenAI", "Claude"],
    staticNodes: ["HK-01", "US-01", "剩余流量：100GB"],
    hasProxyProviders: true,
    proxyProviderKeys: ["prov-a"],
    groupMembers: { PROXY: ["节点选择", "DIRECT"] },
    profileRulesByTarget: {
      OpenAI: [{ condition: "DOMAIN-SUFFIX,openai.com", modifiers: [] }],
      Claude: [{ condition: "DOMAIN-SUFFIX,claude.ai", modifiers: [] }],
    },
  },
  diagnostics: [],
  summaries: [],
  claimedGroups: { OpenAI: "AI 专用" },
};

const sampleOverrides: OverrideFileV2 = {
  version: 2,
  policies: [
    {
      id: "pol-ai000001",
      name: "AI 专用",
      enabled: true,
      egress: {
        kind: "filter",
        include: ["US"],
        exclude: [],
        customFilter: "IEPL",
      },
      scheduler: { kind: "select" },
      mergedGroups: [{ kind: "profileGroup", profileId: "p1", group: "OpenAI" }],
      matchedRules: [],
      placements: [{ parent: { kind: "mainGroup" }, position: { kind: "first" } }],
    },
    {
      id: "pol-ref00002",
      name: "引用组",
      enabled: true,
      egress: { kind: "manual", nodes: [{ kind: "policy", id: "pol-ai000001" }] },
      scheduler: { kind: "select" },
      mergedGroups: [{ kind: "profileGroup", profileId: "p1", group: "OpenAI" }],
      matchedRules: [],
      placements: [],
    },
  ],
  rules: [
    {
      id: "rule-00000001",
      condition: "DOMAIN-SUFFIX,chatgpt.com",
      target: { kind: "policy", id: "pol-ai000001" },
      modifiers: [],
      enabled: true,
    },
  ],
};

beforeEach(() => {
  applyOverridesMock.mockReset();
  dismissMigrationReportMock.mockReset();
  getPolicyWorkspaceMock.mockReset();
  getPolicyWorkspaceMock.mockResolvedValue(baseWorkspace);
  dismissMigrationReportMock.mockResolvedValue(undefined);
  useAppStore.setState({
    coreRunning: false,
    nodes: {},
    groups: [],
    policySaved: sampleOverrides,
    policyDraft: sampleOverrides,
    selectedPolicyId: null,
    newlyCreatedPolicyId: null,
    pendingFocusRuleForPolicyId: null,
    policyApplyState: "idle",
    policyWorkspace: baseWorkspace,
    policyWorkspaceLoading: false,
    policyWorkspaceError: null,
    policyLastApplyDiagnostics: null,
    policyLastRuntimeError: null,
    policyPendingApply: null,
    policyLastRevision: 1,
    policyExternalConflict: false,
    policyQueuedExternalEvent: null,
    overridesHydrated: true,
    overridesLoadError: null,
    filterInfoNodes: true,
    toasts: [],
  });
});

describe("PoliciesPage", () => {
  it("renders ranked policy list with shadowing badges, workspace error retry, and migration dismiss", async () => {
    const user = userEvent.setup();
    getPolicyWorkspaceMock.mockRejectedValueOnce(new Error("load boom")).mockResolvedValueOnce({
      ...baseWorkspace,
      migrationReport: [
        {
          code: "migration-renamed",
          severity: "warning",
          owner: { kind: "policy", id: "pol-ai000001" },
          params: {},
          message: "已自动迁移旧版策略",
        },
      ],
    });

    render(<PoliciesPage />);
    expect(await screen.findByText(/load boom/)).toBeTruthy();
    expect(screen.getByText("#1")).toBeTruthy();
    expect(screen.getByText("#2")).toBeTruthy();
    expect(screen.getByText("已被覆盖")).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "重试" }));
    await waitFor(() => expect(getPolicyWorkspaceMock).toHaveBeenCalledTimes(2));
    expect(await screen.findByText("已自动迁移旧版策略")).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "知道了" }));
    await waitFor(() => expect(dismissMigrationReportMock).toHaveBeenCalledTimes(1));
  });

  it("renders a single create CTA and unified empty state when there are no policies", async () => {
    const emptyOverrides: OverrideFileV2 = { version: 2, policies: [], rules: [] };
    useAppStore.setState({ policySaved: emptyOverrides, policyDraft: emptyOverrides });

    render(<PoliciesPage />);

    const heading = screen.getByRole("heading", { name: "策略组" });
    const createButtons = screen.getAllByRole("button", { name: "新建策略" });
    expect(createButtons).toHaveLength(1);
    expect(heading.parentElement?.parentElement?.contains(createButtons[0])).toBe(true);
    expect(screen.getByText("还没有自定义策略")).toBeTruthy();
    expect(screen.getByText("按条件筛选节点")).toBeTruthy();
    expect(screen.getByText("手动 / 自动选最快 / 故障转移")).toBeTruthy();
    expect(screen.getByText("绑定规则与父策略组")).toBeTruthy();
    expect(screen.queryByPlaceholderText("搜索策略…")).toBeNull();
  });

  it("shows a no-match empty state when the policy search has no results", async () => {
    const user = userEvent.setup();
    render(<PoliciesPage />);

    await user.type(screen.getByPlaceholderText("搜索策略…"), "不存在");

    expect(screen.getByText("没有匹配的策略")).toBeTruthy();
  });

  it("shows the custom-rule empty state, replaces it with the builder, and restores on cancel", async () => {
    const user = userEvent.setup();
    render(<PoliciesPage />);

    await user.click(screen.getByRole("button", { name: "新建策略" }));
    await user.click(screen.getByRole("radio", { name: /自定义规则/ }));
    expect(screen.getByText("还没有自定义规则")).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "添加规则" }));
    expect(screen.queryByText("还没有自定义规则")).toBeNull();

    const cancelButtons = screen.getAllByRole("button", { name: "取消" });
    await user.click(cancelButtons[cancelButtons.length - 1]);
    expect(screen.getByText("还没有自定义规则")).toBeTruthy();
  });

  it("distinguishes an empty group filter from having no groups at all", async () => {
    const user = userEvent.setup();
    const { unmount } = render(<PoliciesPage />);

    await user.click(screen.getByRole("button", { name: "编辑策略 AI 专用" }));
    await user.type(screen.getByPlaceholderText("搜索订阅策略组…"), "不存在");

    expect(screen.getByText("没有匹配的策略组")).toBeTruthy();
    unmount();

    const emptyWorkspace: PolicyWorkspace = {
      ...baseWorkspace,
      topology: {
        ...baseWorkspace.topology,
        mainGroup: "",
        sources: [],
        groupNames: [],
        profileRulesByTarget: {},
      },
    };
    getPolicyWorkspaceMock.mockResolvedValue(emptyWorkspace);
    useAppStore.setState({ selectedPolicyId: null, policyWorkspace: emptyWorkspace });
    render(<PoliciesPage />);

    await user.click(screen.getByRole("button", { name: "编辑策略 AI 专用" }));
    expect(screen.getByText("当前已启用订阅中没有可合并的策略组")).toBeTruthy();
  });

  it("clears stale policy list search query after the list becomes empty and repopulates", async () => {
    const user = userEvent.setup();
    render(<PoliciesPage />);

    await user.type(screen.getByPlaceholderText("搜索策略…"), "不存在");
    expect(screen.getByText("没有匹配的策略")).toBeTruthy();

    const emptyOverrides: OverrideFileV2 = { version: 2, policies: [], rules: [] };
    act(() => {
      useAppStore.setState({ policySaved: emptyOverrides, policyDraft: emptyOverrides });
    });
    await waitFor(() => expect(screen.getByText("还没有自定义策略")).toBeTruthy());

    act(() => {
      useAppStore.setState({ policySaved: sampleOverrides, policyDraft: sampleOverrides });
    });
    await waitFor(() => expect(screen.getByText("AI 专用")).toBeTruthy());
    expect((screen.getByPlaceholderText("搜索策略…") as HTMLInputElement).value).toBe("");
  });

  it("applies list toggle and priority move immediately without leaving a dirty draft", async () => {
    const user = userEvent.setup();
    applyOverridesMock.mockResolvedValue({
      applied: true,
      diagnostics: [],
      summaries: [],
      revision: 2,
    });
    render(<PoliciesPage />);

    await user.click(screen.getByRole("switch", { name: "启用或停用策略 AI 专用" }));
    await waitFor(() => expect(applyOverridesMock).toHaveBeenCalledTimes(1));
    expect(applyOverridesMock.mock.calls[0][0].policies[0].enabled).toBe(false);

    await user.click(screen.getByRole("button", { name: "上移策略 引用组 优先级" }));
    await waitFor(() => expect(applyOverridesMock).toHaveBeenCalledTimes(2));
    expect(applyOverridesMock.mock.calls[1][0].policies[0].id).toBe("pol-ref00002");
  });

  it("opens clean create editor and leaves zero dirty data on cancel", async () => {
    const user = userEvent.setup();
    render(<PoliciesPage />);

    await user.click(screen.getByRole("button", { name: "新建策略" }));
    expect(screen.getByRole("heading", { name: "新建策略" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "返回策略列表" })).toBeTruthy();
    expect(screen.queryByRole("switch", { name: "启用或停用此策略" })).toBeNull();

    const nameInput = screen.getByLabelText("名称");
    await user.clear(nameInput);
    await user.type(nameInput, "临时测试策略");

    await user.click(screen.getByRole("button", { name: "返回策略列表" }));
    expect(screen.queryByText("临时测试策略")).toBeNull();
    expect(screen.getByRole("heading", { name: "策略组" })).toBeTruthy();
    expect(useAppStore.getState().policySaved.policies).toHaveLength(2);
    expect(applyOverridesMock).not.toHaveBeenCalled();
  });

  it("creates new policies as disabled by default without an enabled toggle in the editor", async () => {
    const user = userEvent.setup();
    applyOverridesMock.mockResolvedValueOnce({
      applied: true,
      diagnostics: [],
      summaries: [],
      revision: 6,
    });

    render(<PoliciesPage />);
    await user.click(screen.getByRole("button", { name: "新建策略" }));
    expect(screen.queryByRole("switch", { name: "启用或停用此策略" })).toBeNull();

    const nameInput = screen.getByLabelText("名称");
    await user.clear(nameInput);
    await user.type(nameInput, "新建默认禁用策略");
    await user.click(screen.getByRole("button", { name: "保存并应用" }));

    await waitFor(() => expect(applyOverridesMock).toHaveBeenCalledTimes(1));
    const submitted = applyOverridesMock.mock.calls[0][0] as OverrideFileV2;
    const created = submitted.policies.find((p) => p.name === "新建默认禁用策略");
    expect(created).toBeTruthy();
    expect(created?.enabled).toBe(false);
  });

  it("preserves egress mode drafts, supports multi-group merging and custom rule CRUD on Save & Apply", async () => {
    const user = userEvent.setup();
    applyOverridesMock.mockResolvedValueOnce({
      applied: true,
      diagnostics: [],
      summaries: [],
      revision: 3,
    });

    render(<PoliciesPage />);
    await user.click(screen.getByRole("button", { name: "编辑策略 AI 专用" }));

    expect(screen.getByText("核心未运行，未包含远程节点集中的节点")).toBeTruthy();
    expect(screen.getByText("含自定义正则，完整命中结果以应用重载后为准")).toBeTruthy();

    // Preserves filter regex whitespace & preserves filter state across mode switch
    const regexInput = screen.getByLabelText("自定义包含正则（customFilter）") as HTMLInputElement;
    await user.clear(regexInput);
    await user.type(regexInput, "IEPL | IPLC");
    expect(regexInput.value).toBe("IEPL | IPLC");

    await user.click(screen.getByRole("radio", { name: "手动挑选" }));
    await user.click(screen.getByRole("radio", { name: "按条件筛选" }));
    expect(
      (screen.getByLabelText("自定义包含正则（customFilter）") as HTMLInputElement).value
    ).toBe("IEPL | IPLC");

    await user.type(screen.getByLabelText("添加包含关键词"), "SG{Enter}");
    expect(screen.getByText("SG")).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "添加 Claude" }));

    await user.click(screen.getByRole("radio", { name: /自定义规则/ }));
    await user.click(screen.getByRole("button", { name: "添加规则" }));
    await user.type(screen.getByPlaceholderText("例如：openai.com"), "cursor.sh");
    await user.type(screen.getByLabelText("附加修饰符（逗号分隔，可选）"), "no-resolve");
    await user.click(screen.getByRole("button", { name: "确定" }));

    await user.click(screen.getByRole("button", { name: "保存并应用" }));
    await waitFor(() => expect(applyOverridesMock).toHaveBeenCalledTimes(1));

    const submitted = applyOverridesMock.mock.calls[0][0] as OverrideFileV2;
    const savedAi = submitted.policies.find((p) => p.id === "pol-ai000001");
    expect(savedAi?.egress).toMatchObject({
      kind: "filter",
      include: ["US", "SG"],
      customFilter: "IEPL | IPLC",
    });
    expect(savedAi?.mergedGroups.length).toBeGreaterThanOrEqual(2);
    expect(
      submitted.rules.some(
        (r) =>
          r.condition === "DOMAIN-SUFFIX,cursor.sh" &&
          r.modifiers.includes("no-resolve") &&
          r.target.kind === "policy" &&
          r.target.id === "pol-ai000001"
      )
    ).toBe(true);
  });

  it("keeps editor open and displays runtimeError when save fails", async () => {
    const user = userEvent.setup();
    useAppStore.setState({ selectedPolicyId: "pol-ai000001" });
    render(<PoliciesPage />);

    const nameInput = screen.getByLabelText("名称");
    await user.clear(nameInput);
    await user.type(nameInput, "AI 改名");

    applyOverridesMock.mockResolvedValueOnce({
      applied: false,
      diagnostics: [],
      summaries: [],
      runtimeError: { code: "runtime-config-invalid", message: "mihomo -t failed" },
    });

    await user.click(screen.getByRole("button", { name: "保存并应用" }));
    await waitFor(() => expect(applyOverridesMock).toHaveBeenCalledTimes(1));
    expect((screen.getByLabelText("名称") as HTMLInputElement).value).toBe("AI 改名");
    expect(screen.getByText("mihomo -t failed")).toBeTruthy();
  });

  it("picks existing profile rule and auto-enables reassigned disabled custom rule on Save & Apply", async () => {
    const user = userEvent.setup();
    const withDisabledRule: OverrideFileV2 = {
      ...sampleOverrides,
      rules: [
        ...sampleOverrides.rules,
        {
          id: "rule-off00002",
          condition: "DOMAIN-SUFFIX,disabled-custom.example",
          target: { kind: "builtin", name: "DIRECT" },
          modifiers: [],
          enabled: false,
        },
      ],
    };
    useAppStore.setState({
      policySaved: withDisabledRule,
      policyDraft: withDisabledRule,
      selectedPolicyId: "pol-ai000001",
    });
    applyOverridesMock.mockResolvedValueOnce({
      applied: true,
      diagnostics: [],
      summaries: [],
      revision: 5,
    });

    render(<PoliciesPage />);
    await user.click(screen.getByRole("radio", { name: /选择已有规则/ }));

    await user.click(
      screen.getByRole("button", { name: "添加 DOMAIN-SUFFIX,disabled-custom.example" })
    );
    await user.click(screen.getByRole("button", { name: "添加 DOMAIN-SUFFIX,claude.ai" }));

    await user.click(screen.getByRole("button", { name: "保存并应用" }));
    await waitFor(() => expect(applyOverridesMock).toHaveBeenCalledTimes(1));

    const submitted = applyOverridesMock.mock.calls[0][0] as OverrideFileV2;
    const savedAi = submitted.policies.find((p) => p.id === "pol-ai000001");
    expect(savedAi?.matchedRules.some((r) => r.condition === "DOMAIN-SUFFIX,claude.ai")).toBe(true);
    const reassigned = submitted.rules.find((r) => r.id === "rule-off00002");
    expect(reassigned?.target).toEqual({ kind: "policy", id: "pol-ai000001" });
    expect(reassigned?.enabled).toBe(true);
  });

  it("shows delete confirmation with referrers and cascade-empty warning", async () => {
    const user = userEvent.setup();
    applyOverridesMock.mockResolvedValueOnce({
      applied: true,
      diagnostics: [],
      summaries: [],
      revision: 4,
    });
    render(<PoliciesPage />);

    await user.click(screen.getByRole("button", { name: "删除策略 AI 专用" }));
    const dialog = screen.getByRole("dialog", { name: "删除策略「AI 专用」？" });
    expect(dialog.textContent).toContain("引用组");
    expect(dialog.textContent).toContain("空成员列表");
    await user.click(screen.getByRole("button", { name: "确认删除" }));
    await waitFor(() => expect(applyOverridesMock).toHaveBeenCalledTimes(1));
    expect(
      (applyOverridesMock.mock.calls[0][0] as OverrideFileV2).policies.some(
        (p) => p.id === "pol-ai000001"
      )
    ).toBe(false);
  });

  it("lists only profile staticNodes (never Mihomo built-ins) in manual picker when core is running", async () => {
    const user = userEvent.setup();
    useAppStore.setState({
      coreRunning: true,
      nodes: {
        COMPATIBLE: { name: "COMPATIBLE", type: "Compatible", udp: false, delay: null },
        DIRECT: { name: "DIRECT", type: "Direct", udp: false, delay: null },
        GLOBAL: { name: "GLOBAL", type: "Selector", udp: false, delay: null },
        PASS: { name: "PASS", type: "Pass", udp: false, delay: null },
        "PASS-RULE": { name: "PASS-RULE", type: "PassRule", udp: false, delay: null },
        REJECT: { name: "REJECT", type: "Reject", udp: false, delay: null },
        "REJECT-DROP": { name: "REJECT-DROP", type: "RejectDrop", udp: false, delay: null },
        "HK-01": { name: "HK-01", type: "Shadowsocks", udp: true, delay: 42 },
      },
      selectedPolicyId: "pol-ai000001",
    });

    render(<PoliciesPage />);
    await user.click(screen.getByRole("radio", { name: "手动挑选" }));

    expect(screen.getByText("HK-01")).toBeTruthy();
    expect(screen.getByText("US-01")).toBeTruthy();
    expect(screen.getByText("42 ms")).toBeTruthy();
    for (const builtin of [
      "COMPATIBLE",
      "DIRECT",
      "GLOBAL",
      "PASS",
      "PASS-RULE",
      "REJECT",
      "REJECT-DROP",
    ]) {
      expect(screen.queryByText(builtin)).toBeNull();
    }
  });

  it("shows provider-only hint in manual picker and lets user switch back to filter mode", async () => {
    const user = userEvent.setup();
    const providerOnlyWorkspace: PolicyWorkspace = {
      ...baseWorkspace,
      topology: {
        ...baseWorkspace.topology,
        staticNodes: [],
        hasProxyProviders: true,
        proxyProviderKeys: ["prov-a"],
      },
    };
    getPolicyWorkspaceMock.mockResolvedValue(providerOnlyWorkspace);
    useAppStore.setState({
      coreRunning: true,
      nodes: {
        COMPATIBLE: { name: "COMPATIBLE", type: "Compatible", udp: false, delay: null },
        DIRECT: { name: "DIRECT", type: "Direct", udp: false, delay: null },
        GLOBAL: { name: "GLOBAL", type: "Selector", udp: false, delay: null },
        PASS: { name: "PASS", type: "Pass", udp: false, delay: null },
        "PASS-RULE": { name: "PASS-RULE", type: "PassRule", udp: false, delay: null },
        REJECT: { name: "REJECT", type: "Reject", udp: false, delay: null },
      },
      policyWorkspace: providerOnlyWorkspace,
      selectedPolicyId: "pol-ai000001",
    });

    render(<PoliciesPage />);
    await user.click(screen.getByRole("radio", { name: "手动挑选" }));

    expect(
      screen.getByText(
        "当前订阅仅包含远程节点集（proxy-providers），Mihomo 不支持手动指定节点，请改用「按条件筛选」。"
      )
    ).toBeTruthy();
    expect(screen.queryByText("GLOBAL")).toBeNull();

    await user.click(screen.getByRole("button", { name: "切换到按条件筛选" }));
    expect(screen.getByLabelText("添加包含关键词")).toBeTruthy();
  });

  it("shows multiplier nodes by default, hides info nodes, and supports batch select/deselect/clear in manual picker", async () => {
    const user = userEvent.setup();
    const workspaceWithMultipliers: PolicyWorkspace = {
      ...baseWorkspace,
      topology: {
        ...baseWorkspace.topology,
        staticNodes: [
          "剩余 143.07 GB · 01-01 发放新流量 | 其中 43.40 GB 于 01-01 到期",
          "中国香港-HK-1-流量倍率:0.7",
          "中国香港-HK-2-流量倍率:0.7",
          "荷兰-NL-1-流量倍率:0.5",
        ],
      },
    };
    getPolicyWorkspaceMock.mockResolvedValue(workspaceWithMultipliers);
    useAppStore.setState({
      policyWorkspace: workspaceWithMultipliers,
      selectedPolicyId: "pol-ai000001",
    });

    render(<PoliciesPage />);
    await user.click(screen.getByRole("radio", { name: "手动挑选" }));

    expect(screen.getByText("中国香港-HK-1-流量倍率:0.7")).toBeTruthy();
    expect(screen.getByText("荷兰-NL-1-流量倍率:0.5")).toBeTruthy();
    expect(screen.queryByText(/发放新流量/)).toBeNull();

    await user.type(screen.getByPlaceholderText("搜索节点…"), "香港");
    await user.click(screen.getByRole("button", { name: "全选当前 (2)" }));
    expect(screen.getByText("已选 2 个（有序）")).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "取消当前" }));
    expect(screen.getByText("已选 0 个（有序）")).toBeTruthy();

    await user.clear(screen.getByPlaceholderText("搜索节点…"));
    await user.click(screen.getByRole("button", { name: "全选当前 (3)" }));
    expect(screen.getByText("已选 3 个（有序）")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "清空" }));
    expect(screen.getByText("已选 0 个（有序）")).toBeTruthy();
  });

  it("shows info nodes in the manual picker when info-node filtering is off", async () => {
    const user = userEvent.setup();
    const workspaceWithInfoNode: PolicyWorkspace = {
      ...baseWorkspace,
      topology: {
        ...baseWorkspace.topology,
        staticNodes: ["HK-01", "剩余流量：100GB"],
      },
    };
    getPolicyWorkspaceMock.mockResolvedValue(workspaceWithInfoNode);
    useAppStore.setState({
      filterInfoNodes: false,
      policyWorkspace: workspaceWithInfoNode,
      selectedPolicyId: "pol-ai000001",
    });

    render(<PoliciesPage />);
    await user.click(screen.getByRole("radio", { name: "手动挑选" }));

    expect(screen.getByText("剩余流量：100GB")).toBeTruthy();
  });

  it("displays all rules beyond 60 when expanding a profile policy group", async () => {
    const user = userEvent.setup();
    const manyRules = Array.from({ length: 85 }, (_, idx) => ({
      condition: `DOMAIN-SUFFIX,service-${idx + 1}.example.com`,
      modifiers: [],
    }));
    const workspaceWithManyRules: PolicyWorkspace = {
      ...baseWorkspace,
      topology: {
        ...baseWorkspace.topology,
        profileRulesByTarget: {
          ...baseWorkspace.topology.profileRulesByTarget,
          OpenAI: manyRules,
        },
      },
    };
    getPolicyWorkspaceMock.mockResolvedValue(workspaceWithManyRules);
    useAppStore.setState({
      policyWorkspace: workspaceWithManyRules,
      selectedPolicyId: "pol-ai000001",
    });

    render(<PoliciesPage />);
    await user.click(screen.getByRole("button", { name: "OpenAI" }));

    expect(screen.getByText("DOMAIN-SUFFIX,service-1.example.com")).toBeTruthy();
    expect(screen.getByText("DOMAIN-SUFFIX,service-85.example.com")).toBeTruthy();
  });

  it("expands nested profile sub-groups like Auto to display rules inherited from parent group", async () => {
    const user = userEvent.setup();
    const nestedWorkspace: PolicyWorkspace = {
      ...baseWorkspace,
      topology: {
        ...baseWorkspace.topology,
        mainGroup: "Proxy",
        sources: [
          {
            ...baseWorkspace.topology.sources[0],
            exitGroup: "Proxy",
            groups: [
              { original: "Proxy", resolved: "Proxy" },
              { original: "Auto", resolved: "Auto" },
            ],
          },
        ],
        groupNames: ["Proxy", "Auto"],
        groupMembers: { Proxy: ["Auto", "HK-01"], Auto: ["HK-01", "US-01"] },
        profileRulesByTarget: {
          Proxy: [
            { condition: "DOMAIN-SUFFIX,google.com", modifiers: [] },
            { condition: "MATCH", modifiers: [] },
          ],
        },
      },
    };
    getPolicyWorkspaceMock.mockResolvedValue(nestedWorkspace);
    useAppStore.setState({
      policyWorkspace: nestedWorkspace,
      selectedPolicyId: "pol-ai000001",
    });

    render(<PoliciesPage />);
    expect(screen.getByText("经由 Proxy · 2 条规则")).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "Auto" }));
    expect(
      screen.getByText("继承自 Proxy（该嵌套策略组无直接规则，需合并上级策略组以接管这些规则）")
    ).toBeTruthy();
    expect(screen.getByText("DOMAIN-SUFFIX,google.com")).toBeTruthy();
    expect(screen.getByText("MATCH")).toBeTruthy();

    // Clicking "选上级" on Auto merges the parent group Proxy (which actually owns the rules).
    await user.click(screen.getByRole("button", { name: "选上级 Proxy" }));
    expect(screen.getByRole("button", { name: "已选上级 Proxy" })).toBeTruthy();
    expect(screen.getByText("已选 2 个组（共 2 条规则）")).toBeTruthy();
  });

  it("preserves untouched rule order when saving an edited policy", async () => {
    const user = userEvent.setup();
    const interleaved: OverrideFileV2 = {
      ...sampleOverrides,
      rules: [
        {
          id: "rule-own00001",
          condition: "DOMAIN-SUFFIX,one.example",
          target: { kind: "policy", id: "pol-ai000001" },
          modifiers: [],
          enabled: true,
        },
        {
          id: "rule-ind00002",
          condition: "DOMAIN-SUFFIX,independent.example",
          target: { kind: "builtin", name: "DIRECT" },
          modifiers: [],
          enabled: true,
        },
        {
          id: "rule-own00003",
          condition: "DOMAIN-SUFFIX,three.example",
          target: { kind: "policy", id: "pol-ai000001" },
          modifiers: [],
          enabled: true,
        },
      ],
    };
    useAppStore.setState({ policySaved: interleaved, policyDraft: interleaved });
    applyOverridesMock.mockResolvedValueOnce({
      applied: true,
      diagnostics: [],
      summaries: [],
      revision: 9,
    });
    render(<PoliciesPage />);

    await user.click(screen.getByRole("button", { name: "编辑策略 AI 专用" }));
    const nameInput = screen.getByLabelText("名称");
    await user.clear(nameInput);
    await user.type(nameInput, "AI 专用改");
    await user.click(screen.getByRole("button", { name: "保存并应用" }));
    await waitFor(() => expect(applyOverridesMock).toHaveBeenCalledTimes(1));
    const submitted = applyOverridesMock.mock.calls[0][0] as OverrideFileV2;
    expect(submitted.rules.map((r) => r.id)).toEqual([
      "rule-own00001",
      "rule-ind00002",
      "rule-own00003",
    ]);
  });

  it("surfaces an external override change while the editor is open and lets the user reload", async () => {
    const user = userEvent.setup();
    render(<PoliciesPage />);
    await user.click(screen.getByRole("button", { name: "编辑策略 AI 专用" }));

    const external = {
      ...sampleOverrides,
      policies: sampleOverrides.policies.map((p) =>
        p.id === "pol-ai000001" ? { ...p, name: "AI 外部更新" } : p
      ),
    };
    act(() => {
      useAppStore.setState({ policySaved: external });
    });

    expect(await screen.findByText("配置已在别处更新，当前仍有未应用草稿")).toBeTruthy();
    expect((screen.getByRole("button", { name: "保存并应用" }) as HTMLButtonElement).disabled).toBe(
      true
    );
    await user.click(screen.getByRole("button", { name: "加载最新配置" }));
    expect((screen.getByLabelText("名称") as HTMLInputElement).value).toBe("AI 外部更新");
    expect((screen.getByRole("button", { name: "保存并应用" }) as HTMLButtonElement).disabled).toBe(
      false
    );
  });

  it("runs live validation while creating a default-disabled policy and does not leak rejected diagnostics on cancel", async () => {
    const user = userEvent.setup();
    render(<PoliciesPage />);

    await user.click(screen.getByRole("button", { name: "新建策略" }));
    const nameInput = screen.getByLabelText("名称");
    await user.clear(nameInput);
    await user.type(nameInput, "AI 专用");

    // Duplicate name is caught immediately even though new policy defaults to disabled.
    expect(screen.getByText("存在重复的策略名称：AI 专用")).toBeTruthy();
    expect((screen.getByRole("button", { name: "保存并应用" }) as HTMLButtonElement).disabled).toBe(
      true
    );

    // Fix name, then simulate server validation failure & cancel -> list must stay clean.
    await user.clear(nameInput);
    await user.type(nameInput, "新策略测试");
    applyOverridesMock.mockResolvedValueOnce({
      applied: false,
      diagnostics: [
        {
          code: "policy-name-invalid",
          severity: "error",
          owner: { kind: "policy", id: "pol-ai000001" },
          field: "name",
          params: {},
          message: "server error",
        },
      ],
      summaries: [],
    });
    await user.click(screen.getByRole("button", { name: "保存并应用" }));
    await waitFor(() => expect(applyOverridesMock).toHaveBeenCalledTimes(1));

    await user.click(screen.getByRole("button", { name: "返回策略列表" }));
    expect(screen.queryByText("有错误")).toBeNull();
  });

  it("applies scenario presets in create mode, fills name/egress/rules, deduplicates existing rules, and saves", async () => {
    const user = userEvent.setup();
    applyOverridesMock.mockResolvedValueOnce({
      applied: true,
      diagnostics: [],
      summaries: [],
      revision: 10,
    });

    render(<PoliciesPage />);
    await user.click(screen.getByRole("button", { name: "新建策略" }));

    await user.click(screen.getByRole("button", { name: "AI" }));

    expect((screen.getByLabelText("名称") as HTMLInputElement).value).toBe("AI 服务");
    expect(screen.getByText("DOMAIN-SUFFIX,openai.com")).toBeTruthy();
    expect(screen.getByText("DOMAIN-SUFFIX,claude.ai")).toBeTruthy();
    expect(screen.queryByText("DOMAIN-SUFFIX,chatgpt.com")).toBeNull();
    expect(screen.getByRole("button", { name: "移除关键词 美国" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "移除关键词 US" })).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "流媒体" }));
    expect((screen.getByLabelText("名称") as HTMLInputElement).value).toBe("流媒体");
    expect(screen.getByText("DOMAIN-SUFFIX,netflix.com")).toBeTruthy();
    expect(screen.queryByText("DOMAIN-SUFFIX,openai.com")).toBeNull();

    await user.click(screen.getByRole("button", { name: "AI" }));
    await user.click(screen.getByRole("button", { name: "保存并应用" }));

    await waitFor(() => expect(applyOverridesMock).toHaveBeenCalledTimes(1));
    const submitted = applyOverridesMock.mock.calls[0][0] as OverrideFileV2;
    const created = submitted.policies.find((p) => p.name === "AI 服务");
    expect(created).toBeTruthy();
    expect(created?.enabled).toBe(false);
    expect(created?.egress).toEqual({
      kind: "filter",
      include: ["美国", "US", "日本", "JP", "新加坡", "SG"],
      exclude: ["香港", "HK", "Hong"],
    });
    expect(created?.scheduler).toEqual({ kind: "url-test", interval: 600, tolerance: 150 });
    const owned = submitted.rules.filter(
      (r) => r.target.kind === "policy" && r.target.id === created?.id
    );
    expect(owned).toHaveLength(9);
    expect(owned.some((r) => r.condition === "DOMAIN-SUFFIX,openai.com")).toBe(true);
    expect(owned.some((r) => r.condition === "DOMAIN-SUFFIX,chatgpt.com")).toBe(false);
  });
});
