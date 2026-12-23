import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useAppStore } from "@/stores/useAppStore";
import type { Policy, PolicyTopology, Rule, RunningAppInfo } from "@/types/vanta";

const listRunningAppsMock = vi.fn<() => Promise<RunningAppInfo[]>>();

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return {
    ...actual,
    listRunningApps: () => listRunningAppsMock(),
  };
});

import { AppSplitRoutingDrawer } from "./AppSplitRoutingDrawer";

const topology: PolicyTopology = {
  mainGroup: "PROXY",
  sources: [],
  syntheticGroups: [{ name: "PROXY", kind: "primary" }],
  groupNames: ["PROXY"],
  validTargets: ["PROXY", "DIRECT", "REJECT"],
  staticNodes: ["US-01"],
  hasProxyProviders: false,
  proxyProviderKeys: [],
  groupMembers: {},
  profileRulesByTarget: {},
};

const policies: Policy[] = [
  {
    id: "pol-ai",
    name: "AI 专用",
    enabled: true,
    egress: { kind: "filter", include: ["US"], exclude: [] },
    scheduler: { kind: "select" },
    mergedGroups: [],
    matchedRules: [],
    placements: [],
  },
];

const sampleDraftRules: Rule[] = [
  {
    id: "r-curl",
    condition: "PROCESS-NAME,curl",
    target: { kind: "builtin", name: "DIRECT" },
    modifiers: [],
    enabled: true,
  },
  {
    id: "r-pol-app",
    condition: "PROCESS-NAME,Claude",
    target: { kind: "policy", id: "pol-ai" },
    modifiers: [],
    enabled: true,
  },
  {
    id: "r-path",
    condition: "PROCESS-PATH,/usr/bin/ssh",
    target: { kind: "mainGroup" },
    modifiers: [],
    enabled: false,
  },
  {
    id: "r-domain",
    condition: "DOMAIN-SUFFIX,example.com",
    target: { kind: "builtin", name: "DIRECT" },
    modifiers: [],
    enabled: true,
  },
];

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

beforeEach(() => {
  listRunningAppsMock.mockReset();
  listRunningAppsMock.mockResolvedValue([]);
  useAppStore.setState({
    findProcessMode: "strict",
    openSettingsSection: vi.fn(),
  });
});

