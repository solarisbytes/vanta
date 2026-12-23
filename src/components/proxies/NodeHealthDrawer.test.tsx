import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const { getNodeHealthReport, getNodeHealthSamples, runEgressDiagnostics } = vi.hoisted(() => ({
  getNodeHealthReport: vi.fn(),
  getNodeHealthSamples: vi.fn(),
  runEgressDiagnostics: vi.fn(),
}));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return { ...actual, getNodeHealthReport, getNodeHealthSamples, runEgressDiagnostics };
});

import type {
  DiagnosticEgressIpStage,
  NodeHealthNode,
  NodeHealthReport,
  NodeHealthSeries,
} from "@/types/vanta";
import { NodeHealthDrawer } from "./NodeHealthDrawer";

const NOW = Date.now();

function healthNode(node: string, overrides: Partial<NodeHealthNode> = {}): NodeHealthNode {
  return {
    node,
    sampleCount: 20,
    successRate: 1,
    lastDelayMs: 80,
    p95DelayMs: 80,
    jitterMs: 5,
    lastOkAt: NOW - 5_000,
    consecutiveFailures: 0,
    groups: [{ group: "Proxy", sampleCount: 20, successRate: 1 }],
    ...overrides,
  };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((res) => {
    resolve = res;
  });
  return { promise, resolve };
}

const report: NodeHealthReport = {
  generatedAt: NOW,
  windowHours: 24,
  nodes: [
    {
      node: "HK-01",
      sampleCount: 10,
      successRate: 0.5,
      lastDelayMs: 0,
      p95DelayMs: 320,
      jitterMs: 42,
      lastOkAt: NOW - 60_000,
      consecutiveFailures: 3,
      groups: [
        { group: "AUTO", sampleCount: 6, successRate: 0.5 },
        { group: "manual", sampleCount: 4, successRate: 0.5 },
      ],
    },
    {
      node: "US-01",
      sampleCount: 20,
      successRate: 1,
      lastDelayMs: 90,
      p95DelayMs: 120,
      jitterMs: 8,
      lastOkAt: NOW - 5_000,
      consecutiveFailures: 0,
      groups: [{ group: "AUTO", sampleCount: 20, successRate: 1 }],
    },
  ],
};

const series: NodeHealthSeries = {
  node: "HK-01",
  windowHours: 24,
  total: 5,
  samples: [
    { ts: NOW - 4000, delayMs: 100, ok: true, source: "scheduled", group: "AUTO" },
    { ts: NOW - 3000, delayMs: null, ok: false, source: "group", group: "AUTO" },
  ],
  failures: [{ ts: NOW - 3000, delayMs: null, ok: false, source: "manual", group: "manual" }],
};

function renderDrawer(initialNode?: string | null) {
  const onClose = vi.fn();
  render(<NodeHealthDrawer open onClose={onClose} initialNode={initialNode} />);
  return { onClose };
}

beforeEach(() => {
  getNodeHealthReport.mockReset();
  getNodeHealthSamples.mockReset();
  runEgressDiagnostics.mockReset();
  getNodeHealthReport.mockResolvedValue(report);
  getNodeHealthSamples.mockResolvedValue(series);
});

describe("NodeHealthDrawer overview", () => {
  it("renders nodes in backend order and flags consecutive failures", async () => {
    renderDrawer();

    const rows = await screen.findAllByRole("button", { name: /的健康历史/ });
    expect(rows.map((row) => row.getAttribute("aria-label"))).toEqual([
      "查看 HK-01 的健康历史",
      "查看 US-01 的健康历史",
    ]);

    const failing = within(rows[0]).getByText("连续失败 3");
    expect(failing).toBeTruthy();
    expect(within(rows[1]).queryByText(/连续失败/)).toBeNull();
  });

  it("shows an empty state when the report has no nodes", async () => {
    getNodeHealthReport.mockResolvedValue({ ...report, nodes: [] });
    renderDrawer();

    expect(await screen.findByText("暂无本地健康采样")).toBeTruthy();
  });

  it("shows an empty state when the service returns null", async () => {
    getNodeHealthReport.mockResolvedValue(null);
    renderDrawer();

    expect(await screen.findByText("暂无本地健康采样")).toBeTruthy();
  });
});

describe("NodeHealthDrawer detail", () => {
  it("drills into a node and returns to the overview", async () => {
    renderDrawer();

    fireEvent.click(await screen.findByRole("button", { name: "查看 HK-01 的健康历史" }));

    await waitFor(() => expect(getNodeHealthSamples).toHaveBeenCalledWith("HK-01", 24));
    expect(await screen.findByText("延迟时间线")).toBeTruthy();
    expect(screen.getByRole("img", { name: "2 个采样，成功率 50%" })).toBeTruthy();
    expect(screen.getByText("显示 2 / 5 个采样")).toBeTruthy();
    expect(screen.getAllByText("手动测速").length).toBeGreaterThan(0);

    fireEvent.click(screen.getByRole("button", { name: "返回节点概览" }));
    expect(await screen.findByRole("button", { name: "查看 HK-01 的健康历史" })).toBeTruthy();
  });

  it("opens straight into the node passed as initialNode", async () => {
    renderDrawer("US-01");

    await waitFor(() => expect(getNodeHealthSamples).toHaveBeenCalledWith("US-01", 24));
    expect(screen.queryByRole("button", { name: "查看 HK-01 的健康历史" })).toBeNull();
    expect(await screen.findByText("延迟时间线")).toBeTruthy();
  });

  it("refetches with the new window when the range changes", async () => {
    renderDrawer();

    await waitFor(() => expect(getNodeHealthReport).toHaveBeenCalledWith(24));
    fireEvent.click(screen.getByRole("radio", { name: "1 小时" }));

    await waitFor(() => expect(getNodeHealthReport).toHaveBeenCalledWith(1));
    fireEvent.click(screen.getByRole("radio", { name: "7 天" }));

    await waitFor(() => expect(getNodeHealthReport).toHaveBeenCalledWith(168));
  });

  it("labels a manual failure once instead of repeating the source as its group", async () => {
    renderDrawer("HK-01");

    const failures = (await screen.findByText("最近失败")).closest("section") as HTMLElement;
    expect(within(failures).getAllByText("手动测速")).toHaveLength(1);
  });

  it("hides the downsampling caption when every sample is shown", async () => {
    getNodeHealthSamples.mockResolvedValue({ ...series, total: series.samples.length });
    renderDrawer("HK-01");

    await screen.findByText("延迟时间线");
    expect(screen.queryByText(/^显示 /)).toBeNull();
  });
});

