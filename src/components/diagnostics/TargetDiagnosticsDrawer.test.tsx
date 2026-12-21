import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useAppStore } from "@/stores/useAppStore";
import type { NetworkDiagnosticsReport } from "@/types/vanta";
import { TargetDiagnosticsDrawer } from "./TargetDiagnosticsDrawer";

const runNetworkDiagnosticsMock = vi.fn();
const runEgressDiagnosticsMock = vi.fn();

vi.mock("@/services/tauri", async () => {
  const actual = await vi.importActual<typeof import("@/services/tauri")>("@/services/tauri");
  return {
    ...actual,
    runNetworkDiagnostics: (params: unknown) => runNetworkDiagnosticsMock(params),
    runEgressDiagnostics: () => runEgressDiagnosticsMock(),
  };
});

describe("TargetDiagnosticsDrawer", () => {
  beforeEach(() => {
    runNetworkDiagnosticsMock.mockReset();
    runEgressDiagnosticsMock.mockReset();
    useAppStore.setState({
      coreRunning: true,
      mode: "rule",
      groups: [{ name: "PROXY", type: "Selector", now: "HK-01", all: ["HK-01", "DIRECT"] }],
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

    runNetworkDiagnosticsMock.mockResolvedValueOnce(firstReport);

    const user = userEvent.setup();
    render(<TargetDiagnosticsDrawer />);

    await waitFor(() => {
      expect(screen.getByText("Fake-IP 映射")).toBeTruthy();
      expect(screen.getByText("MATCH,PROXY")).toBeTruthy();
      expect(screen.getAllByText("HK-01")).toHaveLength(2);
      expect(screen.getByText("42 ms")).toBeTruthy();
    });

    // Egress IP lookup must be opt-in only.
    expect(runNetworkDiagnosticsMock).toHaveBeenCalledTimes(1);
    expect(runEgressDiagnosticsMock).not.toHaveBeenCalled();

    await user.click(screen.getByRole("button", { name: "查询当前出口 IP / ASN" }));
    expect(runEgressDiagnosticsMock).toHaveBeenCalledTimes(1);
    await waitFor(() => {
      expect(screen.getByText("203.0.113.8")).toBeTruthy();
      expect(screen.getByText("AS13335 · Cloudflare")).toBeTruthy();
    });
  });
});
