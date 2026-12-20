import { render, screen, waitFor } from "@testing-library/react";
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
});
