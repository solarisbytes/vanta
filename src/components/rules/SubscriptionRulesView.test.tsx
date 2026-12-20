import { Fragment, type ReactNode } from "react";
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
      renderItem,
    }: {
      items: T[];
      renderItem: (item: T, index: number) => ReactNode;
    }) {
      return (
        <div>
          {items.map((item, index) => (
            <Fragment key={index}>{renderItem(item, index)}</Fragment>
          ))}
        </div>
      );
    },
  };
});

import { SubscriptionRulesView } from "./SubscriptionRulesView";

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
  subscriptionRulesByTarget: {},
};

const sampleRules: PlannedRule[] = [
  {
    id: "sub:0",
    line: "DOMAIN-SUFFIX,openai.com,Proxy",
    source: "subscription",
    sourceProfileId: "p1",
    sourceProfileName: "机场A",
  },
  {
    id: "sub:1",
    line: "IP-CIDR,1.1.1.0/24,DIRECT",
    source: "subscription",
    sourceProfileId: "p1",
    sourceProfileName: "机场A",
  },
  {
    id: "sub:2",
    line: "DOMAIN-SUFFIX,claude.ai,Proxy",
    source: "subscription",
    sourceProfileId: "p2",
    sourceProfileName: "机场B",
  },
  {
    id: "sub:3",
    line: "MATCH,PROXY",
    source: "subscription",
  },
];

describe("SubscriptionRulesView subscription filter", () => {
  it("filters rules by selected subscription and updates rule-type counts accordingly", async () => {
    const user = userEvent.setup();
    render(
      <SubscriptionRulesView
        subscriptionRules={sampleRules}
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
});
