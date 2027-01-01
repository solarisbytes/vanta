import { describe, expect, it } from "vitest";
import type { ProfileMeta, RuleItem } from "@/types/vanta";
import { tauriDemo } from "./tauriDemo";

describe("tauriDemo policy workspace rule preview", () => {
  it("includes demo profile rules and custom target resolution in the embedded rule workspace", () => {
    const profile = {
      id: "p-demo",
      name: "Demo Sub",
      updatedAt: 1234,
      type: "remote",
    } as ProfileMeta;
    const rules: RuleItem[] = [
      { id: 1, type: "DomainSuffix", payload: "example.com", proxy: "PROXY" },
      { id: 2, type: "MATCH", payload: "", proxy: "PROXY" },
    ];
    const context = { rules, profiles: [profile], activeProfileId: "p-demo" };

    const ws = tauriDemo.policyWorkspace(context);
    expect(ws.ruleWorkspace?.profileId).toBe("p-demo");
    expect(ws.ruleWorkspace?.profileName).toBe("Demo Sub");
    expect(ws.ruleWorkspace?.profileRules.map((r) => r.line)).toEqual([
      "DomainSuffix,example.com,PROXY",
      "MATCH,PROXY",
    ]);
    expect(ws.ruleWorkspace?.expectedRules.at(-1)?.source).toBe("profile");
  });
});
