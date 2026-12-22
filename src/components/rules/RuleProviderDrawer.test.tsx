import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { RuleProviderSummary } from "@/types/vanta";
import { RuleProviderDrawer } from "./RuleProviderDrawer";

const { updateRuleProviderMock } = vi.hoisted(() => ({ updateRuleProviderMock: vi.fn() }));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return { ...actual, updateMihomoRuleProvider: updateRuleProviderMock };
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

beforeEach(() => {
  updateRuleProviderMock.mockReset();
  updateRuleProviderMock.mockResolvedValue(undefined);
});

function makeProvider(overrides: Partial<RuleProviderSummary> = {}): RuleProviderSummary {
  return {
    name: "geosite-cn",
    behavior: "domain",
    format: "yaml",
    ruleCount: 2,
    type: "Inline",
    vehicleType: "HTTP",
    updatedAt: 1_700_000_000_000,
    payload: ["example.com", "example.org"],
    ...overrides,
  };
}

describe("RuleProviderDrawer", () => {
  it("renders nothing until a provider name is selected", () => {
    render(
      <RuleProviderDrawer
        name={null}
        provider={undefined}
        providerUnavailable={false}
        fetchedAt={null}
        onClose={vi.fn()}
      />
    );
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("shows metadata, entry count and the payload preview", () => {
    render(
      <RuleProviderDrawer
        name="geosite-cn"
        provider={makeProvider()}
        providerUnavailable={false}
        fetchedAt={1_700_000_000_000}
        onClose={vi.fn()}
      />
    );

    const dialog = screen.getByRole("dialog", { name: "规则集 geosite-cn" });
    expect(dialog).toBeTruthy();
    expect(screen.getByRole("heading", { name: "规则集" })).toBeTruthy();
    expect(screen.getByText("规则数")).toBeTruthy();
    expect(screen.getByText("规则条目")).toBeTruthy();
    expect(screen.getByText("2 条")).toBeTruthy();
    expect(screen.getByText("example.com")).toBeTruthy();
    expect(screen.getByText("example.org")).toBeTruthy();
  });

  it("explains why entries are unavailable for external providers", () => {
    render(
      <RuleProviderDrawer
        name="geosite-cn"
        provider={makeProvider({ payload: undefined, vehicleType: "File" })}
        providerUnavailable={false}
        fetchedAt={null}
        onClose={vi.fn()}
      />
    );
    expect(screen.getByText(/通过外部控制器只能获取/)).toBeTruthy();
    expect(screen.queryByRole("listitem")).toBeNull();
  });

  it("distinguishes an unreadable provider from an unloaded one", () => {
    const { rerender } = render(
      <RuleProviderDrawer
        name="geosite-cn"
        provider={undefined}
        providerUnavailable
        fetchedAt={null}
        onClose={vi.fn()}
      />
    );
    expect(screen.getByText(/规则集状态读取失败/)).toBeTruthy();

    rerender(
      <RuleProviderDrawer
        name="geosite-cn"
        provider={undefined}
        providerUnavailable={false}
        fetchedAt={null}
        onClose={vi.fn()}
      />
    );
    expect(screen.getByText(/内核当前没有返回该规则集的状态/)).toBeTruthy();
  });

  it("notes truncation when the payload exceeds the preview limit", () => {
    render(
      <RuleProviderDrawer
        name="huge"
        provider={makeProvider({
          ruleCount: 501,
          payload: Array.from({ length: 501 }, (_, index) => `domain-${index}.example`),
        })}
        providerUnavailable={false}
        fetchedAt={null}
        onClose={vi.fn()}
      />
    );
    expect(screen.getByText(/仅显示前 500 条，共 501 条/)).toBeTruthy();
    expect(screen.getAllByRole("listitem")).toHaveLength(500);
  });

  it("closes through the drawer close button", async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    render(
      <RuleProviderDrawer
        name="geosite-cn"
        provider={makeProvider()}
        providerUnavailable={false}
        fetchedAt={null}
        onClose={onClose}
      />
    );
    await user.click(screen.getByRole("button", { name: "关闭规则集详情" }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("disables update button for Inline providers and enables it for HTTP providers", () => {
    const { rerender } = render(
      <RuleProviderDrawer
        name="inline-set"
        provider={makeProvider({ type: "RuleSet", vehicleType: "Inline" })}
        providerUnavailable={false}
        fetchedAt={null}
        onClose={vi.fn()}
      />
    );
    expect((screen.getByRole("button", { name: "立即更新" }) as HTMLButtonElement).disabled).toBe(
      true
    );

    rerender(
      <RuleProviderDrawer
        name="remote-set"
        provider={makeProvider({ type: "RuleSet", vehicleType: "HTTP" })}
        providerUnavailable={false}
        fetchedAt={null}
        onClose={vi.fn()}
      />
    );
    expect((screen.getByRole("button", { name: "立即更新" }) as HTMLButtonElement).disabled).toBe(
      false
    );
  });

  it("does not present one provider's in-flight update as another provider's busy state", async () => {
    const pending = deferred<void>();
    updateRuleProviderMock.mockReturnValueOnce(pending.promise);
    const user = userEvent.setup();
    const { rerender } = render(
      <RuleProviderDrawer
        name="remote-a"
        provider={makeProvider({ name: "remote-a", type: "RuleSet", vehicleType: "HTTP" })}
        providerUnavailable={false}
        fetchedAt={null}
        onClose={vi.fn()}
      />
    );

    await user.click(screen.getByRole("button", { name: "立即更新" }));
    expect(screen.getByRole("button", { name: "更新中…" })).toBeTruthy();

    rerender(
      <RuleProviderDrawer
        name="remote-b"
        provider={makeProvider({ name: "remote-b", type: "RuleSet", vehicleType: "HTTP" })}
        providerUnavailable={false}
        fetchedAt={null}
        onClose={vi.fn()}
      />
    );

    const button = screen.getByRole("button", { name: "立即更新" }) as HTMLButtonElement;
    expect(button.textContent).not.toContain("更新中");
    expect(button.disabled).toBe(true);

    await act(async () => {
      pending.resolve();
      await pending.promise;
    });
  });
});
