import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { DiagnosticEgressIpStage, ProfileMeta } from "@/types/vanta";

const { runEgressDiagnostics } = vi.hoisted(() => ({
  runEgressDiagnostics: vi.fn<() => Promise<DiagnosticEgressIpStage | null>>(),
}));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return { ...actual, runEgressDiagnostics };
});

import { useAppStore } from "@/stores/useAppStore";
import { FirstConnectionChecklist } from "./FirstConnectionChecklist";

const SAMPLE_PROFILE: ProfileMeta = {
  id: "p1",
  name: "Starter Sub",
  type: "remote",
  url: "https://example.com/sub",
  updatedAt: 1767225600000,
  usedBytes: 0,
  totalBytes: 0,
  nodeCount: 12,
  ruleCount: 120,
  yamlPreview: "",
};

const initialActions = {
  startCore: useAppStore.getState().startCore,
  toggleSystemProxy: useAppStore.getState().toggleSystemProxy,
  openAddProfileModal: useAppStore.getState().openAddProfileModal,
  openTargetDiagnostics: useAppStore.getState().openTargetDiagnostics,
};

beforeEach(() => {
  runEgressDiagnostics.mockReset();
  useAppStore.setState({
    ...initialActions,
    profiles: [],
    activeProfileId: "",
    composition: { sources: [] },
    coreRunning: false,
    binaryFound: true,
    systemProxy: false,
    tunEnabled: false,
    toasts: [],
  });
});

describe("FirstConnectionChecklist", () => {
  it("opens profile import modal and fires onBeforeOpenImport when no profile exists", async () => {
    const user = userEvent.setup();
    const onBeforeOpenImport = vi.fn();
    const openAddProfileModal = vi.fn();
    useAppStore.setState({ openAddProfileModal });

    render(<FirstConnectionChecklist onBeforeOpenImport={onBeforeOpenImport} />);

    await user.click(screen.getByRole("button", { name: "导入订阅" }));
    expect(onBeforeOpenImport).toHaveBeenCalledTimes(1);
    expect(openAddProfileModal).toHaveBeenCalledTimes(1);
  });

  it("starts core from stopped state and surfaces missing-binary hint when binaryFound is false", async () => {
    const user = userEvent.setup();
    const startCore = vi.fn().mockResolvedValue(undefined);
    useAppStore.setState({
      profiles: [SAMPLE_PROFILE],
      activeProfileId: SAMPLE_PROFILE.id,
      coreRunning: false,
      binaryFound: false,
      startCore,
    });

    render(<FirstConnectionChecklist />);

    expect(screen.getByText("未检测到内核文件，启动时会自动下载。")).toBeTruthy();
    const enableProxyBtn = screen.getByRole("button", { name: "开启系统代理" });
    expect((enableProxyBtn as HTMLButtonElement).disabled).toBe(true);

    await user.click(screen.getByRole("button", { name: "下载并启动" }));
    expect(startCore).toHaveBeenCalledTimes(1);
  });

  it("enables system proxy when core is running and takeover is off", async () => {
    const user = userEvent.setup();
    const toggleSystemProxy = vi.fn().mockResolvedValue(undefined);
    useAppStore.setState({
      profiles: [SAMPLE_PROFILE],
      activeProfileId: SAMPLE_PROFILE.id,
      coreRunning: true,
      systemProxy: false,
      tunEnabled: false,
      toggleSystemProxy,
    });

    render(<FirstConnectionChecklist />);

    await user.click(screen.getByRole("button", { name: "开启系统代理" }));
    expect(toggleSystemProxy).toHaveBeenCalledWith(true);
  });

  it("verifies outbound connectivity with IP and ASN and resets when core stops", async () => {
    const user = userEvent.setup();
    runEgressDiagnostics.mockResolvedValue({
      ip: "203.0.113.42",
      asn: 13335,
      asnOrg: "Cloudflare, Inc.",
      asnDbAvailable: true,
      endpoint: "https://api.ipify.org",
      error: null,
    });
    useAppStore.setState({
      profiles: [SAMPLE_PROFILE],
      activeProfileId: SAMPLE_PROFILE.id,
      coreRunning: true,
      systemProxy: true,
    });

    const { rerender } = render(<FirstConnectionChecklist />);

    await user.click(screen.getByRole("button", { name: "验证连接" }));

    await waitFor(() => expect(screen.getByText("203.0.113.42")).toBeTruthy());
    expect(screen.getByText(/Cloudflare, Inc\./)).toBeTruthy();
    expect(screen.getByText("已连通")).toBeTruthy();

    useAppStore.setState({ coreRunning: false });
    rerender(<FirstConnectionChecklist />);

    expect(screen.queryByText("203.0.113.42")).toBeNull();
    expect(screen.queryByText("已连通")).toBeNull();
  });

  it("shows error message and diagnostics shortcut on diagnostic failure or null result", async () => {
    const user = userEvent.setup();
    const openTargetDiagnostics = vi.fn();
    runEgressDiagnostics.mockResolvedValueOnce({
      ip: null,
      asn: null,
      asnOrg: null,
      asnDbAvailable: false,
      endpoint: "https://api.ipify.org",
      error: "proxy connection refused",
    });
    useAppStore.setState({
      profiles: [SAMPLE_PROFILE],
      activeProfileId: SAMPLE_PROFILE.id,
      coreRunning: true,
      systemProxy: true,
      openTargetDiagnostics,
    });

    render(<FirstConnectionChecklist />);

    await user.click(screen.getByRole("button", { name: "验证连接" }));
    await waitFor(() => expect(screen.getByText("proxy connection refused")).toBeTruthy());

    await user.click(screen.getByRole("button", { name: "网络诊断" }));
    expect(openTargetDiagnostics).toHaveBeenCalledTimes(1);

    runEgressDiagnostics.mockResolvedValueOnce(null);
    await user.click(screen.getByRole("button", { name: "重试" }));
    await waitFor(() =>
      expect(
        screen.getByText("当前无法检测出口连通性，请确认内核正在运行并检查节点。")
      ).toBeTruthy()
    );
  });

  it("ignores stale connectivity response if core stops while probe is in flight", async () => {
    const user = userEvent.setup();
    let resolveProbe: ((value: DiagnosticEgressIpStage | null) => void) | null = null;
    runEgressDiagnostics.mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveProbe = resolve;
        })
    );
    useAppStore.setState({
      profiles: [SAMPLE_PROFILE],
      activeProfileId: SAMPLE_PROFILE.id,
      coreRunning: true,
      tunEnabled: true,
    });

    const { rerender } = render(<FirstConnectionChecklist />);
    expect(screen.getByText("增强模式（TUN）已开启。")).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "验证连接" }));
    expect(screen.getByText("正在检测当前出口 IP…")).toBeTruthy();

    useAppStore.setState({ coreRunning: false });
    rerender(<FirstConnectionChecklist />);

    resolveProbe!({
      ip: "198.51.100.7",
      asn: null,
      asnOrg: null,
      asnDbAvailable: false,
      endpoint: "https://api.ipify.org",
      error: null,
    });

    await waitFor(() => expect(screen.queryByText("正在检测当前出口 IP…")).toBeNull());
    expect(screen.queryByText("198.51.100.7")).toBeNull();
  });
});
