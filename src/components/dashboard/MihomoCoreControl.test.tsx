import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import { emptyMemoryHistory } from "@/stores/memoryHistory";
import { useAppStore } from "@/stores/useAppStore";
import { MihomoCoreControl } from "./MihomoCoreControl";

function renderExpanded(): void {
  render(<MihomoCoreControl />);
  fireEvent.click(screen.getByRole("button", { expanded: false }));
}

beforeEach(() => {
  useAppStore.setState({
    coreRunning: true,
    coreVersion: "Mihomo Meta v1.19.0",
    coreStartedAt: 1_700_000_000_000,
    controllerAddr: "127.0.0.1:9097",
    mixedPort: 7897,
    memoryBytes: 1024,
    memoryHistory: [512, 1024],
    serviceBusy: false,
  });
});

describe("MihomoCoreControl", () => {
  it("toggles details from a dedicated header button without wrapping actions", () => {
    render(<MihomoCoreControl />);
    const toggle = screen.getByRole("button", { expanded: false });
    const restart = screen.getByRole("button", { name: "重启" });
    const stop = screen.getByRole("button", { name: "停止" });

    // Actions are siblings of the toggle, never nested interactive controls.
    expect(toggle.contains(restart)).toBe(false);
    expect(toggle.contains(stop)).toBe(false);

    fireEvent.click(toggle);
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByText("127.0.0.1:9097")).toBeTruthy();

    fireEvent.click(restart);
    // Opening the confirmation dialog must not collapse the details panel.
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    expect(screen.getByText("重启 Mihomo 内核？")).toBeTruthy();
  });

  it("draws the memory sparkline once samples exist", () => {
    renderExpanded();
    expect(screen.getByRole("figure", { name: "内存占用曲线" })).toBeTruthy();
  });

  it("shows a pending hint while the memory history has no samples", () => {
    useAppStore.setState({ memoryHistory: emptyMemoryHistory() });
    renderExpanded();
    expect(screen.getByText("等待采样…")).toBeTruthy();
  });

  it("renders a flat line for a single memory sample", () => {
    useAppStore.setState({ memoryBytes: 4096, memoryHistory: [4096] });
    renderExpanded();
    const figure = screen.getByRole("figure", { name: "内存占用曲线" });
    expect(figure.querySelectorAll("path")).toHaveLength(2);
  });
});
