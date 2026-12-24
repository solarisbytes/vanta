import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useAppStore } from "@/stores/useAppStore";
import type { NetworkSensorStatus } from "@/types/vanta";
import { ProxyToolkitDrawer } from "./ProxyToolkitDrawer";

const qrToDataURLMock = vi.fn(
  async (_text: string, _opts?: unknown) => "data:image/png;base64,fake"
);
const listLanAddressesMock = vi.fn(async () => [{ interface: "en0", ip: "192.168.1.25" }]);

function sensorFixture(): NetworkSensorStatus {
  return {
    mixedPort: 7899,
    systemProxy: {
      available: true,
      enabled: true,
      host: "127.0.0.1",
      port: 7899,
      matchesVanta: true,
    },
    tun: {
      configured: true,
      coreRunning: true,
      runtimeEnabled: true,
      interfaceFound: true,
      interfaceName: "utun4",
      interfaceAddress: "198.18.0.1",
      supported: true,
    },
    terminal: {
      shell: "zsh",
      rcPath: "/Users/demo/.zshrc",
      rcExists: true,
      hasProxyExports: false,
      managedBlock: true,
    },
    tools: [
      {
        id: "git",
        state: "off",
        supported: true,
        managed: false,
        configPath: "/Users/demo/.gitconfig",
        httpProxy: null,
        httpsProxy: null,
        detail: null,
      },
      {
        id: "docker",
        state: "external",
        supported: true,
        managed: false,
        configPath: "/Users/demo/.docker/config.json",
        httpProxy: "http://127.0.0.1:8080",
        httpsProxy: "http://127.0.0.1:8080",
        detail: null,
      },
    ],
    ownershipError: null,
    capturedAt: Date.now(),
  };
}

const getNetworkSensorMock = vi.fn(async () => sensorFixture());
const applyCliProxyMock = vi.fn(async (tool: string, host: string) => {
  const status = sensorFixture();
  const url = `http://${host}:${status.mixedPort}`;
  return {
    ...status,
    tools: status.tools.map((item) =>
      item.id === tool
        ? {
            ...item,
            state: "synced" as const,
            managed: true,
            httpProxy: url,
            httpsProxy: url,
          }
        : item
    ),
  };
});
const clearCliProxyMock = vi.fn(async (tool: string) => {
  const status = sensorFixture();
  return {
    ...status,
    tools: status.tools.map((item) =>
      item.id === tool
        ? { ...item, state: "off" as const, managed: false, httpProxy: null, httpsProxy: null }
        : item
    ),
  };
});
const runEgressDiagnosticsMock = vi.fn(async () => ({
  ip: "203.0.113.9",
  asn: 64500,
  asnOrg: "Demo Org",
  asnDbAvailable: true,
  endpoint: "https://api.ipify.org?format=json",
  error: null,
}));

vi.mock("qrcode", () => ({
  default: {
    toDataURL: (text: string, opts?: unknown) => qrToDataURLMock(text, opts),
  },
}));

vi.mock("@/services/tauri", async () => {
  const actual = await vi.importActual<typeof import("@/services/tauri")>("@/services/tauri");
  return {
    ...actual,
    listLanAddresses: () => listLanAddressesMock(),
    getNetworkSensor: () => getNetworkSensorMock(),
    applyCliProxy: (tool: string, host: string) => applyCliProxyMock(tool, host),
    clearCliProxy: (tool: string) => clearCliProxyMock(tool),
    runEgressDiagnostics: () => runEgressDiagnosticsMock(),
  };
});

