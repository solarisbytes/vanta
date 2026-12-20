import { describe, expect, it } from "vitest";
import type { ConnectionItem, Rule, RuleTestResult } from "@/types/vanta";
import {
  buildDraftRules,
  buildRuleCandidates,
  combinePreflight,
  composeRuleLine,
  evaluatePreflight,
  findMatchingOverrideRule,
  hostRuleCondition,
  isLocallyEvaluableRule,
  parseRuleLine,
  probeHostForRule,
  processRuleCondition,
  rootDomainOf,
  ruleTargetLabel,
  stripHostPort,
  validateRuleCondition,
} from "./ruleMatching";

function connection(overrides: Partial<ConnectionItem> = {}): ConnectionItem {
  return {
    id: "c1",
    host: "www.example.com",
    network: "tcp",
    type: "HTTPS",
    sourceIP: "127.0.0.1:51234",
    destinationIP: "1.1.1.1:443",
    rule: "MATCH",
    rulePayload: "",
    chains: ["DIRECT"],
    upload: 0,
    download: 0,
    uploadSpeed: 0,
    downloadSpeed: 0,
    startTime: 0,
    closed: false,
    process: "",
    ...overrides,
  };
}

describe("stripHostPort", () => {
  it("removes ports from IPv4 and bracketed IPv6 addresses", () => {
    expect(stripHostPort("1.1.1.1:443")).toBe("1.1.1.1");
    expect(stripHostPort("[2001:db8::1]:443")).toBe("2001:db8::1");
    expect(stripHostPort("2001:db8::1")).toBe("2001:db8::1");
    expect(stripHostPort("example.com")).toBe("example.com");
  });
});

describe("buildRuleCandidates", () => {
  it("offers domain, process, source and destination targets from the connection", () => {
    const candidates = buildRuleCandidates(
      connection({ process: "Telegram", sourceIP: "127.0.0.1:51234" })
    );
    expect(candidates).toEqual([
      { kind: "domainSuffix", type: "DOMAIN-SUFFIX", payload: "www.example.com" },
      { kind: "rootDomain", type: "DOMAIN-SUFFIX", payload: "example.com" },
      { kind: "domain", type: "DOMAIN", payload: "www.example.com" },
      { kind: "process", type: "PROCESS-NAME", payload: "Telegram" },
      { kind: "destinationIp", type: "IP-CIDR", payload: "1.1.1.1/32" },
      { kind: "sourceIp", type: "SRC-IP-CIDR", payload: "127.0.0.1/32" },
    ]);
  });

  it("offers the root domain across multi-part public suffixes", () => {
    expect(rootDomainOf("www.bbc.co.uk")).toBe("bbc.co.uk");
    expect(rootDomainOf("bbc.co.uk")).toBeUndefined();
    expect(rootDomainOf("1.1.1.1")).toBeUndefined();
    const candidates = buildRuleCandidates(
      connection({ host: "a.b.example.co.uk", process: "", sourceIP: "-", destinationIP: "-" })
    );
    expect(candidates).toEqual([
      { kind: "domainSuffix", type: "DOMAIN-SUFFIX", payload: "a.b.example.co.uk" },
      { kind: "rootDomain", type: "DOMAIN-SUFFIX", payload: "example.co.uk" },
      { kind: "domain", type: "DOMAIN", payload: "a.b.example.co.uk" },
    ]);
  });

  it("prefers PROCESS-PATH over PROCESS-NAME when the executable path is known", () => {
    const candidates = buildRuleCandidates(
      connection({
        host: "example.com",
        process: "Telegram",
        processPath: "/Applications/Telegram.app/Contents/MacOS/Telegram",
        sourceIP: "-",
        destinationIP: "-",
      })
    );
    expect(candidates).toEqual([
      { kind: "domainSuffix", type: "DOMAIN-SUFFIX", payload: "example.com" },
      { kind: "domain", type: "DOMAIN", payload: "example.com" },
      {
        kind: "processPath",
        type: "PROCESS-PATH",
        payload: "/Applications/Telegram.app/Contents/MacOS/Telegram",
      },
      { kind: "process", type: "PROCESS-NAME", payload: "Telegram" },
    ]);
  });

  it("derives single-field conditions for host, source/destination IP and process", () => {
    expect(hostRuleCondition("www.example.com:443")).toEqual({
      type: "DOMAIN-SUFFIX",
      payload: "www.example.com",
    });
    expect(hostRuleCondition("1.1.1.1:443")).toEqual({ type: "IP-CIDR", payload: "1.1.1.1/32" });
    expect(hostRuleCondition("[2001:db8::1]:443")).toEqual({
      type: "IP-CIDR6",
      payload: "2001:db8::1/128",
    });
    expect(hostRuleCondition("127.0.0.1:51234", { source: true })).toEqual({
      type: "SRC-IP-CIDR",
      payload: "127.0.0.1/32",
    });
    expect(hostRuleCondition("-")).toBeNull();
    expect(processRuleCondition({ process: "Telegram", processPath: "/usr/bin/telegram" })).toEqual(
      { type: "PROCESS-PATH", payload: "/usr/bin/telegram" }
    );
    expect(processRuleCondition({ process: "Telegram" })).toEqual({
      type: "PROCESS-NAME",
      payload: "Telegram",
    });
    expect(processRuleCondition({ process: "" })).toBeNull();
  });

  it("falls back to an IP candidate when the host itself is an address", () => {
    const candidates = buildRuleCandidates(
      connection({ host: "9.9.9.9", destinationIP: "-", sourceIP: "-", process: "" })
    );
    expect(candidates).toEqual([{ kind: "destinationIp", type: "IP-CIDR", payload: "9.9.9.9/32" }]);
  });

  it("produces no candidates for placeholder-only metadata", () => {
    expect(
      buildRuleCandidates(connection({ host: "-", destinationIP: "-", sourceIP: "-" }))
    ).toEqual([]);
  });
});

