import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useAppStore } from "@/stores/useAppStore";
import type { ConnectionItem, PolicyWorkspace, RuleVerifyReport, TargetRef } from "@/types/vanta";
import { ConnectionDetailDrawer } from "./ConnectionDetailDrawer";

const { verifyRuleEffect, testRuleMatchPreflight } = vi.hoisted(() => ({
  verifyRuleEffect: vi.fn(),
  testRuleMatchPreflight: vi.fn(),
}));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return { ...actual, verifyRuleEffect, testRuleMatchPreflight };
});

const connection: ConnectionItem = {
  id: "c1",
  host: "example.com",
  sourceIP: "127.0.0.1",
  destinationIP: "1.1.1.1",
  network: "tcp",
  type: "HTTPS",
  rule: "MATCH",
  rulePayload: "",
  chains: ["DIRECT"],
  process: "",
  upload: 1,
  download: 2,
  uploadSpeed: 0,
  downloadSpeed: 0,
  startTime: Date.now(),
  closed: false,
};

const verifiedReport: RuleVerifyReport = {
  status: "verified",
  rulePosition: 13,
  closedConnections: 2,
  matchedType: "DomainSuffix",
  matchedPayload: "example.com",
  matchedTarget: "DIRECT",
  chains: ["node-1", "DIRECT"],
  probeMs: 141,
  probeHost: "example.com",
};

interface DraftRule {
  id: string;
  condition: string;
  target: TargetRef;
  modifiers?: string[];
}

function targetName(rule: DraftRule): string {
  return rule.target.kind === "builtin" ? rule.target.name : "PROXY";
}

const baseWorkspace: PolicyWorkspace = {
  topology: {
    mainGroup: "PROXY",
    sources: [],
    syntheticGroups: [{ name: "PROXY", kind: "primary" }],
    groupNames: ["PROXY"],
    validTargets: ["PROXY", "DIRECT", "REJECT"],
    staticNodes: [],
    hasProxyProviders: false,
    proxyProviderKeys: [],
    groupMembers: {},
    subscriptionRulesByTarget: {},
  },
  diagnostics: [],
  summaries: [],
  claimedGroups: {},
};

function matchedResult(rule: DraftRule) {
  return {
    input: "example.com",
    kind: "domain" as const,
    matched: {
      position: 13,
      ruleId: `custom:${rule.id}`,
      line: [rule.condition, targetName(rule), ...(rule.modifiers ?? [])].join(","),
      source: "custom" as const,
      ruleType: "DOMAIN-SUFFIX",
      payload: "example.com",
      target: targetName(rule),
    },
    skippedUnsupported: 0,
    approximate: false,
  };
}

beforeEach(() => {
  verifyRuleEffect.mockReset();
  testRuleMatchPreflight.mockReset();
  verifyRuleEffect.mockResolvedValue(verifiedReport);
  testRuleMatchPreflight.mockImplementation(
    async (_input: string, ownRule: DraftRule, rules?: DraftRule[]) => ({
      own: matchedResult(ownRule),
      full: matchedResult(rules?.[0] ?? ownRule),
    })
  );
  useAppStore.setState({
    activeProfileId: "p1",
    groups: [],
    connections: [],
    policySaved: { version: 2, policies: [], rules: [] },
    policyDraft: { version: 2, policies: [], rules: [] },
    policyWorkspace: baseWorkspace,
    applyExternalOverrides: vi.fn().mockResolvedValue(true),
  });
});

function drawerAddRuleButton(): HTMLElement {
  const drawer = screen.getByRole("dialog", { name: "连接详情" });
  return within(drawer).getByRole("button", { name: "添加规则" });
}

function ruleDialogSubmitButton(): HTMLElement {
  const dialog = screen.getByRole("dialog", { name: "添加规则" });
  return within(dialog).getByRole("button", { name: "添加规则" });
}

