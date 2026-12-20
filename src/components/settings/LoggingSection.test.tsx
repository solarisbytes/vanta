import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

const { saveSettings } = vi.hoisted(() => ({ saveSettings: vi.fn() }));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return { ...actual, saveSettings };
});

import { useAppStore } from "@/stores/useAppStore";
import { LoggingSection } from "./LoggingSection";

beforeEach(() => {
  saveSettings.mockReset();
  saveSettings.mockResolvedValue(null);
  useAppStore.setState({ coreLogLevel: "warning", logRetentionDays: 7, toasts: [] });
});

describe("LoggingSection", () => {
  it("saves the selected core log level", async () => {
    const user = userEvent.setup();
    render(<LoggingSection />);

    const select = screen.getByRole("combobox", { name: "内核日志级别" });
    expect((select as HTMLSelectElement).value).toBe("warning");

    await user.selectOptions(select, "error");

    await waitFor(() => expect(saveSettings).toHaveBeenCalledWith({ coreLogLevel: "error" }));
    expect(useAppStore.getState().coreLogLevel).toBe("error");
  });
});
