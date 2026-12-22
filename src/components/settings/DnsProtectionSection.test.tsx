import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

const { flushMihomoFakeipCacheMock, getProtectionOverviewMock, queryMihomoDnsMock } = vi.hoisted(
  () => ({
    flushMihomoFakeipCacheMock: vi.fn(),
    getProtectionOverviewMock: vi.fn(),
    queryMihomoDnsMock: vi.fn(),
  })
);

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return {
    ...actual,
    flushMihomoFakeipCache: (...args: unknown[]) => flushMihomoFakeipCacheMock(...args),
    getProtectionOverview: (...args: unknown[]) => getProtectionOverviewMock(...args),
    queryMihomoDns: (...args: unknown[]) => queryMihomoDnsMock(...args),
  };
});

import { useAppStore } from "@/stores/useAppStore";
import { DnsProtectionSection } from "./DnsProtectionSection";

beforeEach(() => {
  flushMihomoFakeipCacheMock.mockReset();
  getProtectionOverviewMock.mockReset();
  queryMihomoDnsMock.mockReset();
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

  it("runs a DNS query from the drawer and marks Fake-IP answers", async () => {
    const user = userEvent.setup();
    useAppStore.setState({ coreRunning: true });
    queryMihomoDnsMock.mockResolvedValueOnce({
      name: "example.com",
      recordType: "A",
      status: 0,
      isFakeIp: true,
      answers: [{ name: "example.com", recordType: 1, ttl: 1, data: "198.18.0.12" }],
    });

    render(<DnsProtectionSection />);
    await user.click(screen.getByRole("button", { name: "DNS 解析诊断" }));

    expect(screen.getByRole("dialog", { name: "DNS 解析诊断" })).toBeTruthy();
    await user.type(screen.getByLabelText("要查询的域名"), "example.com");
    await user.click(screen.getByRole("button", { name: "查询" }));

    await waitFor(() => expect(queryMihomoDnsMock).toHaveBeenCalledWith("example.com", "A"));
    expect(await screen.findByText("Fake-IP")).toBeTruthy();
    expect(screen.getByText("198.18.0.12")).toBeTruthy();
  });
});