describe("ConnectionDetailDrawer", () => {
  it("closes on backdrop press after the nested add-rule dialog closes", async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    render(<ConnectionDetailDrawer connection={connection} onClose={onClose} />);

    await user.click(drawerAddRuleButton());
    expect(screen.getAllByRole("dialog")).toHaveLength(2);

    await user.click(screen.getByRole("button", { name: "取消" }));
    await waitFor(() => expect(screen.getAllByRole("dialog")).toHaveLength(1));

    const overlay = document.querySelector(".modal-overlay");
    expect(overlay).not.toBeNull();
    fireEvent.pointerDown(overlay!);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("opens the rule dialog on the condition of the clicked field", async () => {
    const user = userEvent.setup();
    const withProcess: ConnectionItem = {
      ...connection,
      process: "Telegram",
      processPath: "/Applications/Telegram.app/Contents/MacOS/Telegram",
    };
    render(<ConnectionDetailDrawer connection={withProcess} onClose={() => {}} />);

    await user.click(screen.getByRole("button", { name: "按应用进程生成规则" }));
    expect((screen.getByLabelText("规则类型") as HTMLSelectElement).value).toBe("PROCESS-PATH");
    expect((screen.getByLabelText("匹配内容") as HTMLInputElement).value).toBe(
      "/Applications/Telegram.app/Contents/MacOS/Telegram"
    );
    expect(screen.getByLabelText("匹配依据")).toBeTruthy();
  });

  it("saves the generated rule and reports what the core actually matched", async () => {
    const user = userEvent.setup();
    const applyExternalOverrides = vi.fn().mockResolvedValue(true);
    useAppStore.setState({ applyExternalOverrides });
    render(<ConnectionDetailDrawer connection={connection} onClose={() => {}} />);

    await user.click(drawerAddRuleButton());
    const targetSelect = screen.getByLabelText("目标策略");
    expect((targetSelect as HTMLSelectElement).value).toBe(
      JSON.stringify({ kind: "builtin", name: "DIRECT" })
    );
    await screen.findByText(/将生效为第 13 条规则/);
    await user.click(ruleDialogSubmitButton());

    await waitFor(() => expect(applyExternalOverrides).toHaveBeenCalledTimes(1));
    const [nextOverrides, source] = applyExternalOverrides.mock.calls[0];
    expect(source).toBe("connection");
    expect(nextOverrides.version).toBe(2);
    expect(nextOverrides.rules).toHaveLength(1);
    expect(nextOverrides.rules[0]).toMatchObject({
      condition: "DOMAIN-SUFFIX,example.com",
      target: { kind: "builtin", name: "DIRECT" },
    });

    expect(verifyRuleEffect).toHaveBeenCalledWith(
      {
        condition: "DOMAIN-SUFFIX,example.com",
        target: { kind: "builtin", name: "DIRECT" },
        modifiers: [],
      },
      "example.com",
      true
    );
    await screen.findByText(/规则已生效（第 13 条）· 141ms/);
    expect(screen.getByText(/实际链路：node-1 ← DIRECT/)).toBeTruthy();
    expect(screen.getByText(/已关闭 2 条旧连接/)).toBeTruthy();

    await user.click(screen.getByRole("button", { name: /撤销规则/ }));
    await waitFor(() => expect(applyExternalOverrides).toHaveBeenCalledTimes(2));
    expect(applyExternalOverrides.mock.calls[1][0].rules).toEqual([]);
  });

  it("modifies an existing override in place instead of duplicating it", async () => {
    const user = userEvent.setup();
    const applyExternalOverrides = vi.fn().mockResolvedValue(true);
    const existingOverrides = {
      version: 2 as const,
      policies: [],
      rules: [
        {
          id: "r1",
          condition: "DOMAIN-SUFFIX,example.com",
          target: { kind: "mainGroup" as const },
          modifiers: [],
          enabled: true,
          note: "",
        },
      ],
    };
    useAppStore.setState({
      applyExternalOverrides,
      groups: [{ name: "PROXY" }] as never,
      policySaved: existingOverrides,
      policyDraft: existingOverrides,
    });
    render(<ConnectionDetailDrawer connection={connection} onClose={() => {}} />);

    await user.click(drawerAddRuleButton());
    expect(screen.getByText("修改规则")).toBeTruthy();
    expect((screen.getByLabelText("目标策略") as HTMLSelectElement).value).toBe(
      JSON.stringify({ kind: "mainGroup" })
    );
    await screen.findByText(/将生效为第 13 条规则/);

    await user.click(screen.getByRole("button", { name: "保存修改" }));
    await waitFor(() => expect(applyExternalOverrides).toHaveBeenCalledTimes(1));
    const [nextOverrides] = applyExternalOverrides.mock.calls[0];
    expect(nextOverrides.rules).toHaveLength(1);
    expect(nextOverrides.rules[0]).toMatchObject({
      id: "r1",
      condition: "DOMAIN-SUFFIX,example.com",
      target: { kind: "mainGroup" },
      enabled: true,
    });
  });

  it("passes the close-existing opt-out through to verification", async () => {
    const user = userEvent.setup();
    render(<ConnectionDetailDrawer connection={connection} onClose={() => {}} />);

    await user.click(drawerAddRuleButton());
    await screen.findByText(/将生效为第 13 条规则/);
    await user.click(screen.getByRole("switch", { name: "同时断开该主机的现有连接" }));
    await user.click(ruleDialogSubmitButton());
    await waitFor(() =>
      expect(verifyRuleEffect).toHaveBeenCalledWith(
        {
          condition: "DOMAIN-SUFFIX,example.com",
          target: { kind: "builtin", name: "DIRECT" },
          modifiers: [],
        },
        "example.com",
        false
      )
    );
  });

  it("surfaces mismatched probe results with the rule that actually matched", async () => {
    const user = userEvent.setup();
    verifyRuleEffect.mockResolvedValue({
      ...verifiedReport,
      status: "mismatched",
      matchedType: "DomainKeyword",
      matchedPayload: "example",
      matchedTarget: "DIRECT",
    });
    render(<ConnectionDetailDrawer connection={connection} onClose={() => {}} />);

    await user.click(drawerAddRuleButton());
    await screen.findByText(/将生效为第 13 条规则/);
    await user.click(ruleDialogSubmitButton());
    await screen.findByText(/实际命中 DomainKeyword,example,DIRECT/);
  });
});