describe("NodeHealthDrawer load failures", () => {
  it("surfaces a rejected report read and clears it after a successful refresh", async () => {
    getNodeHealthReport.mockRejectedValueOnce(new Error("health.db locked"));
    renderDrawer();

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("读取节点健康数据失败");
    expect(alert.textContent).toContain("health.db locked");
    expect(screen.queryByText("暂无本地健康采样")).toBeNull();

    const refresh = screen.getByRole("button", { name: "刷新节点健康数据" });
    expect((refresh as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(refresh);

    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
    expect(await screen.findByRole("button", { name: "查看 HK-01 的健康历史" })).toBeTruthy();
  });

  it("surfaces a rejected sample read in the detail view", async () => {
    getNodeHealthSamples.mockRejectedValueOnce(new Error("samples unavailable"));
    renderDrawer("HK-01");

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("读取节点健康数据失败");
    expect(alert.textContent).toContain("samples unavailable");
    expect(screen.queryByText("该时间范围内没有采样")).toBeNull();
    expect(screen.queryByText("该时间范围内没有失败采样")).toBeNull();
    expect(screen.queryByText("暂无分组数据")).toBeNull();
  });

  it("applies the new window's report even when the sample read fails", async () => {
    renderDrawer("HK-01");
    await screen.findByRole("img", { name: /个采样/ });
    expect(screen.getAllByText("50%").length).toBeGreaterThan(0);

    getNodeHealthReport.mockResolvedValueOnce({ ...report, windowHours: 1, nodes: [] });
    getNodeHealthSamples.mockRejectedValueOnce(new Error("samples unavailable"));
    fireEvent.click(screen.getByRole("radio", { name: "1 小时" }));

    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(screen.queryAllByText("50%")).toHaveLength(0);
  });

  it("keeps previously loaded data visible when a refresh fails", async () => {
    renderDrawer("HK-01");
    await screen.findByRole("img", { name: /个采样/ });

    getNodeHealthReport.mockRejectedValueOnce(new Error("health.db locked"));
    fireEvent.click(screen.getByRole("button", { name: "刷新节点健康数据" }));

    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(screen.getByRole("img", { name: /个采样/ })).toBeTruthy();
  });

  it("does not render the previous window's series when the new window's sample read fails", async () => {
    const groupedSeries: NodeHealthSeries = {
      ...series,
      failures: [{ ts: NOW - 3000, delayMs: null, ok: false, source: "group", group: "AUTO" }],
    };
    getNodeHealthSamples.mockResolvedValue(groupedSeries);
    renderDrawer("HK-01");

    expect(await screen.findByRole("img", { name: "2 个采样，成功率 50%" })).toBeTruthy();
    expect(screen.getByText("显示 2 / 5 个采样")).toBeTruthy();
    const failures = screen.getByText("最近失败").closest("section") as HTMLElement;
    expect(within(failures).getByText("分组测速")).toBeTruthy();

    getNodeHealthReport.mockResolvedValueOnce({ ...report, windowHours: 1 });
    getNodeHealthSamples.mockRejectedValueOnce(new Error("samples unavailable"));
    fireEvent.click(screen.getByRole("radio", { name: "1 小时" }));

    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(screen.queryByRole("img")).toBeNull();
    expect(screen.queryByText(/^显示 /)).toBeNull();
    const nextFailures = screen.getByText("最近失败").closest("section") as HTMLElement;
    expect(within(nextFailures).queryByText("分组测速")).toBeNull();
  });

  it("does not present the previous window's report when the new window's report read fails", async () => {
    renderDrawer();

    expect(await screen.findByRole("button", { name: "查看 HK-01 的健康历史" })).toBeTruthy();
    expect(screen.getByText("连续失败 3")).toBeTruthy();

    getNodeHealthReport.mockRejectedValueOnce(new Error("health.db locked"));
    fireEvent.click(screen.getByRole("radio", { name: "1 小时" }));

    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "查看 HK-01 的健康历史" })).toBeNull();
    expect(screen.queryByText("连续失败 3")).toBeNull();
  });

  it("does not render the previous node's failures when the new node's sample read fails", async () => {
    const { rerender } = render(<NodeHealthDrawer open onClose={vi.fn()} initialNode="HK-01" />);

    expect(await screen.findByRole("img", { name: "2 个采样，成功率 50%" })).toBeTruthy();
    const failures = screen.getByText("最近失败").closest("section") as HTMLElement;
    expect(within(failures).getByText("手动测速")).toBeTruthy();

    getNodeHealthSamples.mockRejectedValueOnce(new Error("samples unavailable"));
    rerender(<NodeHealthDrawer open onClose={vi.fn()} initialNode="US-01" />);

    await waitFor(() => expect(getNodeHealthSamples).toHaveBeenCalledWith("US-01", 24));
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(screen.getByRole("heading", { name: "US-01" })).toBeTruthy();
    const nextFailures = screen.getByText("最近失败").closest("section") as HTMLElement;
    expect(within(nextFailures).queryByText("手动测速")).toBeNull();
    expect(screen.queryByRole("img")).toBeNull();
  });
});

describe("NodeHealthDrawer timeline", () => {
  it("buckets a long series into at most the column limit without duplicate keys", async () => {
    const errorSpy = vi.spyOn(console, "error").mockImplementation(() => {});
    const samples = Array.from({ length: 500 }, (_, index) => ({
      ts: index === 0 || index === 1 ? NOW - 4000 : NOW - (500 - index) * 1000,
      delayMs: index % 7 === 0 ? null : 40 + (index % 100),
      ok: index !== 250,
      source: "scheduled" as const,
      group: "AUTO",
    }));
    getNodeHealthSamples.mockResolvedValue({
      ...series,
      total: samples.length,
      samples,
      failures: [
        { ts: NOW - 3000, delayMs: null, ok: false, source: "manual", group: "manual" },
        { ts: NOW - 3000, delayMs: null, ok: false, source: "manual", group: "manual" },
      ],
    });
    renderDrawer("HK-01");

    const timeline = await screen.findByRole("img", { name: /个采样/ });
    expect(timeline.childElementCount).toBeGreaterThan(0);
    expect(timeline.childElementCount).toBeLessThanOrEqual(120);

    const duplicateKeyCalls = errorSpy.mock.calls.filter((call) =>
      call.some((arg) => typeof arg === "string" && arg.includes("same key"))
    );
    expect(duplicateKeyCalls).toHaveLength(0);
  });

  it("labels the timeline with the report entry success rate", async () => {
    getNodeHealthSamples.mockResolvedValue({
      ...series,
      samples: [
        { ts: NOW - 4000, delayMs: 100, ok: true, source: "scheduled", group: "AUTO" },
        { ts: NOW - 3000, delayMs: 90, ok: false, source: "scheduled", group: "AUTO" },
        { ts: NOW - 2000, delayMs: 80, ok: false, source: "scheduled", group: "AUTO" },
        { ts: NOW - 1000, delayMs: 70, ok: false, source: "scheduled", group: "AUTO" },
      ],
    });
    renderDrawer("HK-01");

    expect(await screen.findByRole("img", { name: "4 个采样，成功率 50%" })).toBeTruthy();
  });

  it("falls back to the computed rate when the report has no entry", async () => {
    getNodeHealthReport.mockResolvedValue({ ...report, nodes: [] });
    renderDrawer("HK-01");

    expect(await screen.findByRole("img", { name: "2 个采样，成功率 50%" })).toBeTruthy();
  });
});

const richReport: NodeHealthReport = {
  generatedAt: NOW,
  windowHours: 24,
  nodes: [
    ...report.nodes,
    {
      node: "JP-01",
      sampleCount: 15,
      successRate: 0.9,
      lastDelayMs: 140,
      p95DelayMs: 180,
      jitterMs: 18,
      lastOkAt: NOW - 15_000,
      consecutiveFailures: 0,
      groups: [{ group: "STREAM", sampleCount: 15, successRate: 0.9 }],
    },
    {
      node: "SG-01",
      sampleCount: 12,
      successRate: 0.95,
      lastDelayMs: 105,
      p95DelayMs: 150,
      jitterMs: 12,
      lastOkAt: NOW - 10_000,
      consecutiveFailures: 0,
      groups: [{ group: "AUTO", sampleCount: 12, successRate: 0.95 }],
    },
    {
      node: "NEW-01",
      sampleCount: 2,
      successRate: 1,
      lastDelayMs: 50,
      p95DelayMs: 60,
      jitterMs: 4,
      lastOkAt: NOW - 2_000,
      consecutiveFailures: 0,
      groups: [{ group: "manual", sampleCount: 2, successRate: 1 }],
    },
  ],
};

const switchableGroupReport: NodeHealthReport = {
  generatedAt: NOW,
  windowHours: 24,
  nodes: [
    {
      node: "HK-01",
      sampleCount: 15,
      successRate: 1,
      lastDelayMs: 60,
      p95DelayMs: 75,
      jitterMs: 5,
      lastOkAt: NOW - 5_000,
      consecutiveFailures: 0,
      groups: [
        { group: "Proxy", sampleCount: 10, successRate: 1 },
        { group: "Streaming", sampleCount: 5, successRate: 1 },
      ],
    },
    {
      node: "JP-01",
      sampleCount: 12,
      successRate: 0.95,
      lastDelayMs: 90,
      p95DelayMs: 110,
      jitterMs: 10,
      lastOkAt: NOW - 8_000,
      consecutiveFailures: 0,
      groups: [{ group: "Proxy", sampleCount: 12, successRate: 0.95 }],
    },
  ],
};

