import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { DashboardPage } from "@/pages/Dashboard";
import { ProfilesPage } from "@/pages/Profiles";
import { useAppStore } from "@/stores/useAppStore";
import type { ProfileMeta } from "@/types/vanta";

const profileA: ProfileMeta = {
  id: "p1",
  name: "主力机场",
  type: "remote",
  url: "https://a.example.com/sub",
  updatedAt: Date.now(),
  usedBytes: 0,
  totalBytes: 0,
  nodeCount: 30,
  ruleCount: 200,
  yamlPreview: "",
};

const profileB: ProfileMeta = {
  id: "p2",
  name: "备用机场",
  type: "remote",
  url: "https://b.example.com/sub",
  updatedAt: Date.now(),
  usedBytes: 0,
  totalBytes: 0,
  nodeCount: 15,
  ruleCount: 80,
  yamlPreview: "",
};

beforeEach(() => {
  useAppStore.setState({
    profiles: [profileA, profileB],
    activeProfileId: "p1",
    composition: { sources: [{ profileId: "p1", mode: "full" }] },
    compositionDiagnostics: null,
    coreRunning: true,
    binaryFound: true,
  });
});

describe("ProfilesPage multi-profile composition", () => {
  it("enables a second profile as nodes-only by default and renders multi-source summary", async () => {
    const updateComposition = vi.fn().mockImplementation(async (next) => {
      useAppStore.setState({
        composition: next,
        activeProfileId: next.sources[0]?.profileId ?? "",
      });
    });
    useAppStore.setState({ updateComposition });

    render(<ProfilesPage />);

    // Clicking the profile name opens its edit modal instead of toggling activation.
    fireEvent.click(screen.getByText("备用机场"));
    expect(updateComposition).not.toHaveBeenCalled();
    expect(screen.getByRole("dialog", { name: "编辑订阅信息" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "取消" }));

    const toggleB = screen.getByRole("checkbox", { name: "启用配置 备用机场" });
    fireEvent.click(toggleB);

    expect(updateComposition).toHaveBeenCalledWith({
      sources: [
        { profileId: "p1", mode: "full" },
        { profileId: "p2", mode: "nodes-only" },
      ],
    });
  });

  it("displays composition summary, folded renames, and multi-full warning", () => {
    useAppStore.setState({
      composition: {
        sources: [
          { profileId: "p1", mode: "full" },
          { profileId: "p2", mode: "full" },
        ],
      },
      compositionDiagnostics: {
        sourceCount: 2,
        proxyCount: 45,
        groupCount: 12,
        ruleCount: 280,
        multiFullWarning: true,
        syntheticGroups: [],
        renames: [
          {
            kind: "proxy",
            sourceProfileId: "p2",
            sourceLabel: "备用机场",
            original: "HK 01",
            renamed: "HK 01 @备用机场",
          },
        ],
      },
    });

    render(<ProfilesPage />);

    expect(screen.getByText("2 个订阅 · 45 节点 · 12 策略组 · 280 规则")).toBeTruthy();
    expect(screen.getByText(/已启用多个「完整」订阅/)).toBeTruthy();

    const renameToggle = screen.getByRole("button", { name: /1 个重名项已自动重命名/ });
    expect(screen.queryByText(/HK 01 @备用机场/)).toBeNull();
    fireEvent.click(renameToggle);
    expect(screen.getByText(/HK 01 @备用机场/)).toBeTruthy();
  });

  it("shows a missing-target option instead of silently clearing a stale dialer", () => {
    useAppStore.setState({
      composition: {
        sources: [
          {
            profileId: "p1",
            mode: "full",
            dialerProxy: { kind: "profileGroup", profileId: "p2", group: "Deleted" },
          },
        ],
      },
      policyWorkspace: null,
    });

    render(<ProfilesPage />);

    const select = screen.getByLabelText("主力机场 的前置中转策略") as HTMLSelectElement;
    expect(select.value).toBe("group:p2\u0000Deleted");
    expect(screen.getByRole("option", { name: "目标已失效" })).toBeTruthy();
  });

  it("shows composed summary row on Dashboard when multiple profiles are enabled", () => {
    useAppStore.setState({
      composition: {
        sources: [
          { profileId: "p1", mode: "full" },
          { profileId: "p2", mode: "nodes-only" },
        ],
      },
      compositionDiagnostics: {
        sourceCount: 2,
        proxyCount: 45,
        groupCount: 10,
        ruleCount: 200,
        multiFullWarning: false,
        syntheticGroups: [],
        renames: [],
      },
    });

    render(<DashboardPage />);
    expect(screen.getByText("已合成 2 个订阅")).toBeTruthy();
    expect(screen.getByText("主力机场 · 备用机场")).toBeTruthy();
  });

  it("opens the global AddProfileModal when clicking add profile", () => {
    const openAddProfileModal = vi.fn();
    useAppStore.setState({ openAddProfileModal });

    render(<ProfilesPage />);
    fireEvent.click(screen.getByRole("button", { name: "添加配置" }));
    expect(openAddProfileModal).toHaveBeenCalledTimes(1);
  });
});