describe("ProxyToolkitDrawer", () => {
  beforeEach(() => {
    qrToDataURLMock.mockClear();
    listLanAddressesMock.mockClear();
    getNetworkSensorMock.mockReset();
    getNetworkSensorMock.mockResolvedValue(sensorFixture());
    applyCliProxyMock.mockClear();
    clearCliProxyMock.mockClear();
    runEgressDiagnosticsMock.mockClear();
    useAppStore.setState({
      mixedPort: 7899,
      allowLan: true,
      controllerPort: 9090,
      toasts: [],
    });
  });

  it("switches shell templates with live port and generates secret-free LAN QR code", async () => {
    const user = userEvent.setup();
    render(<ProxyToolkitDrawer open onClose={() => {}} />);

    expect(screen.getByText(/export https_proxy=http:\/\/127\.0\.0\.1:7899/)).toBeTruthy();

    await waitFor(() => {
      expect(qrToDataURLMock).toHaveBeenCalledWith(
        "http://192.168.1.25:7899",
        expect.objectContaining({ width: 168 })
      );
    });
    const img = await screen.findByRole("img");
    expect(img.getAttribute("src")).toBe("data:image/png;base64,fake");
    expect(img.getAttribute("alt") ?? "").not.toContain("9090");

    await user.selectOptions(screen.getByLabelText("命令模板"), "fish");
    expect(screen.getByText(/set -gx https_proxy http:\/\/127\.0\.0\.1:7899/)).toBeTruthy();
  });

  it("falls back to loopback when a LAN refresh removes the selected host", async () => {
    listLanAddressesMock.mockResolvedValueOnce([{ interface: "en0", ip: "192.168.1.25" }]);
    listLanAddressesMock.mockResolvedValueOnce([{ interface: "en1", ip: "10.0.0.5" }]);
    const user = userEvent.setup();
    render(<ProxyToolkitDrawer open onClose={() => {}} />);

    await waitFor(() =>
      expect((screen.getByLabelText("代理地址") as HTMLSelectElement).textContent).toContain(
        "192.168.1.25"
      )
    );
    await user.selectOptions(screen.getByLabelText("代理地址"), "192.168.1.25");
    expect(screen.getByText(/export https_proxy=http:\/\/192\.168\.1\.25:7899/)).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "刷新局域网地址" }));

    await waitFor(() =>
      expect(screen.getByText(/export https_proxy=http:\/\/127\.0\.0\.1:7899/)).toBeTruthy()
    );
    expect(screen.queryByText(/192\.168\.1\.25/)).toBeNull();
    expect((screen.getByLabelText("代理地址") as HTMLSelectElement).value).toBe("127.0.0.1");
  });

  it("toggles allowLan directly via the LAN section switch", async () => {
    const updateSettings = vi.fn().mockResolvedValue(undefined);
    useAppStore.setState({ allowLan: false, updateSettings });
    const user = userEvent.setup();
    render(<ProxyToolkitDrawer open onClose={() => {}} />);

    const lanSwitch = screen.getByRole("switch", { name: "允许局域网连接" });
    expect(lanSwitch.getAttribute("aria-checked")).toBe("false");

    await user.click(lanSwitch);
    expect(updateSettings).toHaveBeenCalledWith({ allowLan: true });
  });

  it("shows sensor status, refreshes, and queries egress IP on demand", async () => {
    const user = userEvent.setup();
    render(<ProxyToolkitDrawer open onClose={() => {}} />);

    await waitFor(() => expect(screen.getByText("指向 Vanta")).toBeTruthy());
    expect(screen.getByText("utun4 · 198.18.0.1")).toBeTruthy();
    expect(screen.getByText("Vanta 受管区块")).toBeTruthy();
    expect(screen.getByText("/Users/demo/.zshrc")).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "刷新网络环境状态" }));
    expect(getNetworkSensorMock).toHaveBeenCalledTimes(2);

    await user.click(screen.getByRole("button", { name: "查询出口 IP" }));
    await waitFor(() => expect(screen.getByText("203.0.113.9 · AS64500 Demo Org")).toBeTruthy());
    expect(runEgressDiagnosticsMock).toHaveBeenCalledTimes(1);
  });

  it("applies and clears CLI proxy config with toasts and error handling", async () => {
    const user = userEvent.setup();
    render(<ProxyToolkitDrawer open onClose={() => {}} />);

    await waitFor(() => expect(screen.getByText("/Users/demo/.gitconfig")).toBeTruthy());
    const applyButtons = screen.getAllByRole("button", { name: "同步" });
    await user.click(applyButtons[0]);
    expect(applyCliProxyMock).toHaveBeenCalledWith("git", "127.0.0.1");
    await waitFor(() =>
      expect(
        useAppStore.getState().toasts.some((toast) => toast.title === "已同步 Git 代理配置")
      ).toBe(true)
    );

    const clearButton = await screen.findByRole("button", { name: "清除" });
    await user.click(clearButton);
    expect(clearCliProxyMock).toHaveBeenCalledWith("git");
    await waitFor(() =>
      expect(
        useAppStore.getState().toasts.some((toast) => toast.title === "已清除 Git 代理配置")
      ).toBe(true)
    );

    applyCliProxyMock.mockRejectedValueOnce(new Error("write failed"));
    const retryButtons = screen.getAllByRole("button", { name: "同步" });
    await user.click(retryButtons[0]);
    await waitFor(() =>
      expect(
        useAppStore.getState().toasts.some((toast) => toast.title === "同步 CLI 代理配置失败")
      ).toBe(true)
    );
  });

  it("reports clear and egress failures with error toasts", async () => {
    const status = sensorFixture();
    getNetworkSensorMock.mockResolvedValueOnce({
      ...status,
      tools: status.tools.map((item) =>
        item.id === "git"
          ? {
              ...item,
              state: "synced" as const,
              managed: true,
              httpProxy: "http://127.0.0.1:7899",
              httpsProxy: "http://127.0.0.1:7899",
            }
          : item
      ),
    });
    clearCliProxyMock.mockRejectedValueOnce(new Error("clear failed"));
    runEgressDiagnosticsMock.mockRejectedValueOnce(new Error("egress failed"));
    const user = userEvent.setup();
    render(<ProxyToolkitDrawer open onClose={() => {}} />);

    const clearButton = await screen.findByRole("button", { name: "清除" });
    await user.click(clearButton);
    await waitFor(() =>
      expect(
        useAppStore.getState().toasts.some((toast) => toast.title === "清除 CLI 代理配置失败")
      ).toBe(true)
    );

    await user.click(screen.getByRole("button", { name: "查询出口 IP" }));
    await waitFor(() =>
      expect(
        useAppStore.getState().toasts.some((toast) => toast.title === "出口 IP 查询失败")
      ).toBe(true)
    );
  });

  it("reports sensor load failures without breaking the toolkit", async () => {
    getNetworkSensorMock.mockRejectedValueOnce(new Error("sensor failed"));
    render(<ProxyToolkitDrawer open onClose={() => {}} />);

    await waitFor(() =>
      expect(
        useAppStore.getState().toasts.some((toast) => toast.title === "读取网络环境状态失败")
      ).toBe(true)
    );
    expect(screen.getAllByText("无法读取网络环境状态").length).toBeGreaterThan(0);
  });

  it("handles empty LAN addresses, load errors, and endpoint copy success/failure", async () => {
    const user = userEvent.setup();
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText },
      configurable: true,
    });

    listLanAddressesMock.mockResolvedValueOnce([]);
    const { unmount } = render(<ProxyToolkitDrawer open onClose={() => {}} />);

    await waitFor(() =>
      expect(screen.getByLabelText("局域网网卡").textContent).toContain("未检测到可用 IPv4 地址")
    );
    expect(screen.queryByRole("img")).toBeNull();
    unmount();

    listLanAddressesMock.mockRejectedValueOnce(new Error("if_addrs failed"));
    const { unmount: unmountErr } = render(<ProxyToolkitDrawer open onClose={() => {}} />);
    await waitFor(() =>
      expect(
        useAppStore.getState().toasts.some((toast) => toast.title === "读取局域网地址失败")
      ).toBe(true)
    );
    unmountErr();

    useAppStore.setState({ toasts: [] });
    listLanAddressesMock.mockResolvedValueOnce([{ interface: "en0", ip: "192.168.1.25" }]);
    render(<ProxyToolkitDrawer open onClose={() => {}} />);

    const copyHttp = await screen.findByRole("button", { name: "复制 HTTP / Mixed 地址" });
    await user.click(copyHttp);
    expect(writeText).toHaveBeenCalledWith("192.168.1.25:7899");
    expect(useAppStore.getState().toasts.some((toast) => toast.title === "已复制代理地址")).toBe(
      true
    );

    writeText.mockRejectedValueOnce(new Error("clipboard denied"));
    const copySocks = screen.getByRole("button", { name: "复制 SOCKS5 地址" });
    await user.click(copySocks);
    await waitFor(() =>
      expect(useAppStore.getState().toasts.some((toast) => toast.title === "复制失败")).toBe(true)
    );
  });
});