function makeSwitchableGroupMock() {
  return vi.fn((nodeName: string, preferredGroup?: string | null) => {
    if (preferredGroup === "Streaming" && nodeName === "HK-01") return "Streaming";
    return "Proxy";
  });
}

describe("NodeHealthDrawer leaderboard", () => {
  it("ranks confident healthy nodes ahead of failing and low-confidence nodes and displays scores", async () => {
    getNodeHealthReport.mockResolvedValue(richReport);
    renderDrawer();

    await screen.findAllByRole("button", { name: /的健康历史/ });
    fireEvent.click(screen.getByRole("radio", { name: "稳定榜单" }));

    const buttons = await screen.findAllByRole("button", { name: /的健康历史/ });
    expect(buttons.map((button) => button.getAttribute("aria-label"))).toEqual([
      "查看 US-01 的健康历史",
      "查看 SG-01 的健康历史",
      "查看 JP-01 的健康历史",
      "查看 HK-01 的健康历史",
      "查看 NEW-01 的健康历史",
    ]);

    expect(screen.getByText("#1")).toBeTruthy();
    expect(screen.getByText("#5")).toBeTruthy();
    expect(screen.getByText("样本不足")).toBeTruthy();
    expect(screen.getByLabelText("稳定评分 99")).toBeTruthy();
  });

  it("filters by group and resets the filter when the selected group vanishes after a window switch", async () => {
    getNodeHealthReport.mockResolvedValueOnce(richReport);
    renderDrawer();

    await screen.findAllByRole("button", { name: /的健康历史/ });
    fireEvent.click(screen.getByRole("radio", { name: "稳定榜单" }));

    const select = (await screen.findByRole("combobox", {
      name: "按分组筛选稳定榜单",
    })) as HTMLSelectElement;
    expect(within(select).getByRole("option", { name: "手动测速" })).toBeTruthy();

    fireEvent.change(select, { target: { value: "STREAM" } });
    expect(select.value).toBe("STREAM");

    const filteredButtons = screen.getAllByRole("button", { name: /的健康历史/ });
    expect(filteredButtons.map((button) => button.getAttribute("aria-label"))).toEqual([
      "查看 JP-01 的健康历史",
    ]);

    getNodeHealthReport.mockResolvedValueOnce({
      generatedAt: NOW,
      windowHours: 1,
      nodes: report.nodes,
    });
    fireEvent.click(screen.getByRole("radio", { name: "1 小时" }));

    await waitFor(() => expect(getNodeHealthReport).toHaveBeenCalledWith(1));
    expect(
      (screen.getByRole("radio", { name: "稳定榜单" }) as HTMLButtonElement).getAttribute(
        "aria-checked"
      )
    ).toBe("true");
    await waitFor(() =>
      expect(screen.getAllByRole("button", { name: /的健康历史/ })).toHaveLength(2)
    );
    expect(
      (screen.getByRole("combobox", { name: "按分组筛选稳定榜单" }) as HTMLSelectElement).value
    ).toBe("");
  });

  it("renders empty states cleanly in leaderboard and compare modes when report is null", async () => {
    getNodeHealthReport.mockResolvedValue(null);
    renderDrawer();

    expect(await screen.findByText("暂无本地健康采样")).toBeTruthy();

    fireEvent.click(screen.getByRole("radio", { name: "稳定榜单" }));
    expect(await screen.findByText("暂无本地健康采样")).toBeTruthy();

    fireEvent.click(screen.getByRole("radio", { name: "横向对比" }));
    expect(await screen.findByText("至少需要 2 个已采样节点才可横向对比")).toBeTruthy();
  });

  it("uses the active leaderboard group filter when switching from the detail view", async () => {
    const onSelectNode = vi.fn().mockResolvedValue(undefined);
    getNodeHealthReport.mockResolvedValue(switchableGroupReport);

    const switchableGroupForNode = makeSwitchableGroupMock();
    const activeNodeInGroup = vi.fn(() => "JP-01");

    render(
      <NodeHealthDrawer
        open
        onClose={vi.fn()}
        coreRunning
        switchableGroupForNode={switchableGroupForNode}
        activeNodeInGroup={activeNodeInGroup}
        onSelectNode={onSelectNode}
      />
    );

    await screen.findAllByRole("button", { name: /的健康历史/ });
    fireEvent.click(screen.getByRole("radio", { name: "稳定榜单" }));
    const select = (await screen.findByRole("combobox", {
      name: "按分组筛选稳定榜单",
    })) as HTMLSelectElement;
    fireEvent.change(select, { target: { value: "Streaming" } });

    fireEvent.click(screen.getByRole("button", { name: "查看 HK-01 的健康历史" }));
    const useButton = await screen.findByRole("button", {
      name: "在 Streaming 中选用 HK-01",
    });
    expect(useButton.getAttribute("title")).toBe("在 Streaming 中选用 HK-01");
    expect(switchableGroupForNode).toHaveBeenLastCalledWith("HK-01", "Streaming");

    fireEvent.click(useButton);
    await waitFor(() => expect(onSelectNode).toHaveBeenCalledWith("Streaming", "HK-01"));
  });

  it("passes the filtered group to switchableGroupForNode and labels switch buttons with the target group", async () => {
    const onSelectNode = vi.fn().mockResolvedValue(undefined);
    getNodeHealthReport.mockResolvedValue(switchableGroupReport);

    const switchableGroupForNode = makeSwitchableGroupMock();
    const activeNodeInGroup = vi.fn((groupName: string) =>
      groupName === "Proxy" ? "HK-01" : "JP-01"
    );

    render(
      <NodeHealthDrawer
        open
        onClose={vi.fn()}
        coreRunning
        switchableGroupForNode={switchableGroupForNode}
        activeNodeInGroup={activeNodeInGroup}
        onSelectNode={onSelectNode}
      />
    );

    await screen.findAllByRole("button", { name: /的健康历史/ });
    fireEvent.click(screen.getByRole("radio", { name: "稳定榜单" }));

    const jpProxyBtn = screen.getByRole("button", { name: "在 Proxy 中选用 JP-01" });
    expect(jpProxyBtn.getAttribute("title")).toBe("在 Proxy 中选用 JP-01");
    expect(switchableGroupForNode).toHaveBeenCalledWith("HK-01", null);

    const select = screen.getByRole("combobox", {
      name: "按分组筛选稳定榜单",
    }) as HTMLSelectElement;
    fireEvent.change(select, { target: { value: "Streaming" } });

    expect(switchableGroupForNode).toHaveBeenCalledWith("HK-01", "Streaming");
    const hkStreamingBtn = screen.getByRole("button", { name: "在 Streaming 中选用 HK-01" });
    expect(hkStreamingBtn.getAttribute("title")).toBe("在 Streaming 中选用 HK-01");

    fireEvent.click(hkStreamingBtn);
    await waitFor(() => expect(onSelectNode).toHaveBeenCalledWith("Streaming", "HK-01"));
    expect(onSelectNode).not.toHaveBeenCalledWith("Proxy", "HK-01");
  });

  it("resets overviewMode to issues when reopened", async () => {
    const onClose = vi.fn();
    const { rerender } = render(<NodeHealthDrawer open onClose={onClose} />);

    await screen.findAllByRole("button", { name: /的健康历史/ });
    fireEvent.click(screen.getByRole("radio", { name: "稳定榜单" }));
    expect(screen.getByText("本地稳定榜单")).toBeTruthy();

    rerender(<NodeHealthDrawer open={false} onClose={onClose} />);
    rerender(<NodeHealthDrawer open onClose={onClose} />);

    expect(await screen.findByText("节点概览")).toBeTruthy();
  });
});

