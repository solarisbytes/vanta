import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Rule, RuleTestResult } from "@/types/vanta";

const { testRuleMatch } = vi.hoisted(() => ({ testRuleMatch: vi.fn() }));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return { ...actual, testRuleMatch };
});

import { RuleTestDialog } from "./RuleTestDialog";

const draftRules: Rule[] = [
  {
    id: "rule-1",
    condition: "DOMAIN-SUFFIX,example.com",
    target: { kind: "mainGroup" },
    modifiers: [],
    enabled: true,
    note: "",
  },
];

function matchResult(overrides: Partial<RuleTestResult> = {}): RuleTestResult {
  return {
    input: "example.com",
    kind: "domain",
    matched: {
      position: 12,
      ruleId: "rule-1",
      line: "DOMAIN-SUFFIX,example.com,PROXY",
      source: "custom",
      ruleType: "DOMAIN-SUFFIX",
      payload: "example.com",
      target: "PROXY",
    },
    skippedUnsupported: 0,
    approximate: false,
    ...overrides,
  };
}

function renderDialog(open = true) {
  const onClose = vi.fn();
  const ui = render(<RuleTestDialog open={open} draftRules={draftRules} onClose={onClose} />);
  return { onClose, ui };
}

beforeEach(() => {
  testRuleMatch.mockReset();
});

describe("RuleTestDialog", () => {
  it("focuses the input, tests on Enter, and renders the match", async () => {
    const user = userEvent.setup();
    testRuleMatch.mockResolvedValue(matchResult());
    renderDialog();

    const input = screen.getByRole("textbox");
    await waitFor(() => expect(document.activeElement).toBe(input));
    const submit = screen.getByRole("button", { name: "测试" });
    expect((submit as HTMLButtonElement).disabled).toBe(true);

    await user.type(input, "example.com");
    expect(testRuleMatch).not.toHaveBeenCalled();

    await user.keyboard("{Enter}");
    await waitFor(() => expect(testRuleMatch).toHaveBeenCalledWith("example.com", draftRules));
    expect(await screen.findByText("DOMAIN-SUFFIX,example.com,PROXY")).toBeTruthy();
    expect(screen.getByText("PROXY")).toBeTruthy();
    expect(screen.getByText("命中第 12 条 · 我的规则")).toBeTruthy();
  });

  it("clears stale results when the input changes", async () => {
    const user = userEvent.setup();
    testRuleMatch.mockResolvedValue(matchResult());
    renderDialog();

    await user.type(screen.getByRole("textbox"), "example.com{Enter}");
    expect(await screen.findByText("DOMAIN-SUFFIX,example.com,PROXY")).toBeTruthy();

    await user.type(screen.getByRole("textbox"), "x");
    expect(screen.queryByText("DOMAIN-SUFFIX,example.com,PROXY")).toBeNull();
  });

  it("shows the no-match state and the approximate notice", async () => {
    const user = userEvent.setup();
    testRuleMatch.mockResolvedValue(
      matchResult({ matched: null, approximate: true, skippedUnsupported: 3 })
    );
    renderDialog();

    await user.type(screen.getByRole("textbox"), "unmatched.test{Enter}");
    expect(await screen.findByText("未命中任何可本地求值的规则")).toBeTruthy();
    expect(screen.getByText(/前面有 3 条规则/)).toBeTruthy();
  });

  it("reports failures and the desktop-only fallback", async () => {
    const user = userEvent.setup();
    testRuleMatch.mockRejectedValueOnce(new Error("boom"));
    renderDialog();

    const input = screen.getByRole("textbox");
    await user.type(input, "example.com{Enter}");
    expect(await screen.findByText("规则测试失败：boom")).toBeTruthy();

    testRuleMatch.mockResolvedValueOnce(null);
    await user.type(input, "{Enter}");
    expect(await screen.findByText("仅桌面端可用")).toBeTruthy();
  });

  it("ignores responses that arrive after the dialog was closed", async () => {
    const user = userEvent.setup();
    let resolvePending: (value: RuleTestResult | null) => void = () => {};
    testRuleMatch.mockImplementation(
      () =>
        new Promise<RuleTestResult | null>((resolve) => {
          resolvePending = resolve;
        })
    );
    const { ui } = renderDialog();

    await user.type(screen.getByRole("textbox"), "example.com{Enter}");
    expect(screen.getByText("测试中…")).toBeTruthy();

    ui.rerender(<RuleTestDialog open={false} draftRules={draftRules} onClose={() => {}} />);
    ui.rerender(<RuleTestDialog open draftRules={draftRules} onClose={() => {}} />);

    await act(async () => {
      resolvePending(matchResult());
      await Promise.resolve();
    });

    expect(screen.queryByText("DOMAIN-SUFFIX,example.com,PROXY")).toBeNull();
    expect(screen.getByRole("button", { name: "测试" })).toBeTruthy();
  });

  it("renders the profile source label for profile-matched rules", async () => {
    const user = userEvent.setup();
    testRuleMatch.mockResolvedValue(
      matchResult({
        matched: {
          position: 4,
          ruleId: "profile:4",
          line: "DOMAIN-SUFFIX,example.com,PROXY",
          source: "profile",
          ruleType: "DOMAIN-SUFFIX",
          payload: "example.com",
          target: "PROXY",
        },
      })
    );
    renderDialog();

    await user.type(screen.getByRole("textbox"), "example.com{Enter}");
    expect(await screen.findByText("命中第 4 条 · 订阅")).toBeTruthy();
  });
});