describe("AppSplitRoutingDrawer", () => {
  it("lists configured process rules with toggle, target change, delete, and read-only policy-owned rows", async () => {
    const user = userEvent.setup();
    const onDispatch = vi.fn();

    render(
      <AppSplitRoutingDrawer
        open
        draftRules={sampleDraftRules}
        policies={policies}
        topology={topology}
        coreRunning
        onDispatch={onDispatch}
        onClose={vi.fn()}
      />
    );

    expect(screen.getByText("curl")).toBeTruthy();
    expect(screen.getByText("Claude")).toBeTruthy();
    expect(screen.getByText("/usr/bin/ssh")).toBeTruthy();
    expect(screen.queryByText("DOMAIN-SUFFIX,example.com")).toBeNull();

    const curlRow = screen.getByText("curl").closest("div.group") as HTMLElement;
    await user.click(within(curlRow).getByRole("switch"));
    expect(onDispatch).toHaveBeenCalledWith({ type: "toggleRule", id: "r-curl", enabled: false });

    const curlSelect = screen.getByLabelText("为应用 curl 选择目标策略");
    await user.selectOptions(curlSelect, JSON.stringify({ kind: "mainGroup" }));
    expect(onDispatch).toHaveBeenCalledWith({
      type: "updateRule",
      id: "r-curl",
      patch: { target: { kind: "mainGroup" } },
    });

    await user.click(screen.getByRole("button", { name: "删除应用 curl 的规则" }));
    expect(onDispatch).toHaveBeenCalledWith({ type: "deleteRule", id: "r-curl" });

    const policyRow = screen.getByText("Claude").closest("div.group") as HTMLElement;
    expect(within(policyRow).getByText("AI 专用")).toBeTruthy();
    expect(within(policyRow).queryByRole("combobox")).toBeNull();
    expect(within(policyRow).queryByRole("button", { name: /删除/ })).toBeNull();
  });

  it("loads running apps, hides already configured apps, and supports 1-click direct/proxy add", async () => {
    const user = userEvent.setup();
    const onDispatch = vi.fn();
    listRunningAppsMock.mockResolvedValue([
      { processName: "curl", connectionCount: 5 },
      { processName: "Discord", connectionCount: 3 },
      { processName: "Spotify", connectionCount: 2 },
    ]);

    render(
      <AppSplitRoutingDrawer
        open
        draftRules={sampleDraftRules}
        policies={policies}
        topology={topology}
        coreRunning
        onDispatch={onDispatch}
        onClose={vi.fn()}
      />
    );

    expect(await screen.findByText("Discord")).toBeTruthy();
    expect(screen.getByText("Spotify")).toBeTruthy();
    expect(screen.getAllByText("curl")).toHaveLength(1);

    const discordRow = screen.getByText("Discord").closest("div.group") as HTMLElement;
    await user.click(within(discordRow).getByRole("button", { name: "代理" }));
    expect(onDispatch).toHaveBeenCalledWith(
      expect.objectContaining({
        type: "addRule",
        prepend: true,
        rule: expect.objectContaining({
          condition: "PROCESS-NAME,Discord",
          target: { kind: "mainGroup" },
          enabled: true,
        }),
      })
    );

    const spotifyRow = screen.getByText("Spotify").closest("div.group") as HTMLElement;
    await user.click(within(spotifyRow).getByRole("button", { name: "直连" }));
    expect(onDispatch).toHaveBeenCalledWith(
      expect.objectContaining({
        type: "addRule",
        prepend: true,
        rule: expect.objectContaining({
          condition: "PROCESS-NAME,Spotify",
          target: { kind: "builtin", name: "DIRECT" },
          enabled: true,
        }),
      })
    );
  });

  it("ignores stale running-apps responses after close/reopen and supports manual refresh", async () => {
    const user = userEvent.setup();
    const first = deferred<RunningAppInfo[]>();
    const second = deferred<RunningAppInfo[]>();
    listRunningAppsMock
      .mockReturnValueOnce(first.promise)
      .mockReturnValueOnce(second.promise)
      .mockResolvedValueOnce([{ processName: "RefreshedApp", connectionCount: 4 }]);

    const { rerender } = render(
      <AppSplitRoutingDrawer
        open
        draftRules={[]}
        policies={policies}
        topology={topology}
        coreRunning
        onDispatch={vi.fn()}
        onClose={vi.fn()}
      />
    );

    await waitFor(() => expect(listRunningAppsMock).toHaveBeenCalledTimes(1));

    rerender(
      <AppSplitRoutingDrawer
        open={false}
        draftRules={[]}
        policies={policies}
        topology={topology}
        coreRunning
        onDispatch={vi.fn()}
        onClose={vi.fn()}
      />
    );
    rerender(
      <AppSplitRoutingDrawer
        open
        draftRules={[]}
        policies={policies}
        topology={topology}
        coreRunning
        onDispatch={vi.fn()}
        onClose={vi.fn()}
      />
    );

    await waitFor(() => expect(listRunningAppsMock).toHaveBeenCalledTimes(2));

    second.resolve([{ processName: "FreshApp", connectionCount: 1 }]);
    expect(await screen.findByText("FreshApp")).toBeTruthy();

    first.resolve([{ processName: "StaleApp", connectionCount: 9 }]);
    await waitFor(() => {
      expect(screen.getByText("FreshApp")).toBeTruthy();
      expect(screen.queryByText("StaleApp")).toBeNull();
    });

    await user.click(screen.getByRole("button", { name: "刷新" }));
    expect(await screen.findByText("RefreshedApp")).toBeTruthy();
  });

  it("shows findProcessMode off warning with settings jump that closes the drawer", async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const openSettingsSection = vi.fn();
    useAppStore.setState({ findProcessMode: "off", openSettingsSection });

    render(
      <AppSplitRoutingDrawer
        open
        draftRules={[]}
        policies={policies}
        topology={topology}
        coreRunning
        onDispatch={vi.fn()}
        onClose={onClose}
      />
    );

    expect(screen.getByText(/进程识别（find-process-mode）当前已关闭/)).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "前往开启" }));
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(openSettingsSection).toHaveBeenCalledWith("find-process-mode");
  });

  it("handles manual add, duplicate in-place update, policy-owned duplicate error, and invalid input", async () => {
    const user = userEvent.setup();
    const onDispatch = vi.fn();

    render(
      <AppSplitRoutingDrawer
        open
        draftRules={sampleDraftRules}
        policies={policies}
        topology={topology}
        coreRunning={false}
        onDispatch={onDispatch}
        onClose={vi.fn()}
      />
    );

    expect(screen.getByText(/内核未运行，无法读取当前活跃应用/)).toBeTruthy();
    expect(listRunningAppsMock).not.toHaveBeenCalled();

    const input = screen.getByLabelText("进程名");
    const submit = screen.getByRole("button", { name: "添加" });

    await user.type(input, "bad,name");
    await user.click(submit);
    expect(screen.getByText("匹配内容和策略不能包含逗号或换行")).toBeTruthy();
    expect(onDispatch).not.toHaveBeenCalled();

    await user.clear(input);
    await user.type(input, "claude");
    await user.click(submit);
    expect(screen.getByText("该进程已由自定义策略管理，请前往对应策略修改。")).toBeTruthy();
    expect(onDispatch).not.toHaveBeenCalled();

    await user.clear(input);
    await user.type(input, "CURL");
    await user.selectOptions(
      screen.getByLabelText("手动添加应用规则的目标策略"),
      JSON.stringify({ kind: "mainGroup" })
    );
    await user.click(submit);
    expect(onDispatch).toHaveBeenCalledWith({
      type: "updateRule",
      id: "r-curl",
      patch: { target: { kind: "mainGroup" }, enabled: true },
    });

    await user.type(input, "Telegram");
    await user.click(submit);
    expect(onDispatch).toHaveBeenCalledWith(
      expect.objectContaining({
        type: "addRule",
        prepend: true,
        rule: expect.objectContaining({
          condition: "PROCESS-NAME,Telegram",
          target: { kind: "mainGroup" },
          enabled: true,
        }),
      })
    );
  });

  it("shows error alert with retry when listRunningApps fails", async () => {
    const user = userEvent.setup();
    listRunningAppsMock
      .mockRejectedValueOnce(new Error("controller down"))
      .mockResolvedValueOnce([{ processName: "RecoveredApp", connectionCount: 2 }]);

    render(
      <AppSplitRoutingDrawer
        open
        draftRules={[]}
        policies={policies}
        topology={topology}
        coreRunning
        onDispatch={vi.fn()}
        onClose={vi.fn()}
      />
    );

    expect(await screen.findByText("controller down")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "重试" }));
    expect(await screen.findByText("RecoveredApp")).toBeTruthy();
  });

  it("blocks manual submit with missingTarget error when selected target becomes disabled or removed", async () => {
    const user = userEvent.setup();
    const onDispatch = vi.fn();

    const { rerender } = render(
      <AppSplitRoutingDrawer
        open
        draftRules={[]}
        policies={policies}
        topology={topology}
        coreRunning={false}
        onDispatch={onDispatch}
        onClose={vi.fn()}
      />
    );

    const targetSelect = screen.getByLabelText("手动添加应用规则的目标策略");
    await user.selectOptions(targetSelect, JSON.stringify({ kind: "policy", id: "pol-ai" }));
    await user.type(screen.getByLabelText("进程名"), "Discord");

    const disabledPolicies: Policy[] = [{ ...policies[0], enabled: false }];
    rerender(
      <AppSplitRoutingDrawer
        open
        draftRules={[]}
        policies={disabledPolicies}
        topology={topology}
        coreRunning={false}
        onDispatch={onDispatch}
        onClose={vi.fn()}
      />
    );

    await user.click(screen.getByRole("button", { name: "添加" }));
    expect(screen.getByText("请选择目标策略")).toBeTruthy();
    expect(onDispatch).not.toHaveBeenCalled();

    await user.selectOptions(targetSelect, JSON.stringify({ kind: "mainGroup" }));
    const topologyWithoutMain: PolicyTopology = {
      ...topology,
      mainGroup: "",
      groupNames: [],
      validTargets: ["DIRECT", "REJECT"],
    };
    rerender(
      <AppSplitRoutingDrawer
        open
        draftRules={[]}
        policies={disabledPolicies}
        topology={topologyWithoutMain}
        coreRunning={false}
        onDispatch={onDispatch}
        onClose={vi.fn()}
      />
    );

    await user.click(screen.getByRole("button", { name: "添加" }));
    expect(screen.getByText("请选择目标策略")).toBeTruthy();
    expect(onDispatch).not.toHaveBeenCalled();
  });

  it("never dispatches an invalid PROCESS-NAME rule for malformed running app names", async () => {
    const user = userEvent.setup();
    const onDispatch = vi.fn();
    listRunningAppsMock.mockResolvedValue([
      { processName: "Bad,Name", connectionCount: 2 },
      { processName: "ValidApp", connectionCount: 1 },
    ]);

    render(
      <AppSplitRoutingDrawer
        open
        draftRules={[]}
        policies={policies}
        topology={topology}
        coreRunning
        onDispatch={onDispatch}
        onClose={vi.fn()}
      />
    );

    expect(await screen.findByText("Bad,Name")).toBeTruthy();
    const badRow = screen.getByText("Bad,Name").closest("div.group") as HTMLElement;
    const directBtn = within(badRow).getByRole("button", { name: "直连" }) as HTMLButtonElement;
    const proxyBtn = within(badRow).getByRole("button", { name: "代理" }) as HTMLButtonElement;
    expect(directBtn.disabled).toBe(true);
    expect(proxyBtn.disabled).toBe(true);

    await user.click(directBtn);
    await user.click(proxyBtn);
    expect(onDispatch).not.toHaveBeenCalled();

    const validRow = screen.getByText("ValidApp").closest("div.group") as HTMLElement;
    await user.click(within(validRow).getByRole("button", { name: "直连" }));
    expect(onDispatch).toHaveBeenCalledTimes(1);
    expect(onDispatch).toHaveBeenCalledWith(
      expect.objectContaining({
        type: "addRule",
        rule: expect.objectContaining({ condition: "PROCESS-NAME,ValidApp" }),
      })
    );
  });

  it("clears stale running apps across coreRunning false->true and open false->true transitions while next fetch is pending", async () => {
    const second = deferred<RunningAppInfo[]>();
    const third = deferred<RunningAppInfo[]>();
    listRunningAppsMock
      .mockResolvedValueOnce([{ processName: "SessionOneApp", connectionCount: 3 }])
      .mockReturnValueOnce(second.promise)
      .mockReturnValueOnce(third.promise);

    const { rerender } = render(
      <AppSplitRoutingDrawer
        open
        draftRules={[]}
        policies={policies}
        topology={topology}
        coreRunning
        onDispatch={vi.fn()}
        onClose={vi.fn()}
      />
    );

    expect(await screen.findByText("SessionOneApp")).toBeTruthy();

    rerender(
      <AppSplitRoutingDrawer
        open
        draftRules={[]}
        policies={policies}
        topology={topology}
        coreRunning={false}
        onDispatch={vi.fn()}
        onClose={vi.fn()}
      />
    );
    expect(screen.queryByText("SessionOneApp")).toBeNull();

    rerender(
      <AppSplitRoutingDrawer
        open
        draftRules={[]}
        policies={policies}
        topology={topology}
        coreRunning
        onDispatch={vi.fn()}
        onClose={vi.fn()}
      />
    );

    await waitFor(() => expect(listRunningAppsMock).toHaveBeenCalledTimes(2));
    expect(screen.queryByText("SessionOneApp")).toBeNull();
    expect(screen.getByText("正在读取活跃应用…")).toBeTruthy();

    second.resolve([{ processName: "SessionTwoApp", connectionCount: 1 }]);
    expect(await screen.findByText("SessionTwoApp")).toBeTruthy();

    rerender(
      <AppSplitRoutingDrawer
        open={false}
        draftRules={[]}
        policies={policies}
        topology={topology}
        coreRunning
        onDispatch={vi.fn()}
        onClose={vi.fn()}
      />
    );
    rerender(
      <AppSplitRoutingDrawer
        open
        draftRules={[]}
        policies={policies}
        topology={topology}
        coreRunning
        onDispatch={vi.fn()}
        onClose={vi.fn()}
      />
    );

    await waitFor(() => expect(listRunningAppsMock).toHaveBeenCalledTimes(3));
    expect(screen.queryByText("SessionTwoApp")).toBeNull();
    expect(screen.getByText("正在读取活跃应用…")).toBeTruthy();

    third.resolve([{ processName: "SessionThreeApp", connectionCount: 2 }]);
    expect(await screen.findByText("SessionThreeApp")).toBeTruthy();
  });
});
