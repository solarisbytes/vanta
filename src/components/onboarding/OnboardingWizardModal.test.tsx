import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { SCENARIO_PRESETS } from "@/lib/policyTemplates";
import type { OverrideFileV2, PolicyWorkspace, ProfileMeta } from "@/types/vanta";

const { runEgressDiagnostics } = vi.hoisted(() => ({
  runEgressDiagnostics: vi.fn(),
}));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return { ...actual, runEgressDiagnostics };
});

import { useAppStore } from "@/stores/useAppStore";
import { OnboardingWizardModal } from "./OnboardingWizardModal";

const EMPTY_OVERRIDES: OverrideFileV2 = { version: 2, policies: [], rules: [] };

const SAMPLE_PROFILE: ProfileMeta = {
  id: "p1",
  name: "Main Subscription",
  type: "remote",
  url: "https://example.com/sub",
  updatedAt: 1767225600000,
  usedBytes: 0,
  totalBytes: 0,
  nodeCount: 24,
  ruleCount: 300,
  yamlPreview: "",
};

const initialActions = {
  setMode: useAppStore.getState().setMode,
  startCore: useAppStore.getState().startCore,
  toggleSystemProxy: useAppStore.getState().toggleSystemProxy,
  toggleTun: useAppStore.getState().toggleTun,
  commitPolicyOverrides: useAppStore.getState().commitPolicyOverrides,
  loadPolicyWorkspace: useAppStore.getState().loadPolicyWorkspace,
  openAddProfileModal: useAppStore.getState().openAddProfileModal,
  setOnboardingCompleted: useAppStore.getState().setOnboardingCompleted,
};

function makeSuccessStartCore() {
  return vi.fn().mockImplementation(async () => {
    useAppStore.setState({ coreRunning: true, lastError: null });
  });
}

function makeSuccessToggleSystemProxy() {
  return vi.fn().mockImplementation(async (next?: boolean) => {
    useAppStore.setState({ systemProxy: next ?? true });
  });
}

function makeSuccessToggleTun() {
  return vi.fn().mockImplementation(async (next?: boolean) => {
    useAppStore.setState({ tunEnabled: next ?? true });
  });
}

beforeEach(() => {
  runEgressDiagnostics.mockReset();
  runEgressDiagnostics.mockResolvedValue(null);
  useAppStore.setState({
    ...initialActions,
    loadPolicyWorkspace: vi.fn().mockResolvedValue(undefined),
    profiles: [],
    activeProfileId: "",
    composition: { sources: [] },
    coreRunning: false,
    lastError: null,
    binaryFound: true,
    mode: "rule",
    systemProxy: false,
    tunEnabled: false,
    tunSupported: true,
    serviceInstalled: false,
    overridesHydrated: true,
    policySaved: EMPTY_OVERRIDES,
    policyDraft: EMPTY_OVERRIDES,
    policyWorkspace: null,
    policyLastRuntimeError: null,
    onboardingCompleted: false,
    onboardingOpen: true,
    toasts: [],
  });
});

