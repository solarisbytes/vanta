import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import type { MisrouteFinding } from "@/lib/misrouteHeuristics";
import type { Policy } from "@/types/vanta";
import { MisrouteDiagnosticsDrawer } from "./MisrouteDiagnosticsDrawer";

const sampleFindings: MisrouteFinding[] = [
  {
    id: "domestic-via-match|jd.com|MATCH|PROXY",
    kind: "domestic-via-match",
    severity: "warn",
    rootHost: "jd.com",
    sampleHost: "item.jd.com",
    matchedRule: "MATCH",
    egressChain: "PROXY",
    connectionCount: 4,
    suggestedCondition: "DOMAIN-SUFFIX,jd.com",
    suggestedModifiers: [],
    alreadyCoveredInDraft: false,
  },
  {
    id: "private-via-proxy|192.168.1.2|MATCH|PROXY",
    kind: "private-via-proxy",
    severity: "warn",
    rootHost: "192.168.1.2",
    sampleHost: "192.168.1.2",
    matchedRule: "MATCH",
    egressChain: "PROXY",
    connectionCount: 2,
    suggestedCondition: "IP-CIDR,192.168.1.2/32",
    suggestedModifiers: ["no-resolve"],
    alreadyCoveredInDraft: false,
  },
  {
    id: "domestic-via-proxy|bilibili.com|DOMAIN-SUFFIX,bilibili.com|HK-01",
    kind: "domestic-via-proxy",
    severity: "info",
    rootHost: "bilibili.com",
    sampleHost: "api.bilibili.com",
    matchedRule: "DOMAIN-SUFFIX,bilibili.com",
    egressChain: "HK-01",
    connectionCount: 1,
    suggestedCondition: "DOMAIN-SUFFIX,bilibili.com",
    suggestedModifiers: [],
    alreadyCoveredInDraft: true,
  },
];

function rowForHost(host: string): HTMLElement {
  const label = screen.getByText(host);
  const row = label.closest("div.group");
  if (!row) throw new Error(`Row not found for ${host}`);
  return row as HTMLElement;
}

