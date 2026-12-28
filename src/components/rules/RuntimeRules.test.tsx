import type { ReactNode } from "react";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { RuleItem, RuleProviderSummary } from "@/types/vanta";
import type { RuntimeRulesState, WorkspaceState } from "./useRulesData";

vi.mock("@/components/ui", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/components/ui")>();
  return {
    ...actual,
    VirtualList: function MockVirtualList<T>({
      items,
      renderItem,
      empty,
    }: {
      items: readonly T[];
      renderItem: (item: T, index: number) => ReactNode;
      empty?: ReactNode;
    }) {
      if (items.length === 0) {
        return <div>{empty}</div>;
      }
      return (
        <ul aria-label="运行时规则列表">
          {items.map((item, index) => (
            <li key={index}>{renderItem(item, index)}</li>
          ))}
        </ul>
      );
    },
  };
});

import { RuntimeRules } from "./RuntimeRules";

const EMPTY_WORKSPACE: WorkspaceState = {
  data: null,
  loading: false,
  error: null,
};

function makeRuntimeState(overrides: Partial<RuntimeRulesState> = {}): RuntimeRulesState {
  return {
    rules: [],
    providers: [],
    fetchedAt: Date.now(),
    providerFetchedAt: Date.now(),
    loading: false,
    error: null,
    providerError: null,
    ...overrides,
  };
}

const sampleRules: RuleItem[] = [
  {
    id: 0,
    type: "DOMAIN-SUFFIX",
    payload: "alpha.example.com",
    proxy: "PROXY",
    extra: { hitCount: 15 },
  },
  {
    id: 1,
    type: "RULE-SET",
    payload: "reject-ads",
    proxy: "REJECT",
    extra: { hitCount: 40 },
  },
  {
    id: 2,
    type: "DOMAIN-SUFFIX",
    payload: "unused.example.com",
    proxy: "DIRECT",
    extra: { hitCount: 0 },
  },
  {
    id: 3,
    type: "DOMAIN-SUFFIX",
    payload: "beta.example.com",
    proxy: "PROXY",
    extra: { hitCount: 15 },
  },
  {
    id: 4,
    type: "IP-CIDR",
    payload: "10.0.0.0/8",
    proxy: "DIRECT",
  },
  {
    id: 5,
    type: "MATCH",
    payload: "",
    proxy: "PROXY",
    extra: { hitCount: 30 },
  },
];

const sampleProviders: RuleProviderSummary[] = [
  {
    name: "reject-ads",
    behavior: "domain",
    format: "mrs",
    ruleCount: 1200,
    type: "HTTP",
    vehicleType: "HTTP",
    updatedAt: null,
  },
];

