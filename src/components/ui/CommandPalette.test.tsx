import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { useAppStore } from "@/stores/useAppStore";
import { CommandPalette } from "./CommandPalette";

beforeEach(() => {
  useAppStore.setState({
    commandOpen: false,
    onboardingOpen: false,
  });
});

describe("CommandPalette", () => {
  it("filters and triggers the onboarding wizard action and closes the palette", async () => {
    const user = userEvent.setup();
    useAppStore.setState({ commandOpen: true, onboardingOpen: false });

    render(<CommandPalette />);

    const searchInput = screen.getByRole("textbox", { name: "搜索命令" });
    await user.type(searchInput, "上手向导");

    const onboardingButton = screen.getByRole("button", { name: /打开上手向导/ });
    await user.click(onboardingButton);

    expect(useAppStore.getState().onboardingOpen).toBe(true);
    expect(useAppStore.getState().commandOpen).toBe(false);
  });

  it("shows empty state when no command matches the query", async () => {
    const user = userEvent.setup();
    useAppStore.setState({ commandOpen: true, onboardingOpen: false });

    render(<CommandPalette />);

    const searchInput = screen.getByRole("textbox", { name: "搜索命令" });
    await user.type(searchInput, "definitely-no-match-xyz");

    expect(screen.getByText("未找到匹配命令")).toBeTruthy();
    expect(useAppStore.getState().onboardingOpen).toBe(false);
  });
});

describe("CommandPalette keyboard navigation", () => {
  it("supports ArrowUp/ArrowDown and Enter without only running the first item", async () => {
    const user = userEvent.setup();
    useAppStore.setState({ commandOpen: true, activePage: "dashboard" });
    render(<CommandPalette />);

    const input = screen.getByRole("textbox", { name: "搜索命令" });
    await user.type(input, "命令导航测试不会匹配");
    await user.clear(input);

    await user.keyboard("{ArrowDown}{ArrowDown}");
    await user.keyboard("{Enter}");

    expect(useAppStore.getState().activePage).not.toBe("dashboard");
    expect(useAppStore.getState().commandOpen).toBe(false);
  });
});
