import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useAppStore } from "@/stores/useAppStore";
import type { NetworkDiagnosticsReport, OverrideFileV2, Rule, RuleTestResult } from "@/types/vanta";
import { TargetDiagnosticsDrawer } from "./TargetDiagnosticsDrawer";

const runNetworkDiagnosticsMock = vi.fn();
const runEgressDiagnosticsMock = vi.fn();
const testRuleMatchMock = vi.fn();

vi.mock("@/services/tauri", async () => {
  const actual = await vi.importActual<typeof import("@/services/tauri")>("@/services/tauri");
  return {
    ...actual,
    runNetworkDiagnostics: (params: unknown) => runNetworkDiagnosticsMock(params),
    runEgressDiagnostics: () => runEgressDiagnosticsMock(),
    testRuleMatch: (input: string, rules?: Rule[]) => testRuleMatchMock(input, rules),
  };
});

describe("TargetDiagnosticsDrawer", () => {
  beforeEach(() => {
    runNetworkDiagnosticsMock.mockReset();
    runEgressDiagnosticsMock.mockReset();
    testRuleMatchMock.mockReset().mockResolvedValue(null);
    useAppStore.setState({
      coreRunning: true,
      mode: "rule",
      groups: [{ name: "PROXY", type: "Selector", now: "HK-01", all: ["HK-01", "DIRECT"] }],
      globalGroup: null,
      targetDiagnostics: { open: true, target: "example.com", probeNode: null },
      toasts: [],
    });
  });

  it("clears stale results before rerunning and ignores failed runs", async () => {
    const firstReport: NetworkDiagnosticsReport = {
      target: "example.com",
      normalizedHost: "example.com",
      kind: "domain",
      coreRunning: true,
      mode: "rule",
      routeChain: ["REJECT"],
      dns: {
        skipped: false,
        queryName: "example.com",
        recordType: "A",
        status: 0,
        isFakeIp: true,
        elapsedMs: 14,
        answers: [{ name: "example.com", type: 1, ttl: 1, data: "198.18.0.2" }],
        error: null,
      },
      ruleMatch: {
        input: "example.com",
        kind: "domain",
        matched: {
          position: 1,
          ruleId: "profile:0",
          line: "MATCH,REJECT",
          source: "profile",
          ruleType: "MATCH",
          payload: "",
          target: "REJECT",
        },
        skippedUnsupported: 0,
        approximate: false,
      },
      connectivity: null,
    };
    runNetworkDiagnosticsMock.mockResolvedValueOnce(firstReport);
    runNetworkDiagnosticsMock.mockRejectedValueOnce(new Error("boom"));

    const user = userEvent.setup();
    render(<TargetDiagnosticsDrawer />);

    await waitFor(() => {
      expect(screen.getByText("Fake-IP 映射")).toBeTruthy();
    });

    const input = screen.getByLabelText("诊断目标地址");
    await user.clear(input);
    await user.type(input, "bad.example");
    await user.click(screen.getByRole("button", { name: "诊断" }));

    await waitFor(() => {
      expect(runNetworkDiagnosticsMock).toHaveBeenCalledTimes(2);
      expect(screen.queryByText("Fake-IP 映射")).toBeNull();
    });
  });

  it("renders DNS, approximate rule warning, frontend-expanded chain, and probes leaf", async () => {
    const firstReport: NetworkDiagnosticsReport = {
      target: "example.com",
      normalizedHost: "example.com",
      kind: "domain",
      coreRunning: true,
      mode: "rule",
      routeChain: ["PROXY", "HK-01"],
      dns: {
        skipped: false,
        queryName: "example.com",
        recordType: "A",
        status: 0,
        isFakeIp: true,
        elapsedMs: 14,
        answers: [{ name: "example.com", type: 1, ttl: 1, data: "198.18.0.2" }],
        error: null,
      },
      ruleMatch: {
        input: "example.com",
        kind: "domain",
        matched: {
          position: 3,
          ruleId: "profile:2",
          line: "MATCH,PROXY",
          source: "profile",
          ruleType: "MATCH",
          payload: "",
          target: "PROXY",
        },
        skippedUnsupported: 2,
        approximate: true,
      },
      connectivity: {
        nodeName: "HK-01",
        targetUrl: "https://example.com",
        delayMs: 42,
        reachable: true,
        error: null,
      },
    };

    runEgressDiagnosticsMock.mockResolvedValueOnce({
      ip: "203.0.113.8",
      asn: 13335,
      asnOrg: "Cloudflare",
      asnDbAvailable: true,
      endpoint: "https://api.ipify.org?format=json",
      error: null,
    });

    runNetworkDiagnosticsMock
      .mockResolvedValueOnce(firstReport)
      .mockResolvedValueOnce({ ...firstReport, routeChain: ["HK-01"] });

    const user = userEvent.setup();
    render(<TargetDiagnosticsDrawer />);

    await waitFor(() => {
      expect(screen.getByText("Fake-IP 映射")).toBeTruthy();
      expect(screen.getByText("MATCH,PROXY")).toBeTruthy();
      expect(screen.getAllByText("HK-01")).toHaveLength(2);
      expect(screen.getByText("42 ms")).toBeTruthy();
    });

    // The first pass resolves the route; the second probes the resolved leaf.
    expect(runNetworkDiagnosticsMock).toHaveBeenCalledTimes(2);
    expect(runNetworkDiagnosticsMock).toHaveBeenNthCalledWith(1, {
      target: "example.com",
    });
    expect(runNetworkDiagnosticsMock).toHaveBeenNthCalledWith(2, {
      target: "example.com",
      probeNode: "HK-01",
      skipDns: true,
      skipRules: true,
    });

    // Egress IP lookup must be opt-in only.
    expect(runEgressDiagnosticsMock).not.toHaveBeenCalled();

    await user.click(screen.getByRole("button", { name: "查询当前出口 IP / ASN" }));
    expect(runEgressDiagnosticsMock).toHaveBeenCalledTimes(1);
    await waitFor(() => {
      expect(screen.getByText("203.0.113.8")).toBeTruthy();
      expect(screen.getByText("AS13335 · Cloudflare")).toBeTruthy();
    });
  });

  it("expands the global-mode chain from the live GLOBAL group and probes the resolved leaf", async () => {
    useAppStore.setState({
      groups: [
        { name: "PROXY", type: "Selector", now: "HK-01", all: ["HK-01", "DIRECT"] },
        { name: "GLOBAL-ENTRY", type: "Selector", now: "PROXY", all: ["PROXY", "DIRECT"] },
      ],
      globalGroup: {
        name: "GLOBAL",
        type: "Selector",
        now: "GLOBAL-ENTRY",
        all: ["GLOBAL-ENTRY", "DIRECT"],
      },
      targetDiagnostics: { open: true, target: "example.com", probeNode: null },
    });
    const baseReport: NetworkDiagnosticsReport = {
      target: "example.com",
      normalizedHost: "example.com",
      kind: "domain",
      coreRunning: true,
      mode: "global",
      routeChain: [],
      dns: null,
      ruleMatch: null,
      connectivity: null,
    };
    runNetworkDiagnosticsMock.mockResolvedValueOnce(baseReport).mockResolvedValueOnce({
      ...baseReport,
      routeChain: ["HK-01"],
      connectivity: {
        nodeName: "HK-01",
        targetUrl: "https://example.com",
        delayMs: 33,
        reachable: true,
        error: null,
      },
    });

    render(<TargetDiagnosticsDrawer />);

    await waitFor(() => expect(screen.getByText("33 ms")).toBeTruthy());
    // The chain is expanded locally instead of relying on the backend's [].
    expect(screen.getByText("GLOBAL")).toBeTruthy();
    expect(screen.getByText("GLOBAL-ENTRY")).toBeTruthy();
    expect(screen.getByText("PROXY")).toBeTruthy();
    expect(screen.getAllByText("HK-01").length).toBeGreaterThanOrEqual(2);

    expect(runNetworkDiagnosticsMock).toHaveBeenNthCalledWith(1, {
      target: "example.com",
    });
    expect(runNetworkDiagnosticsMock).toHaveBeenNthCalledWith(2, {
      target: "example.com",
      probeNode: "HK-01",
      skipDns: true,
      skipRules: true,
    });
  });

  it("drops an in-flight report after the drawer closes", async () => {
    let resolveFirst!: (report: NetworkDiagnosticsReport) => void;
    runNetworkDiagnosticsMock.mockReturnValueOnce(
      new Promise<NetworkDiagnosticsReport>((resolve) => {
        resolveFirst = resolve;
      })
    );

    render(<TargetDiagnosticsDrawer />);
    await waitFor(() => expect(runNetworkDiagnosticsMock).toHaveBeenCalledTimes(1));

    act(() => {
      useAppStore.setState({
        targetDiagnostics: { open: false, target: "example.com", probeNode: null },
      });
    });
    resolveFirst({
      target: "example.com",
      normalizedHost: "example.com",
      kind: "domain",
      coreRunning: true,
      mode: "rule",
      routeChain: ["HK-01"],
      dns: {
        skipped: false,
        queryName: "example.com",
        recordType: "A",
        status: 0,
        isFakeIp: true,
        elapsedMs: 14,
        answers: [{ name: "example.com", type: 1, ttl: 1, data: "198.18.0.2" }],
        error: null,
      },
      ruleMatch: null,
      connectivity: null,
    });

    act(() => {
      useAppStore.setState({
        targetDiagnostics: { open: true, target: "", probeNode: null },
      });
    });
    // Reopened blank: the stale report must not reappear.
    expect(screen.queryByText("Fake-IP 映射")).toBeNull();
    expect(screen.queryByText("HK-01")).toBeNull();
  });

  it("hides the draft section when the draft matches the saved overrides", async () => {
    runNetworkDiagnosticsMock.mockResolvedValueOnce({
      target: "example.com",
      normalizedHost: "example.com",
      kind: "domain",
      coreRunning: true,
      mode: "rule",
      routeChain: [],
      dns: null,
      ruleMatch: null,
      connectivity: null,
    });

    render(<TargetDiagnosticsDrawer />);

    await waitFor(() => expect(screen.getByText("DNS 解析")).toBeTruthy());
    expect(screen.queryByText("规则命中（草稿）")).toBeNull();
  });

  it("shows the draft hit when the draft differs from the saved overrides", async () => {
    const user = userEvent.setup();
    const saved: OverrideFileV2 = { version: 2, policies: [], rules: [] };
    const draft: OverrideFileV2 = {
      ...saved,
      rules: [
        {
          id: "r1",
          condition: "DOMAIN-SUFFIX,example.com",
          target: { kind: "builtin", name: "REJECT" },
          modifiers: [],
          enabled: true,
        },
      ],
    };
    useAppStore.setState({ policySaved: saved, policyDraft: draft });
    runNetworkDiagnosticsMock.mockResolvedValueOnce({
      target: "example.com",
      normalizedHost: "example.com",
      kind: "domain",
      coreRunning: true,
      mode: "rule",
      routeChain: [],
      dns: null,
      ruleMatch: null,
      connectivity: null,
    });
    const draftMatch: RuleTestResult = {
      input: "example.com",
      kind: "domain",
      matched: {
        position: 1,
        ruleId: "custom:r1",
        line: "DOMAIN-SUFFIX,example.com,REJECT",
        source: "custom",
        ruleType: "DOMAIN-SUFFIX",
        payload: "example.com",
        target: "REJECT",
      },
      skippedUnsupported: 0,
      approximate: false,
    };
    testRuleMatchMock.mockResolvedValue(draftMatch);

    render(<TargetDiagnosticsDrawer />);

    expect(await screen.findByText("规则命中（草稿）")).toBeTruthy();
    expect(await screen.findByText("DOMAIN-SUFFIX,example.com,REJECT")).toBeTruthy();
    expect(screen.getByText("出口：")).toBeTruthy();
    expect(screen.getByText("#1")).toBeTruthy();

    testRuleMatchMock.mockClear();
    const input = screen.getByLabelText("诊断目标地址");
    await user.clear(input);
    await user.type(input, "fresh.example");
    await user.click(screen.getByRole("button", { name: "诊断" }));
    await waitFor(() =>
      expect(testRuleMatchMock).toHaveBeenCalledWith(
        "fresh.example",
        useAppStore.getState().policyDraft.rules
      )
    );
  });

  it("keeps the draft evaluation available when the core is stopped and no report exists", async () => {
    runNetworkDiagnosticsMock.mockRejectedValue(new Error("core stopped"));
    testRuleMatchMock.mockResolvedValue({
      input: "example.com",
      kind: "domain",
      matched: {
        position: 1,
        ruleId: "custom:r1",
        line: "DOMAIN-SUFFIX,example.com,REJECT",
        source: "custom",
        ruleType: "DOMAIN-SUFFIX",
        payload: "example.com",
        target: "REJECT",
      },
      skippedUnsupported: 0,
      approximate: false,
    });
    useAppStore.setState({ coreRunning: false });

    render(<TargetDiagnosticsDrawer />);

    expect(await screen.findByText("规则命中（草稿）")).toBeTruthy();
    expect(screen.getByText("DOMAIN-SUFFIX,example.com,REJECT")).toBeTruthy();
    expect(screen.queryByText("DNS 解析")).toBeNull();
  });
});
