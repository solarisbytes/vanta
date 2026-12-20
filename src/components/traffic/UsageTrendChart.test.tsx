import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { UsageTrendChart, type UsageTrendPoint } from "./UsageTrendChart";

const POINTS: UsageTrendPoint[] = [
  { key: "2026-12-16", axisLabel: "12/16", title: "12月16日", upload: 512, download: 1024 },
  { key: "2026-12-17", axisLabel: "12/17", title: "12月17日", upload: 0, download: 2048 },
];

describe("UsageTrendChart", () => {
  it("shows the hovered day readout and drills down on click", () => {
    const onSelectPoint = vi.fn();
    render(
      <UsageTrendChart
        points={POINTS}
        ariaLabel="每日流量柱状图"
        idleHint="点击某天查看走势"
        emptyText="暂无用量记录"
        onSelectPoint={onSelectPoint}
      />
    );
    expect(screen.getByText("点击某天查看走势")).toBeTruthy();

    const button = screen.getByRole("button", {
      name: "12月16日：下载 1.0 KB，上传 512 B，查看当日走势",
    });
    expect(button.tabIndex).toBe(0);
    expect(
      screen.getByRole("button", {
        name: "12月17日：下载 2.0 KB，上传 0 B，查看当日走势",
      }).tabIndex
    ).toBe(-1);

    fireEvent.click(button);
    expect(onSelectPoint).toHaveBeenCalledWith(POINTS[0]);
    expect(screen.getByText("12月16日 · ↓ 1.0 KB · ↑ 512 B")).toBeTruthy();

    fireEvent.blur(button);
    expect(screen.getByText("点击某天查看走势")).toBeTruthy();
  });
});
