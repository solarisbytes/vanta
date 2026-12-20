import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { MemoryChart } from "./MemoryChart";

describe("MemoryChart", () => {
  it("shows a readout when hovering a sample and clears it on blur", () => {
    render(<MemoryChart data={[512, 1024, 2048]} />);
    expect(screen.getByText("悬停查看各时刻内存")).toBeTruthy();

    const button = screen.getByRole("button", { name: "3 秒前：内存 512 B" });
    fireEvent.mouseEnter(button);
    expect(screen.getByText("3 秒前 · 512 B")).toBeTruthy();

    fireEvent.blur(button);
    expect(screen.getByText("悬停查看各时刻内存")).toBeTruthy();
  });

  it("labels the newest sample as now", () => {
    render(<MemoryChart data={[512, 1024, 2048]} />);
    expect(screen.getByRole("button", { name: "现在：内存 2.0 KB" })).toBeTruthy();
  });
});