describe("validateRuleCondition", () => {
  it("validates CIDR prefixes per address family", () => {
    expect(validateRuleCondition("IP-CIDR", "1.2.3.0/24", "PROXY")).toBeNull();
    expect(validateRuleCondition("IP-CIDR", "1.2.3.0/33", "PROXY")).toBe("invalidCidr");
    expect(validateRuleCondition("IP-CIDR6", "2001:db8::/64", "PROXY")).toBeNull();
    expect(validateRuleCondition("IP-CIDR6", "2001:db8::/129", "PROXY")).toBe("invalidCidr");
    expect(validateRuleCondition("IP-CIDR", "1.2.3.4", "PROXY")).toBe("invalidCidr");
  });

  it("validates domain payloads and rejects separators", () => {
    expect(validateRuleCondition("DOMAIN-SUFFIX", "example.com", "PROXY")).toBeNull();
    expect(validateRuleCondition("DOMAIN-SUFFIX", "bad host", "PROXY")).toBe("invalidDomain");
    expect(validateRuleCondition("DOMAIN", "example.com,REJECT", "PROXY")).toBe("unsupportedChars");
    expect(validateRuleCondition("DOMAIN", "example.com", "PRO XY")).toBeNull();
    expect(validateRuleCondition("DOMAIN", "example.com", "PROXY,no-resolve")).toBe(
      "unsupportedChars"
    );
    // An empty payload is simply incomplete input, not a format error.
    expect(validateRuleCondition("DOMAIN-SUFFIX", "", "PROXY")).toBeNull();
  });
});

describe("existing rule matching and drafts", () => {
  const rules: Rule[] = [
    {
      id: "r1",
      condition: "DOMAIN-SUFFIX,Example.com",
      target: { kind: "mainGroup" },
      modifiers: [],
      enabled: true,
      note: "",
    },
    {
      id: "r2",
      condition: "MATCH",
      target: { kind: "builtin", name: "DIRECT" },
      modifiers: [],
      enabled: true,
      note: "",
    },
  ];

  it("finds an existing override with the same type and payload", () => {
    const match = findMatchingOverrideRule(rules, "DOMAIN-SUFFIX", "example.com");
    expect(match?.id).toBe("r1");
    expect(ruleTargetLabel(match!.target)).toBe("PROXY");
    expect(findMatchingOverrideRule(rules, "DOMAIN", "example.com")).toBeNull();
  });

  it("replaces an existing rule in place and re-enables it", () => {
    const next = buildDraftRules(
      [{ ...rules[0], enabled: false }, rules[1]],
      {
        condition: "DOMAIN-SUFFIX,example.com",
        target: { kind: "builtin", name: "DIRECT" },
        modifiers: [],
      },
      { replaceId: "r1", newId: "new" }
    );
    expect(next.map((rule) => rule.id)).toEqual(["r1", "r2"]);
    expect(next[0].target).toEqual({ kind: "builtin", name: "DIRECT" });
    expect(next[0].enabled).toBe(true);
  });

  it("appends new rules after existing overrides", () => {
    const next = buildDraftRules(
      rules,
      {
        condition: "DOMAIN,api.example.com",
        target: { kind: "builtin", name: "REJECT" },
        modifiers: [],
      },
      { newId: "new" }
    );
    expect(next).toHaveLength(3);
    expect(next[2].id).toBe("new");
  });

  it("parses raw lines into structured rules", () => {
    expect(parseRuleLine("IP-CIDR,10.0.0.0/8,DIRECT,no-resolve")).toEqual({
      condition: "IP-CIDR,10.0.0.0/8",
      target: { kind: "builtin", name: "DIRECT" },
      targetName: "DIRECT",
      modifiers: ["no-resolve"],
    });
    expect(parseRuleLine("MATCH,PROXY")).toEqual({
      condition: "MATCH",
      target: { kind: "mainGroup" },
      targetName: "PROXY",
      modifiers: [],
    });
    expect(parseRuleLine("AND,((NETWORK,UDP),(DST-PORT,443)),REJECT")).toEqual({
      condition: "AND,((NETWORK,UDP),(DST-PORT,443))",
      target: { kind: "builtin", name: "REJECT" },
      targetName: "REJECT",
      modifiers: [],
    });
    expect(parseRuleLine("# comment")).toBeNull();
  });

  it("composes lines with optional trailing parameters", () => {
    expect(composeRuleLine("DOMAIN", "example.com", "PROXY")).toBe("DOMAIN,example.com,PROXY");
    expect(composeRuleLine("IP-CIDR", "1.2.3.0/24", "DIRECT", "no-resolve")).toBe(
      "IP-CIDR,1.2.3.0/24,DIRECT,no-resolve"
    );
  });
});