describe("NodeHealthDrawer comparison", () => {
  it("shows empty guidance when fewer than 2 sampled nodes exist", async () => {
    getNodeHealthReport.mockResolvedValue({
      ...report,
      nodes: [report.nodes[0]],
    });
    renderDrawer();

    await screen.findAllByRole("button", { name: /的健康历史/ });
    fireEvent.click(screen.getByRole("radio", { name: "横向对比" }));

    expect(await screen.findByText("至少需要 2 个已采样节点才可横向对比")).toBeTruthy();
  });

  it("picks top 3, renders side-by-side winners, caps manual toggles at 4, and removes columns", async () => {
    getNodeHealthReport.mockResolvedValue(richReport);
    renderDrawer();

    await screen.findAllByRole("button", { name: /的健康历史/ });
    fireEvent.click(screen.getByRole("radio", { name: "横向对比" }));

    expect(await screen.findByText("请从上方选择 2–4 个节点进行横向对比")).toBeTruthy();

    fireEvent.click(screen.getAllByRole("button", { name: "对比前 3" })[0]);

    expect(screen.getByRole("radio", { name: "横向对比 (3)" })).toBeTruthy();
    const table = screen.getByRole("table");
    expect(within(table).getByRole("button", { name: "查看 US-01 的健康历史" })).toBeTruthy();
    expect(within(table).getByRole("button", { name: "查看 SG-01 的健康历史" })).toBeTruthy();
    expect(within(table).getByRole("button", { name: "查看 JP-01 的健康历史" })).toBeTruthy();

    const scoreRow = within(table).getByText("稳定评分").closest("tr") as HTMLElement;
    const scoreCells = within(scoreRow).getAllByRole("cell");
    expect(scoreCells[1].getAttribute("data-winner")).toBe("true");
    expect(scoreCells[2].getAttribute("data-winner")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "HK-01" }));
    expect(screen.getByRole("radio", { name: "横向对比 (4)" })).toBeTruthy();
    expect((screen.getByRole("button", { name: "NEW-01" }) as HTMLButtonElement).disabled).toBe(
      true
    );

    fireEvent.click(within(table).getByRole("button", { name: "移出对比 HK-01" }));
    expect(screen.getByRole("radio", { name: "横向对比 (3)" })).toBeTruthy();
    expect((screen.getByRole("button", { name: "NEW-01" }) as HTMLButtonElement).disabled).toBe(
      false
    );

    fireEvent.click(screen.getByRole("button", { name: "清空" }));
    expect(screen.getByText("请从上方选择 2–4 个节点进行横向对比")).toBeTruthy();
  });

  it("reconciles stale compared nodes across window switches, unlocking the cap and showing empty hints", async () => {
    getNodeHealthReport.mockResolvedValueOnce(richReport);
    renderDrawer();

    await screen.findAllByRole("button", { name: /的健康历史/ });
    fireEvent.click(screen.getByRole("radio", { name: "横向对比" }));
    fireEvent.click(screen.getAllByRole("button", { name: "对比前 3" })[0]);
    fireEvent.click(screen.getByRole("button", { name: "HK-01" }));

    expect(screen.getByRole("radio", { name: "横向对比 (4)" })).toBeTruthy();
    expect((screen.getByRole("button", { name: "NEW-01" }) as HTMLButtonElement).disabled).toBe(
      true
    );

    getNodeHealthReport.mockResolvedValueOnce({
      generatedAt: NOW,
      windowHours: 1,
      nodes: [
        richReport.nodes[1],
        richReport.nodes[4],
        {
          node: "DE-01",
          sampleCount: 8,
          successRate: 0.9,
          lastDelayMs: 180,
          p95DelayMs: 210,
          jitterMs: 20,
          lastOkAt: NOW - 10_000,
          consecutiveFailures: 0,
          groups: [{ group: "AUTO", sampleCount: 8, successRate: 0.9 }],
        },
      ],
    });
    fireEvent.click(screen.getByRole("radio", { name: "1 小时" }));

    await waitFor(() => expect(getNodeHealthReport).toHaveBeenCalledWith(1));
    expect(await screen.findByRole("radio", { name: "横向对比 (1)" })).toBeTruthy();
    expect(screen.getByText("请从上方选择 2–4 个节点进行横向对比")).toBeTruthy();
    expect((screen.getByRole("button", { name: "NEW-01" }) as HTMLButtonElement).disabled).toBe(
      false
    );
    expect((screen.getByRole("button", { name: "DE-01" }) as HTMLButtonElement).disabled).toBe(
      false
    );

    fireEvent.click(screen.getByRole("button", { name: "DE-01" }));
    expect(screen.getByRole("radio", { name: "横向对比 (2)" })).toBeTruthy();
    expect(screen.getByRole("table")).toBeTruthy();

    getNodeHealthReport.mockResolvedValueOnce({
      generatedAt: NOW,
      windowHours: 168,
      nodes: [richReport.nodes[1]],
    });
    fireEvent.click(screen.getByRole("radio", { name: "7 天" }));

    await waitFor(() => expect(getNodeHealthReport).toHaveBeenCalledWith(168));
    expect(await screen.findByText("至少需要 2 个已采样节点才可横向对比")).toBeTruthy();
    expect(screen.getByRole("radio", { name: "横向对比 (1)" })).toBeTruthy();
  });

  it("suppresses winner highlights on tied metrics and renders '—' without false winners for null P95/jitter", async () => {
    const tiedNullReport: NodeHealthReport = {
      generatedAt: NOW,
      windowHours: 24,
      nodes: [
        {
          node: "Twin-A",
          sampleCount: 10,
          successRate: 0.9,
          lastDelayMs: null,
          p95DelayMs: null,
          jitterMs: null,
          lastOkAt: NOW - 10_000,
          consecutiveFailures: 0,
          groups: [{ group: "AUTO", sampleCount: 10, successRate: 0.9 }],
        },
        {
          node: "Twin-B",
          sampleCount: 10,
          successRate: 0.9,
          lastDelayMs: null,
          p95DelayMs: null,
          jitterMs: null,
          lastOkAt: NOW - 10_000,
          consecutiveFailures: 0,
          groups: [{ group: "AUTO", sampleCount: 10, successRate: 0.9 }],
        },
      ],
    };
    getNodeHealthReport.mockResolvedValue(tiedNullReport);
    renderDrawer();

    await screen.findAllByRole("button", { name: /的健康历史/ });
    fireEvent.click(screen.getByRole("radio", { name: "横向对比" }));
    fireEvent.click(screen.getAllByRole("button", { name: "对比前 3" })[0]);

    const table = screen.getByRole("table");
    for (const rowLabel of ["稳定评分", "成功率", "P95 延迟", "延迟抖动", "连续失败"]) {
      const row = within(table).getByText(rowLabel).closest("tr") as HTMLElement;
      const cells = within(row).getAllByRole("cell");
      expect(cells[1].getAttribute("data-winner")).toBeNull();
      expect(cells[2].getAttribute("data-winner")).toBeNull();
    }

    const p95Row = within(table).getByText("P95 延迟").closest("tr") as HTMLElement;
    const p95Cells = within(p95Row).getAllByRole("cell");
    expect(p95Cells[1].textContent).toBe("—");
    expect(p95Cells[2].textContent).toBe("—");

    const jitterRow = within(table).getByText("延迟抖动").closest("tr") as HTMLElement;
    const jitterCells = within(jitterRow).getAllByRole("cell");
    expect(jitterCells[1].textContent).toBe("—");
    expect(jitterCells[2].textContent).toBe("—");
  });

  it("suppresses tied p95 and jitter winners when a third compared node has null metrics", async () => {
    const tiedWithNullReport: NodeHealthReport = {
      generatedAt: NOW,
      windowHours: 24,
      nodes: [
        {
          node: "Tie-A",
          sampleCount: 10,
          successRate: 0.9,
          lastDelayMs: 120,
          p95DelayMs: 120,
          jitterMs: 15,
          lastOkAt: NOW - 10_000,
          consecutiveFailures: 0,
          groups: [{ group: "AUTO", sampleCount: 10, successRate: 0.9 }],
        },
        {
          node: "Tie-B",
          sampleCount: 10,
          successRate: 0.9,
          lastDelayMs: 120,
          p95DelayMs: 120,
          jitterMs: 15,
          lastOkAt: NOW - 10_000,
          consecutiveFailures: 0,
          groups: [{ group: "AUTO", sampleCount: 10, successRate: 0.9 }],
        },
        {
          node: "Null-C",
          sampleCount: 10,
          successRate: 0.8,
          lastDelayMs: null,
          p95DelayMs: null,
          jitterMs: null,
          lastOkAt: NOW - 10_000,
          consecutiveFailures: 0,
          groups: [{ group: "AUTO", sampleCount: 10, successRate: 0.8 }],
        },
      ],
    };
    getNodeHealthReport.mockResolvedValue(tiedWithNullReport);
    renderDrawer();

    await screen.findAllByRole("button", { name: /的健康历史/ });
    fireEvent.click(screen.getByRole("radio", { name: "横向对比" }));
    fireEvent.click(screen.getAllByRole("button", { name: "对比前 3" })[0]);

    const table = screen.getByRole("table");
    const headers = within(table).getAllByRole("columnheader");
    const columnFor = (name: string) =>
      headers.findIndex(
        (header) =>
          within(header).queryByRole("button", { name: `查看 ${name} 的健康历史` }) !== null
      );
    const tieA = columnFor("Tie-A");
    const tieB = columnFor("Tie-B");
    const nullC = columnFor("Null-C");
    expect(tieA).toBeGreaterThan(0);
    expect(tieB).toBeGreaterThan(0);
    expect(nullC).toBeGreaterThan(0);

    const p95Row = within(table).getByText("P95 延迟").closest("tr") as HTMLElement;
    const p95Cells = within(p95Row).getAllByRole("cell");
    expect(p95Cells[tieA].getAttribute("data-winner")).toBeNull();
    expect(p95Cells[tieB].getAttribute("data-winner")).toBeNull();
    expect(p95Cells[nullC].getAttribute("data-winner")).toBeNull();
    expect(p95Cells[nullC].textContent).toBe("—");

    const jitterRow = within(table).getByText("延迟抖动").closest("tr") as HTMLElement;
    const jitterCells = within(jitterRow).getAllByRole("cell");
    expect(jitterCells[tieA].getAttribute("data-winner")).toBeNull();
    expect(jitterCells[tieB].getAttribute("data-winner")).toBeNull();
    expect(jitterCells[nullC].getAttribute("data-winner")).toBeNull();
    expect(jitterCells[nullC].textContent).toBe("—");
  });
});

