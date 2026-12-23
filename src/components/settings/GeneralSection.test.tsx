import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

const { saveSettings } = vi.hoisted(() => ({ saveSettings: vi.fn() }));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return { ...actual, saveSettings };
});

import { useAppStore } from "@/stores/useAppStore";
import { GeneralSection } from "./GeneralSection";

beforeEach(() => {
  saveSettings.mockReset();
  saveSettings.mockResolvedValue(null);
  useAppStore.setState({
    autostart: false,
    silentStart: false,
    findProcessMode: "strict",
    controllerAddr: "127.0.0.1:9097",
    coreRunning: false,
    coreVersion: "",
    globalShortcuts: {
      toggleSystemProxy: null,
      toggleTun: null,
      cycleMode: null,
      toggleWindow: null,
    },
    toasts: [],
  });
});

describe("GeneralSection", () => {
  it("saves the process lookup mode", async () => {
    const user = userEvent.setup();
    render(<GeneralSection />);

    const select = screen.getByRole("combobox", { name: "进程识别模式" });
    expect((select as HTMLSelectElement).value).toBe("strict");

    await user.selectOptions(select, "always");

    await waitFor(() => expect(saveSettings).toHaveBeenCalledWith({ findProcessMode: "always" }));
    expect(useAppStore.getState().findProcessMode).toBe("always");
  });

  it("records Control and Command distinctly on macOS and allows bare function keys", async () => {
    const user = userEvent.setup();
    const originalPlatform = navigator.platform;
    Object.defineProperty(navigator, "platform", { value: "MacIntel", configurable: true });
    try {
      render(<GeneralSection />);
      await user.click(screen.getByRole("button", { name: /全局快捷键/ }));
      const input = screen.getByLabelText("切换系统代理");

      fireEvent.keyDown(input, { key: "K", ctrlKey: true, shiftKey: true });
      await waitFor(() =>
        expect(saveSettings).toHaveBeenCalledWith({
          globalShortcuts: expect.objectContaining({ toggleSystemProxy: "Control+Shift+K" }),
        })
      );

      fireEvent.keyDown(input, { key: "K", metaKey: true });
      await waitFor(() =>
        expect(saveSettings).toHaveBeenCalledWith({
          globalShortcuts: expect.objectContaining({ toggleSystemProxy: "Command+K" }),
        })
      );

      fireEvent.keyDown(input, { key: "F8" });
      await waitFor(() =>
        expect(saveSettings).toHaveBeenCalledWith({
          globalShortcuts: expect.objectContaining({ toggleSystemProxy: "F8" }),
        })
      );
    } finally {
      Object.defineProperty(navigator, "platform", {
        value: originalPlatform,
        configurable: true,
      });
    }
  });

  it("opens the onboarding wizard from the setup wizard row", async () => {
    const user = userEvent.setup();
    useAppStore.setState({ onboardingOpen: false });

    render(<GeneralSection />);
    await user.click(screen.getByRole("button", { name: /上手向导/ }));
    expect(useAppStore.getState().onboardingOpen).toBe(true);
  });
});
