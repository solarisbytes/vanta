import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const { getNodeHealthReport, getNodeHealthSamples } = vi.hoisted(() => ({
  getNodeHealthReport: vi.fn(),
  getNodeHealthSamples: vi.fn(),
}));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return { ...actual, getNodeHealthReport, getNodeHealthSamples };
});

import type { NodeHealthNode } from "@/types/vanta";
import { ProxiesPage } from "@/pages/Proxies";
import { useAppStore } from "@/stores/useAppStore";
import { GroupCard, type FilteredProxyGroup } from "./GroupCard";

const parentGroup: FilteredProxyGroup = {
  name: "PROXY",
  type: "Selector",
  now: "DIRECT",
  filteredAll: ["AUTO", "DIRECT"],
  fixed: null,
};

const autoGroup: FilteredProxyGroup = {
  name: "AUTO",
  type: "URLTest",
  now: "US-01",
  filteredAll: ["US-01", "HK-01"],
  fixed: "HK-01",
};

beforeEach(() => {
  useAppStore.setState({
    coreRunning: true,
    mode: "rule",
    activeProfileId: "p1",
    autoTestOnEnter: false,
    groups: [
      { name: "PROXY", type: "Selector", now: "DIRECT", all: ["AUTO", "DIRECT"] },
      { name: "OpenAI", type: "Selector", now: "US-01", all: ["US-01", "DIRECT"] },
      { name: "AUTO", type: "URLTest", now: "US-01", all: ["US-01", "HK-01"], fixed: "HK-01" },
      { name: "ORPHAN", type: "Selector", now: "HK-01", all: ["HK-01"] },
    ],
    rules: [
      { id: 1, type: "DomainSuffix", payload: "openai.com", proxy: "OpenAI" },
      { id: 2, type: "Match", payload: "", proxy: "PROXY" },
    ],
    nodes: {
      "US-01": { name: "US-01", type: "Shadowsocks", udp: true, delay: 80 },
      "HK-01": { name: "HK-01", type: "Shadowsocks", udp: true, delay: 40 },
      DIRECT: { name: "DIRECT", type: "Direct", udp: false, delay: null },
    },
    policySaved: { version: 2, policies: [], rules: [] },
  });
  getNodeHealthReport.mockResolvedValue(null);
  getNodeHealthSamples.mockResolvedValue(null);
});

describe("GroupCard flat interaction", () => {
  it("selects a subgroup member via row click and jumps via trailing button without nesting", () => {
    const onJump = vi.fn();
    const groupsByName = new Map(useAppStore.getState().groups.map((g) => [g.name, g]));

    render(
      <GroupCard
        group={parentGroup}
        allGroupsByName={groupsByName}
        expanded
        canJumpToSubgroup
        onToggleExpand={vi.fn()}
        onJumpToGroup={onJump}
      />
    );

    const selectBtn = screen.getByRole("button", { name: "选择策略组 AUTO" });
    const jumpBtn = screen.getByRole("button", { name: "跳转到策略组 AUTO" });

    // Jumping must not alter selection.
    fireEvent.click(jumpBtn);
    expect(onJump).toHaveBeenCalledWith("AUTO");
    expect(useAppStore.getState().groups.find((g) => g.name === "PROXY")?.now).toBe("DIRECT");

    fireEvent.click(selectBtn);
    expect(useAppStore.getState().groups.find((g) => g.name === "PROXY")?.now).toBe("AUTO");
  });

  it("keeps URLTest pinFailed alert visible even when collapsed", () => {
    const groupsByName = new Map(useAppStore.getState().groups.map((g) => [g.name, g]));

    render(
      <GroupCard
        group={autoGroup}
        allGroupsByName={groupsByName}
        expanded={false}
        onToggleExpand={vi.fn()}
      />
    );

    expect(screen.getByText("固定失效")).toBeTruthy();
    expect(screen.getByText(/固定节点 HK-01 不可用/)).toBeTruthy();
  });

  it("hides jump arrow in global mode", () => {
    const groupsByName = new Map(useAppStore.getState().groups.map((g) => [g.name, g]));

    render(
      <GroupCard
        group={parentGroup}
        allGroupsByName={groupsByName}
        expanded
        canJumpToSubgroup={false}
        onToggleExpand={vi.fn()}
        onJumpToGroup={vi.fn()}
      />
    );

    expect(screen.queryByRole("button", { name: "跳转到策略组 AUTO" })).toBeNull();
  });
});

describe("ProxiesPage three-layer layout", () => {
  it("expands only default entry by default, jumps to subgroup, and temporarily expands on search", () => {
    render(<ProxiesPage />);

    // Layer 1 shows default egress breadcrumb.
    const summary = screen.getByRole("region", { name: "默认出口" });
    expect(within(summary).getByText("PROXY")).toBeTruthy();
    expect(within(summary).getByText("DIRECT")).toBeTruthy();

    // Default entry (PROXY) expanded, other entry (OpenAI) and subgroup (AUTO) collapsed.
    const proxyCard = document.querySelector('[data-group-name="PROXY"]') as HTMLElement;
    const openaiCard = document.querySelector('[data-group-name="OpenAI"]') as HTMLElement;
    const autoCard = document.querySelector('[data-group-name="AUTO"]') as HTMLElement;
    expect(within(proxyCard).getByRole("button", { name: "选择策略组 AUTO" })).toBeTruthy();
    expect(within(openaiCard).queryByRole("button", { name: "选择节点 US-01" })).toBeNull();
    expect(within(autoCard).queryByText("HK-01")).toBeNull();

    // Jumping from PROXY to AUTO expands AUTO.
    fireEvent.click(within(proxyCard).getByRole("button", { name: "跳转到策略组 AUTO" }));
    expect(within(autoCard).getByText("HK-01")).toBeTruthy();

    // Search temporarily expands OpenAI for direct member US-01, then restores collapse on clear.
    const search = screen.getByLabelText("搜索节点");
    fireEvent.change(search, { target: { value: "US-01" } });
    expect(within(openaiCard).getByRole("button", { name: "选择节点 US-01" })).toBeTruthy();
    expect(document.querySelector('[data-group-name="PROXY"]')).toBeNull();

    fireEvent.change(search, { target: { value: "" } });
    const openaiAfterClear = document.querySelector('[data-group-name="OpenAI"]') as HTMLElement;
    expect(within(openaiAfterClear).queryByRole("button", { name: "选择节点 US-01" })).toBeNull();
  });
});

