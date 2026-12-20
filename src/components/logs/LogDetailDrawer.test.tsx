import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useAppStore } from "@/stores/useAppStore";
import type { LogEntry } from "@/types/vanta";
import { LogDetailDrawer } from "./LogDetailDrawer";

const connectionLog: LogEntry = {
  id: "l-5",
  timestamp: "20:38:05",
  level: "debug",
  payload:
    "[TCP] 127.0.0.1:54120 --> api.github.com:443 match DomainSuffix(github.com) using 🚀 节点选择[🇭🇰 香港 01 · IPLC]",
};

const plainLog: LogEntry = {
  id: "l-1",
  timestamp: "20:38:01",
  level: "info",
  payload: "Start initial configuration in progress",
};

beforeEach(() => {
  useAppStore.setState({ pushToast: vi.fn() } as never);
});

const drawer = () => screen.getByRole("dialog", { name: "日志详情" });

describe("LogDetailDrawer", () => {
  it("shows overview, parsed connection fields and the raw payload", () => {
    render(<LogDetailDrawer entry={connectionLog} onClose={vi.fn()} />);

    expect(drawer()).toBeTruthy();
    expect(screen.getByText("127.0.0.1:54120")).toBeTruthy();
    expect(screen.getByText("api.github.com:443")).toBeTruthy();
    expect(screen.getByText("DomainSuffix(github.com)")).toBeTruthy();
    expect(screen.getByText("🚀 节点选择 ← 🇭🇰 香港 01 · IPLC")).toBeTruthy();
    expect(screen.getByText(connectionLog.payload)).toBeTruthy();
  });

  it("omits the parsed section for unstructured lines", () => {
    render(<LogDetailDrawer entry={plainLog} onClose={vi.fn()} />);

    expect(screen.queryByText("解析结果")).toBeNull();
    expect(screen.getByText(plainLog.payload)).toBeTruthy();
  });

  it("renders key=value payloads as a table", () => {
    const kvLog: LogEntry = {
      id: "l-kv",
      timestamp: "20:38:10",
      level: "info",
      payload: 'level=info msg="dns resolve ok" host=example.com',
    };
    render(<LogDetailDrawer entry={kvLog} onClose={vi.fn()} />);

    expect(screen.getByRole("table")).toBeTruthy();
    expect(screen.getByText("level")).toBeTruthy();
    expect(screen.getByText("dns resolve ok")).toBeTruthy();
    expect(screen.getByText("host")).toBeTruthy();
    expect(screen.getByText("example.com")).toBeTruthy();
    expect(screen.queryByText(kvLog.payload)).toBeNull();
  });

  it("copies the raw payload to the clipboard", async () => {
    const user = userEvent.setup();
    render(<LogDetailDrawer entry={connectionLog} onClose={vi.fn()} />);

    await user.click(screen.getByRole("button", { name: "复制内容" }));
    expect(await navigator.clipboard.readText()).toBe(connectionLog.payload);
    expect(await screen.findByRole("button", { name: "已复制" })).toBeTruthy();
  });

  it("calls onClose when the close button is pressed", async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    render(<LogDetailDrawer entry={connectionLog} onClose={onClose} />);

    await user.click(screen.getByRole("button", { name: "关闭日志详情" }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});
