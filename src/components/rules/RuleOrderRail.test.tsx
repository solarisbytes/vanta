import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { RuleOrderRail } from "./RuleOrderRail";

describe("RuleOrderRail", () => {
  it("renders the full match order with counts and highlights the active tab", () => {
    render(
      <RuleOrderRail
        activeTab="mine"
        mineCount={3}
        remoteCount={1}
        profileCount={645}
        onSelectTab={() => {}}
      />
    );

    expect(screen.getByRole("navigation", { name: "规则匹配顺序" })).toBeTruthy();
    expect(screen.getByText("匹配顺序")).toBeTruthy();
    expect(screen.getByText("兜底 MATCH")).toBeTruthy();
    expect(screen.getByText("3")).toBeTruthy();
    expect(screen.getByText("645")).toBeTruthy();

    expect(screen.getByRole("button", { name: /我的规则/ }).getAttribute("aria-current")).toBe(
      "true"
    );
    expect(screen.getByRole("button", { name: /订阅规则/ }).getAttribute("aria-current")).toBe(
      null
    );
  });

  it("hides counts that are unavailable and skips navigation for the fallback step", () => {
    render(
      <RuleOrderRail
        activeTab="profile"
        mineCount={null}
        remoteCount={null}
        profileCount={null}
        onSelectTab={() => {}}
      />
    );

    expect(screen.getByRole("button", { name: "我的规则" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "远程规则" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: /兜底/ })).toBeNull();
  });

  it("navigates between order steps and renders the trailing status", async () => {
    const user = userEvent.setup();
    const onSelectTab = vi.fn();
    render(
      <RuleOrderRail
        activeTab="mine"
        mineCount={0}
        remoteCount={2}
        profileCount={10}
        onSelectTab={onSelectTab}
        trailing={<span>内核运行中</span>}
      />
    );

    expect(screen.getByText("内核运行中")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: /远程规则/ }));
    expect(onSelectTab).toHaveBeenCalledWith("remote");
  });
});
