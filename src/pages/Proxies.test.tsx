import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { getNodeHealthReport, getNodeHealthSamples } = vi.hoisted(() => ({
  getNodeHealthReport: vi.fn(),
  getNodeHealthSamples: vi.fn(),
}));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return { ...actual, getNodeHealthReport, getNodeHealthSamples };
});

import { ProxiesPage } from "@/pages/Proxies";
import { useAppStore } from "@/stores/useAppStore";
import type { NodeHealthReport, ProxyGroup, RuleItem } from "@/types/vanta";

const NOW = Date.now();

const BASE_GROUPS: ProxyGroup[] = [
  { name: "Proxy", type: "Selector", all: ["HK-01", "JP-01"], now: "HK-01" },
  { name: "Streaming", type: "Selector", all: ["HK-01", "JP-01"], now: "JP-01" },
  { name: "AUTO", type: "URLTest", all: ["HK-01", "JP-01"], now: "HK-01" },
  { name: "__vanta_src_1", type: "Selector", all: ["Hidden-Only", "HK-01"], now: "Hidden-Only" },
  { name: "OrphanSelector", type: "Selector", all: ["Orphan-Only", "HK-01"], now: "Orphan-Only" },
];

const BASE_RULES: RuleItem[] = [
  { id: 1, type: "DOMAIN-SUFFIX", payload: "netflix.com", proxy: "Streaming" },
  { id: 2, type: "DOMAIN-SUFFIX", payload: "fast.com", proxy: "AUTO" },
  { id: 3, type: "MATCH", payload: "", proxy: "Proxy" },
];

const HEALTH_REPORT: NodeHealthReport = {
  generatedAt: NOW,
  windowHours: 24,
  nodes: [
    {
      node: "HK-01",
      sampleCount: 20,
      successRate: 1,
      lastDelayMs: 60,
      p95DelayMs: 75,
      jitterMs: 5,
      lastOkAt: NOW - 5_000,
      consecutiveFailures: 0,
      groups: [
        { group: "Proxy", sampleCount: 10, successRate: 1 },
        { group: "Streaming", sampleCount: 6, successRate: 1 },
        { group: "AUTO", sampleCount: 4, successRate: 1 },
      ],
    },
    {
      node: "JP-01",
      sampleCount: 18,
      successRate: 0.95,
      lastDelayMs: 90,
      p95DelayMs: 110,
      jitterMs: 10,
      lastOkAt: NOW - 6_000,
      consecutiveFailures: 0,
      groups: [
        { group: "Proxy", sampleCount: 10, successRate: 0.95 },
        { group: "Streaming", sampleCount: 4, successRate: 0.95 },
        { group: "AUTO", sampleCount: 4, successRate: 0.95 },
      ],
    },
    {
      node: "Hidden-Only",
      sampleCount: 12,
      successRate: 0.9,
      lastDelayMs: 120,
      p95DelayMs: 140,
      jitterMs: 12,
      lastOkAt: NOW - 8_000,
      consecutiveFailures: 0,
      groups: [{ group: "__vanta_src_1", sampleCount: 12, successRate: 0.9 }],
    },
    {
      node: "Orphan-Only",
      sampleCount: 12,
      successRate: 0.85,
      lastDelayMs: 130,
      p95DelayMs: 150,
      jitterMs: 15,
      lastOkAt: NOW - 9_000,
      consecutiveFailures: 0,
      groups: [{ group: "OrphanSelector", sampleCount: 12, successRate: 0.85 }],
    },
  ],
};

const initialStoreState = useAppStore.getState();

function setupStore(overrides: Partial<ReturnType<typeof useAppStore.getState>> = {}) {
  const selectProxy = vi.fn().mockResolvedValue(undefined);
  useAppStore.setState({
    ...initialStoreState,
    coreRunning: true,
    mode: "rule",
    groups: BASE_GROUPS,
    nodes: {
      "HK-01": { name: "HK-01", type: "Shadowsocks", udp: true, delay: 60 },
      "JP-01": { name: "JP-01", type: "Shadowsocks", udp: true, delay: 90 },
      "Hidden-Only": { name: "Hidden-Only", type: "Shadowsocks", udp: true, delay: 120 },
      "Orphan-Only": { name: "Orphan-Only", type: "Shadowsocks", udp: true, delay: 130 },
    },
    rules: BASE_RULES,
    proxyProviders: [],
    autoTestOnEnter: false,
    profiles: [],
    compositionDiagnostics: {
      sourceCount: 1,
      proxyCount: 4,
      groupCount: 5,
      ruleCount: 3,
      renames: [],
      multiFullWarning: false,
      syntheticGroups: [
        {
          name: "__vanta_src_1",
          kind: "dedicated",
          label: "Source 1",
        },
      ],
    },
    targetDiagnostics: { open: false, target: "", probeNode: null },
    selectProxy,
    loadPolicyWorkspace: vi.fn().mockResolvedValue(undefined),
    runAutoDelayTest: vi.fn().mockResolvedValue(undefined),
    testGroupDelay: vi.fn().mockResolvedValue(undefined),
    ...overrides,
  });
  return { selectProxy };
}

