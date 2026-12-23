import { describe, expect, it } from "vitest";
import {
  analyzeMisroutes,
  extractRootDomain,
  isDirectOrRejectChain,
  isDomesticHost,
  isPrivateOrLocalHost,
} from "./misrouteHeuristics";
import { isIPv6 } from "./ruleMatching";
import type { ConnectionItem, Policy, Rule } from "@/types/vanta";

function makeConnection(overrides: Partial<ConnectionItem> = {}): ConnectionItem {
  return {
    id: "conn-1",
    host: "api.jd.com",
    network: "tcp",
    type: "HTTPS",
    sourceIP: "127.0.0.1",
    destinationIP: "1.2.3.4",
    rule: "MATCH",
    rulePayload: "",
    chains: ["HK-01", "PROXY"],
    upload: 100,
    download: 200,
    uploadSpeed: 0,
    downloadSpeed: 0,
    startTime: 1700000000000,
    ...overrides,
  };
}

function makeRule(id: string, condition: string, overrides: Partial<Rule> = {}): Rule {
  return {
    id,
    condition,
    target: { kind: "builtin", name: "DIRECT" },
    modifiers: [],
    enabled: true,
    ...overrides,
  };
}

function makePolicy(id: string, overrides: Partial<Policy> = {}): Policy {
  return {
    id,
    name: `Policy ${id}`,
    enabled: true,
    egress: { kind: "filter", include: [], exclude: [] },
    scheduler: { kind: "select" },
    mergedGroups: [],
    matchedRules: [],
    placements: [],
    ...overrides,
  };
}

describe("extractRootDomain", () => {
  it("normalizes case, ports, trailing dots, and Chinese multi-level suffixes", () => {
    expect(extractRootDomain("api.jd.com")).toBe("jd.com");
    expect(extractRootDomain("API.JD.COM:443")).toBe("jd.com");
    expect(extractRootDomain("sub.api.jd.com.")).toBe("jd.com");
    expect(extractRootDomain("ebank.icbc.com.cn")).toBe("icbc.com.cn");
    expect(extractRootDomain("icbc.com.cn")).toBe("icbc.com.cn");
    expect(extractRootDomain("a.b.net.cn")).toBe("b.net.cn");
    expect(extractRootDomain("mail.tsinghua.edu.cn")).toBe("tsinghua.edu.cn");
    expect(extractRootDomain("www.beijing.gov.cn")).toBe("beijing.gov.cn");
    expect(extractRootDomain("sub.org.cn")).toBe("sub.org.cn");
    expect(extractRootDomain("lab.cas.ac.cn")).toBe("cas.ac.cn");
    expect(extractRootDomain("foo.bar.cn")).toBe("bar.cn");
    expect(extractRootDomain("12306.cn")).toBe("12306.cn");
    expect(extractRootDomain("localhost:3000")).toBe("localhost");
    expect(extractRootDomain("")).toBe("");
  });

  it("preserves IPv4 and IPv6 literals after stripping ports and brackets", () => {
    expect(extractRootDomain("192.168.1.10")).toBe("192.168.1.10");
    expect(extractRootDomain("192.168.1.10:8080")).toBe("192.168.1.10");
    expect(extractRootDomain("[::1]:8080")).toBe("::1");
    expect(extractRootDomain("[FE80::1]:443")).toBe("fe80::1");
    expect(extractRootDomain("2001:db8::1")).toBe("2001:db8::1");
  });
});

