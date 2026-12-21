import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { DashboardPage } from "@/pages/Dashboard";
import { useAppStore } from "@/stores/useAppStore";

describe("DashboardPage system proxy mismatch banner", () => {
  it("shows passive restore alert only when desired and observed states diverge", () => {
    const toggleSpy = vi.fn().mockResolvedValue(undefined);
    useAppStore.setState({
      coreRunning: true,
      desiredSystemProxy: true,
      systemProxy: false,
      toggleSystemProxy: toggleSpy,
    });

    const { rerender } = render(<DashboardPage />);
    expect(screen.getByText("系统代理已变更或失效，当前未指向 Vanta。")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "恢复" }));
    expect(toggleSpy).toHaveBeenCalledWith(true);

    useAppStore.setState({ systemProxy: true });
    rerender(<DashboardPage />);
    expect(screen.queryByText("系统代理已变更或失效，当前未指向 Vanta。")).toBeNull();
  });
});