describe("RuntimeRules hit statistics", () => {
  it("renders hit statistics summary and invokes onOpenMisroute when fallback hits exist", async () => {
    const user = userEvent.setup();
    const onOpenMisroute = vi.fn();

    render(
      <RuntimeRules
        workspace={EMPTY_WORKSPACE}
        runtime={makeRuntimeState({ rules: sampleRules, providers: sampleProviders })}
        coreRunning
        mode="rule"
        onRefresh={vi.fn()}
        onOpenMisroute={onOpenMisroute}
      />
    );

    const statsRegion = screen.getByRole("region", { name: "规则命中统计" });
    expect(within(statsRegion).getByText("总命中")).toBeTruthy();
    expect(within(statsRegion).getByText("100")).toBeTruthy();
    expect(within(statsRegion).getByText("已命中规则")).toBeTruthy();
    expect(within(statsRegion).getByText("4 / 6")).toBeTruthy();
    expect(within(statsRegion).getByText("兜底 MATCH")).toBeTruthy();
    expect(within(statsRegion).getByText("30 (30%)")).toBeTruthy();

    const misrouteButton = within(statsRegion).getByRole("button", { name: "排查误伤" });
    await user.click(misrouteButton);
    expect(onOpenMisroute).toHaveBeenCalledTimes(1);
  });

  it("counts FINAL rules toward fallback hits and hides misroute action when absent or zero", () => {
    const rulesWithFinal: RuleItem[] = [
      {
        id: 0,
        type: "DOMAIN",
        payload: "a.com",
        proxy: "PROXY",
        extra: { hitCount: 3 },
      },
      {
        id: 1,
        type: "FINAL",
        payload: "",
        proxy: "DIRECT",
        extra: { hitCount: 1 },
      },
    ];

    const { rerender } = render(
      <RuntimeRules
        workspace={EMPTY_WORKSPACE}
        runtime={makeRuntimeState({ rules: rulesWithFinal })}
        coreRunning
        mode="rule"
        onRefresh={vi.fn()}
      />
    );

    const statsRegion = screen.getByRole("region", { name: "规则命中统计" });
    expect(within(statsRegion).getByText("1 (25%)")).toBeTruthy();
    expect(within(statsRegion).queryByRole("button", { name: "排查误伤" })).toBeNull();

    rerender(
      <RuntimeRules
        workspace={EMPTY_WORKSPACE}
        runtime={makeRuntimeState({
          rules: [
            { id: 0, type: "DOMAIN", payload: "a.com", proxy: "PROXY", extra: { hitCount: 5 } },
            { id: 1, type: "MATCH", payload: "", proxy: "PROXY", extra: { hitCount: 0 } },
          ],
        })}
        coreRunning
        mode="rule"
        onRefresh={vi.fn()}
        onOpenMisroute={vi.fn()}
      />
    );

    expect(within(statsRegion).getByText("0 (0%)")).toBeTruthy();
    expect(within(statsRegion).queryByRole("button", { name: "排查误伤" })).toBeNull();
  });

  it("renders hitCount on RULE-SET rows alongside the provider summary", () => {
    render(
      <RuntimeRules
        workspace={EMPTY_WORKSPACE}
        runtime={makeRuntimeState({ rules: sampleRules, providers: sampleProviders })}
        coreRunning
        mode="rule"
        onRefresh={vi.fn()}
      />
    );

    const providerButton = screen.getByRole("button", { name: "查看规则集 reject-ads" });
    expect(within(providerButton).getByText("reject-ads")).toBeTruthy();
    expect(within(providerButton).getByText("命中 40")).toBeTruthy();
    expect(within(providerButton).getByText("1,200 条")).toBeTruthy();
  });

  it("sorts by hit count descending while preserving original priority index and breaking ties by index", async () => {
    const user = userEvent.setup();

    render(
      <RuntimeRules
        workspace={EMPTY_WORKSPACE}
        runtime={makeRuntimeState({ rules: sampleRules, providers: sampleProviders })}
        coreRunning
        mode="rule"
        onRefresh={vi.fn()}
      />
    );

    const sortSelect = screen.getByLabelText("运行时规则排序方式");
    await user.selectOptions(sortSelect, "hits");

    const rows = screen.getAllByRole("listitem");
    expect(rows).toHaveLength(6);

    expect(within(rows[0]).getByText("2")).toBeTruthy();
    expect(within(rows[0]).getByText("reject-ads")).toBeTruthy();

    expect(within(rows[1]).getByText("6")).toBeTruthy();
    expect(within(rows[1]).getByText("MATCH")).toBeTruthy();

    expect(within(rows[2]).getByText("1")).toBeTruthy();
    expect(within(rows[2]).getByText("alpha.example.com")).toBeTruthy();

    expect(within(rows[3]).getByText("4")).toBeTruthy();
    expect(within(rows[3]).getByText("beta.example.com")).toBeTruthy();

    expect(within(rows[4]).getByText("3")).toBeTruthy();
    expect(within(rows[4]).getByText("unused.example.com")).toBeTruthy();

    expect(within(rows[5]).getByText("5")).toBeTruthy();
    expect(within(rows[5]).getByText("10.0.0.0/8")).toBeTruthy();

    await user.selectOptions(sortSelect, "order");
    const restoredRows = screen.getAllByRole("listitem");
    expect(within(restoredRows[0]).getByText("alpha.example.com")).toBeTruthy();
    expect(within(restoredRows[1]).getByText("reject-ads")).toBeTruthy();
  });

  it("filters out zero-hit and missing-hit rules when matched-only chip is toggled", async () => {
    const user = userEvent.setup();

    render(
      <RuntimeRules
        workspace={EMPTY_WORKSPACE}
        runtime={makeRuntimeState({ rules: sampleRules, providers: sampleProviders })}
        coreRunning
        mode="rule"
        onRefresh={vi.fn()}
      />
    );

    const chip = screen.getByRole("button", { name: "仅看有命中" });
    expect(chip.getAttribute("aria-pressed")).toBe("false");
    expect(screen.getByText("unused.example.com")).toBeTruthy();
    expect(screen.getByText("10.0.0.0/8")).toBeTruthy();

    await user.click(chip);
    expect(chip.getAttribute("aria-pressed")).toBe("true");
    expect(screen.getAllByRole("listitem")).toHaveLength(4);
    expect(screen.queryByText("unused.example.com")).toBeNull();
    expect(screen.queryByText("10.0.0.0/8")).toBeNull();
    expect(screen.getByText("alpha.example.com")).toBeTruthy();
    expect(screen.getByText("reject-ads")).toBeTruthy();

    await user.click(chip);
    expect(chip.getAttribute("aria-pressed")).toBe("false");
    expect(screen.getAllByRole("listitem")).toHaveLength(6);
  });

  it("shows empty match state when all rules have zero hits and resets hidden filter if metrics disappear", async () => {
    const user = userEvent.setup();
    const zeroHitRules: RuleItem[] = [
      {
        id: 0,
        type: "DOMAIN",
        payload: "zero.example.com",
        proxy: "PROXY",
        extra: { hitCount: 0 },
      },
      { id: 1, type: "MATCH", payload: "", proxy: "DIRECT", extra: { hitCount: 0 } },
    ];

    const { rerender } = render(
      <RuntimeRules
        workspace={EMPTY_WORKSPACE}
        runtime={makeRuntimeState({ rules: zeroHitRules })}
        coreRunning
        mode="rule"
        onRefresh={vi.fn()}
        onOpenMisroute={vi.fn()}
      />
    );

    const statsRegion = screen.getByRole("region", { name: "规则命中统计" });
    expect(within(statsRegion).getByText("0 / 2")).toBeTruthy();
    expect(within(statsRegion).getByText("0 (0%)")).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "仅看有命中" }));
    expect(screen.getByText("没有匹配的运行时规则。")).toBeTruthy();

    rerender(
      <RuntimeRules
        workspace={EMPTY_WORKSPACE}
        runtime={makeRuntimeState({
          rules: [{ id: 0, type: "DOMAIN", payload: "legacy.example.com", proxy: "PROXY" }],
        })}
        coreRunning
        mode="rule"
        onRefresh={vi.fn()}
      />
    );

    expect(screen.queryByRole("region", { name: "规则命中统计" })).toBeNull();
    expect(screen.getByText("legacy.example.com")).toBeTruthy();
  });

  it("keeps the target column right-aligned and matched-only button on the md control scale", async () => {
    const user = userEvent.setup();
    render(
      <RuntimeRules
        workspace={EMPTY_WORKSPACE}
        runtime={makeRuntimeState({ rules: sampleRules })}
        coreRunning
        mode="rule"
        onRefresh={vi.fn()}
      />
    );

    const targetHeader = screen.getByText("策略");
    const headerRow = targetHeader.parentElement;
    expect(headerRow?.children).toHaveLength(4);
    expect(headerRow?.lastElementChild?.textContent).toBe("策略");
    expect(headerRow?.lastElementChild?.className).toContain("text-right");

    const sortSelect = screen.getByRole("combobox", { name: "运行时规则排序方式" });
    const button = screen.getByRole("button", { name: "仅看有命中" });
    expect(sortSelect.className).toContain("h-8");
    expect(button.className).toContain("h-8");
    expect(button.className).toContain("text-body");
    expect(button.className).toContain("border");

    await user.click(button);
    expect(button.getAttribute("aria-pressed")).toBe("true");
    expect(button.className).toContain("border");
    expect(button.className).toContain("h-8");
  });

  it("degrades gracefully when hitCount is absent on all rules", () => {
    const rulesWithoutHits: RuleItem[] = [
      { id: 0, type: "DOMAIN-SUFFIX", payload: "example.com", proxy: "PROXY" },
      { id: 1, type: "RULE-SET", payload: "reject-ads", proxy: "REJECT" },
      { id: 2, type: "MATCH", payload: "", proxy: "DIRECT" },
    ];

    render(
      <RuntimeRules
        workspace={EMPTY_WORKSPACE}
        runtime={makeRuntimeState({ rules: rulesWithoutHits, providers: sampleProviders })}
        coreRunning
        mode="rule"
        onRefresh={vi.fn()}
        onOpenMisroute={vi.fn()}
      />
    );

    expect(screen.queryByRole("region", { name: "规则命中统计" })).toBeNull();
    expect(screen.queryByLabelText("运行时规则排序方式")).toBeNull();
    expect(screen.queryByRole("button", { name: "仅看有命中" })).toBeNull();
    expect(screen.getByText("example.com")).toBeTruthy();
    expect(screen.getByText("reject-ads")).toBeTruthy();
  });

  it("hides stats bar and hit controls when core is stopped or runtime errored", () => {
    const { rerender } = render(
      <RuntimeRules
        workspace={EMPTY_WORKSPACE}
        runtime={makeRuntimeState({ rules: sampleRules, providers: sampleProviders })}
        coreRunning={false}
        mode="rule"
        onRefresh={vi.fn()}
        onOpenMisroute={vi.fn()}
      />
    );

    expect(screen.queryByRole("region", { name: "规则命中统计" })).toBeNull();
    expect(screen.queryByLabelText("运行时规则排序方式")).toBeNull();
    expect(screen.queryByRole("button", { name: "仅看有命中" })).toBeNull();
    expect(screen.getByText("内核未运行，无法读取运行时规则")).toBeTruthy();

    rerender(
      <RuntimeRules
        workspace={EMPTY_WORKSPACE}
        runtime={makeRuntimeState({
          rules: sampleRules,
          error: "connection refused",
        })}
        coreRunning
        mode="rule"
        onRefresh={vi.fn()}
        onOpenMisroute={vi.fn()}
      />
    );

    expect(screen.queryByRole("region", { name: "规则命中统计" })).toBeNull();
    expect(screen.getByText(/无法读取运行时规则/)).toBeTruthy();
  });
});
