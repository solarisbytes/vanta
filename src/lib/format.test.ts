import { describe, expect, it } from "vitest";
import { formatLatency, formatPercent, getLatencyColor } from "./format";

describe("formatLatency", () => {
  it("formats measured, timed-out and pending latencies", () => {
    expect(formatLatency(123, { timeout: "超时" })).toBe("123 ms");
    expect(formatLatency(0, { timeout: "超时" })).toBe("超时");
    expect(formatLatency(null, { timeout: "超时" })).toBeNull();
    expect(formatLatency(undefined, { timeout: "超时", pending: "未测试" })).toBe("未测试");
  });
});

describe("formatPercent", () => {
  it("keeps one decimal and flags values under the precision floor", () => {
    expect(formatPercent(12.34)).toBe("12.3%");
    expect(formatPercent(0.04)).toBe("<0.1%");
    expect(formatPercent(0)).toBe("0.0%");
  });
});

describe("getLatencyColor", () => {
  it("maps latency tiers and treats timeout as danger", () => {
    expect(getLatencyColor(undefined)).toBe("text-fg-muted");
    expect(getLatencyColor(0)).toBe("text-danger");
    expect(getLatencyColor(120)).toBe("text-success");
    expect(getLatencyColor(200)).toBe("text-warning");
    expect(getLatencyColor(500)).toBe("text-danger");
  });
});
