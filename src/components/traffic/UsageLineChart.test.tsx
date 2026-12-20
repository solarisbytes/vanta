import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import type { UsageTrendPoint } from "./UsageTrendChart";
import { UsageLineChart } from "./UsageLineChart";

const POINTS: UsageTrendPoint[] = [
  {
    key: "quarter-0",
    axisLabel: "00:00",
    title: "12月18日 00:00–00:15",
    upload: 512,
    download: 1024,
  },
  {
    key: "quarter-15",
    axisLabel: "",
    title: "12月18日 00:15–00:30",
    upload: 0,
    download: 0,
  },
  {
    key: "quarter-30",
    axisLabel: "",
    title: "12月18日 00:30–00:45",
    upload: 0,
    download: 2048,
  },
  {
    key: "quarter-45",
    axisLabel: "",
    title: "12月18日 00:45–01:00",
    upload: 0,
    download: 0,
  },
];

describe("UsageLineChart", () => {
  it("only exposes observed buckets and shows the hovered readout", () => {
    render(
      <UsageLineChart
        points={POINTS}
        visibleCount={2}
        ariaLabel="日走势流量曲线图"
        idleHint="悬停查看 15 分钟明细"
        emptyText="该日暂无用量记录"
      />
    );
    expect(screen.getByText("悬停查看 15 分钟明细")).toBeTruthy();

    const first = screen.getByRole("button", {
      name: "12月18日 00:00–00:15：下载 1.0 KB，上传 512 B",
    });
    expect(
      screen.queryByRole("button", {
        name: "12月18日 00:30–00:45：下载 2.0 KB，上传 0 B",
      })
    ).toBeNull();

    fireEvent.mouseEnter(first);
    expect(screen.getByText("12月18日 00:00–00:15 · ↓ 1.0 KB · ↑ 512 B")).toBeTruthy();

    fireEvent.blur(first);
    expect(screen.getByText("悬停查看 15 分钟明细")).toBeTruthy();
  });
});