beforeEach(() => {
  getNodeHealthReport.mockReset();
  getNodeHealthSamples.mockReset();
  getNodeHealthReport.mockResolvedValue(HEALTH_REPORT);
  getNodeHealthSamples.mockResolvedValue(null);
  setupStore();
});

afterEach(() => {
  useAppStore.setState(initialStoreState);
});

describe("ProxiesPage drawer mutual exclusion", () => {
  it("mutually excludes DiagnosticsDrawer, NodeHealthDrawer, and TargetDiagnosticsDrawer", async () => {
    render(<ProxiesPage />);

    fireEvent.click(screen.getByRole("button", { name: /^路由诊断/ }));
    expect(screen.getByRole("dialog", { name: "路由诊断" })).toBeTruthy();
    expect(useAppStore.getState().targetDiagnostics.open).toBe(false);

    fireEvent.click(screen.getByRole("button", { name: /^节点健康/ }));
    expect(screen.queryByRole("dialog", { name: "路由诊断" })).toBeNull();
    expect(await screen.findByRole("dialog", { name: "节点健康" })).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "目标诊断" }));
    expect(screen.queryByRole("dialog", { name: "节点健康" })).toBeNull();
    expect(screen.queryByRole("dialog", { name: "路由诊断" })).toBeNull();
    expect(useAppStore.getState().targetDiagnostics.open).toBe(true);

    fireEvent.click(screen.getByRole("button", { name: /^路由诊断/ }));
    expect(screen.getByRole("dialog", { name: "路由诊断" })).toBeTruthy();
    expect(useAppStore.getState().targetDiagnostics.open).toBe(false);

    fireEvent.click(screen.getByRole("button", { name: "目标诊断" }));
    expect(screen.queryByRole("dialog", { name: "路由诊断" })).toBeNull();
    expect(useAppStore.getState().targetDiagnostics.open).toBe(true);

    fireEvent.click(screen.getByRole("button", { name: /^节点健康/ }));
    expect(await screen.findByRole("dialog", { name: "节点健康" })).toBeTruthy();
    expect(useAppStore.getState().targetDiagnostics.open).toBe(false);

    act(() => {
      useAppStore.getState().openTargetDiagnostics("example.com");
    });
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "节点健康" })).toBeNull());
    expect(useAppStore.getState().targetDiagnostics.open).toBe(true);

    fireEvent.click(screen.getByRole("button", { name: /^路由诊断/ }));
    expect(screen.getByRole("dialog", { name: "路由诊断" })).toBeTruthy();
    act(() => {
      useAppStore.getState().openTargetDiagnostics("example.org");
    });
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "路由诊断" })).toBeNull());
  });
});