describe("NodeHealthDrawer detail & node switching", () => {
  it("toggles comparison and switches node from detail view", async () => {
    const onSelectNode = vi.fn().mockResolvedValue(undefined);
    const switchableGroupForNode = vi.fn((name: string) => (name === "US-01" ? "PROXY" : null));
    const activeNodeInGroup = vi.fn(() => "HK-01");

    render(
      <NodeHealthDrawer
        open
        onClose={vi.fn()}
        initialNode="US-01"
        coreRunning
        switchableGroupForNode={switchableGroupForNode}
        activeNodeInGroup={activeNodeInGroup}
        onSelectNode={onSelectNode}
      />
    );

    await screen.findByText("延迟时间线");

    const addCompare = screen.getByRole("button", { name: "加入对比" });
    fireEvent.click(addCompare);
    expect(screen.getByRole("button", { name: "移出对比" })).toBeTruthy();

    const detailUseBtn = screen.getByRole("button", { name: "在 PROXY 中选用 US-01" });
    expect(detailUseBtn.getAttribute("title")).toBe("在 PROXY 中选用 US-01");
    expect(switchableGroupForNode).toHaveBeenCalledWith("US-01", null);
    fireEvent.click(detailUseBtn);
    await waitFor(() => expect(onSelectNode).toHaveBeenCalledWith("PROXY", "US-01"));

    fireEvent.click(screen.getByRole("button", { name: "返回节点概览" }));
    expect(await screen.findByRole("radio", { name: "横向对比 (1)" })).toBeTruthy();
  });

  it("disables detail '加入对比' at the 4-node cap and when entry is missing while keeping '移出对比' enabled", async () => {
    getNodeHealthReport.mockResolvedValue(richReport);
    renderDrawer();

    await screen.findAllByRole("button", { name: /的健康历史/ });
    fireEvent.click(screen.getByRole("radio", { name: "横向对比" }));
    fireEvent.click(screen.getAllByRole("button", { name: "对比前 3" })[0]);
    fireEvent.click(screen.getByRole("button", { name: "HK-01" }));
    expect(screen.getByRole("radio", { name: "横向对比 (4)" })).toBeTruthy();

    fireEvent.click(screen.getByRole("radio", { name: "稳定榜单" }));
    fireEvent.click(screen.getByRole("button", { name: "查看 NEW-01 的健康历史" }));
    await screen.findByText("延迟时间线");
    expect((screen.getByRole("button", { name: "加入对比" }) as HTMLButtonElement).disabled).toBe(
      true
    );

    fireEvent.click(screen.getByRole("button", { name: "返回节点概览" }));
    fireEvent.click(await screen.findByRole("button", { name: "查看 US-01 的健康历史" }));
    await screen.findByText("延迟时间线");
    const removeButton = screen.getByRole("button", { name: "移出对比" }) as HTMLButtonElement;
    expect(removeButton.disabled).toBe(false);
    fireEvent.click(removeButton);
    expect((screen.getByRole("button", { name: "加入对比" }) as HTMLButtonElement).disabled).toBe(
      false
    );
  });

  it("disables detail '加入对比' when the inspected node has no entry in the report", async () => {
    getNodeHealthReport.mockResolvedValue(report);
    renderDrawer("Ghost-Node");

    await screen.findByText("延迟时间线");
    expect((screen.getByRole("button", { name: "加入对比" }) as HTMLButtonElement).disabled).toBe(
      true
    );
  });

  it("shows disabled current indicator when already active and hides switch button when core stopped", async () => {
    const onSelectNode = vi.fn().mockResolvedValue(undefined);
    const { rerender } = render(
      <NodeHealthDrawer
        open
        onClose={vi.fn()}
        initialNode="US-01"
        coreRunning
        switchableGroupForNode={() => "PROXY"}
        activeNodeInGroup={() => "US-01"}
        onSelectNode={onSelectNode}
      />
    );

    await screen.findByText("延迟时间线");
    expect((screen.getByRole("button", { name: "当前使用" }) as HTMLButtonElement).disabled).toBe(
      true
    );

    rerender(
      <NodeHealthDrawer
        open
        onClose={vi.fn()}
        initialNode="US-01"
        coreRunning={false}
        switchableGroupForNode={() => "PROXY"}
        activeNodeInGroup={() => "HK-01"}
        onSelectNode={onSelectNode}
      />
    );
    expect(screen.queryByRole("button", { name: "在 PROXY 中选用 US-01" })).toBeNull();
    expect(screen.queryByText("选用此节点")).toBeNull();
  });

  it("handles node switching and rejected promises cleanly from leaderboard and compare views", async () => {
    const onSelectNode = vi
      .fn()
      .mockRejectedValueOnce(new Error("switch failed"))
      .mockResolvedValueOnce(undefined);

    render(
      <NodeHealthDrawer
        open
        onClose={vi.fn()}
        coreRunning
        switchableGroupForNode={() => "PROXY"}
        activeNodeInGroup={() => "HK-01"}
        onSelectNode={onSelectNode}
      />
    );

    await screen.findAllByRole("button", { name: /的健康历史/ });
    fireEvent.click(screen.getByRole("radio", { name: "稳定榜单" }));

    expect(
      (screen.getByRole("button", { name: "当前使用 HK-01" }) as HTMLButtonElement).disabled
    ).toBe(true);

    const useUsButton = screen.getByRole("button", {
      name: "在 PROXY 中选用 US-01",
    }) as HTMLButtonElement;
    expect(useUsButton.getAttribute("title")).toBe("在 PROXY 中选用 US-01");
    fireEvent.click(useUsButton);

    await waitFor(() => expect(onSelectNode).toHaveBeenCalledWith("PROXY", "US-01"));
    await waitFor(() => expect(useUsButton.disabled).toBe(false));

    fireEvent.click(screen.getByRole("radio", { name: "横向对比" }));
    fireEvent.click(screen.getAllByRole("button", { name: "对比前 3" })[0]);

    const table = screen.getByRole("table");
    const compareUseButton = within(table).getByRole("button", {
      name: "在 PROXY 中选用 US-01",
    });
    expect(compareUseButton.getAttribute("title")).toBe("在 PROXY 中选用 US-01");
    fireEvent.click(compareUseButton);
    await waitFor(() => expect(onSelectNode).toHaveBeenCalledTimes(2));
    expect(onSelectNode).toHaveBeenLastCalledWith("PROXY", "US-01");
  });
});

