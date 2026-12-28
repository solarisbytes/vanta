import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  isTauri: vi.fn(() => true),
  list: vi.fn(),
  remove: vi.fn(),
  update: vi.fn(),
  preview: vi.fn(),
  add: vi.fn(),
  setEnabled: vi.fn(),
  setSetEnabled: vi.fn(),
  setPriority: vi.fn(),
  setBindings: vi.fn(),
  onChanged: vi.fn(),
}));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return {
    ...actual,
    isTauriRuntime: () => mocks.isTauri(),
    listRemoteSources: () => mocks.list(),
    removeRemoteSource: (id: string) => mocks.remove(id),
    updateRemoteSource: (id: string, bindings?: unknown) => mocks.update(id, bindings),
    previewRemotePack: (url: string) => mocks.preview(url),
    addRemoteSource: (url: string, bindings: unknown, name?: string | null) =>
      mocks.add(url, bindings, name),
    setRemoteSourceEnabled: (id: string, enabled: boolean) => mocks.setEnabled(id, enabled),
    setRemoteSetEnabled: (id: string, setId: string, enabled: boolean) =>
      mocks.setSetEnabled(id, setId, enabled),
    setRemoteSourcePriority: (id: string, priority: number) => mocks.setPriority(id, priority),
    setRemoteSourceBindings: (id: string, bindings: unknown) => mocks.setBindings(id, bindings),
    onRemoteSourcesChanged: () => mocks.onChanged(),
  };
});

import { useAppStore } from "@/stores/useAppStore";
import { RemoteRulesSection } from "./RemoteRulesSection";

const source = {
  id: "src-aaaaaaaaaaaa",
  name: "常用规则",
  manifestUrl: "https://example.com/manifest.yaml",
  enabled: true,
  priority: 0,
  bindings: { proxy: { kind: "mainGroup" as const } },
  slots: [{ id: "proxy", name: "代理" }],
  status: "ok" as const,
  lastError: null,
  lastCheckedAt: null,
  lastSuccessAt: null,
  sets: [
    {
      id: "youtube",
      name: "YouTube",
      behavior: "classical" as const,
      format: "yaml" as const,
      intent: "proxy",
      enabled: true,
      entryCount: 12,
      url: "https://example.com/youtube.yaml",
    },
  ],
  diagnostics: [],
};

beforeEach(() => {
  mocks.isTauri.mockReturnValue(true);
  mocks.list.mockReset().mockResolvedValue([source]);
  mocks.remove.mockReset().mockResolvedValue(undefined);
  mocks.update.mockReset().mockResolvedValue(source);
  mocks.preview.mockReset();
  mocks.add.mockReset().mockResolvedValue(source);
  mocks.setBindings.mockReset().mockResolvedValue(source);
  mocks.setEnabled.mockReset().mockResolvedValue(source);
  mocks.setSetEnabled.mockReset().mockResolvedValue(source);
  mocks.setPriority.mockReset().mockResolvedValue(source);
  mocks.onChanged.mockReset().mockResolvedValue(() => {});
  useAppStore.setState({
    profiles: [],
    policySaved: { version: 2, policies: [], rules: [] },
    policyDraft: { version: 2, policies: [], rules: [] },
  });
});

function policy(id: string, name: string, enabled: boolean) {
  return {
    id,
    name,
    enabled,
    egress: { kind: "filter" as const, include: ["US"], exclude: [] },
    scheduler: { kind: "select" as const },
    mergedGroups: [],
    matchedRules: [],
    placements: [],
  };
}

