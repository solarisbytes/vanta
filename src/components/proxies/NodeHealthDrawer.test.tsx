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

import type { NodeHealthReport, NodeHealthSeries } from "@/types/vanta";
import { NodeHealthDrawer } from "./NodeHealthDrawer";

const NOW = Date.now();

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
