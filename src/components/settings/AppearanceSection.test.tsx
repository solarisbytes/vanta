import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { saveSettings } = vi.hoisted(() => ({ saveSettings: vi.fn() }));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return { ...actual, saveSettings };
});

import { useAppStore } from "@/stores/useAppStore";
import { AppearanceSection } from "./AppearanceSection";

const originalPlatform = navigator.platform;

beforeEach(() => {
  saveSettings.mockReset();
  saveSettings.mockResolvedValue(null);
  Object.defineProperty(navigator, "platform", { value: "MacIntel", configurable: true });
  useAppStore.setState({
    theme: "system",
    language: "system",
    traySpeed: true,
    toasts: [],
  });
});

afterEach(() => {
  Object.defineProperty(navigator, "platform", { value: originalPlatform, configurable: true });
});

describe("AppearanceSection", () => {
  it("saves the tray speed toggle on macOS", async () => {
    const user = userEvent.setup();
    render(<AppearanceSection />);

    const toggle = screen.getByRole("switch", { name: "托盘显示速率" });
    expect(toggle.getAttribute("aria-checked")).toBe("true");

    await user.click(toggle);

    await waitFor(() => expect(saveSettings).toHaveBeenCalledWith({ traySpeed: false }));
    expect(useAppStore.getState().traySpeed).toBe(false);
  });

  it("hides the tray speed toggle on non-macOS platforms", () => {
    Object.defineProperty(navigator, "platform", { value: "Win32", configurable: true });
    render(<AppearanceSection />);
    expect(screen.queryByRole("switch", { name: "托盘显示速率" })).toBeNull();
  });
});
