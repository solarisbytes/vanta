import { fireEvent, render, screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ConnectionFlow } from "@/components/connections/ConnectionFlow";
import type { ConnectionItem } from "@/types/vanta";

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
    startTime: Date.now() - 180_000,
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

const closedConn = makeConn({
  id: "c3",
  host: "closed.example.com:443",
  process: "ClosedApp",
  chains: ["DIRECT"],
  closed: true,
});

function renderFlow(overrides?: {
  connections?: ConnectionItem[];
  findProcessMode?: "off" | "strict" | "always";
}) {
  const onOpenConnectionDetail = vi.fn();
  const onCloseConnection = vi.fn();
  const onOpenSettings = vi.fn();
  render(
    <ConnectionFlow
      connections={overrides?.connections ?? [chromeGithub, terminalDirect, closedConn]}
      findProcessMode={overrides?.findProcessMode ?? "always"}
      onOpenSettings={onOpenSettings}
      onOpenConnectionDetail={onOpenConnectionDetail}
      onCloseConnection={onCloseConnection}
    />
  );
  return { onOpenConnectionDetail, onCloseConnection, onOpenSettings };
}

function createFakeContext() {
  const arcs: Array<{ x: number; y: number }> = [];
  const ctx = {
    arcs,
    clearRect: vi.fn(),
    save: vi.fn(),
    restore: vi.fn(),
    beginPath: vi.fn(),
    moveTo: vi.fn(),
    lineTo: vi.fn(),
    bezierCurveTo: vi.fn(),
    closePath: vi.fn(),
    arc: (x: number, y: number) => {
      arcs.push({ x, y });
    },
    fill: vi.fn(),
    stroke: vi.fn(),
    setLineDash: vi.fn(),
    setTransform: vi.fn(),
  };
  return ctx as unknown as CanvasRenderingContext2D & { arcs: Array<{ x: number; y: number }> };
}

beforeEach(() => {
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(() => null);
});

