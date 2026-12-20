import { describe, expect, it } from "vitest";
import { logSourceTag, parseKeyValuePairs, parseLogDetails } from "./logDetail";

describe("parseLogDetails", () => {
  it("parses connection log lines into source, destination, rule and chain", () => {
    const details = parseLogDetails(
      "[TCP] 127.0.0.1:54120 --> api.github.com:443 match DomainSuffix(github.com) using 🚀 节点选择[🇭🇰 香港 01 · IPLC]"
    );
    expect(details).toEqual({
      kind: "connection",
      network: "TCP",
      source: "127.0.0.1:54120",
      destination: "api.github.com:443",
      ruleType: "DomainSuffix",
      rulePayload: "github.com",
      chains: ["🚀 节点选择", "🇭🇰 香港 01 · IPLC"],
    });
  });

  it("handles rules without payload and direct chains", () => {
    const details = parseLogDetails(
      "[UDP] 198.18.0.1:60122 --> dns.google:443 match Match using DIRECT"
    );
    expect(details).toMatchObject({
      kind: "connection",
      network: "UDP",
      ruleType: "Match",
      rulePayload: "",
      chains: ["DIRECT"],
    });
  });

  it("parses DNS resolve and cache-hit lines", () => {
    expect(parseLogDetails("[DNS] resolve example.com -> 142.250.190.42 (18ms)")).toEqual({
      kind: "dns",
      domain: "example.com",
      address: "142.250.190.42",
      elapsedMs: 18,
      cached: false,
    });
    expect(parseLogDetails("[DNS] cache hit www.youtube.com -> 142.250.72.206")).toEqual({
      kind: "dns",
      domain: "www.youtube.com",
      address: "142.250.72.206",
      elapsedMs: null,
      cached: true,
    });
  });

  it("returns null for unstructured lines", () => {
    expect(parseLogDetails("Start initial configuration in progress")).toBeNull();
  });
});

describe("logSourceTag", () => {
  it("extracts the leading bracket tag", () => {
    expect(logSourceTag("[URLTest] node delay test timeout")).toBe("URLTest");
    expect(logSourceTag("RESTful API listening at: 127.0.0.1:9097")).toBeNull();
  });
});

describe("parseKeyValuePairs", () => {
  it("extracts bare and quoted key=value pairs", () => {
    expect(parseKeyValuePairs('level=info msg="dns resolve ok" host=example.com')).toEqual([
      { key: "level", value: "info" },
      { key: "msg", value: "dns resolve ok" },
      { key: "host", value: "example.com" },
    ]);
  });

  it("parses JSON object payloads", () => {
    expect(parseKeyValuePairs('{"level":"error","code":500}')).toEqual([
      { key: "level", value: "error" },
      { key: "code", value: "500" },
    ]);
  });

  it("returns no pairs for unstructured lines", () => {
    expect(parseKeyValuePairs("Start initial configuration in progress")).toEqual([]);
  });
});