describe("probe and preflight helpers", () => {
  it("only probes rules that a host can exercise", () => {
    expect(probeHostForRule("DOMAIN-SUFFIX", "example.com")).toBe("example.com");
    expect(probeHostForRule("IP-CIDR", "1.2.3.4/32")).toBe("1.2.3.4");
    expect(probeHostForRule("PROCESS-NAME", "Telegram")).toBeUndefined();
    expect(probeHostForRule("MATCH", "", "example.com:443")).toBe("example.com");
    expect(probeHostForRule("RULE-SET", "ads")).toBeUndefined();
    expect(isLocallyEvaluableRule("DOMAIN-SUFFIX")).toBe(true);
    expect(isLocallyEvaluableRule("PROCESS-NAME")).toBe(false);
    expect(isLocallyEvaluableRule("GEOIP")).toBe(false);
  });

  const result = (overrides: Partial<RuleTestResult> = {}): RuleTestResult => ({
    input: "example.com",
    kind: "domain",
    matched: null,
    skippedUnsupported: 0,
    approximate: false,
    ...overrides,
  });

  it("reports the expected position when the new rule wins", () => {
    const preflight = evaluatePreflight(
      result({
        matched: {
          position: 13,
          ruleId: "custom:new",
          line: "DOMAIN-SUFFIX,example.com,PROXY",
          source: "custom",
          ruleType: "DOMAIN-SUFFIX",
          payload: "example.com",
          target: "PROXY",
        },
      }),
      "new"
    );
    expect(preflight.expectedPosition).toBe(13);
    expect(preflight.shadowedBy).toBeNull();
  });

  it("reports the shadowing rule when an earlier rule consumes the traffic", () => {
    const preflight = evaluatePreflight(
      result({
        matched: {
          position: 2,
          ruleId: "custom:r1",
          line: "DOMAIN-KEYWORD,example,DIRECT",
          source: "custom",
          ruleType: "DOMAIN-KEYWORD",
          payload: "example",
          target: "DIRECT",
        },
        approximate: true,
        skippedUnsupported: 1,
      }),
      "new"
    );
    expect(preflight.expectedPosition).toBeNull();
    expect(preflight.shadowedBy?.position).toBe(2);
    expect(preflight.approximate).toBe(true);
  });
});

