import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { TrafficChart } from "./TrafficChart";

const DATA = [
  { time: "14:32:03", upload: 512, download: 1024 },
  { time: "14:32:04", upload: 0, download: 0 },
  { time: "14:32:05", upload: 0, download: 2048 },
];

describe("TrafficChart", () => {
  it("shows a readout when hovering a sample and clears it on blur", () => {
    render(<TrafficChart data={DATA} download={0} upload={0} />);
    expect(screen.getByText("悬停查看 60 秒内明细")).toBeTruthy();

    const button = screen.getByRole("button", {
      name: "14:32:03：下载 1.0 KB/s，上传 512 B/s",
    });
    fireEvent.mouseEnter(button);
    expect(screen.getByText("14:32:03 · ↓ 1.0 KB/s · ↑ 512 B/s")).toBeTruthy();

    fireEvent.blur(button);
    expect(screen.getByText("悬停查看 60 秒内明细")).toBeTruthy();
  });
});
