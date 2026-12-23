import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

const { saveSettings } = vi.hoisted(() => ({ saveSettings: vi.fn() }));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return { ...actual, saveSettings };
});

import { useAppStore } from "@/stores/useAppStore";
import { SubscriptionSection } from "./SubscriptionSection";

beforeEach(() => {
  saveSettings.mockReset();
  saveSettings.mockResolvedValue(null);
  useAppStore.setState({
    filterInfoNodes: true,
    infoNodeBlocklist: ["倍率", "测试"],
    toasts: [],
  });
});

describe("SubscriptionSection", () => {
  it("toggles info-node filtering", async () => {
    const user = userEvent.setup();
    render(<SubscriptionSection />);

    const toggle = screen.getByRole("switch", { name: "过滤信息节点" });
    expect(toggle.getAttribute("aria-checked")).toBe("true");

    await user.click(toggle);

    await waitFor(() => expect(saveSettings).toHaveBeenCalledWith({ filterInfoNodes: false }));
    expect(useAppStore.getState().filterInfoNodes).toBe(false);
  });

  it("shows the blocklist count and opens the blocklist drawer", async () => {
    const user = userEvent.setup();
    render(<SubscriptionSection />);

    expect(screen.getByText("2 个词")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: /自定义屏蔽词/ }));
    expect(screen.getByRole("heading", { name: "信息节点屏蔽词" })).toBeTruthy();
  });
});