describe("combinePreflight", () => {
  const ownResult = (matched: RuleTestResult["matched"]): RuleTestResult => ({
    input: "example.com",
    kind: "domain",
    matched,
    skippedUnsupported: 0,
    approximate: false,
  });

  it("marks a rule shadowed when the full draft is consumed by an earlier custom rule", () => {
    const match = (ruleId: string, position: number, source: "custom" | "guard" = "custom") => ({
      position,
      ruleId,
      line: "DOMAIN-KEYWORD,example,DIRECT",
      source,
      ruleType: "DOMAIN-KEYWORD",
      payload: "example",
      target: "DIRECT",
    });
    const preflight = combinePreflight(
      ownResult(match("custom:new", 13)),
      ownResult(match("custom:r1", 2)),
      "new"
    );
    expect(preflight.shadowedBy?.ruleId).toBe("custom:r1");
    expect(preflight.verifiable).toBe(true);
  });

  it("reports the budgeted position when the rule wins in the full draft", () => {
    const preflight = combinePreflight(
      ownResult({
        position: 13,
        ruleId: "custom:new",
        line: "DOMAIN-SUFFIX,example.com,PROXY",
        source: "custom",
        ruleType: "DOMAIN-SUFFIX",
        payload: "example.com",
        target: "PROXY",
      }),
      ownResult({
        position: 13,
        ruleId: "custom:new",
        line: "DOMAIN-SUFFIX,example.com,PROXY",
        source: "custom",
        ruleType: "DOMAIN-SUFFIX",
        payload: "example.com",
        target: "PROXY",
      }),
      "new"
    );
    expect(preflight.expectedPosition).toBe(13);
    expect(preflight.shadowedBy).toBeNull();
    expect(preflight.verifiable).toBe(true);
  });

  it("flags guard interception and unrelated probe inputs", () => {
    const guardMatch = {
      position: 9,
      ruleId: "guard:8",
      line: "DOMAIN-SUFFIX,dns.google,REJECT",
      source: "guard" as const,
      ruleType: "DOMAIN-SUFFIX",
      payload: "dns.google",
      target: "REJECT",
    };
    expect(
      combinePreflight(ownResult(guardMatch), ownResult(guardMatch), "new").shadowedBy?.source
    ).toBe("guard");

    const unrelated = combinePreflight(
      ownResult({
        position: 5,
        ruleId: "subscription:4",
        line: "MATCH,PROXY",
        source: "subscription",
        ruleType: "MATCH",
        payload: "",
        target: "PROXY",
      }),
      ownResult(null),
      "new"
    );
    expect(unrelated.shadowedBy).toBeNull();
    expect(unrelated.verifiable).toBe(false);
  });
});

describe("buildDraftRules & validateRuleCondition", () => {
  it("updates or clears note on replaceId and optionally preserves enabled state", () => {
    const existing: Rule[] = [
      {
        id: "r1",
        condition: "DOMAIN-SUFFIX,old.example.com",
        target: { kind: "mainGroup" },
        modifiers: [],
        enabled: false,
        note: "old note",
      },
    ];
    const updated = buildDraftRules(
      existing,
      {
        condition: "DOMAIN-SUFFIX,new.example.com",
        target: { kind: "builtin", name: "DIRECT" },
        modifiers: ["no-resolve"],
      },
      { replaceId: "r1", newId: "r2", note: "updated note", preserveEnabled: true }
    );
    expect(updated).toHaveLength(1);
    expect(updated[0]).toMatchObject({
      id: "r1",
      condition: "DOMAIN-SUFFIX,new.example.com",
      target: { kind: "builtin", name: "DIRECT" },
      modifiers: ["no-resolve"],
      enabled: false,
      note: "updated note",
    });

    const cleared = buildDraftRules(
      updated,
      {
        condition: "DOMAIN-SUFFIX,new.example.com",
        target: { kind: "builtin", name: "DIRECT" },
        modifiers: [],
      },
      { replaceId: "r1", newId: "r3", note: "" }
    );
    expect(cleared[0].note).toBeUndefined();
    expect(cleared[0].enabled).toBe(true);
  });

  it("allows comma-separated modifiers in extra while rejecting newlines", () => {
    expect(validateRuleCondition("IP-CIDR", "10.0.0.0/8", "DIRECT", "no-resolve,src")).toBeNull();
    expect(validateRuleCondition("IP-CIDR", "10.0.0.0/8", "DIRECT", "no-resolve\nsrc")).toBe(
      "unsupportedChars"
    );
  });

  it("allows nested commas in logical rules but rejects top-level payload commas", () => {
    expect(validateRuleCondition("AND", "((DOMAIN,a.com),(NETWORK,UDP))", "")).toBeNull();
    expect(validateRuleCondition("OR", "((DOMAIN,a.com),(DOMAIN,b.com))", "")).toBeNull();
    expect(validateRuleCondition("NOT", "((DOMAIN,a.com))", "")).toBeNull();
    expect(validateRuleCondition("DOMAIN-SUFFIX", "a.com,b.com", "")).toBe("unsupportedChars");
    expect(validateRuleCondition("AND", "(DOMAIN,a.com),(NETWORK,UDP)", "")).toBe(
      "unsupportedChars"
    );
  });
});
