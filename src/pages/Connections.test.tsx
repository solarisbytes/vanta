import type { ReactNode } from "react";
import { fireEvent, render, screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ConnectionsPage } from "@/pages/Connections";
import { useAppStore } from "@/stores/useAppStore";
import type { ConnectionItem } from "@/types/vanta";

vi.mock("@/components/ui", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/components/ui")>();
  return {
    ...actual,
    VirtualList: function MockVirtualList<T>({
      items,
      renderItem,
    }: {
      items: T[];
      renderItem: (item: T, index: number) => ReactNode;
    }) {
      return <div>{items.map((item, index) => renderItem(item, index))}</div>;
    },
  };
});

function makeConn(overrides: Partial<ConnectionItem> & { id: string }): ConnectionItem {
  return {
    host: "example.com:443",
    network: "tcp",
    type: "HTTPS",
    sourceIP: "127.0.0.1:50000",
    destinationIP: "1.1.1.1",
    rule: "MATCH",
    rulePayload: "",
    chains: ["DIRECT"],
    upload: 0,
    download: 0,
    uploadSpeed: 0,
    downloadSpeed: 0,
    startTime: Date.now() - 120_000,
    ...overrides,
  };
}

const chromeGithub = makeConn({
  id: "c1",
  host: "api.github.com:443",
  process: "Chrome",
  rule: "DOMAIN-SUFFIX",
  rulePayload: "github.com",
  chains: ["🇭🇰 香港 01", "🚀 节点选择"],
  downloadSpeed: 900_000,
  uploadSpeed: 120_000,
});

const terminalDirect = makeConn({
  id: "c2",
  host: "223.5.5.5:443",
  process: "Terminal",
  rule: "GEOIP",
  rulePayload: "CN",
  chains: ["DIRECT"],
  downloadSpeed: 200_000,
  uploadSpeed: 10_000,
});

beforeEach(() => {
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(() => null);
  useAppStore.setState({
    connections: [chromeGithub, terminalDirect],
    findProcessMode: "always",
  });
});

describe("ConnectionsPage flow view", () => {
  it("stays on the flow view and shows node connections in the dock", () => {
    render(<ConnectionsPage />);

    // List view first.
    expect(screen.getByText("api.github.com:443")).toBeTruthy();
    expect(screen.getByText("目标主机")).toBeTruthy();

    fireEvent.click(screen.getByRole("radio", { name: "流向" }));

    // Flow view is active (list header is gone).
    expect(screen.queryByText("目标主机")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /Chrome/ }));

    // Still on the flow view; the dock lists the node's connections.
    expect(screen.queryByText("目标主机")).toBeNull();
    const dock = screen.getByRole("region", { name: "节点连接" });
    expect(within(dock).getByText("api.github.com:443")).toBeTruthy();
    expect(within(dock).queryByText("223.5.5.5:443")).toBeNull();

    // Full details opens the existing connection drawer on top.
    fireEvent.click(within(dock).getByRole("button", { name: /api\.github\.com:443/ }));
    fireEvent.click(within(dock).getByRole("button", { name: "完整详情" }));
    expect(screen.getByText("连接详情")).toBeTruthy();
  });

  it("deep-links the process hint to the process identification setting", () => {
    useAppStore.setState({ findProcessMode: "strict", settingsSectionFocus: null });
    render(<ConnectionsPage />);

    fireEvent.click(screen.getByRole("radio", { name: "流向" }));
    fireEvent.click(screen.getByRole("button", { name: "前往设置" }));

    expect(useAppStore.getState().settingsSectionFocus).toBe("find-process-mode");
    expect(useAppStore.getState().activePage).toBe("settings");
  });
});