describe("OnboardingWizardModal", () => {
  it("guides through 3 steps, opens AddProfileModal, and preserves step across suspension", async () => {
    const user = userEvent.setup();
    const openAddProfileModal = vi.fn();
    const onClose = vi.fn();
    useAppStore.setState({ openAddProfileModal });

    const { rerender } = render(<OnboardingWizardModal open suspended={false} onClose={onClose} />);

    expect(screen.getByText("第 1 / 3 步")).toBeTruthy();
    const nextBtn = screen.getByRole("button", { name: "下一步" });
    expect((nextBtn as HTMLButtonElement).disabled).toBe(true);

    await user.click(screen.getByRole("button", { name: "导入订阅配置" }));
    expect(openAddProfileModal).toHaveBeenCalledTimes(1);

    useAppStore.setState({
      profiles: [SAMPLE_PROFILE],
      activeProfileId: SAMPLE_PROFILE.id,
    });
    rerender(<OnboardingWizardModal open suspended onClose={onClose} />);
    expect(screen.queryByRole("dialog")).toBeNull();

    rerender(<OnboardingWizardModal open suspended={false} onClose={onClose} />);
    expect(screen.getByText("第 1 / 3 步")).toBeTruthy();
    expect(screen.getByText("已导入 1 个配置")).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "下一步" }));
    expect(screen.getByText("第 2 / 3 步")).toBeTruthy();

    rerender(<OnboardingWizardModal open suspended onClose={onClose} />);
    rerender(<OnboardingWizardModal open suspended={false} onClose={onClose} />);
    expect(screen.getByText("第 2 / 3 步")).toBeTruthy();
  });

  it("disables TUN when tunSupported is false and applies mode, scenario presets, core start, and takeover", async () => {
    const user = userEvent.setup();
    const setMode = vi.fn().mockResolvedValue(undefined);
    const startCore = makeSuccessStartCore();
    const toggleSystemProxy = makeSuccessToggleSystemProxy();
    const toggleTun = makeSuccessToggleTun();
    let committedOverrides: OverrideFileV2 | null = null;
    const commitPolicyOverrides = vi.fn().mockImplementation(async (next) => {
      committedOverrides =
        typeof next === "function"
          ? next({ policySaved: EMPTY_OVERRIDES, policyDraft: EMPTY_OVERRIDES })
          : next;
      return { applied: true, diagnostics: [] };
    });
    const setOnboardingCompleted = vi.fn();
    const onClose = vi.fn();

    useAppStore.setState({
      profiles: [SAMPLE_PROFILE],
      activeProfileId: SAMPLE_PROFILE.id,
      tunSupported: false,
      overridesHydrated: true,
      setMode,
      startCore,
      toggleSystemProxy,
      toggleTun,
      commitPolicyOverrides,
      setOnboardingCompleted,
    });

    render(<OnboardingWizardModal open suspended={false} onClose={onClose} />);

    await user.click(screen.getByRole("button", { name: "下一步" }));
    expect(screen.getByText("第 2 / 3 步")).toBeTruthy();

    const tunCard = screen.getByRole("button", { name: /增强模式（TUN）/ });
    expect((tunCard as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText("当前系统不支持 TUN 模式，将使用系统代理")).toBeTruthy();

    await user.click(screen.getByRole("button", { name: /看不懂？对比说明/ }));
    expect(screen.getByText(/日常推荐「规则」模式/)).toBeTruthy();

    await user.click(screen.getByRole("button", { name: /全局/ }));
    await user.click(screen.getByRole("button", { name: /AI 服务/ }));
    await user.click(screen.getByRole("button", { name: /流媒体/ }));

    await user.click(screen.getByRole("button", { name: "下一步" }));
    expect(screen.getByText("第 3 / 3 步")).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "应用并连接" }));

    await waitFor(() => expect(toggleSystemProxy).toHaveBeenCalledWith(true));
    expect(setMode).toHaveBeenCalledWith("global");
    expect(commitPolicyOverrides).toHaveBeenCalledTimes(1);
    expect(committedOverrides).not.toBeNull();
    expect(committedOverrides!.policies).toHaveLength(2);
    expect(committedOverrides!.rules.length).toBeGreaterThan(10);
    expect(startCore).toHaveBeenCalledTimes(1);
    expect(toggleTun).not.toHaveBeenCalled();

    await user.click(screen.getByRole("button", { name: "完成" }));
    expect(setOnboardingCompleted).toHaveBeenCalledWith(true);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("handles scenario preset commit rejection gracefully without blocking core start", async () => {
    const user = userEvent.setup();
    const setMode = vi.fn().mockResolvedValue(undefined);
    const startCore = makeSuccessStartCore();
    const toggleSystemProxy = makeSuccessToggleSystemProxy();
    const commitPolicyOverrides = vi
      .fn()
      .mockRejectedValue(new Error("override validation failed"));

    useAppStore.setState({
      profiles: [SAMPLE_PROFILE],
      activeProfileId: SAMPLE_PROFILE.id,
      setMode,
      startCore,
      toggleSystemProxy,
      commitPolicyOverrides,
    });

    render(<OnboardingWizardModal open suspended={false} onClose={vi.fn()} />);

    await user.click(screen.getByRole("button", { name: "下一步" }));
    await user.click(screen.getByRole("button", { name: /游戏加速/ }));
    await user.click(screen.getByRole("button", { name: "下一步" }));
    await user.click(screen.getByRole("button", { name: "应用并连接" }));

    await waitFor(() => expect(screen.getByText("override validation failed")).toBeTruthy());
    expect(startCore).toHaveBeenCalledTimes(1);
    expect(toggleSystemProxy).toHaveBeenCalledWith(true);
  });

  it("does not enable system proxy or TUN when startCore fails and surfaces error alert", async () => {
    const user = userEvent.setup();
    const setMode = vi.fn().mockResolvedValue(undefined);
    const startCore = vi.fn().mockImplementation(async () => {
      useAppStore.setState({
        coreRunning: false,
        lastError: "mihomo binary failed to bind port 7897",
      });
    });
    const toggleSystemProxy = makeSuccessToggleSystemProxy();
    const toggleTun = makeSuccessToggleTun();

    useAppStore.setState({
      profiles: [SAMPLE_PROFILE],
      activeProfileId: SAMPLE_PROFILE.id,
      setMode,
      startCore,
      toggleSystemProxy,
      toggleTun,
    });

    render(<OnboardingWizardModal open suspended={false} onClose={vi.fn()} />);

    await user.click(screen.getByRole("button", { name: "下一步" }));
    await user.click(screen.getByRole("button", { name: "下一步" }));
    await user.click(screen.getByRole("button", { name: "应用并连接" }));

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("mihomo binary failed to bind port 7897");
    expect(startCore).toHaveBeenCalledTimes(1);
    expect(toggleSystemProxy).not.toHaveBeenCalled();
    expect(toggleTun).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "应用并连接" })).toBeTruthy();
  });

  it("shows fallback coreStartFailed alert when startCore fails without lastError", async () => {
    const user = userEvent.setup();
    const setMode = vi.fn().mockResolvedValue(undefined);
    const startCore = vi.fn().mockResolvedValue(undefined);
    const toggleSystemProxy = makeSuccessToggleSystemProxy();
    const toggleTun = makeSuccessToggleTun();

    useAppStore.setState({
      profiles: [SAMPLE_PROFILE],
      activeProfileId: SAMPLE_PROFILE.id,
      setMode,
      startCore,
      toggleSystemProxy,
      toggleTun,
    });

    render(<OnboardingWizardModal open suspended={false} onClose={vi.fn()} />);

    await user.click(screen.getByRole("button", { name: "下一步" }));
    await user.click(screen.getByRole("button", { name: "下一步" }));
    await user.click(screen.getByRole("button", { name: "应用并连接" }));

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("内核启动失败");
    expect(toggleSystemProxy).not.toHaveBeenCalled();
    expect(toggleTun).not.toHaveBeenCalled();
  });

  it("keeps retry action visible and shows error alert when TUN takeover is cancelled or fails", async () => {
    const user = userEvent.setup();
    const setMode = vi.fn().mockResolvedValue(undefined);
    const startCore = makeSuccessStartCore();
    const toggleSystemProxy = makeSuccessToggleSystemProxy();
    const toggleTun = vi.fn().mockResolvedValue(undefined);

    useAppStore.setState({
      profiles: [SAMPLE_PROFILE],
      activeProfileId: SAMPLE_PROFILE.id,
      tunSupported: true,
      setMode,
      startCore,
      toggleSystemProxy,
      toggleTun,
    });

    render(<OnboardingWizardModal open suspended={false} onClose={vi.fn()} />);

    await user.click(screen.getByRole("button", { name: "下一步" }));
    await user.click(screen.getByRole("button", { name: /增强模式（TUN）/ }));
    await user.click(screen.getByRole("button", { name: "下一步" }));
    await user.click(screen.getByRole("button", { name: "应用并连接" }));

    await waitFor(() => expect(toggleTun).toHaveBeenCalledWith(true));
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("增强模式（TUN）开启失败");
    expect(screen.getByRole("button", { name: "应用并连接" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "重新应用" })).toBeNull();
  });

  it("keeps retry action visible and shows error alert when system proxy takeover fails", async () => {
    const user = userEvent.setup();
    const setMode = vi.fn().mockResolvedValue(undefined);
    const startCore = makeSuccessStartCore();
    const toggleSystemProxy = vi.fn().mockResolvedValue(undefined);

    useAppStore.setState({
      profiles: [SAMPLE_PROFILE],
      activeProfileId: SAMPLE_PROFILE.id,
      setMode,
      startCore,
      toggleSystemProxy,
    });

    render(<OnboardingWizardModal open suspended={false} onClose={vi.fn()} />);

    await user.click(screen.getByRole("button", { name: "下一步" }));
    await user.click(screen.getByRole("button", { name: "下一步" }));
    await user.click(screen.getByRole("button", { name: "应用并连接" }));

    await waitFor(() => expect(toggleSystemProxy).toHaveBeenCalledWith(true));
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("系统代理开启失败");
    expect(screen.getByRole("button", { name: "应用并连接" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "重新应用" })).toBeNull();
  });

  it("surfaces store lastError in error alert when takeover fails with detail", async () => {
    const user = userEvent.setup();
    const setMode = vi.fn().mockResolvedValue(undefined);
    const startCore = makeSuccessStartCore();
    const toggleSystemProxy = vi.fn().mockImplementation(async () => {
      useAppStore.setState({
        systemProxy: false,
        lastError: "networksetup returned permission denied",
      });
    });

    useAppStore.setState({
      profiles: [SAMPLE_PROFILE],
      activeProfileId: SAMPLE_PROFILE.id,
      setMode,
      startCore,
      toggleSystemProxy,
    });

    render(<OnboardingWizardModal open suspended={false} onClose={vi.fn()} />);

    await user.click(screen.getByRole("button", { name: "下一步" }));
    await user.click(screen.getByRole("button", { name: "下一步" }));
    await user.click(screen.getByRole("button", { name: "应用并连接" }));

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("networksetup returned permission denied");
    expect(screen.getByRole("button", { name: "应用并连接" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "重新应用" })).toBeNull();
  });

  it("shows coreStartFailed alert if core stops during takeover", async () => {
    const user = userEvent.setup();
    const setMode = vi.fn().mockResolvedValue(undefined);
    const startCore = makeSuccessStartCore();
    const toggleTun = vi.fn().mockImplementation(async () => {
      useAppStore.setState({ coreRunning: false, tunEnabled: false, lastError: null });
    });

    useAppStore.setState({
      profiles: [SAMPLE_PROFILE],
      activeProfileId: SAMPLE_PROFILE.id,
      tunSupported: true,
      setMode,
      startCore,
      toggleTun,
    });

    render(<OnboardingWizardModal open suspended={false} onClose={vi.fn()} />);

    await user.click(screen.getByRole("button", { name: "下一步" }));
    await user.click(screen.getByRole("button", { name: /增强模式（TUN）/ }));
    await user.click(screen.getByRole("button", { name: "下一步" }));
    await user.click(screen.getByRole("button", { name: "应用并连接" }));

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("内核启动失败");
    expect(screen.getByRole("button", { name: "应用并连接" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "重新应用" })).toBeNull();
  });

  it("loads policyWorkspace before committing presets and avoids topology name collisions", async () => {
    const user = userEvent.setup();
    const callOrder: string[] = [];
    const workspaceWithStreaming: PolicyWorkspace = {
      topology: {
        mainGroup: "PROXY",
        sources: [],
        syntheticGroups: [{ name: "PROXY", kind: "primary" }],
        groupNames: ["PROXY", "流媒体"],
        validTargets: ["PROXY", "DIRECT", "流媒体"],
        staticNodes: ["HK-01", "US-01"],
        hasProxyProviders: false,
        proxyProviderKeys: [],
        groupMembers: {},
        profileRulesByTarget: {},
      },
      diagnostics: [],
      summaries: [],
      claimedGroups: {},
    };
    const loadPolicyWorkspace = vi.fn().mockImplementation(async () => {
      callOrder.push("loadPolicyWorkspace");
      useAppStore.setState({ policyWorkspace: workspaceWithStreaming });
    });
    let committedOverrides: OverrideFileV2 | null = null;
    const commitPolicyOverrides = vi.fn().mockImplementation(async (next) => {
      callOrder.push("commitPolicyOverrides");
      committedOverrides =
        typeof next === "function"
          ? next({ policySaved: EMPTY_OVERRIDES, policyDraft: EMPTY_OVERRIDES })
          : next;
      return { applied: true, diagnostics: [], summaries: [] };
    });
    const setMode = vi.fn().mockResolvedValue(undefined);
    const startCore = makeSuccessStartCore();
    const toggleSystemProxy = makeSuccessToggleSystemProxy();

    useAppStore.setState({
      profiles: [SAMPLE_PROFILE],
      activeProfileId: SAMPLE_PROFILE.id,
      policyWorkspace: null,
      loadPolicyWorkspace,
      commitPolicyOverrides,
      setMode,
      startCore,
      toggleSystemProxy,
    });

    render(<OnboardingWizardModal open suspended={false} onClose={vi.fn()} />);

    await user.click(screen.getByRole("button", { name: "下一步" }));
    await user.click(screen.getByRole("button", { name: /流媒体/ }));
    await user.click(screen.getByRole("button", { name: "下一步" }));
    await user.click(screen.getByRole("button", { name: "应用并连接" }));

    await waitFor(() => expect(toggleSystemProxy).toHaveBeenCalledWith(true));
    expect(callOrder).toEqual(["loadPolicyWorkspace", "commitPolicyOverrides"]);
    expect(committedOverrides).not.toBeNull();
    expect(committedOverrides!.policies).toHaveLength(1);
    expect(committedOverrides!.policies[0].name).toBe("流媒体 2");
  });

  it("shows warning and still connects when commitPolicyOverrides resolves null", async () => {
    const user = userEvent.setup();
    const setMode = vi.fn().mockResolvedValue(undefined);
    const startCore = makeSuccessStartCore();
    const toggleSystemProxy = makeSuccessToggleSystemProxy();
    const commitPolicyOverrides = vi.fn().mockResolvedValue(null);

    useAppStore.setState({
      profiles: [SAMPLE_PROFILE],
      activeProfileId: SAMPLE_PROFILE.id,
      setMode,
      startCore,
      toggleSystemProxy,
      commitPolicyOverrides,
    });

    render(<OnboardingWizardModal open suspended={false} onClose={vi.fn()} />);

    await user.click(screen.getByRole("button", { name: "下一步" }));
    await user.click(screen.getByRole("button", { name: /游戏加速/ }));
    await user.click(screen.getByRole("button", { name: "下一步" }));
    await user.click(screen.getByRole("button", { name: "应用并连接" }));

    await waitFor(() => expect(toggleSystemProxy).toHaveBeenCalledWith(true));
    expect(
      screen.getByText("场景预设应用失败，内核仍会按基础配置启动；稍后可在「策略」页调整。")
    ).toBeTruthy();
    expect(startCore).toHaveBeenCalledTimes(1);
  });

  it("shows diagnostic warning and still connects when commitPolicyOverrides resolves applied:false", async () => {
    const user = userEvent.setup();
    const setMode = vi.fn().mockResolvedValue(undefined);
    const startCore = makeSuccessStartCore();
    const toggleSystemProxy = makeSuccessToggleSystemProxy();
    const commitPolicyOverrides = vi.fn().mockResolvedValue({
      applied: false,
      diagnostics: [
        {
          code: "policy-name-collision",
          severity: "error",
          owner: { kind: "policy", id: "pol-1" },
          params: {},
          message: "策略名称与订阅组冲突",
        },
      ],
      summaries: [],
      runtimeError: null,
    });

    useAppStore.setState({
      profiles: [SAMPLE_PROFILE],
      activeProfileId: SAMPLE_PROFILE.id,
      setMode,
      startCore,
      toggleSystemProxy,
      commitPolicyOverrides,
    });

    render(<OnboardingWizardModal open suspended={false} onClose={vi.fn()} />);

    await user.click(screen.getByRole("button", { name: "下一步" }));
    await user.click(screen.getByRole("button", { name: /游戏加速/ }));
    await user.click(screen.getByRole("button", { name: "下一步" }));
    await user.click(screen.getByRole("button", { name: "应用并连接" }));

    await waitFor(() => expect(toggleSystemProxy).toHaveBeenCalledWith(true));
    expect(screen.getByText("策略名称与订阅组冲突")).toBeTruthy();
    expect(startCore).toHaveBeenCalledTimes(1);
  });

  it("skips commitPolicyOverrides when all selected preset domains already exist as enabled rules", async () => {
    const user = userEvent.setup();
    const gamingSpec = SCENARIO_PRESETS.find((spec) => spec.id === "gaming")!;
    const prefilledOverrides: OverrideFileV2 = {
      version: 2,
      policies: [],
      rules: gamingSpec.domains.map((domain, idx) => ({
        id: `rule-pre0000${idx}`,
        condition: `DOMAIN-SUFFIX,${domain}`,
        target: { kind: "mainGroup" as const },
        modifiers: [],
        enabled: true,
      })),
    };
    const setMode = vi.fn().mockResolvedValue(undefined);
    const startCore = makeSuccessStartCore();
    const toggleSystemProxy = makeSuccessToggleSystemProxy();
    const commitPolicyOverrides = vi.fn();

    useAppStore.setState({
      profiles: [SAMPLE_PROFILE],
      activeProfileId: SAMPLE_PROFILE.id,
      policySaved: prefilledOverrides,
      policyDraft: prefilledOverrides,
      setMode,
      startCore,
      toggleSystemProxy,
      commitPolicyOverrides,
    });

    render(<OnboardingWizardModal open suspended={false} onClose={vi.fn()} />);

    await user.click(screen.getByRole("button", { name: "下一步" }));
    await user.click(screen.getByRole("button", { name: /游戏加速/ }));
    await user.click(screen.getByRole("button", { name: "下一步" }));
    await user.click(screen.getByRole("button", { name: "应用并连接" }));

    await waitFor(() => expect(toggleSystemProxy).toHaveBeenCalledWith(true));
    expect(commitPolicyOverrides).not.toHaveBeenCalled();
    expect(startCore).toHaveBeenCalledTimes(1);
  });

  it("persists completion when skipped", async () => {
    const user = userEvent.setup();
    const setOnboardingCompleted = vi.fn();
    const onClose = vi.fn();
    useAppStore.setState({ setOnboardingCompleted });

    render(<OnboardingWizardModal open suspended={false} onClose={onClose} />);

    await user.click(screen.getByRole("button", { name: "稍后设置" }));
    expect(setOnboardingCompleted).toHaveBeenCalledWith(true);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("supports selecting TUN takeover and skips presets cleanly when overrides are not hydrated", async () => {
    const user = userEvent.setup();
    const setMode = vi.fn().mockResolvedValue(undefined);
    const startCore = makeSuccessStartCore();
    const toggleSystemProxy = makeSuccessToggleSystemProxy();
    const toggleTun = makeSuccessToggleTun();
    const commitPolicyOverrides = vi.fn();

    useAppStore.setState({
      profiles: [SAMPLE_PROFILE],
      activeProfileId: SAMPLE_PROFILE.id,
      tunSupported: true,
      serviceInstalled: false,
      overridesHydrated: false,
      setMode,
      startCore,
      toggleSystemProxy,
      toggleTun,
      commitPolicyOverrides,
    });

    render(<OnboardingWizardModal open suspended={false} onClose={vi.fn()} />);

    await user.click(screen.getByRole("button", { name: "下一步" }));

    expect(screen.getByText("覆写配置尚未就绪，稍后可在「策略」页添加场景预设。")).toBeTruthy();
    const aiCard = screen.getByRole("button", { name: /AI 服务/ });
    expect((aiCard as HTMLButtonElement).disabled).toBe(true);

    await user.click(screen.getByRole("button", { name: /增强模式（TUN）/ }));
    await user.click(screen.getByRole("button", { name: "下一步" }));
    await user.click(screen.getByRole("button", { name: "应用并连接" }));

    await waitFor(() => expect(toggleTun).toHaveBeenCalledWith(true));
    expect(commitPolicyOverrides).not.toHaveBeenCalled();
    expect(toggleSystemProxy).not.toHaveBeenCalled();
    expect(startCore).toHaveBeenCalledTimes(1);
  });
});