describe("ProxiesPage switchableGroupForNode integration", () => {
  it("skips hidden and orphan groups, respects Leaderboard group filter, and disables switching in direct mode", async () => {
    const { selectProxy } = setupStore();
    render(<ProxiesPage />);

    fireEvent.click(screen.getByRole("button", { name: /^节点健康/ }));
    const drawer = await screen.findByRole("dialog", { name: "节点健康" });
    await within(drawer).findAllByRole("button", { name: /的健康历史/ });

    fireEvent.click(within(drawer).getByRole("radio", { name: "稳定榜单" }));

    expect(
      within(drawer).getByRole("button", { name: "查看 Hidden-Only 的健康历史" })
    ).toBeTruthy();
    expect(
      within(drawer).getByRole("button", { name: "查看 Orphan-Only 的健康历史" })
    ).toBeTruthy();
    expect(within(drawer).queryByRole("button", { name: /选用 Hidden-Only/ })).toBeNull();
    expect(within(drawer).queryByRole("button", { name: /当前使用 Hidden-Only/ })).toBeNull();
    expect(within(drawer).queryByRole("button", { name: /选用 Orphan-Only/ })).toBeNull();
    expect(within(drawer).queryByRole("button", { name: /当前使用 Orphan-Only/ })).toBeNull();

    const defaultUseJp = within(drawer).getByRole("button", { name: "在 Proxy 中选用 JP-01" });
    expect(defaultUseJp.getAttribute("title")).toBe("在 Proxy 中选用 JP-01");
    fireEvent.click(defaultUseJp);
    await waitFor(() => expect(selectProxy).toHaveBeenCalledWith("Proxy", "JP-01"));

    const groupSelect = within(drawer).getByRole("combobox", {
      name: "按分组筛选稳定榜单",
    }) as HTMLSelectElement;
    fireEvent.change(groupSelect, { target: { value: "Streaming" } });

    const streamingUseHk = within(drawer).getByRole("button", {
      name: "在 Streaming 中选用 HK-01",
    });
    expect(streamingUseHk.getAttribute("title")).toBe("在 Streaming 中选用 HK-01");
    fireEvent.click(streamingUseHk);
    await waitFor(() => expect(selectProxy).toHaveBeenCalledWith("Streaming", "HK-01"));

    fireEvent.change(groupSelect, { target: { value: "AUTO" } });
    expect(within(drawer).getByRole("button", { name: "在 Proxy 中选用 JP-01" })).toBeTruthy();

    act(() => {
      useAppStore.setState({ mode: "direct" });
    });
    await waitFor(() =>
      expect(within(drawer).queryByRole("button", { name: /中选用 / })).toBeNull()
    );
    expect(within(drawer).queryByRole("button", { name: /当前使用 / })).toBeNull();
  });

  it("switches through GLOBAL in global mode and ignores selector-only nodes", async () => {
    const globalGroups: ProxyGroup[] = [
      { name: "PROXY", type: "Selector", all: ["HK-01", "JP-01", "US-Only"], now: "HK-01" },
      { name: "UNREACHABLE", type: "Selector", all: ["HK-01", "JP-01"], now: "HK-01" },
    ];
    const globalReport: NodeHealthReport = {
      ...HEALTH_REPORT,
      nodes: [
        ...HEALTH_REPORT.nodes,
        {
          node: "US-Only",
          sampleCount: 10,
          successRate: 0.9,
          lastDelayMs: 100,
          p95DelayMs: 110,
          jitterMs: 9,
          lastOkAt: NOW - 7_000,
          consecutiveFailures: 0,
          groups: [{ group: "PROXY", sampleCount: 10, successRate: 0.9 }],
        },
      ],
    };
    getNodeHealthReport.mockResolvedValue(globalReport);
    const { selectProxy } = setupStore({
      mode: "global",
      groups: globalGroups,
      nodes: {
        ...useAppStore.getState().nodes,
        "US-Only": { name: "US-Only", type: "Shadowsocks", udp: true, delay: 100 },
      },
      globalGroup: {
        name: "GLOBAL",
        type: "Selector",
        all: ["HK-01", "JP-01"],
        now: "DIRECT",
      },
    });
    render(<ProxiesPage />);

    fireEvent.click(screen.getByRole("button", { name: /^节点健康/ }));
    const drawer = await screen.findByRole("dialog", { name: "节点健康" });
    await within(drawer).findAllByRole("button", { name: /的健康历史/ });
    fireEvent.click(within(drawer).getByRole("radio", { name: "稳定榜单" }));

    const useJp = within(drawer).getByRole("button", { name: "在 GLOBAL 中选用 JP-01" });
    expect(useJp.getAttribute("title")).toBe("在 GLOBAL 中选用 JP-01");
    fireEvent.click(useJp);
    await waitFor(() => expect(selectProxy).toHaveBeenCalledWith("GLOBAL", "JP-01"));
    expect(selectProxy).not.toHaveBeenCalledWith("PROXY", expect.anything());
    expect(selectProxy).not.toHaveBeenCalledWith("UNREACHABLE", expect.anything());

    expect(within(drawer).getByRole("button", { name: "查看 US-Only 的健康历史" })).toBeTruthy();
    expect(within(drawer).queryByRole("button", { name: /中选用 US-Only/ })).toBeNull();
    expect(within(drawer).queryByRole("button", { name: /当前使用 US-Only/ })).toBeNull();
  });

  it("fails closed when composition diagnostics are unavailable", async () => {
    const { selectProxy } = setupStore({ compositionDiagnostics: null });
    render(<ProxiesPage />);

    fireEvent.click(screen.getByRole("button", { name: /^节点健康/ }));
    const drawer = await screen.findByRole("dialog", { name: "节点健康" });
    await within(drawer).findAllByRole("button", { name: /的健康历史/ });
    fireEvent.click(within(drawer).getByRole("radio", { name: "稳定榜单" }));

    expect(
      within(drawer).getByRole("button", { name: "查看 Hidden-Only 的健康历史" })
    ).toBeTruthy();
    expect(within(drawer).queryByRole("button", { name: /中选用 / })).toBeNull();
    expect(within(drawer).queryByRole("button", { name: /当前使用 / })).toBeNull();
    expect(selectProxy).not.toHaveBeenCalled();
  });
});