describe("MisrouteDiagnosticsDrawer", () => {
  it("renders findings with matched rule, egress chain, counts, and triggers add-direct and diagnose callbacks", async () => {
    const user = userEvent.setup();
    const onAddDirectRule = vi.fn();
    const onDiagnoseHost = vi.fn();

    render(
      <MisrouteDiagnosticsDrawer
        open
        findings={sampleFindings}
        coreRunning
        onAddDirectRule={onAddDirectRule}
        onDiagnoseHost={onDiagnoseHost}
        onOpenTemplates={vi.fn()}
        onClose={vi.fn()}
      />
    );

    expect(screen.getByText(/100% 本地分析/)).toBeTruthy();

    const jdRow = rowForHost("jd.com");
    expect(within(jdRow).getByText("兜底误代理")).toBeTruthy();
    expect(within(jdRow).getByText("MATCH")).toBeTruthy();
    expect(within(jdRow).getByText("PROXY")).toBeTruthy();
    expect(within(jdRow).getByText("4 条连接")).toBeTruthy();
    expect(within(jdRow).getByText("示例 item.jd.com")).toBeTruthy();

    await user.click(within(jdRow).getByRole("button", { name: "添加直连" }));
    expect(onAddDirectRule).toHaveBeenCalledWith(sampleFindings[0]);

    await user.click(within(jdRow).getByRole("button", { name: "诊断" }));
    expect(onDiagnoseHost).toHaveBeenCalledWith("item.jd.com");

    const lanRow = rowForHost("192.168.1.2");
    expect(within(lanRow).getByText("私网走代理")).toBeTruthy();
    expect(within(lanRow).queryByText(/示例/)).toBeNull();

    const coveredRow = rowForHost("bilibili.com");
    expect(within(coveredRow).getByText("国内走代理")).toBeTruthy();
    expect(within(coveredRow).getByText("DOMAIN-SUFFIX,bilibili.com")).toBeTruthy();
    expect(within(coveredRow).getByText("HK-01")).toBeTruthy();
    expect(within(coveredRow).getByText("已添加直连")).toBeTruthy();
    expect(within(coveredRow).queryByRole("button", { name: "添加直连" })).toBeNull();
  });

  it("renders core-stopped empty state and opens templates when requested", async () => {
    const user = userEvent.setup();
    const onOpenTemplates = vi.fn();

    render(
      <MisrouteDiagnosticsDrawer
        open
        findings={[]}
        coreRunning={false}
        onAddDirectRule={vi.fn()}
        onDiagnoseHost={vi.fn()}
        onOpenTemplates={onOpenTemplates}
        onClose={vi.fn()}
      />
    );

    expect(screen.getByText("内核未运行，暂无法观测连接")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "打开规则模板" }));
    expect(onOpenTemplates).toHaveBeenCalledTimes(1);
  });

  it("renders clean empty state when core is running and no misroutes are detected", async () => {
    const user = userEvent.setup();
    const onOpenTemplates = vi.fn();

    render(
      <MisrouteDiagnosticsDrawer
        open
        findings={[]}
        coreRunning
        onAddDirectRule={vi.fn()}
        onDiagnoseHost={vi.fn()}
        onOpenTemplates={onOpenTemplates}
        onClose={vi.fn()}
      />
    );

    expect(screen.getByText("未检测到疑似误伤")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "打开规则模板" }));
    expect(onOpenTemplates).toHaveBeenCalledTimes(1);
  });

  it("shows policy-shadowed label and Edit policy button instead of Add direct when shadowedByPolicyId is set", async () => {
    const user = userEvent.setup();
    const onAddDirectRule = vi.fn();
    const onOpenPolicy = vi.fn();
    const policies: Policy[] = [
      {
        id: "pol-1",
        name: "自定义出海",
        enabled: true,
        egress: { kind: "filter", include: ["US"], exclude: [] },
        scheduler: { kind: "select" },
        mergedGroups: [],
        matchedRules: [],
        placements: [],
      },
    ];
    const shadowedFindings: MisrouteFinding[] = [
      {
        id: "domestic-via-proxy|jd.com|DOMAIN-SUFFIX,jd.com|自定义出海",
        kind: "domestic-via-proxy",
        severity: "info",
        rootHost: "jd.com",
        sampleHost: "item.jd.com",
        matchedRule: "DOMAIN-SUFFIX,jd.com",
        egressChain: "自定义出海",
        connectionCount: 1,
        suggestedCondition: "DOMAIN-SUFFIX,jd.com",
        suggestedModifiers: [],
        alreadyCoveredInDraft: false,
        shadowedByPolicyId: "pol-1",
      },
      {
        id: "domestic-via-proxy|taobao.com|DOMAIN-SUFFIX,taobao.com|pol-missing",
        kind: "domestic-via-proxy",
        severity: "info",
        rootHost: "taobao.com",
        sampleHost: "www.taobao.com",
        matchedRule: "DOMAIN-SUFFIX,taobao.com",
        egressChain: "pol-missing",
        connectionCount: 2,
        suggestedCondition: "DOMAIN-SUFFIX,taobao.com",
        suggestedModifiers: [],
        alreadyCoveredInDraft: false,
        shadowedByPolicyId: "pol-missing",
      },
    ];

    render(
      <MisrouteDiagnosticsDrawer
        open
        findings={shadowedFindings}
        policies={policies}
        coreRunning
        onAddDirectRule={onAddDirectRule}
        onOpenPolicy={onOpenPolicy}
        onDiagnoseHost={vi.fn()}
        onOpenTemplates={vi.fn()}
        onClose={vi.fn()}
      />
    );

    const jdRow = rowForHost("jd.com");
    expect(within(jdRow).getByText("由策略「自定义出海」控制")).toBeTruthy();
    expect(within(jdRow).queryByRole("button", { name: "添加直连" })).toBeNull();

    await user.click(within(jdRow).getByRole("button", { name: "查看策略" }));
    expect(onOpenPolicy).toHaveBeenCalledWith("pol-1");
    expect(onAddDirectRule).not.toHaveBeenCalled();

    const taobaoRow = rowForHost("taobao.com");
    expect(within(taobaoRow).getByText("由策略「pol-missing」控制")).toBeTruthy();
    expect(within(taobaoRow).queryByRole("button", { name: "添加直连" })).toBeNull();
  });

  it("formats singular and plural connection counts in English locale", () => {
    expect(i18n.t("rules.misroute.connectionCount", { count: 1, lng: "en-US" })).toBe(
      "1 connection"
    );
    expect(i18n.t("rules.misroute.connectionCount", { count: 3, lng: "en-US" })).toBe(
      "3 connections"
    );
    expect(i18n.t("rules.appSplit.connectionCount", { count: 1, lng: "en-US" })).toBe(
      "1 connection"
    );
    expect(i18n.t("rules.appSplit.connectionCount", { count: 2, lng: "en-US" })).toBe(
      "2 connections"
    );
  });
});
