import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

const { flushMihomoFakeipCacheMock, getProtectionOverviewMock } = vi.hoisted(() => ({
  flushMihomoFakeipCacheMock: vi.fn(),
  getProtectionOverviewMock: vi.fn(),
}));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return {
    ...actual,
    flushMihomoFakeipCache: (...args: unknown[]) => flushMihomoFakeipCacheMock(...args),
    getProtectionOverview: (...args: unknown[]) => getProtectionOverviewMock(...args),
  };
});

import { useAppStore } from "@/stores/useAppStore";
import { DnsProtectionSection } from "./DnsProtectionSection";

beforeEach(() => {
  flushMihomoFakeipCacheMock.mockReset();
  getProtectionOverviewMock.mockReset();
  getProtectionOverviewMock.mockResolvedValue(null);
  useAppStore.setState({ coreRunning: false, toasts: [] });
});

describe("DnsProtectionSection", () => {
  it("disables Fake-IP flush when core is stopped and confirms before flushing when running", async () => {
    const user = userEvent.setup();
    const { rerender } = render(<DnsProtectionSection />);

    const clearBtn = screen.getByRole("button", { name: "清空 Fake-IP 缓存" }) as HTMLButtonElement;
    expect(clearBtn.disabled).toBe(true);

    useAppStore.setState({ coreRunning: true });
    rerender(<DnsProtectionSection />);
    expect(clearBtn.disabled).toBe(false);

    flushMihomoFakeipCacheMock.mockResolvedValueOnce(undefined);
    await user.click(clearBtn);
    expect(flushMihomoFakeipCacheMock).not.toHaveBeenCalled();

    const confirmBtn = screen.getByRole("button", { name: "确认清空" });
    await user.click(confirmBtn);

    await waitFor(() => expect(flushMihomoFakeipCacheMock).toHaveBeenCalledTimes(1));
    expect(
      useAppStore.getState().toasts.some((toast) => toast.title === "已清空 Fake-IP 缓存")
    ).toBe(true);

    flushMihomoFakeipCacheMock.mockRejectedValueOnce(new Error("controller unreachable"));
    await user.click(clearBtn);
    await user.click(screen.getByRole("button", { name: "确认清空" }));
    await waitFor(() =>
      expect(
        useAppStore.getState().toasts.some((toast) => toast.title === "清空 Fake-IP 缓存失败")
      ).toBe(true)
    );
  });
});
