import type { ReactNode } from "react";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { PlannedRule, PolicyTopology } from "@/types/vanta";

vi.mock("@/components/ui", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/components/ui")>();
  return {
    ...actual,
    VirtualList: function MockVirtualList<T>({
      items,
      rowClassName,
      renderItem,
    }: {
      items: T[];
      rowClassName?: string;
      renderItem: (item: T, index: number) => ReactNode;
    }) {
      return (
        <div>
          {items.map((item, index) => (
            <div key={index} className={rowClassName}>
              {renderItem(item, index)}
            </div>
          ))}
        </div>
      );
    },
  };
});

import { ProfileRulesView } from "./ProfileRulesView";

const sampleTopology: PolicyTopology = {
  mainGroup: "PROXY",
  sources: [
    {
      profileId: "p1",
      label: "机场A",
      mode: "full",
      exitGroup: "Proxy",
      groups: [],
      proxies: [],
    },
    {
      profileId: "p2",
      label: "机场B",
      mode: "full",
      exitGroup: "Proxy @机场B",
      groups: [],
      proxies: [],
    },
  ],
  syntheticGroups: [],
  groupNames: ["PROXY"],
  validTargets: ["PROXY", "DIRECT"],
  staticNodes: [],
  hasProxyProviders: false,
  proxyProviderKeys: [],
  groupMembers: {},
  profileRulesByTarget: {},
};

const sampleRules: PlannedRule[] = [
  {
    id: "profile:0",
    line: "DOMAIN-SUFFIX,openai.com,Proxy",
    source: "profile",
    sourceProfileId: "p1",
    sourceProfileName: "机场A",
  },
  {
    id: "profile:1",
    line: "IP-CIDR,1.1.1.0/24,DIRECT",
    source: "profile",
    sourceProfileId: "p1",
    sourceProfileName: "机场A",
  },
  {
    id: "profile:2",
    line: "DOMAIN-SUFFIX,claude.ai,Proxy",
    source: "profile",
    sourceProfileId: "p2",
    sourceProfileName: "机场B",
  },
  {
    id: "profile:3",
    line: "MATCH,PROXY",
    source: "profile",
  },
];

describe("ProfileRulesView profile filter", () => {
  it("filters rules by selected profile and updates rule-type counts accordingly", async () => {
    const user = userEvent.setup();
    render(
      <ProfileRulesView
        profileRules={sampleRules}
        loading={false}
        error={null}
        topology={sampleTopology}
        onRetry={vi.fn()}
      />
    );

    expect(screen.getByText("openai.com")).toBeTruthy();
    expect(screen.getByText("claude.ai")).toBeTruthy();

    const sourceSelect = screen.getByLabelText("按订阅筛选规则");
    await user.selectOptions(sourceSelect, "p1");
    expect(screen.getByText("openai.com")).toBeTruthy();
    expect(screen.getByText("1.1.1.0/24")).toBeTruthy();
    expect(screen.queryByText("claude.ai")).toBeNull();
    expect(screen.getByText("2 / 4 条")).toBeTruthy();

    await user.selectOptions(sourceSelect, "p2");
    expect(screen.getByText("claude.ai")).toBeTruthy();
    expect(screen.queryByText("openai.com")).toBeNull();
    expect(screen.getByText("1 / 4 条")).toBeTruthy();

    await user.selectOptions(sourceSelect, "ALL");
    expect(screen.getByText("openai.com")).toBeTruthy();
    expect(screen.getByText("claude.ai")).toBeTruthy();
  });

  it("renders raw subscription targets without composed group names", () => {
    const renamedTopology: PolicyTopology = {
      ...sampleTopology,
      sources: [
        {
          ...sampleTopology.sources[0],
          groups: [{ original: "Proxy", resolved: "机场A · Proxy" }],
        },
      ],
    };
    render(
      <ProfileRulesView
        profileRules={[
          {
            id: "profile:0",
            line: "DOMAIN-SUFFIX,openai.com,Proxy",
            source: "profile",
            sourceProfileId: "p1",
            sourceProfileName: "机场A",
          },
        ]}
        loading={false}
        error={null}
        topology={renamedTopology}
        onRetry={vi.fn()}
      />
    );

    expect(screen.getByText("Proxy")).toBeTruthy();
    expect(screen.queryByText("机场A · Proxy")).toBeNull();
  });

  it("right-aligns target as the last grid column without an empty trailing track", () => {
    render(
      <ProfileRulesView
        profileRules={sampleRules.slice(0, 1)}
        loading={false}
        error={null}
        topology={sampleTopology}
        onRetry={vi.fn()}
      />
    );

    const targetHeader = screen.getByText("策略");
    const headerRow = targetHeader.parentElement;
    expect(headerRow?.children).toHaveLength(4);
    expect(headerRow?.lastElementChild?.textContent).toBe("策略");
    expect(headerRow?.lastElementChild?.className).toContain("text-right");

    const targetCell = screen.getByText("Proxy").closest("span.justify-end");
    expect(targetCell).toBeTruthy();
    const rowGrid = targetCell?.parentElement;
    expect(rowGrid?.children).toHaveLength(4);
    expect(rowGrid?.lastElementChild).toBe(targetCell);
    expect(rowGrid?.className).toContain("grid-cols-[2rem_5.25rem_minmax(0,1fr)_7.5rem]");
  });

  it("keeps readable raw rules visible when another source read failed", () => {
    render(
      <ProfileRulesView
        profileRules={sampleRules.slice(0, 1)}
        loading={false}
        error="机场B: 读取失败"
        topology={sampleTopology}
        onRetry={vi.fn()}
      />
    );

    expect(screen.getByText("openai.com")).toBeTruthy();
    expect(screen.getByText(/无法读取订阅规则/)).toBeTruthy();
  });
});