describe("ConnectionFlow", () => {
  it("renders ingress, rule and egress nodes with both speeds and skips closed connections", () => {
    renderFlow();

    const chrome = screen.getByRole("button", { name: /Chrome/ });
    expect(chrome.getAttribute("aria-label")).toContain("下载");
    expect(chrome.getAttribute("aria-label")).toContain("上传");
    expect(screen.queryByRole("button", { name: /ClosedApp/ })).toBeNull();
    expect(screen.getByRole("button", { name: /DOMAIN-SUFFIX,github\.com/ })).toBeTruthy();
    expect(screen.getByRole("button", { name: /🇭🇰 香港 01/ })).toBeTruthy();
  });

  it("warns about process matching outside Always mode and links to settings", () => {
    const { onOpenSettings } = renderFlow({
      connections: [chromeGithub],
      findProcessMode: "strict",
    });

    expect(screen.getByText(/进程识别模式不是「始终」/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "前往设置" }));
    expect(onOpenSettings).toHaveBeenCalledTimes(1);
  });

  it("merges unknown processes into one node and hides the hint in Always mode", () => {
    const noProcess = makeConn({
      id: "c4",
      host: "example.com:443",
      chains: ["DIRECT"],
      downloadSpeed: 1000,
    });
    renderFlow({ connections: [noProcess], findProcessMode: "always" });

    expect(screen.queryByText(/进程识别模式不是「始终」/)).toBeNull();
    expect(screen.getAllByRole("button", { name: /未知进程/ })).toHaveLength(1);
  });

  it("lists the node's active connections in the dock when the node is clicked", () => {
    renderFlow();
    expect(screen.getByText("悬停节点或链路查看速率 · 点击节点查看该节点的连接")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: /Chrome/ }));

    const dock = screen.getByRole("region", { name: "节点连接" });
    expect(within(dock).getByText("入口 · 来源")).toBeTruthy();
    expect(within(dock).getByText("Chrome")).toBeTruthy();
    expect(within(dock).getByText("1 条连接")).toBeTruthy();
    expect(within(dock).getByText("api.github.com:443")).toBeTruthy();
    expect(within(dock).queryByText("223.5.5.5:443")).toBeNull();
    expect(within(dock).queryByText("closed.example.com:443")).toBeNull();

    // Clicking the same node again collapses the selection back to idle.
    fireEvent.click(screen.getByRole("button", { name: /Chrome/ }));
    expect(
      within(dock).getByText("悬停节点或链路查看速率 · 点击节点查看该节点的连接")
    ).toBeTruthy();
    expect(within(dock).queryByText("api.github.com:443")).toBeNull();
  });

  it("opens the in-dock connection detail with the route chain and actions", () => {
    const { onOpenConnectionDetail, onCloseConnection } = renderFlow();
    fireEvent.click(screen.getByRole("button", { name: /Chrome/ }));

    const dock = screen.getByRole("region", { name: "节点连接" });
    fireEvent.click(within(dock).getByRole("button", { name: /api\.github\.com:443/ }));

    expect(within(dock).getByRole("button", { name: /返回 Chrome/ })).toBeTruthy();
    expect(within(dock).getByText("api.github.com:443")).toBeTruthy();
    expect(within(dock).getByText("Chrome")).toBeTruthy();
    expect(within(dock).getByText("DOMAIN-SUFFIX,github.com")).toBeTruthy();
    expect(within(dock).getByText("🚀 节点选择")).toBeTruthy();
    expect(within(dock).getByText("🇭🇰 香港 01")).toBeTruthy();

    fireEvent.click(within(dock).getByRole("button", { name: "完整详情" }));
    expect(onOpenConnectionDetail).toHaveBeenCalledWith(chromeGithub);

    fireEvent.click(within(dock).getByRole("button", { name: "断开连接" }));
    expect(onCloseConnection).toHaveBeenCalledWith(chromeGithub);

    fireEvent.click(within(dock).getByRole("button", { name: /返回 Chrome/ }));
    expect(within(dock).getByText("1 条连接")).toBeTruthy();
  });

  it("keeps the bottom dock collapsed until a node is selected", () => {
    renderFlow();
    expect(screen.getByRole("button", { name: "展开连接面板" })).toBeTruthy();
    expect(screen.queryByRole("region", { name: "节点连接" })).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: /Chrome/ }));
    expect(screen.queryByRole("button", { name: "展开连接面板" })).toBeNull();
    expect(screen.getByRole("region", { name: "节点连接" })).toBeTruthy();
  });

  it("collapses the dock and re-expands it when a node is clicked", () => {
    renderFlow();
    fireEvent.click(screen.getByRole("button", { name: /Chrome/ }));

    fireEvent.click(screen.getByRole("button", { name: "收起连接面板" }));
    expect(screen.getByRole("button", { name: "展开连接面板" })).toBeTruthy();
    expect(screen.queryByText("api.github.com:443")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: /DOMAIN-SUFFIX,github\.com/ }));
    expect(screen.queryByRole("button", { name: "展开连接面板" })).toBeNull();
    expect(screen.getByRole("region", { name: "节点连接" })).toBeTruthy();
  });

  it("highlights the selected node's routes and dims unrelated nodes", () => {
    renderFlow();
    const terminal = screen.getByRole("button", { name: /Terminal/ });
    fireEvent.mouseEnter(screen.getByRole("button", { name: /Chrome/ }));
    expect(terminal.className).toContain("opacity-40");
    fireEvent.mouseLeave(screen.getByRole("button", { name: /Chrome/ }));
    expect(terminal.className).not.toContain("opacity-40");

    fireEvent.click(screen.getByRole("button", { name: /Chrome/ }));
    expect(terminal.className).toContain("opacity-40");

    fireEvent.keyDown(window, { key: "Escape" });
    expect(terminal.className).not.toContain("opacity-40");
  });

  it("keeps node order stable across snapshot updates", () => {
    const ruleB = makeConn({
      id: "rb",
      process: "App",
      rule: "DOMAIN-SUFFIX",
      rulePayload: "b.com",
      chains: ["node-x"],
      downloadSpeed: 100,
    });
    const ruleD = makeConn({
      id: "rd",
      process: "App",
      rule: "DOMAIN-SUFFIX",
      rulePayload: "d.com",
      chains: ["node-x"],
      downloadSpeed: 100,
    });
    const { rerender } = render(
      <ConnectionFlow
        connections={[ruleB, ruleD]}
        findProcessMode="always"
        onOpenSettings={vi.fn()}
        onOpenConnectionDetail={vi.fn()}
        onCloseConnection={vi.fn()}
      />
    );
    const ruleNames = () =>
      screen
        .getAllByRole("button", { name: /DOMAIN-SUFFIX/ })
        .map((el) => el.getAttribute("aria-label") ?? "");
    expect(ruleNames()[0]).toContain("b.com");
    expect(ruleNames()[1]).toContain("d.com");

    const ruleA = makeConn({
      id: "ra",
      process: "App",
      rule: "DOMAIN-SUFFIX",
      rulePayload: "a.com",
      chains: ["node-x"],
      downloadSpeed: 900,
    });
    rerender(
      <ConnectionFlow
        connections={[ruleB, ruleD, ruleA]}
        findProcessMode="always"
        onOpenSettings={vi.fn()}
        onOpenConnectionDetail={vi.fn()}
        onCloseConnection={vi.fn()}
      />
    );
    const names = ruleNames();
    expect(names[0]).toContain("b.com");
    expect(names[1]).toContain("d.com");
    expect(names[2]).toContain("a.com");
  });

  it("ignores Escape while a modal dialog is open", () => {
    renderFlow();
    fireEvent.click(screen.getByRole("button", { name: /Chrome/ }));
    expect(
      within(screen.getByRole("region", { name: "节点连接" })).getByText("api.github.com:443")
    ).toBeTruthy();

    const dialog = document.createElement("div");
    dialog.setAttribute("role", "dialog");
    dialog.setAttribute("aria-modal", "true");
    document.body.appendChild(dialog);
    fireEvent.keyDown(window, { key: "Escape" });
    expect(
      within(screen.getByRole("region", { name: "节点连接" })).getByText("api.github.com:443")
    ).toBeTruthy();
    dialog.remove();

    fireEvent.keyDown(window, { key: "Escape" });
    expect(
      within(screen.getByRole("region", { name: "节点连接" })).queryByText("api.github.com:443")
    ).toBeNull();
  });

  it("labels blocked hops in the connection detail", () => {
    const blocked = makeConn({
      id: "b1",
      host: "ads.example.com:443",
      process: "App",
      rule: "RULE-SET",
      rulePayload: "ads",
      chains: ["REJECT"],
    });
    renderFlow({ connections: [blocked] });
    fireEvent.click(screen.getByRole("button", { name: /App/ }));
    const dock = screen.getByRole("region", { name: "节点连接" });
    fireEvent.click(within(dock).getByRole("button", { name: /ads\.example\.com/ }));
    expect(within(dock).getByText("拦截 · 丢弃")).toBeTruthy();
  });

  it("keeps packet positions frozen under prefers-reduced-motion", () => {
    const fakeCtx = createFakeContext();
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(
      () => fakeCtx as unknown as CanvasRenderingContext2D
    );
    const originalMatchMedia = window.matchMedia;
    window.matchMedia = vi
      .fn()
      .mockReturnValue({ matches: true }) as unknown as typeof window.matchMedia;
    const nowSpy = vi.spyOn(performance, "now");
    try {
      renderFlow();
      const chrome = screen.getByRole("button", { name: /Chrome/ });

      nowSpy.mockReturnValue(100_000);
      fakeCtx.arcs.length = 0;
      fireEvent.mouseEnter(chrome);
      const first = fakeCtx.arcs.slice();

      nowSpy.mockReturnValue(200_000);
      fakeCtx.arcs.length = 0;
      fireEvent.mouseLeave(chrome);
      const second = fakeCtx.arcs.slice();

      expect(first.length).toBeGreaterThan(0);
      expect(second).toEqual(first);
    } finally {
      window.matchMedia = originalMatchMedia;
    }
  });

  it("eases particle density between snapshots instead of snapping", () => {
    const fakeCtx = createFakeContext();
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(
      () => fakeCtx as unknown as CanvasRenderingContext2D
    );
    let now = 0;
    vi.spyOn(performance, "now").mockImplementation(() => now);
    let rafCallback: FrameRequestCallback | null = null;
    vi.spyOn(window, "requestAnimationFrame").mockImplementation((callback) => {
      rafCallback = callback;
      return 1;
    });
    vi.spyOn(window, "cancelAnimationFrame").mockImplementation(() => {});

    const calm = makeConn({ id: "c9", downloadSpeed: 50_000, uploadSpeed: 0 });
    const props = {
      findProcessMode: "always" as const,
      onOpenSettings: vi.fn(),
      onOpenConnectionDetail: vi.fn(),
      onCloseConnection: vi.fn(),
    };
    const step = () => {
      now += 16;
      const callback = rafCallback;
      rafCallback = null;
      callback?.(now);
    };

    const { rerender } = render(<ConnectionFlow connections={[calm]} {...props} />);
    step();

    // The snapshot rate jumps 80x; density must ease in rather than snap to 6.
    const busy = { ...calm, downloadSpeed: 4_000_000 };
    rerender(<ConnectionFlow connections={[busy]} {...props} />);
    step();
    fakeCtx.arcs.length = 0;
    step();
    const early = fakeCtx.arcs.length;

    for (let index = 0; index < 90; index += 1) step();
    fakeCtx.arcs.length = 0;
    step();
    const settled = fakeCtx.arcs.length;

    expect(early).toBeGreaterThan(0);
    expect(early).toBeLessThan(settled);
    // Steady state saturates every lane at the max density (6 dots per lane).
    expect(settled).toBeGreaterThanOrEqual(6);
    expect(settled % 6).toBe(0);
  });

  it("lists every distinct node without collapsing into other buckets", () => {
    const many = Array.from({ length: 8 }, (_, index) =>
      makeConn({
        id: `r-${index}`,
        host: `site-${index}.example.com:443`,
        process: `App-${index}`,
        rule: "DOMAIN-SUFFIX",
        rulePayload: `site-${index}.com`,
        chains: [`node-${index}`],
        downloadSpeed: 1000,
      })
    );
    renderFlow({ connections: many });
    expect(screen.getAllByRole("button", { name: /DOMAIN-SUFFIX/ })).toHaveLength(8);
    expect(screen.getAllByRole("button", { name: /App-\d/ })).toHaveLength(8);
    expect(screen.getAllByRole("button", { name: /node-\d/ })).toHaveLength(8);
  });

  it("shows an empty state when there are no active connections", () => {
    renderFlow({ connections: [closedConn], findProcessMode: "strict" });
    expect(screen.getByText("暂无活跃连接")).toBeTruthy();
  });
});
