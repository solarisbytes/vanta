import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

const { getSystemHealth } = vi.hoisted(() => ({ getSystemHealth: vi.fn() }));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return { ...actual, getSystemHealth };
});

import { useAppStore } from "@/stores/useAppStore";
import { SystemHealthSection } from "./SystemHealthSection";

beforeEach(() => {
  getSystemHealth.mockReset();
  getSystemHealth.mockResolvedValue({
    checkedAt: 1,
    safeMode: false,
    issues: [
      {
        id: "tun.fallback",
        severity: "warn",
        params: { reason: "tun-start-failed" },
        actions: ["retryTun"],
        since: 1,
      },
    ],
  });
  useAppStore.setState({
    coreRunning: true,
    tunEnabled: true,
    systemProxy: false,
    coreStartedAt: 1,
    toggleTun: vi.fn().mockResolvedValue(undefined),
    toasts: [],
  });
});

describe("SystemHealthSection", () => {
  it("renders an actionable issue and runs its action", async () => {
    const user = userEvent.setup();
    render(<SystemHealthSection />);

    await screen.findByText("TUN 启动失败，已降级为非 TUN 运行");
    await user.click(screen.getByRole("button", { name: "重试 TUN" }));

    await waitFor(() => expect(useAppStore.getState().toggleTun).toHaveBeenCalledWith(true));
  });
});