describe("GroupCard P0-2 pin and P0-4 unfix controls", () => {
  it("shows restore auto button when fixed is set and toggles tray pin on Selector", () => {
    const groupsByName = new Map(useAppStore.getState().groups.map((g) => [g.name, g]));

    const { rerender } = render(
      <GroupCard
        group={autoGroup}
        allGroupsByName={groupsByName}
        expanded={false}
        onToggleExpand={vi.fn()}
      />
    );
    expect(screen.getByRole("button", { name: "恢复自动" })).toBeTruthy();

    rerender(
      <GroupCard
        group={parentGroup}
        allGroupsByName={groupsByName}
        expanded={false}
        onToggleExpand={vi.fn()}
      />
    );
    // The primary Selector is always shown in the tray; it has no pin slot.
    expect(screen.queryByRole("button", { name: "固定到托盘菜单" })).toBeNull();

    rerender(
      <GroupCard
        group={{ ...parentGroup, name: "OpenAI" }}
        allGroupsByName={groupsByName}
        expanded={false}
        onToggleExpand={vi.fn()}
      />
    );
    expect(screen.getByRole("button", { name: "固定到托盘菜单" })).toBeTruthy();
  });
});

describe("ProxiesPage node health entry points", () => {
  const NOW = Date.now();

  function healthNode(node: string, consecutiveFailures: number): NodeHealthNode {
    return {
      node,
      sampleCount: 12,
      successRate: consecutiveFailures > 0 ? 0.5 : 1,
      lastDelayMs: consecutiveFailures > 0 ? 0 : 90,
      p95DelayMs: 120,
      jitterMs: 8,
      lastOkAt: NOW - 5_000,
      consecutiveFailures,
      groups: [{ group: "AUTO", sampleCount: 12, successRate: 1 }],
    };
  }

  beforeEach(() => {
    useAppStore.setState({
      coreRunning: true,
      mode: "rule",
      activeProfileId: "p1",
      autoTestOnEnter: false,
      groups: [
        { name: "PROXY", type: "Selector", now: "US-01", all: ["US-01", "HK-01", "AUTO"] },
        { name: "AUTO", type: "URLTest", now: "US-01", all: ["US-01", "HK-01"] },
      ],
      rules: [{ id: 1, type: "Match", payload: "", proxy: "PROXY" }],
      nodes: {
        "US-01": { name: "US-01", type: "Shadowsocks", udp: true, delay: 80 },
        "HK-01": { name: "HK-01", type: "Shadowsocks", udp: true, delay: 40 },
      },
      policySaved: { version: 2, policies: [], rules: [] },
    });
    getNodeHealthSamples.mockResolvedValue({
      node: "US-01",
      windowHours: 24,
      total: 0,
      samples: [],
      failures: [],
    });
  });

  it("badges the header button with the number of nodes currently failing", async () => {
    getNodeHealthReport.mockResolvedValue({
      generatedAt: NOW,
      windowHours: 24,
      nodes: [healthNode("US-01", 0), healthNode("HK-01", 2)],
    });
    render(<ProxiesPage />);

    const button = screen.getByRole("button", { name: /节点健康/ });
    await waitFor(() => expect(within(button).getByText("1")).toBeTruthy());
  });

  it("omits the badge when no node is failing", async () => {
    getNodeHealthReport.mockResolvedValue({
      generatedAt: NOW,
      windowHours: 24,
      nodes: [healthNode("US-01", 0), healthNode("HK-01", 0)],
    });
    render(<ProxiesPage />);

    const button = screen.getByRole("button", { name: /节点健康/ });
    await waitFor(() => expect(getNodeHealthReport).toHaveBeenCalled());
    expect(within(button).queryByText("0")).toBeNull();
  });

  it("opens the drawer on the node detail from a sampled leaf row", async () => {
    getNodeHealthReport.mockResolvedValue({
      generatedAt: NOW,
      windowHours: 24,
      nodes: [healthNode("US-01", 0)],
    });
    render(<ProxiesPage />);

    const openButton = await screen.findByRole("button", { name: "查看 US-01 的健康历史" });
    fireEvent.click(openButton);

    await waitFor(() => expect(getNodeHealthSamples).toHaveBeenCalledWith("US-01", 24));
    expect(await screen.findByText("延迟时间线")).toBeTruthy();
  });

  it("renders no health button for rows without samples and for subgroup rows", async () => {
    getNodeHealthReport.mockResolvedValue({
      generatedAt: NOW,
      windowHours: 24,
      nodes: [healthNode("US-01", 0), healthNode("AUTO", 0)],
    });
    render(<ProxiesPage />);

    expect(await screen.findByRole("button", { name: "查看 US-01 的健康历史" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "查看 HK-01 的健康历史" })).toBeNull();
    expect(screen.queryByRole("button", { name: "查看 AUTO 的健康历史" })).toBeNull();
  });
});