const datacenterEgress: DiagnosticEgressIpStage = {
  ip: "203.0.113.10",
  asn: 16509,
  asnOrg: "AMAZON-02 - Amazon.com, Inc.",
  asnDbAvailable: true,
  endpoint: "https://api.ipify.org",
  error: null,
};

describe("NodeHealthDrawer local risk mitigation", () => {
  it("does not auto-run egress lookup and renders exit risk after explicit click", async () => {
    runEgressDiagnostics.mockResolvedValue(datacenterEgress);
    render(<NodeHealthDrawer open onClose={vi.fn()} coreRunning />);

    const rows = await screen.findAllByRole("button", { name: /的健康历史/ });
    expect(within(rows[0]).getByText("风险：高风险")).toBeTruthy();
    expect(screen.getByText(/隐私说明/)).toBeTruthy();
    expect(runEgressDiagnostics).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "检查出口 IP 与 ASN" }));
    await waitFor(() => expect(runEgressDiagnostics).toHaveBeenCalledTimes(1));

    expect(await screen.findByText("203.0.113.10")).toBeTruthy();
    expect(screen.getByText("AS16509 · AMAZON-02 - Amazon.com, Inc.")).toBeTruthy();
    expect(screen.getByText("出口 IP 属于数据中心/云服务商：AWS")).toBeTruthy();
    expect(screen.getAllByText("中风险").length).toBeGreaterThan(0);
    expect(screen.getByText("当前出口为数据中心 IP，建议切换到更健康的节点")).toBeTruthy();
  });

  it("shows a localized error when the egress lookup rejects", async () => {
    runEgressDiagnostics.mockRejectedValueOnce(new Error("egress blocked"));
    render(<NodeHealthDrawer open onClose={vi.fn()} coreRunning />);

    await screen.findAllByRole("button", { name: /的健康历史/ });
    fireEvent.click(screen.getByRole("button", { name: "检查出口 IP 与 ASN" }));

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("检查出口 IP 失败");
    expect(alert.textContent).toContain("egress blocked");
  });

  it("shows unavailable text when the egress lookup returns null without an error alert", async () => {
    runEgressDiagnostics.mockResolvedValueOnce(null);
    render(<NodeHealthDrawer open onClose={vi.fn()} coreRunning />);

    await screen.findAllByRole("button", { name: /的健康历史/ });
    fireEvent.click(screen.getByRole("button", { name: "检查出口 IP 与 ASN" }));

    expect(await screen.findByText(/无法获取出口诊断结果/)).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("shows the missing ASN database hint and unknown severity", async () => {
    runEgressDiagnostics.mockResolvedValueOnce({
      ip: "198.51.100.1",
      asn: null,
      asnOrg: null,
      asnDbAvailable: false,
      endpoint: "https://api.ipify.org",
      error: null,
    });
    render(<NodeHealthDrawer open onClose={vi.fn()} coreRunning />);

    await screen.findAllByRole("button", { name: /的健康历史/ });
    fireEvent.click(screen.getByRole("button", { name: "检查出口 IP 与 ASN" }));

    expect(await screen.findByText("198.51.100.1")).toBeTruthy();
    expect(screen.getByText("缺少本地 ASN 数据库，无法解析 ASN")).toBeTruthy();
    expect(screen.getByText("未知")).toBeTruthy();
    expect(screen.getByText("ASN 信息不可用")).toBeTruthy();
  });

  it("shows node risk reasons and switches to a suggested healthy candidate in detail view", async () => {
    const onSelectNode = vi.fn().mockResolvedValue(undefined);
    const switchableGroupForNode = vi.fn(() => "AUTO");
    const activeNodeInGroup = vi.fn(() => "HK-01");
    render(
      <NodeHealthDrawer
        open
        onClose={vi.fn()}
        initialNode="HK-01"
        coreRunning
        switchableGroupForNode={switchableGroupForNode}
        activeNodeInGroup={activeNodeInGroup}
        onSelectNode={onSelectNode}
      />
    );

    expect(await screen.findByText("本地风险提示")).toBeTruthy();
    expect(screen.getByText("连续失败 3 次")).toBeTruthy();
    expect(screen.getByText("成功率偏低（50%）")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /选用 HK-01/ })).toBeNull();

    const useButton = await screen.findByRole("button", { name: "在 AUTO 中选用 US-01" });
    fireEvent.click(useButton);
    await waitFor(() => expect(onSelectNode).toHaveBeenCalledWith("AUTO", "US-01"));
  });

  it("invalidates the exit IP snapshot after switching to a suggested healthy node", async () => {
    const onSelectNode = vi.fn().mockResolvedValue(undefined);
    runEgressDiagnostics.mockResolvedValueOnce(datacenterEgress);
    render(
      <NodeHealthDrawer
        open
        onClose={vi.fn()}
        coreRunning
        switchableGroupForNode={() => "AUTO"}
        activeNodeInGroup={() => "HK-01"}
        onSelectNode={onSelectNode}
      />
    );

    await screen.findAllByRole("button", { name: /的健康历史/ });
    fireEvent.click(screen.getByRole("button", { name: "检查出口 IP 与 ASN" }));

    expect(await screen.findByText("203.0.113.10")).toBeTruthy();
    expect(screen.getByText("出口 IP 属于数据中心/云服务商：AWS")).toBeTruthy();
    expect(screen.getByText("当前出口为数据中心 IP，建议切换到更健康的节点")).toBeTruthy();

    fireEvent.click(await screen.findByRole("button", { name: "在 AUTO 中选用 US-01" }));
    await waitFor(() => expect(onSelectNode).toHaveBeenCalledWith("AUTO", "US-01"));

    await waitFor(() => expect(screen.queryByText("203.0.113.10")).toBeNull());
    expect(screen.queryByText("出口 IP 属于数据中心/云服务商：AWS")).toBeNull();
    expect(screen.queryByText("当前出口为数据中心 IP，建议切换到更健康的节点")).toBeNull();
    expect(runEgressDiagnostics).toHaveBeenCalledTimes(1);
  });

  it("keeps the exit IP snapshot when switching to a suggested candidate rejects", async () => {
    const onSelectNode = vi.fn().mockRejectedValueOnce(new Error("switch failed"));
    runEgressDiagnostics.mockResolvedValueOnce(datacenterEgress);
    render(
      <NodeHealthDrawer
        open
        onClose={vi.fn()}
        coreRunning
        switchableGroupForNode={() => "AUTO"}
        activeNodeInGroup={() => "HK-01"}
        onSelectNode={onSelectNode}
      />
    );

    await screen.findAllByRole("button", { name: /的健康历史/ });
    fireEvent.click(screen.getByRole("button", { name: "检查出口 IP 与 ASN" }));

    expect(await screen.findByText("203.0.113.10")).toBeTruthy();
    expect(screen.getByText("出口 IP 属于数据中心/云服务商：AWS")).toBeTruthy();
    expect(screen.getByText("当前出口为数据中心 IP，建议切换到更健康的节点")).toBeTruthy();

    const useButton = await screen.findByRole("button", { name: "在 AUTO 中选用 US-01" });
    fireEvent.click(useButton);
    await waitFor(() => expect(onSelectNode).toHaveBeenCalledWith("AUTO", "US-01"));
    await waitFor(() => expect((useButton as HTMLButtonElement).disabled).toBe(false));

    expect(screen.getByText("203.0.113.10")).toBeTruthy();
    expect(screen.getByText("出口 IP 属于数据中心/云服务商：AWS")).toBeTruthy();
    expect(screen.getByText("当前出口为数据中心 IP，建议切换到更健康的节点")).toBeTruthy();
    expect(runEgressDiagnostics).toHaveBeenCalledTimes(1);
  });

  it("shows empty guidance without switch buttons when groups are not switchable or core is stopped", async () => {
    const switchableGroupForNode = vi.fn(() => null);
    const { rerender } = render(
      <NodeHealthDrawer
        open
        onClose={vi.fn()}
        coreRunning
        switchableGroupForNode={switchableGroupForNode}
        onSelectNode={vi.fn()}
      />
    );

    await screen.findAllByRole("button", { name: /的健康历史/ });
    expect(screen.getByText("检测到 1 个存在本地风险的节点")).toBeTruthy();
    expect(screen.getByText(/没有可一键切换的健康候选节点/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: /选用/ })).toBeNull();

    rerender(
      <NodeHealthDrawer
        open
        onClose={vi.fn()}
        coreRunning={false}
        switchableGroupForNode={() => "AUTO"}
        onSelectNode={vi.fn()}
      />
    );

    expect(
      (screen.getByRole("button", { name: "检查出口 IP 与 ASN" }) as HTMLButtonElement).disabled
    ).toBe(true);
    expect(screen.getByText("核心未运行，启动核心后才能检查出口 IP")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /选用/ })).toBeNull();
  });

  it("does not render a risk warning for a healthy node in detail view", async () => {
    render(<NodeHealthDrawer open onClose={vi.fn()} initialNode="US-01" />);

    await screen.findByText("延迟时间线");
    expect(screen.queryByText("本地风险提示")).toBeNull();
    expect(screen.queryByText("建议切换到以下健康节点")).toBeNull();
  });
});