describe("RemoteRulesSection", () => {
  it("renders sources and requires confirmation before deleting", async () => {
    const user = userEvent.setup();
    render(<RemoteRulesSection />);
    expect(await screen.findByText("常用规则")).toBeTruthy();
    expect(screen.getByText("共 1 个来源")).toBeTruthy();
    expect(screen.getByText("代理 → 主策略组")).toBeTruthy();
    expect(screen.getByText(/YouTube · classical\/yaml · proxy → 主策略组/)).toBeTruthy();

    await user.click(screen.getByLabelText("删除 常用规则"));
    expect(screen.getByText("删除远程规则？")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "取消" }));
    expect(mocks.remove).not.toHaveBeenCalled();

    await user.click(screen.getByLabelText("删除 常用规则"));
    await user.click(screen.getByRole("button", { name: "删除" }));
    await waitFor(() => expect(mocks.remove).toHaveBeenCalledWith("src-aaaaaaaaaaaa"));
  });

  it("shows an unavailable notice in plain browser mode", async () => {
    mocks.isTauri.mockReturnValue(false);
    mocks.list.mockResolvedValue([]);
    render(<RemoteRulesSection />);
    expect(await screen.findByText("远程规则仅在桌面应用中可用")).toBeTruthy();
    expect(screen.getByText("暂无远程规则")).toBeTruthy();
  });

  it("requires explicit binding for custom slots and renders preview sets", async () => {
    const user = userEvent.setup();
    mocks.preview.mockResolvedValue({
      name: "媒体规则",
      version: "1",
      updatedAt: null,
      slots: [
        { id: "proxy", name: "代理" },
        { id: "media", name: "媒体" },
      ],
      sets: [
        {
          id: "yt",
          name: "YouTube",
          behavior: "classical",
          format: "yaml",
          intent: "proxy",
          url: "https://example.com/yt.yaml",
        },
        {
          id: "media-set",
          name: "媒体集",
          behavior: "domain",
          format: "yaml",
          intent: "media",
          url: "https://example.com/media.yaml",
        },
      ],
      diagnostics: [
        {
          code: "remote-shadowed",
          severity: "warning",
          owner: { kind: "remoteSet", id: "new/media-set" },
          params: {},
          message: "预览警告",
        },
      ],
    });
    render(<RemoteRulesSection />);
    await screen.findByText("常用规则");
    await user.click(screen.getByRole("button", { name: "添加远程规则" }));
    await user.type(screen.getByLabelText("远程规则清单地址"), "https://example.com/media.yaml");
    await user.click(screen.getByRole("button", { name: "预览" }));
    expect(await screen.findByText(/媒体规则/)).toBeTruthy();
    expect(screen.getAllByText(/YouTube · classical\/yaml · proxy/)).toHaveLength(2);
    expect(screen.getByText("预览警告")).toBeTruthy();

    const addButton = screen.getByRole("button", { name: "添加" }) as HTMLButtonElement;
    expect(addButton.disabled).toBe(true);
    const mediaSelect = screen.getByLabelText("为槽位 media 选择本地目标") as HTMLSelectElement;
    expect(mediaSelect.value).toBe("");
    await user.selectOptions(mediaSelect, "mainGroup");
    expect(addButton.disabled).toBe(false);
    await user.click(addButton);
    await waitFor(() =>
      expect(mocks.add).toHaveBeenCalledWith(
        "https://example.com/media.yaml",
        { proxy: { kind: "mainGroup" }, media: { kind: "mainGroup" } },
        "媒体规则"
      )
    );
  });

  it("clears a stale preview when the manifest URL changes", async () => {
    const user = userEvent.setup();
    mocks.preview.mockResolvedValue({
      name: "旧远程规则",
      version: null,
      updatedAt: null,
      slots: [{ id: "proxy", name: "代理" }],
      sets: [],
      diagnostics: [],
    });
    render(<RemoteRulesSection />);
    await screen.findByText("常用规则");
    await user.click(screen.getByRole("button", { name: "添加远程规则" }));
    const input = screen.getByLabelText("远程规则清单地址");
    await user.type(input, "https://example.com/a.yaml");
    await user.click(screen.getByRole("button", { name: "预览" }));
    expect(await screen.findByText("旧远程规则")).toBeTruthy();

    await user.clear(input);
    await user.type(input, "https://example.com/b.yaml");
    expect(screen.queryByText("旧远程规则")).toBeNull();
    expect((screen.getByRole("button", { name: "添加" }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("shows binding save errors inside the binding modal", async () => {
    const user = userEvent.setup();
    mocks.setBindings.mockRejectedValue(new Error("保存失败原因"));
    render(<RemoteRulesSection />);
    await screen.findByText("常用规则");
    await user.click(screen.getByLabelText("编辑 常用规则 的槽位绑定"));
    await user.click(screen.getByRole("button", { name: "保存绑定" }));
    expect(await screen.findByText("保存失败原因")).toBeTruthy();
  });

  it("hides disabled policies and blocks saving a disabled policy binding", async () => {
    const user = userEvent.setup();
    useAppStore.setState({
      policySaved: {
        version: 2,
        policies: [
          policy("pol-enabled1234", "启用策略", true),
          policy("pol-disabled123", "禁用策略", false),
        ],
        rules: [],
      },
    });
    mocks.list.mockResolvedValue([
      { ...source, bindings: { proxy: { kind: "mainGroup" as const } } },
    ]);
    const { unmount } = render(<RemoteRulesSection />);
    await screen.findByText("常用规则");
    await user.click(screen.getByLabelText("编辑 常用规则 的槽位绑定"));
    const select = screen.getByLabelText("为槽位 proxy 选择本地目标") as HTMLSelectElement;
    const values = Array.from(select.options).map((option) => option.value);
    expect(values).toContain("policy:pol-enabled1234");
    expect(values).not.toContain("policy:pol-disabled123");
    unmount();

    mocks.list.mockResolvedValue([
      {
        ...source,
        bindings: { proxy: { kind: "policy" as const, id: "pol-disabled123" } },
      },
    ]);
    render(<RemoteRulesSection />);
    await screen.findByText("常用规则");
    expect(screen.getAllByText(/禁用策略 · 已禁用/).length).toBeGreaterThan(0);
    await user.click(screen.getByLabelText("编辑 常用规则 的槽位绑定"));
    expect((screen.getByRole("button", { name: "保存绑定" }) as HTMLButtonElement).disabled).toBe(
      true
    );
  });

  it("renders per-set diagnostics with error severity", async () => {
    mocks.list.mockResolvedValue([
      {
        ...source,
        diagnostics: [
          {
            code: "remote-shadowed",
            severity: "warning" as const,
            owner: { kind: "remoteSource", id: source.id },
            params: {},
            message: "源级警告",
          },
          {
            code: "remote-snapshot-missing",
            severity: "error" as const,
            owner: { kind: "remoteSet", id: `${source.id}/youtube` },
            params: {},
            message: "集级错误",
          },
        ],
      },
    ]);
    render(<RemoteRulesSection />);
    expect(await screen.findByText("源级警告")).toBeTruthy();
    expect(screen.getByText("集级错误").closest("[role='alert']")).toBeTruthy();
  });

  it("shows an error with retry instead of the empty state on load failure", async () => {
    const user = userEvent.setup();
    mocks.list.mockRejectedValueOnce(new Error("网络失败")).mockResolvedValueOnce([]);
    render(<RemoteRulesSection />);
    expect(await screen.findByText("网络失败")).toBeTruthy();
    expect(screen.queryByText("暂无远程规则")).toBeNull();
    await user.click(screen.getByRole("button", { name: "重试" }));
    expect(await screen.findByText("暂无远程规则")).toBeTruthy();
  });

  it("keeps restored high priority values selectable", async () => {
    mocks.list.mockResolvedValue([{ ...source, priority: 9 }]);
    render(<RemoteRulesSection />);
    const select = (await screen.findByLabelText("常用规则的优先级")) as HTMLSelectElement;
    expect(select.value).toBe("9");
    expect(Array.from(select.options).some((option) => option.value === "9")).toBe(true);
  });

  it("unsubscribes when unmounted before the event listener resolves", async () => {
    let resolveListen!: (fn: () => void) => void;
    mocks.onChanged.mockReturnValue(
      new Promise((resolve) => {
        resolveListen = resolve;
      })
    );
    const { unmount } = render(<RemoteRulesSection />);
    await screen.findByText("常用规则");
    unmount();
    const unlisten = vi.fn();
    resolveListen(unlisten);
    await waitFor(() => expect(unlisten).toHaveBeenCalled());
  });

  it("keeps another source busy until its own action finishes", async () => {
    const user = userEvent.setup();
    const second = { ...source, id: "src-bbbbbbbbbbbb", name: "第二个远程规则" };
    mocks.list.mockResolvedValue([source, second]);
    const resolvers: Record<string, (value: unknown) => void> = {};
    mocks.setEnabled.mockImplementation(
      (id: string) =>
        new Promise((resolve) => {
          resolvers[id] = resolve;
        })
    );
    render(<RemoteRulesSection />);
    const switchA = (await screen.findByRole("switch", {
      name: "启用远程规则 常用规则",
    })) as HTMLButtonElement;
    const switchB = screen.getByRole("switch", {
      name: "启用远程规则 第二个远程规则",
    }) as HTMLButtonElement;
    await user.click(switchA);
    await user.click(switchB);
    expect(switchA.disabled).toBe(true);
    expect(switchB.disabled).toBe(true);

    resolvers[source.id]({ ...source, enabled: false });
    await waitFor(() => expect(switchA.disabled).toBe(false));
    expect(switchB.disabled).toBe(true);

    resolvers[second.id]({ ...second, enabled: false });
    await waitFor(() => expect(switchB.disabled).toBe(false));
  });

  it("shows delete failures inside the confirmation dialog", async () => {
    const user = userEvent.setup();
    mocks.remove.mockRejectedValueOnce(new Error("删除失败"));
    render(<RemoteRulesSection />);
    await screen.findByText("常用规则");
    await user.click(screen.getByLabelText("删除 常用规则"));
    await user.click(screen.getByRole("button", { name: "删除" }));
    expect(await screen.findByText("删除失败")).toBeTruthy();
  });

  it("labels unresolved profile bindings instead of exposing internal ids", async () => {
    mocks.list.mockResolvedValue([
      {
        ...source,
        bindings: {
          proxy: { kind: "profileGroup" as const, profileId: "prof-missing", group: "Media" },
        },
      },
    ]);
    render(<RemoteRulesSection />);
    expect(await screen.findByText("代理 → 未解析目标")).toBeTruthy();
    expect(screen.queryByText(/profileGroup:/)).toBeNull();
  });
});