describe("isPrivateOrLocalHost", () => {
  it("detects RFC1918, CGNAT, loopback, link-local, ULA IPv6, and local hostnames", () => {
    expect(isPrivateOrLocalHost("10.0.0.1")).toBe(true);
    expect(isPrivateOrLocalHost("10.255.255.255:443")).toBe(true);
    expect(isPrivateOrLocalHost("172.16.0.1")).toBe(true);
    expect(isPrivateOrLocalHost("172.31.255.255")).toBe(true);
    expect(isPrivateOrLocalHost("192.168.1.1")).toBe(true);
    expect(isPrivateOrLocalHost("100.64.0.1")).toBe(true);
    expect(isPrivateOrLocalHost("100.127.255.254")).toBe(true);
    expect(isPrivateOrLocalHost("127.0.0.1")).toBe(true);
    expect(isPrivateOrLocalHost("169.254.1.2")).toBe(true);
    expect(isPrivateOrLocalHost("::1")).toBe(true);
    expect(isPrivateOrLocalHost("[::1]:8443")).toBe(true);
    expect(isPrivateOrLocalHost("0:0:0:0:0:0:0:1")).toBe(true);
    expect(isPrivateOrLocalHost("fe80::1")).toBe(true);
    expect(isPrivateOrLocalHost("febf::abcd")).toBe(true);
    expect(isPrivateOrLocalHost("fc00::1")).toBe(true);
    expect(isPrivateOrLocalHost("fd12:3456::1")).toBe(true);
    expect(isPrivateOrLocalHost("::ffff:192.168.1.5")).toBe(true);
    expect(isPrivateOrLocalHost("localhost")).toBe(true);
    expect(isPrivateOrLocalHost("dev.localhost:3000")).toBe(true);
    expect(isPrivateOrLocalHost("printer.local")).toBe(true);
    expect(isPrivateOrLocalHost("router.lan")).toBe(true);
    expect(isPrivateOrLocalHost("nas.home.arpa")).toBe(true);
    expect(isPrivateOrLocalHost("svc.internal")).toBe(true);
  });

  it("rejects public IPs, boundary non-private IPs, and public domains", () => {
    expect(isPrivateOrLocalHost("172.15.255.255")).toBe(false);
    expect(isPrivateOrLocalHost("172.32.0.1")).toBe(false);
    expect(isPrivateOrLocalHost("100.63.255.255")).toBe(false);
    expect(isPrivateOrLocalHost("100.128.0.1")).toBe(false);
    expect(isPrivateOrLocalHost("8.8.8.8")).toBe(false);
    expect(isPrivateOrLocalHost("2001:4860:4860::8888")).toBe(false);
    expect(isPrivateOrLocalHost("fec0::1")).toBe(false);
    expect(isPrivateOrLocalHost("fe00::1")).toBe(false);
    expect(isPrivateOrLocalHost("example.com")).toBe(false);
    expect(isPrivateOrLocalHost("internal.example.com")).toBe(false);
    expect(isPrivateOrLocalHost("")).toBe(false);
  });
});

describe("isDomesticHost", () => {
  it("matches .cn domains and curated domestic root domains", () => {
    expect(isDomesticHost("api.jd.com")).toBe(true);
    expect(isDomesticHost("ebank.icbc.com.cn")).toBe(true);
    expect(isDomesticHost("12306.cn")).toBe(true);
    expect(isDomesticHost("m.ele.me:443")).toBe(true);
    expect(isDomesticHost("cdn.aliyun.com")).toBe(true);
    expect(isDomesticHost("openai.com")).toBe(false);
    expect(isDomesticHost("google.com")).toBe(false);
    expect(isDomesticHost("192.168.1.1")).toBe(false);
    expect(isDomesticHost("foo.cn.local")).toBe(false);
    expect(isDomesticHost("")).toBe(false);
  });
});

describe("isDirectOrRejectChain", () => {
  it("detects empty chains and direct/reject builtin hops case-insensitively", () => {
    expect(isDirectOrRejectChain([])).toBe(true);
    expect(isDirectOrRejectChain(["DIRECT"])).toBe(true);
    expect(isDirectOrRejectChain(["direct"])).toBe(true);
    expect(isDirectOrRejectChain(["REJECT"])).toBe(true);
    expect(isDirectOrRejectChain(["reject-drop"])).toBe(true);
    expect(isDirectOrRejectChain(["PASS"])).toBe(true);
    expect(isDirectOrRejectChain(["COMPATIBLE"])).toBe(true);
    expect(isDirectOrRejectChain(["PROXY", "DIRECT"])).toBe(true);
    expect(isDirectOrRejectChain(["HK-01", "PROXY"])).toBe(false);
  });
});