describe("NodeHealthDrawer risk guidance states", () => {
  it("does not claim no risk when the report fails to load", async () => {
    getNodeHealthReport.mockRejectedValueOnce(new Error("health.db locked"));
    render(<NodeHealthDrawer open onClose={vi.fn()} coreRunning />);

    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(screen.queryByText("未检测到明显的本地风险。")).toBeNull();
  });

  it("does not claim no risk when the service returns null and shows unavailable text", async () => {
    getNodeHealthReport.mockResolvedValue(null);
    render(<NodeHealthDrawer open onClose={vi.fn()} coreRunning />);

    expect(await screen.findByText("健康数据不可用，暂无法评估本地风险")).toBeTruthy();
    expect(screen.queryByText("未检测到明显的本地风险。")).toBeNull();
  });

  it("shows unavailable guidance instead of empty candidate guidance when health data fails to load", async () => {
    getNodeHealthReport.mockRejectedValueOnce(new Error("health.db locked"));
    runEgressDiagnostics.mockResolvedValueOnce(datacenterEgress);
    render(<NodeHealthDrawer open onClose={vi.fn()} coreRunning />);

    expect(await screen.findByRole("alert")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "检查出口 IP 与 ASN" }));

    expect(await screen.findByText("203.0.113.10")).toBeTruthy();
    expect(screen.getByText("健康数据不可用，暂无法评估本地风险")).toBeTruthy();
    expect(
      screen.queryByText("没有可一键切换的健康候选节点（核心未运行、直连模式或分组不可切换）")
    ).toBeNull();
  });

  it("does not claim no risk when every node has insufficient samples", async () => {
    getNodeHealthReport.mockResolvedValue({
      generatedAt: NOW,
      windowHours: 24,
      nodes: [
        healthNode("NEW-01", {
          sampleCount: 2,
          groups: [{ group: "Proxy", sampleCount: 2, successRate: 1 }],
        }),
      ],
    });
    render(<NodeHealthDrawer open onClose={vi.fn()} coreRunning />);

    expect(await screen.findByText("节点样本不足，暂无法评估本地风险")).toBeTruthy();
    expect(screen.queryByText("未检测到明显的本地风险。")).toBeNull();
  });

  it("claims no risk only after an all-healthy confident report loads", async () => {
    getNodeHealthReport.mockResolvedValue({
      generatedAt: NOW,
      windowHours: 24,
      nodes: [healthNode("US-01")],
    });
    render(<NodeHealthDrawer open onClose={vi.fn()} coreRunning />);

    expect(await screen.findByText("未检测到明显的本地风险。")).toBeTruthy();
  });

  it("shows insufficient-sample guidance in overview and no risk warning in detail", async () => {
    getNodeHealthReport.mockResolvedValue({
      generatedAt: NOW,
      windowHours: 24,
      nodes: [
        healthNode("NEW-01", {
          sampleCount: 2,
          groups: [{ group: "Proxy", sampleCount: 2, successRate: 1 }],
        }),
      ],
    });
    render(<NodeHealthDrawer open onClose={vi.fn()} coreRunning />);

    expect(await screen.findByText("节点样本不足，暂无法评估本地风险")).toBeTruthy();
    expect(screen.queryByText("未检测到明显的本地风险。")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "查看 NEW-01 的健康历史" }));
    await screen.findByText("延迟时间线");
    expect(screen.queryByText("本地风险提示")).toBeNull();
    expect(screen.queryByText("建议切换到以下健康节点")).toBeNull();
  });
});

