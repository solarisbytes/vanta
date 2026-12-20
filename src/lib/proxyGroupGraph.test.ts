import { describe, expect, it } from "vitest";
import {
  buildProxyGroupGraph,
  resolveDefaultEntryGroup,
  resolveEffectiveRoute,
} from "./proxyGroupGraph";
import type { ProxyGroup, RuleItem } from "@/types/vanta";

const sampleGroups: ProxyGroup[] = [
  { name: "PROXY", type: "Selector", now: "HK-AUTO", all: ["HK-AUTO", "US-01", "DIRECT"] },
  { name: "OpenAI", type: "Selector", now: "US-01", all: ["US-01", "PROXY"] },
  { name: "HK-AUTO", type: "URLTest", now: "HK-01", all: ["HK-01", "HK-02"] },
  { name: "UNUSED", type: "Selector", now: "HK-01", all: ["HK-01"] },
];

const sampleRules: RuleItem[] = [
  { id: 1, type: "DomainSuffix", payload: "openai.com", proxy: "OpenAI" },
  { id: 2, type: "Match", payload: "", proxy: "PROXY" },
];

describe("proxyGroupGraph", () => {
  it("resolves default entry group from case-insensitive MATCH rule", () => {
    expect(resolveDefaultEntryGroup(sampleGroups, sampleRules, "rule")).toBe("PROXY");
  });

  it("falls back to first rule target when MATCH points to DIRECT", () => {
    const whitelistRules: RuleItem[] = [
      { id: 1, type: "DomainSuffix", payload: "openai.com", proxy: "OpenAI" },
      { id: 2, type: "Match", payload: "", proxy: "DIRECT" },
    ];
    expect(resolveDefaultEntryGroup(sampleGroups, whitelistRules, "rule")).toBe("OpenAI");
  });

  it("resolves GLOBAL in global mode and null in direct mode", () => {
    const withGlobal: ProxyGroup[] = [
      ...sampleGroups,
      { name: "GLOBAL", type: "Selector", now: "PROXY", all: ["PROXY", "DIRECT"] },
    ];
    expect(resolveDefaultEntryGroup(withGlobal, sampleRules, "global")).toBe("GLOBAL");
    expect(resolveDefaultEntryGroup(withGlobal, sampleRules, "direct")).toBeNull();
  });

  it("separates entryNames, reachableNames, and orphanNames", () => {
    const graph = buildProxyGroupGraph(sampleGroups, sampleRules, "rule");
    expect(graph.entryNames).toEqual(["PROXY", "OpenAI"]);
    expect(graph.reachableNames).toEqual(["PROXY", "OpenAI", "HK-AUTO"]);
    expect(graph.orphanNames).toEqual(["UNUSED"]);
    expect(graph.ruleCountByGroup).toEqual({ OpenAI: 1, PROXY: 1 });
  });

  it("resolves effective route path without infinite loops", () => {
    const byName = new Map(sampleGroups.map((g) => [g.name, g]));
    expect(resolveEffectiveRoute("PROXY", byName)).toEqual({
      path: ["PROXY", "HK-AUTO", "HK-01"],
      leaf: "HK-01",
    });
  });
});