describe("analyzeMisroutes", () => {
  it("classifies domestic-via-match, domestic-via-proxy, and private-via-proxy", () => {
    const connections: ConnectionItem[] = [
      makeConnection({
        id: "c1",
        host: "api.jd.com",
        rule: "MATCH",
        rulePayload: "",
        chains: ["HK-01", "PROXY"],
      }),
      makeConnection({
        id: "c2",
        host: "www.taobao.com",
        rule: "DOMAIN-KEYWORD",
        rulePayload: "taobao",
        chains: ["US-02", "PROXY"],
      }),
      makeConnection({
        id: "c3",
        host: "192.168.1.10:8080",
        rule: "MATCH",
        rulePayload: "",
        chains: ["JP-01", "PROXY"],
      }),
      makeConnection({
        id: "c4",
        host: "printer.local",
        rule: "FINAL",
        rulePayload: "",
        chains: ["SG-01", "PROXY"],
      }),
      makeConnection({
        id: "c5",
        host: "[fe80::1]:443",
        rule: "MATCH",
        rulePayload: "",
        chains: ["SG-01", "PROXY"],
      }),
    ];

    const findings = analyzeMisroutes(connections, []);
    expect(findings).toHaveLength(5);

    const byHost = new Map(findings.map((f) => [f.rootHost, f]));
    expect(byHost.get("jd.com")).toMatchObject({
      kind: "domestic-via-match",
      severity: "warn",
      sampleHost: "api.jd.com",
      matchedRule: "MATCH",
      egressChain: "HK-01",
      suggestedCondition: "DOMAIN-SUFFIX,jd.com",
      suggestedModifiers: [],
      alreadyCoveredInDraft: false,
    });
    expect(byHost.get("taobao.com")).toMatchObject({
      kind: "domestic-via-proxy",
      severity: "info",
      sampleHost: "www.taobao.com",
      matchedRule: "DOMAIN-KEYWORD,taobao",
      egressChain: "US-02",
      suggestedCondition: "DOMAIN-SUFFIX,taobao.com",
      suggestedModifiers: [],
      alreadyCoveredInDraft: false,
    });
    expect(byHost.get("192.168.1.10")).toMatchObject({
      kind: "private-via-proxy",
      severity: "warn",
      sampleHost: "192.168.1.10",
      matchedRule: "MATCH",
      egressChain: "JP-01",
      suggestedCondition: "IP-CIDR,192.168.1.10/32",
      suggestedModifiers: ["no-resolve"],
      alreadyCoveredInDraft: false,
    });
    expect(byHost.get("local")).toMatchObject({
      kind: "private-via-proxy",
      severity: "warn",
      sampleHost: "printer.local",
      matchedRule: "FINAL",
      egressChain: "SG-01",
      suggestedCondition: "DOMAIN-SUFFIX,local",
      suggestedModifiers: [],
      alreadyCoveredInDraft: false,
    });
    expect(byHost.get("fe80::1")).toMatchObject({
      kind: "private-via-proxy",
      severity: "warn",
      sampleHost: "fe80::1",
      suggestedCondition: "IP-CIDR6,fe80::1/128",
      suggestedModifiers: ["no-resolve"],
    });
  });

  it("ignores empty hosts, non-domestic public hosts, and DIRECT/REJECT chains", () => {
    const connections: ConnectionItem[] = [
      makeConnection({ id: "c1", host: "" }),
      makeConnection({ id: "c2", host: "   " }),
      makeConnection({ id: "c3", host: "openai.com" }),
      makeConnection({ id: "c4", host: "8.8.8.8" }),
      makeConnection({ id: "c5", host: "api.jd.com", chains: ["DIRECT"] }),
      makeConnection({ id: "c6", host: "api.jd.com", chains: ["REJECT"] }),
      makeConnection({ id: "c7", host: "192.168.1.1", chains: ["REJECT-DROP"] }),
      makeConnection({ id: "c8", host: "192.168.1.1", chains: [] }),
    ];

    expect(analyzeMisroutes(connections, [])).toEqual([]);
  });

  it("aggregates by kind, rootHost, matchedRule, and egressChain and tracks most frequent sampleHost", () => {
    const connections: ConnectionItem[] = [
      makeConnection({ id: "c1", host: "img.jd.com", rule: "MATCH", chains: ["HK-01"] }),
      makeConnection({ id: "c2", host: "api.jd.com", rule: "MATCH", chains: ["HK-01"] }),
      makeConnection({ id: "c3", host: "api.jd.com", rule: "MATCH", chains: ["HK-01"] }),
      makeConnection({ id: "c4", host: "api.jd.com", rule: "MATCH", chains: ["US-01"] }),
      makeConnection({
        id: "c5",
        host: "api.jd.com",
        rule: "RULE-SET",
        rulePayload: "proxy",
        chains: ["HK-01"],
      }),
    ];

    const findings = analyzeMisroutes(connections, []);
    expect(findings).toHaveLength(3);
    expect(findings[0]).toMatchObject({
      id: "domestic-via-match|jd.com|MATCH|HK-01",
      connectionCount: 3,
      sampleHost: "api.jd.com",
    });
    expect(findings[1]).toMatchObject({
      id: "domestic-via-match|jd.com|MATCH|US-01",
      connectionCount: 1,
    });
    expect(findings[2]).toMatchObject({
      id: "domestic-via-proxy|jd.com|RULE-SET,proxy|HK-01",
      connectionCount: 1,
    });
  });

  it("computes alreadyCoveredInDraft for exact, parent suffix, exact DOMAIN, and parent CIDR DIRECT rules only", () => {
    const connections: ConnectionItem[] = [
      makeConnection({ id: "c1", host: "ebank.icbc.com.cn", rule: "MATCH", chains: ["HK-01"] }),
      makeConnection({ id: "c2", host: "api.jd.com", rule: "MATCH", chains: ["HK-01"] }),
      makeConnection({ id: "c3", host: "www.baidu.com", rule: "MATCH", chains: ["HK-01"] }),
      makeConnection({ id: "c4", host: "192.168.1.50", rule: "MATCH", chains: ["HK-01"] }),
      makeConnection({ id: "c5", host: "10.0.0.5", rule: "MATCH", chains: ["HK-01"] }),
      makeConnection({ id: "c6", host: "www.qq.com", rule: "MATCH", chains: ["HK-01"] }),
      makeConnection({ id: "c7", host: "www.weibo.com", rule: "MATCH", chains: ["HK-01"] }),
    ];

    const draftRules: Rule[] = [
      makeRule("r1", "DOMAIN-SUFFIX,cn"),
      makeRule("r2", "DOMAIN,api.jd.com"),
      makeRule("r3", "DOMAIN-SUFFIX,baidu.com", { enabled: false }),
      makeRule("r4", "IP-CIDR,192.168.0.0/16"),
      makeRule("r5", "IP-CIDR,10.0.0.0/8", { enabled: false }),
      makeRule("r6", "DOMAIN-SUFFIX,qq.com", { target: { kind: "mainGroup" } }),
      makeRule("r7", "DOMAIN-SUFFIX,notweibo.com"),
    ];

    const findings = analyzeMisroutes(connections, draftRules);
    const covered = new Map(findings.map((f) => [f.rootHost, f.alreadyCoveredInDraft]));

    expect(covered.get("icbc.com.cn")).toBe(true);
    expect(covered.get("jd.com")).toBe(true);
    expect(covered.get("baidu.com")).toBe(false);
    expect(covered.get("192.168.1.50")).toBe(true);
    expect(covered.get("10.0.0.5")).toBe(false);
    expect(covered.get("qq.com")).toBe(false);
    expect(covered.get("weibo.com")).toBe(false);
  });

  it("sorts deterministically: uncovered first, warn before info, count desc, rootHost asc", () => {
    const connections: ConnectionItem[] = [
      makeConnection({ id: "c1", host: "www.qq.com", rule: "MATCH", chains: ["HK-01"] }),
      makeConnection({ id: "c2", host: "www.baidu.com", rule: "MATCH", chains: ["HK-01"] }),
      makeConnection({
        id: "c3",
        host: "api.taobao.com",
        rule: "RULE-SET",
        rulePayload: "gfw",
        chains: ["HK-01"],
      }),
      makeConnection({
        id: "c4",
        host: "api.taobao.com",
        rule: "RULE-SET",
        rulePayload: "gfw",
        chains: ["HK-01"],
      }),
      makeConnection({ id: "c5", host: "www.zhihu.com", rule: "MATCH", chains: ["HK-01"] }),
      makeConnection({ id: "c6", host: "www.zhihu.com", rule: "MATCH", chains: ["HK-01"] }),
      makeConnection({ id: "c7", host: "api.jd.com", rule: "MATCH", chains: ["HK-01"] }),
      makeConnection({ id: "c8", host: "api.jd.com", rule: "MATCH", chains: ["HK-01"] }),
      makeConnection({ id: "c9", host: "api.jd.com", rule: "MATCH", chains: ["HK-01"] }),
    ];

    const draftRules: Rule[] = [makeRule("r1", "DOMAIN-SUFFIX,jd.com")];

    const findings = analyzeMisroutes(connections, draftRules);
    expect(
      findings.map((f) => ({
        rootHost: f.rootHost,
        covered: f.alreadyCoveredInDraft,
        severity: f.severity,
        count: f.connectionCount,
      }))
    ).toEqual([
      { rootHost: "zhihu.com", covered: false, severity: "warn", count: 2 },
      { rootHost: "baidu.com", covered: false, severity: "warn", count: 1 },
      { rootHost: "qq.com", covered: false, severity: "warn", count: 1 },
      { rootHost: "taobao.com", covered: false, severity: "info", count: 2 },
      { rootHost: "jd.com", covered: true, severity: "warn", count: 3 },
    ]);
  });

  it("handles malformed IPv6 hosts and CIDR rules safely without throwing", () => {
    const malformedInputs = [
      "fe80:::1",
      ":fe80::1",
      "fe80::1:",
      ":::",
      "1:2::3::4",
      "192.168.1.1::",
    ];
    for (const input of malformedInputs) {
      expect(isIPv6(input)).toBe(false);
      expect(isPrivateOrLocalHost(input)).toBe(false);
    }
    expect(isIPv6("1:2:3:4:5:6:7::8")).toBe(false);
    expect(isIPv6("::1")).toBe(true);
    expect(isIPv6("::")).toBe(true);
    expect(isIPv6("0:0:0:0:0:ffff:192.168.1.5")).toBe(true);

    const malformedConns = malformedInputs.map((host, idx) =>
      makeConnection({ id: `bad-v6-${idx}`, host, rule: "MATCH", chains: ["HK-01"] })
    );
    expect(analyzeMisroutes(malformedConns, [])).toEqual([]);

    const findings = analyzeMisroutes(
      [makeConnection({ id: "v6-1", host: "[fe80::1]:443", rule: "MATCH", chains: ["HK-01"] })],
      [makeRule("r-bad-v6", "IP-CIDR6,fe80:::1/64")]
    );
    expect(findings).toHaveLength(1);
    expect(findings[0]).toMatchObject({
      rootHost: "fe80::1",
      alreadyCoveredInDraft: false,
      shadowedByPolicyId: null,
    });
  });

  it("requires every observed host in a bucket to match DIRECT strictly", () => {
    const exactRootRule = [makeRule("r-root", "DOMAIN,jd.com")];
    const subOnly = analyzeMisroutes(
      [makeConnection({ id: "c1", host: "item.jd.com", rule: "MATCH", chains: ["HK-01"] })],
      exactRootRule
    );
    expect(subOnly).toHaveLength(1);
    expect(subOnly[0].alreadyCoveredInDraft).toBe(false);

    const mixedConnections = [
      makeConnection({ id: "c1", host: "api.jd.com", rule: "MATCH", chains: ["HK-01"] }),
      makeConnection({ id: "c2", host: "api.jd.com", rule: "MATCH", chains: ["HK-01"] }),
      makeConnection({ id: "c3", host: "pay.jd.com", rule: "MATCH", chains: ["HK-01"] }),
    ];

    const partialDomain = analyzeMisroutes(mixedConnections, [
      makeRule("r-api", "DOMAIN,api.jd.com"),
    ]);
    expect(partialDomain).toHaveLength(1);
    expect(partialDomain[0].alreadyCoveredInDraft).toBe(false);

    const partialSuffix = analyzeMisroutes(mixedConnections, [
      makeRule("r-api-suffix", "DOMAIN-SUFFIX,api.jd.com"),
    ]);
    expect(partialSuffix).toHaveLength(1);
    expect(partialSuffix[0].alreadyCoveredInDraft).toBe(false);

    const bothDomainsCovered = analyzeMisroutes(mixedConnections, [
      makeRule("r-api", "DOMAIN,api.jd.com"),
      makeRule("r-pay", "DOMAIN,pay.jd.com"),
    ]);
    expect(bothDomainsCovered).toHaveLength(1);
    expect(bothDomainsCovered[0].alreadyCoveredInDraft).toBe(true);

    const rootSuffixCovered = analyzeMisroutes(mixedConnections, [
      makeRule("r-jd-suffix", "DOMAIN-SUFFIX,jd.com"),
    ]);
    expect(rootSuffixCovered).toHaveLength(1);
    expect(rootSuffixCovered[0].alreadyCoveredInDraft).toBe(true);
  });

  it("evaluates coverage in compiled rule priority order and reports policy shadowing", () => {
    const conn = [
      makeConnection({ id: "c1", host: "api.jd.com", rule: "MATCH", chains: ["HK-01"] }),
    ];

    const shadowedByIndependent = analyzeMisroutes(conn, [
      makeRule("r-proxy", "DOMAIN-SUFFIX,jd.com", { target: { kind: "mainGroup" } }),
      makeRule("r-direct", "DOMAIN-SUFFIX,jd.com", { target: { kind: "builtin", name: "DIRECT" } }),
    ]);
    expect(shadowedByIndependent).toHaveLength(1);
    expect(shadowedByIndependent[0]).toMatchObject({
      alreadyCoveredInDraft: false,
      shadowedByPolicyId: null,
    });

    const shadowedByMatch = analyzeMisroutes(conn, [
      makeRule("r-match", "MATCH", { target: { kind: "mainGroup" } }),
      makeRule("r-direct", "DOMAIN-SUFFIX,jd.com", { target: { kind: "builtin", name: "DIRECT" } }),
    ]);
    expect(shadowedByMatch).toHaveLength(1);
    expect(shadowedByMatch[0]).toMatchObject({
      alreadyCoveredInDraft: false,
      shadowedByPolicyId: null,
    });

    const enabledPolicy = makePolicy("pol-1", { enabled: true });
    const shadowedByPolicy = analyzeMisroutes(
      conn,
      [
        makeRule("r-direct", "DOMAIN-SUFFIX,jd.com", {
          target: { kind: "builtin", name: "DIRECT" },
        }),
        makeRule("r-policy", "DOMAIN-SUFFIX,jd.com", {
          target: { kind: "policy", id: "pol-1" },
        }),
      ],
      [enabledPolicy]
    );
    expect(shadowedByPolicy).toHaveLength(1);
    expect(shadowedByPolicy[0]).toMatchObject({
      alreadyCoveredInDraft: false,
      shadowedByPolicyId: "pol-1",
    });

    const disabledPolicy = makePolicy("pol-1", { enabled: false });
    const notShadowedByDisabledPolicy = analyzeMisroutes(
      conn,
      [
        makeRule("r-policy", "DOMAIN-SUFFIX,jd.com", {
          target: { kind: "policy", id: "pol-1" },
        }),
        makeRule("r-direct", "DOMAIN-SUFFIX,jd.com", {
          target: { kind: "builtin", name: "DIRECT" },
        }),
      ],
      [disabledPolicy]
    );
    expect(notShadowedByDisabledPolicy).toHaveLength(1);
    expect(notShadowedByDisabledPolicy[0]).toMatchObject({
      alreadyCoveredInDraft: true,
      shadowedByPolicyId: null,
    });

    const partialPolicyShadow = analyzeMisroutes(
      [
        makeConnection({ id: "c1", host: "api.jd.com", rule: "MATCH", chains: ["HK-01"] }),
        makeConnection({ id: "c2", host: "pay.jd.com", rule: "MATCH", chains: ["HK-01"] }),
      ],
      [
        makeRule("r-direct", "DOMAIN-SUFFIX,jd.com", {
          target: { kind: "builtin", name: "DIRECT" },
        }),
        makeRule("r-pay-policy", "DOMAIN,pay.jd.com", {
          target: { kind: "policy", id: "pol-1" },
        }),
      ],
      [enabledPolicy]
    );
    expect(partialPolicyShadow).toHaveLength(1);
    expect(partialPolicyShadow[0]).toMatchObject({
      alreadyCoveredInDraft: false,
      shadowedByPolicyId: "pol-1",
    });
  });

  it("skips malformed non-IP hosts cleanly before emitting findings", () => {
    const malformedHosts = [
      "..cn",
      "bad,host.cn",
      "bad host.cn",
      "bad\nhost.cn",
      "bad\rhost.cn",
      "bad,sub.jd.com",
      "bad host.local",
      "..local",
    ];
    const connections = malformedHosts.map((host, idx) =>
      makeConnection({ id: `bad-${idx}`, host, rule: "MATCH", chains: ["HK-01"] })
    );
    expect(analyzeMisroutes(connections, [])).toEqual([]);
  });
});
