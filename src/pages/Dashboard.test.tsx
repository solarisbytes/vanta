import { fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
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

describe("DashboardPage onboarding checklist and mode guide", () => {
  it("shows first-connection checklist until dismissed and lets users open the setup wizard", async () => {
    const user = userEvent.setup();
    useAppStore.setState({
      onboardingCompleted: false,
      onboardingOpen: false,
      coreRunning: false,
      profiles: [],
    });

    const { rerender } = render(<DashboardPage />);

    expect(screen.getByText("首次连接检查")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "打开向导" }));
    expect(useAppStore.getState().onboardingOpen).toBe(true);

    await user.click(screen.getByRole("button", { name: "不再显示" }));
    expect(useAppStore.getState().onboardingCompleted).toBe(true);

    rerender(<DashboardPage />);
    expect(screen.queryByText("首次连接检查")).toBeNull();
  });

  it("opens ModeGuideDrawer from connection controls", async () => {
    const user = userEvent.setup();
    useAppStore.setState({ onboardingCompleted: true });

    render(<DashboardPage />);

    await user.click(screen.getByRole("button", { name: "模式说明" }));
    expect(screen.getByRole("dialog", { name: "模式与接管说明" })).toBeTruthy();
    expect(screen.getByText("流量接管方式")).toBeTruthy();
    expect(screen.getByText("订阅与策略")).toBeTruthy();
  });
});
