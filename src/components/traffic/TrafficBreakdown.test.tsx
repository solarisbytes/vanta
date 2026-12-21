import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { TrafficBreakdown } from "./TrafficBreakdown";

describe("TrafficBreakdown", () => {
  it("renders unattributed delta when rangeTotal exceeds attributed sum", () => {
    render(
      <TrafficBreakdown
        rows={[{ key: "DOMAIN-SUFFIX,openai.com", upload: 1024, download: 2048 }]}
        label="规则"
        emptyText="空"
        rangeTotal={5120}
      />
    );
    expect(screen.getByText("DOMAIN-SUFFIX,openai.com")).toBeTruthy();
    expect(screen.getByText("未归因（短连接采样差值）")).toBeTruthy();
    expect(screen.getByText("40.0%")).toBeTruthy();
  });

  it("shows unattributed delta even when no dimension rows were attributed", () => {
    render(<TrafficBreakdown rows={[]} label="规则" emptyText="暂无归因" rangeTotal={2048} />);
    expect(screen.getByText("未归因（短连接采样差值）")).toBeTruthy();
    expect(screen.getByText("2.0 KB")).toBeTruthy();
    expect(screen.queryByText("暂无归因")).toBeNull();
  });

  it("hides unattributed delta when rangeTotal matches attributed sum", () => {
    render(
      <TrafficBreakdown
        rows={[{ key: "curl", upload: 1024, download: 2048 }]}
        label="进程"
        emptyText="空"
        rangeTotal={3072}
      />
    );
    expect(screen.queryByText("未归因（短连接采样差值）")).toBeNull();
  });
});
