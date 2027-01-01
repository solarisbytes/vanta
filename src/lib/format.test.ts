import { describe, expect, it } from "vitest";
import { formatBytes, formatLatency, formatPercent, getLatencyColor } from "./format";

describe("formatLatency", () => {
  it("formats measured, timed-out and pending latencies", () => {
    expect(formatLatency(123, { timeout: "超时" })).toBe("123 ms");
    expect(formatLatency(0, { timeout: "超时" })).toBe("超时");
    expect(formatLatency(null, { timeout: "超时" })).toBeNull();
    expect(formatLatency(undefined, { timeout: "超时", pending: "未测试" })).toBe("未测试");
  });
});

describe("formatBytes", () => {
  it("handles fractional bytes and non-finite values", () => {
    expect(formatBytes(0.5)).toBe("1 B");
    expect(formatBytes(1)).toBe("1 B");
    expect(formatBytes(1536)).toBe("1.5 KB");
    expect(formatBytes(Number.NaN)).toBe("0 B");
    expect(formatBytes(-1)).toBe("0 B");
  });
});

describe("formatPercent", () => {
  it("keeps one decimal and flags values under the precision floor", () => {
    expect(formatPercent(12.34)).toBe("12.3%");
    expect(formatPercent(0.04)).toBe("<0.1%");
    expect(formatPercent(0)).toBe("0.0%");
  });

  it("scales the precision floor with the requested decimals", () => {
    expect(formatPercent(0.4, 0)).toBe("<1%");
    expect(formatPercent(1.2, 0)).toBe("1%");
    expect(formatPercent(0.004, 2)).toBe("<0.01%");
    expect(formatPercent(0.05, 2)).toBe("0.05%");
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