describe("NodeHealthDrawer candidate eligibility", () => {
  const fourHealthyWithRiskReport: NodeHealthReport = {
    generatedAt: NOW,
    windowHours: 24,
    nodes: [
      healthNode("RISKY-01", {
        sampleCount: 10,
        successRate: 0.5,
        lastDelayMs: 0,
        p95DelayMs: 320,
        jitterMs: 42,
        consecutiveFailures: 3,
        groups: [{ group: "Proxy", sampleCount: 10, successRate: 0.5 }],
      }),
      healthNode("FAST-01", { p95DelayMs: 50, jitterMs: 2 }),
      healthNode("MID-01", { p95DelayMs: 120, jitterMs: 12 }),
      healthNode("SLOW-01", { p95DelayMs: 200, jitterMs: 20 }),
      healthNode("FOURTH-01", { p95DelayMs: 400, jitterMs: 60 }),
    ],
  };

  it("offers the fourth healthy candidate when top-ranked candidates are not switchable", async () => {
    getNodeHealthReport.mockResolvedValue(fourHealthyWithRiskReport);
    const switchableGroupForNode = vi.fn((nodeName: string) =>
      ["FAST-01", "MID-01", "SLOW-01"].includes(nodeName) ? null : "Proxy"
    );
    render(
      <NodeHealthDrawer
        open
        onClose={vi.fn()}
        coreRunning
        switchableGroupForNode={switchableGroupForNode}
        activeNodeInGroup={() => "RISKY-01"}
        onSelectNode={vi.fn().mockResolvedValue(undefined)}
      />
    );

    await screen.findAllByRole("button", { name: /的健康历史/ });
    expect(await screen.findByRole("button", { name: "在 Proxy 中选用 FOURTH-01" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "在 Proxy 中选用 FAST-01" })).toBeNull();
    expect(screen.queryByRole("button", { name: "在 Proxy 中选用 MID-01" })).toBeNull();
    expect(screen.queryByRole("button", { name: "在 Proxy 中选用 SLOW-01" })).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "查看 RISKY-01 的健康历史" }));
    expect(await screen.findByRole("button", { name: "在 Proxy 中选用 FOURTH-01" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "在 Proxy 中选用 FAST-01" })).toBeNull();
  });

  it("excludes the healthy active node from switch candidates in overview and detail", async () => {
    getNodeHealthReport.mockResolvedValue({
      generatedAt: NOW,
      windowHours: 24,
      nodes: [
        healthNode("HK-01", { successRate: 0.5, consecutiveFailures: 3 }),
        healthNode("US-01"),
        healthNode("JP-01", { p95DelayMs: 200, jitterMs: 20 }),
      ],
    });
    const switchableGroupForNode = vi.fn(() => "Proxy");
    const activeNodeInGroup = vi.fn(() => "US-01");
    render(
      <NodeHealthDrawer
        open
        onClose={vi.fn()}
        coreRunning
        switchableGroupForNode={switchableGroupForNode}
        activeNodeInGroup={activeNodeInGroup}
        onSelectNode={vi.fn().mockResolvedValue(undefined)}
      />
    );

    await screen.findAllByRole("button", { name: /的健康历史/ });
    expect(await screen.findByRole("button", { name: "在 Proxy 中选用 JP-01" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "在 Proxy 中选用 US-01" })).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "查看 HK-01 的健康历史" }));
    expect(await screen.findByRole("button", { name: "在 Proxy 中选用 JP-01" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "在 Proxy 中选用 US-01" })).toBeNull();
  });
});

describe("NodeHealthDrawer egress error and race handling", () => {
  it("surfaces the backend egress error text alongside the unknown-risk state", async () => {
    runEgressDiagnostics.mockResolvedValueOnce({
      ip: null,
      asn: null,
      asnOrg: null,
      asnDbAvailable: true,
      endpoint: "https://api.ipify.org",
      error: "timeout",
    });
    render(<NodeHealthDrawer open onClose={vi.fn()} coreRunning />);

    await screen.findAllByRole("button", { name: /的健康历史/ });
    fireEvent.click(screen.getByRole("button", { name: "检查出口 IP 与 ASN" }));

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("检查出口 IP 失败");
    expect(alert.textContent).toContain("timeout");
    expect(screen.getByText("未知")).toBeTruthy();
    expect(screen.getByText("无法获取出口 IP")).toBeTruthy();
  });

  it("renders the asn-not-found exit reason when ASN is missing from an available database", async () => {
    runEgressDiagnostics.mockResolvedValueOnce({
      ip: "198.51.100.1",
      asn: null,
      asnOrg: null,
      asnDbAvailable: true,
      endpoint: "https://api.ipify.org",
      error: null,
    });
    render(<NodeHealthDrawer open onClose={vi.fn()} coreRunning />);

    await screen.findAllByRole("button", { name: /的健康历史/ });
    fireEvent.click(screen.getByRole("button", { name: "检查出口 IP 与 ASN" }));

    expect(await screen.findByText("198.51.100.1")).toBeTruthy();
    expect(screen.getAllByText("本地 ASN 数据库中未找到该出口 IP").length).toBeGreaterThanOrEqual(
      2
    );
    expect(screen.getByText("未知")).toBeTruthy();
  });

  it("renders the residential-or-other exit reason for a non-datacenter ASN", async () => {
    runEgressDiagnostics.mockResolvedValueOnce({
      ip: "198.51.100.2",
      asn: 7922,
      asnOrg: "Comcast Cable Communications, LLC",
      asnDbAvailable: true,
      endpoint: "https://api.ipify.org",
      error: null,
    });
    render(<NodeHealthDrawer open onClose={vi.fn()} coreRunning />);

    await screen.findAllByRole("button", { name: /的健康历史/ });
    fireEvent.click(screen.getByRole("button", { name: "检查出口 IP 与 ASN" }));

    expect(await screen.findByText("198.51.100.2")).toBeTruthy();
    expect(screen.getByText("AS7922 · Comcast Cable Communications, LLC")).toBeTruthy();
    expect(screen.getByText("出口 IP 未匹配到已知数据中心服务商")).toBeTruthy();
    expect(screen.getAllByText("低风险").length).toBeGreaterThan(0);
  });

  it("renders high-p95 and high-jitter node risk reasons in detail view", async () => {
    getNodeHealthReport.mockResolvedValue({
      generatedAt: NOW,
      windowHours: 24,
      nodes: [healthNode("LAGGY-01", { p95DelayMs: 1200, jitterMs: 200 }), healthNode("US-01")],
    });
    render(<NodeHealthDrawer open onClose={vi.fn()} initialNode="LAGGY-01" />);

    expect(await screen.findByText("本地风险提示")).toBeTruthy();
    expect(screen.getByText("P95 延迟偏高（1200 ms）")).toBeTruthy();
    expect(screen.getByText("延迟抖动偏高（200 ms）")).toBeTruthy();
  });

  it("ignores a stale egress response after close and reopen and allows a new lookup", async () => {
    const first = deferred<DiagnosticEgressIpStage | null>();
    const second = deferred<DiagnosticEgressIpStage | null>();
    runEgressDiagnostics.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
    const { rerender } = render(<NodeHealthDrawer open onClose={vi.fn()} coreRunning />);

    await screen.findAllByRole("button", { name: /的健康历史/ });
    fireEvent.click(screen.getByRole("button", { name: "检查出口 IP 与 ASN" }));
    await waitFor(() => expect(runEgressDiagnostics).toHaveBeenCalledTimes(1));

    rerender(<NodeHealthDrawer open={false} onClose={vi.fn()} coreRunning />);
    rerender(<NodeHealthDrawer open onClose={vi.fn()} coreRunning />);
    await screen.findAllByRole("button", { name: /的健康历史/ });

    await act(async () => {
      first.resolve({ ...datacenterEgress, ip: "198.51.100.77" });
      await first.promise;
    });
    expect(screen.queryByText("198.51.100.77")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "检查出口 IP 与 ASN" }));
    await waitFor(() => expect(runEgressDiagnostics).toHaveBeenCalledTimes(2));
    await act(async () => {
      second.resolve({ ...datacenterEgress, ip: "203.0.113.99" });
      await second.promise;
    });
    expect(await screen.findByText("203.0.113.99")).toBeTruthy();
    expect(screen.queryByText("198.51.100.77")).toBeNull();
  });

  it("renders only the latest result when duplicate egress lookups overlap", async () => {
    const first = deferred<DiagnosticEgressIpStage | null>();
    const second = deferred<DiagnosticEgressIpStage | null>();
    runEgressDiagnostics.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
    render(<NodeHealthDrawer open onClose={vi.fn()} coreRunning />);

    await screen.findAllByRole("button", { name: /的健康历史/ });
    const button = screen.getByRole("button", { name: "检查出口 IP 与 ASN" });
    act(() => {
      button.click();
      button.click();
    });
    expect(runEgressDiagnostics).toHaveBeenCalledTimes(2);

    await act(async () => {
      second.resolve({ ...datacenterEgress, ip: "203.0.113.20" });
      await second.promise;
    });
    expect(await screen.findByText("203.0.113.20")).toBeTruthy();

    await act(async () => {
      first.resolve({ ...datacenterEgress, ip: "203.0.113.10" });
      await first.promise;
    });
    expect(screen.queryByText("203.0.113.10")).toBeNull();
    expect(screen.getByText("203.0.113.20")).toBeTruthy();
  });
});
