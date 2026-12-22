import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ApplyOverridesResult, OverrideFileV2, PolicyWorkspace } from "@/types/vanta";

const { applyOverridesMock, deleteProfileMock, getPolicyWorkspaceMock } = vi.hoisted(() => ({
  applyOverridesMock: vi.fn(),
  deleteProfileMock: vi.fn(),
  getPolicyWorkspaceMock: vi.fn(),
}));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return {
    ...actual,
    applyOverrides: applyOverridesMock,
    deleteProfile: deleteProfileMock,
    getPolicyWorkspace: getPolicyWorkspaceMock,
  };
});

import { useAppStore } from "@/stores/useAppStore";

const workspaceStub: PolicyWorkspace = {
  topology: {
    mainGroup: "PROXY",
    sources: [],
    syntheticGroups: [{ name: "PROXY", kind: "primary" }],
    groupNames: ["PROXY"],
    validTargets: ["PROXY", "DIRECT"],
    staticNodes: ["HK-01"],
    hasProxyProviders: false,
    proxyProviderKeys: [],
    groupMembers: {},
    profileRulesByTarget: {},
  },
  diagnostics: [],
  summaries: [],
  claimedGroups: {},
};

const baseOverrides: OverrideFileV2 = {
  version: 2,
  policies: [
    {
      id: "p1",
      name: "HK",
      enabled: true,
      egress: { kind: "filter", include: ["HK"], exclude: [] },
      scheduler: { kind: "select" },
      mergedGroups: [],
      matchedRules: [],
      placements: [],
    },
  ],
  rules: [],
};

const externalOverrides: OverrideFileV2 = {
  version: 2,
  policies: [
    {
      id: "p2",
      name: "JP",
      enabled: true,
      egress: { kind: "filter", include: ["JP"], exclude: [] },
      scheduler: { kind: "select" },
      mergedGroups: [],
      matchedRules: [],
      placements: [],
    },
  ],
  rules: [],
};

beforeEach(() => {
  applyOverridesMock.mockReset();
  deleteProfileMock.mockReset();
  getPolicyWorkspaceMock.mockReset();
  getPolicyWorkspaceMock.mockResolvedValue(workspaceStub);
  useAppStore.setState({
    policySaved: baseOverrides,
    policyDraft: baseOverrides,
    policyApplyState: "idle",
    policyPendingApply: null,
    policyLastRevision: 5,
    policyExternalConflict: false,
    policyQueuedExternalEvent: null,
    policyWorkspace: workspaceStub,
    policyLastApplyDiagnostics: null,
    policyLastRuntimeError: null,
    pendingRepair: null,
    overridesHydrated: true,
    overridesLoadError: null,
    toasts: [],
  });
});

describe("policyDraftSlice overrides-updated handling", () => {
  it("applies newer external event cleanly when draft is not dirty", () => {
    useAppStore.getState().receiveOverridesUpdated({
      overrides: externalOverrides,
      revision: 6,
      source: "restore",
    });

    const s = useAppStore.getState();
    expect(s.policySaved.policies[0].id).toBe("p2");
    expect(s.policyDraft.policies[0].id).toBe("p2");
    expect(s.policyLastRevision).toBe(6);
    expect(s.policyExternalConflict).toBe(false);
    expect(getPolicyWorkspaceMock).toHaveBeenCalledTimes(1);
  });

  it("sets conflict flag when draft is dirty and preserves user draft", () => {
    useAppStore.getState().dispatchPolicyDraft({
      type: "updatePolicy",
      id: "p1",
      patch: { name: "HK Dirty" },
    });

    useAppStore.getState().receiveOverridesUpdated({
      overrides: externalOverrides,
      revision: 6,
      source: "external",
    });

    const s = useAppStore.getState();
    expect(s.policyExternalConflict).toBe(true);
    expect(s.policySaved.policies[0].id).toBe("p2");
    expect(s.policyDraft.policies[0].name).toBe("HK Dirty");

    useAppStore.getState().resolveExternalConflict("keep");
    expect(useAppStore.getState().policyExternalConflict).toBe(false);
    expect(useAppStore.getState().policyDraft.policies[0].name).toBe("HK Dirty");
  });

  it("ignores older or duplicate revisions", () => {
    useAppStore.getState().receiveOverridesUpdated({
      overrides: externalOverrides,
      revision: 5,
      source: "external",
    });
    expect(useAppStore.getState().policySaved.policies[0].id).toBe("p1");

    useAppStore.getState().receiveOverridesUpdated({
      overrides: externalOverrides,
      revision: 4,
      source: "external",
    });
    expect(useAppStore.getState().policySaved.policies[0].id).toBe("p1");
  });

  it("suppresses self-echo when incoming overrides match policyPendingApply hash", () => {
    useAppStore.getState().dispatchPolicyDraft({
      type: "updatePolicy",
      id: "p1",
      patch: { name: "HK Saved" },
    });
    // Set pending apply hash matching draft via applyPolicyDraft.
    let resolveApply!: (value: ApplyOverridesResult) => void;
    applyOverridesMock.mockReturnValue(
      new Promise<ApplyOverridesResult>((resolve) => {
        resolveApply = resolve;
      })
    );

    const applyPromise = useAppStore.getState().applyPolicyDraft();
    expect(useAppStore.getState().policyApplyState).toBe("applying");
    expect(useAppStore.getState().policyPendingApply).not.toBeNull();

    // Queue an external event while applying.
    useAppStore.getState().receiveOverridesUpdated({
      overrides: externalOverrides,
      revision: 8,
      source: "restore",
    });
    expect(useAppStore.getState().policyQueuedExternalEvent?.revision).toBe(8);

    // Finish apply with revision 7; queued revision 8 should then be processed.
    resolveApply({ applied: true, diagnostics: [], summaries: [], revision: 7 });
    return applyPromise.then(() => {
      const s = useAppStore.getState();
      expect(s.policyApplyState).toBe("idle");
      expect(s.policyQueuedExternalEvent).toBeNull();
      expect(s.policyLastRevision).toBe(8);
      expect(s.policySaved.policies[0].id).toBe("p2");
      expect(s.policyDraft.policies[0].id).toBe("p2");
    });
  });

  it("preserves edits made while an apply is in flight", async () => {
    let resolveApply!: (value: ApplyOverridesResult) => void;
    applyOverridesMock.mockReturnValue(
      new Promise<ApplyOverridesResult>((resolve) => {
        resolveApply = resolve;
      })
    );

    const applyPromise = useAppStore.getState().applyPolicyDraft();
    expect(useAppStore.getState().policyApplyState).toBe("applying");
    useAppStore.getState().dispatchPolicyDraft({
      type: "updatePolicy",
      id: "p1",
      patch: { name: "HK Newer" },
    });
    resolveApply({ applied: true, diagnostics: [], summaries: [], revision: 6 });
    await applyPromise;

    const s = useAppStore.getState();
    expect(s.policySaved.policies[0].name).toBe("HK");
    expect(s.policyDraft.policies[0].name).toBe("HK Newer");
  });

  it("suppresses matching self-echo when idle with pendingApply", () => {
    useAppStore.getState().dispatchPolicyDraft({
      type: "updatePolicy",
      id: "p1",
      patch: { name: "HK Edited" },
    });
    const draft = useAppStore.getState().policyDraft;
    useAppStore.setState({
      policyPendingApply: {
        draftHash: JSON.stringify({
          policies: [
            {
              egress: { exclude: [], include: ["HK"], kind: "filter" },
              enabled: true,
              id: "p1",
              matchedRules: [],
              mergedGroups: [],
              name: "HK Edited",
              placements: [],
              scheduler: { kind: "select" },
            },
          ],
          rules: [],
          version: 2,
        }),
      },
    });

    useAppStore.getState().receiveOverridesUpdated({
      overrides: draft,
      revision: 9,
      source: "connection",
    });
    const s = useAppStore.getState();
    expect(s.policyLastRevision).toBe(9);
    expect(s.policyPendingApply).toBeNull();
    expect(s.policyExternalConflict).toBe(false);
  });

  it("reconciles policyDraft.policies when commitPolicyOverrides runs with unsaved rule edits", async () => {
    // User edits a standalone rule on the Rules page without applying yet.
    const pendingRule = {
      id: "rule-unsaved1",
      condition: "DOMAIN-SUFFIX,unsaved.example",
      target: { kind: "builtin" as const, name: "DIRECT" as const },
      modifiers: [],
      enabled: true,
    };
    useAppStore.getState().dispatchPolicyDraft({ type: "addRule", rule: pendingRule });

    // Meanwhile on the Policies page, user toggles/renames p1 and commits immediately.
    const committed: OverrideFileV2 = {
      version: 2,
      policies: [{ ...baseOverrides.policies[0], name: "HK Committed", enabled: false }],
      rules: [],
    };
    applyOverridesMock.mockResolvedValueOnce({
      applied: true,
      diagnostics: [],
      summaries: [],
      revision: 11,
    });
    await useAppStore.getState().commitPolicyOverrides(committed, { silentSuccess: true });

    const s = useAppStore.getState();
    expect(s.policySaved.policies[0]).toMatchObject({ name: "HK Committed", enabled: false });
    // Draft keeps the unsaved independent rule AND adopts the committed policies so saving Rules never reverts them.
    expect(s.policyDraft.policies[0]).toMatchObject({ name: "HK Committed", enabled: false });
    expect(s.policyDraft.rules.some((r) => r.id === "rule-unsaved1")).toBe(true);
  });

  it("preserves PolicyEditorView added rules in policyDraft when Rules page has unsaved edits, and does not leak rejected diagnostics", async () => {
    const pendingRule = {
      id: "rule-unsaved2",
      condition: "DOMAIN-SUFFIX,draft-only.example",
      target: { kind: "builtin" as const, name: "DIRECT" as const },
      modifiers: [],
      enabled: true,
    };
    useAppStore.getState().dispatchPolicyDraft({ type: "addRule", rule: pendingRule });

    const ownedRule = {
      id: "rule-owned01",
      condition: "DOMAIN-SUFFIX,ai.example",
      target: { kind: "policy" as const, id: baseOverrides.policies[0].id },
      modifiers: [],
      enabled: true,
    };
    applyOverridesMock.mockResolvedValueOnce({
      applied: true,
      diagnostics: [],
      summaries: [],
      revision: 12,
    });
    await useAppStore
      .getState()
      .commitPolicyOverrides({ ...baseOverrides, rules: [ownedRule] }, { silentSuccess: true });

    const afterSuccess = useAppStore.getState();
    expect(afterSuccess.policyDraft.rules.some((r) => r.id === "rule-owned01")).toBe(true);
    expect(afterSuccess.policyDraft.rules.some((r) => r.id === "rule-unsaved2")).toBe(true);

    // Rejected commit must not overwrite global policyLastApplyDiagnostics.
    applyOverridesMock.mockResolvedValueOnce({
      applied: false,
      diagnostics: [
        {
          code: "policy-name-duplicate",
          severity: "error",
          owner: { kind: "policy", id: baseOverrides.policies[0].id },
          field: "name",
          params: {},
          message: "duplicate",
        },
      ],
      summaries: [],
    });
    const res = await useAppStore.getState().commitPolicyOverrides(afterSuccess.policySaved);
    expect(res?.applied).toBe(false);
    expect(useAppStore.getState().policyLastApplyDiagnostics).toEqual([]);
  });

  it("queues applyPolicyDraft while another apply is in flight instead of dropping it", async () => {
    let resolveFirst!: (result: ApplyOverridesResult) => void;
    applyOverridesMock.mockImplementationOnce(
      () =>
        new Promise<ApplyOverridesResult>((resolve) => {
          resolveFirst = resolve;
        })
    );
    applyOverridesMock.mockResolvedValue({
      applied: true,
      diagnostics: [],
      summaries: [],
      revision: 8,
    });

    const first = useAppStore.getState().applyPolicyDraft();
    useAppStore.getState().dispatchPolicyDraft({
      type: "updatePolicy",
      id: "p1",
      patch: { name: "Queued" },
    });
    const second = useAppStore.getState().applyPolicyDraft();
    expect(applyOverridesMock).toHaveBeenCalledTimes(1);

    resolveFirst({ applied: true, diagnostics: [], summaries: [], revision: 7 });
    await first;
    const secondResult = await second;
    expect(secondResult?.applied).toBe(true);
    expect(applyOverridesMock).toHaveBeenCalledTimes(2);
    expect((applyOverridesMock.mock.calls[1][0] as OverrideFileV2).policies[0].name).toBe("Queued");
  });

  it("evaluates queued commitPolicyOverrides updaters against the latest saved state", async () => {
    let resolveFirst!: (result: ApplyOverridesResult) => void;
    applyOverridesMock.mockImplementationOnce(
      () =>
        new Promise<ApplyOverridesResult>((resolve) => {
          resolveFirst = resolve;
        })
    );
    applyOverridesMock.mockResolvedValue({
      applied: true,
      diagnostics: [],
      summaries: [],
      revision: 9,
    });

    const first = useAppStore
      .getState()
      .commitPolicyOverrides(baseOverrides, { silentSuccess: true });
    const second = useAppStore.getState().commitPolicyOverrides(
      (state) => ({
        ...state.policySaved,
        policies: state.policySaved.policies.map((p) => ({ ...p, enabled: false })),
      }),
      { silentSuccess: true }
    );
    expect(applyOverridesMock).toHaveBeenCalledTimes(1);

    resolveFirst({ applied: true, diagnostics: [], summaries: [], revision: 8 });
    await first;
    const secondResult = await second;
    expect(secondResult?.applied).toBe(true);
    expect(applyOverridesMock).toHaveBeenCalledTimes(2);
    expect((applyOverridesMock.mock.calls[1][0] as OverrideFileV2).policies[0].enabled).toBe(false);
  });
});

describe("profileSlice v2 repair", () => {
  it("repairs stale profileDefault/profileGroup refs across both enabled and disabled policies", async () => {
    const withBrokenRefs: OverrideFileV2 = {
      version: 2,
      policies: [
        {
          id: "p-enabled",
          name: "Enabled",
          enabled: true,
          egress: { kind: "filter", include: ["HK"], exclude: [] },
          scheduler: { kind: "select" },
          mergedGroups: [{ kind: "profileGroup", profileId: "gone", group: "Media" }],
          matchedRules: [],
          placements: [
            {
              parent: { kind: "profileDefault", profileId: "gone" },
              position: { kind: "first" },
            },
          ],
        },
        {
          id: "p-disabled",
          name: "Disabled",
          enabled: false,
          egress: { kind: "filter", include: ["US"], exclude: [] },
          scheduler: { kind: "select" },
          mergedGroups: [{ kind: "profileGroup", profileId: "gone", group: "AI" }],
          matchedRules: [],
          placements: [
            {
              parent: { kind: "profileGroup", profileId: "gone", group: "Default" },
              position: { kind: "last" },
            },
          ],
        },
      ],
      rules: [
        {
          id: "r1",
          condition: "DOMAIN-SUFFIX,example.com",
          target: { kind: "profileDefault", profileId: "gone" },
          modifiers: [],
          enabled: true,
        },
      ],
    };

    applyOverridesMock.mockResolvedValue({ applied: true, diagnostics: [], revision: 10 });
    useAppStore.setState({
      policySaved: withBrokenRefs,
      policyDraft: withBrokenRefs,
      pendingRepair: { kind: "delete", id: "gone" },
    });

    await useAppStore.getState().confirmRepair();

    expect(applyOverridesMock).toHaveBeenCalledTimes(1);
    const [repaired, source] = applyOverridesMock.mock.calls[0];
    expect(source).toBe("repair");
    expect(repaired.version).toBe(2);
    expect(repaired.policies[0].mergedGroups).toEqual([]);
    expect(repaired.policies[0].placements).toEqual([]);
    expect(repaired.policies[1].mergedGroups).toEqual([]);
    expect(repaired.policies[1].placements).toEqual([]);
    expect(repaired.rules[0].target).toEqual({ kind: "mainGroup" });
  });

  it("offers repair when only a disabled policy references a deleted profile", async () => {
    deleteProfileMock.mockRejectedValueOnce(new Error("reload failed"));
    const disabledOnly: OverrideFileV2 = {
      version: 2,
      policies: [
        {
          id: "pol-disabled01",
          name: "Disabled",
          enabled: false,
          egress: { kind: "filter", include: ["HK"], exclude: [] },
          scheduler: { kind: "select" },
          mergedGroups: [{ kind: "profileGroup", profileId: "gone", group: "Media" }],
          matchedRules: [],
          placements: [],
        },
      ],
      rules: [],
    };
    useAppStore.setState({
      policySaved: disabledOnly,
      policyDraft: disabledOnly,
      pendingRepair: null,
    });

    await useAppStore.getState().deleteProfile("gone");
    expect(useAppStore.getState().pendingRepair).toEqual({ kind: "delete", id: "gone" });
  });
});

describe("policyDraftSlice overrides hydration gate", () => {
  it("blocks draft edits and applies until overrides have loaded", async () => {
    useAppStore.setState({
      overridesHydrated: false,
      overridesLoadError: "overrides boom",
      policySaved: baseOverrides,
      policyDraft: baseOverrides,
      policyApplyState: "idle",
      policyPendingApply: null,
      toasts: [],
    });
    applyOverridesMock.mockReset();

    useAppStore.getState().dispatchPolicyDraft({ type: "deletePolicy", id: "p1" });
    expect(useAppStore.getState().policyDraft.policies).toHaveLength(1);

    await expect(useAppStore.getState().applyPolicyDraft()).resolves.toBeNull();
    await expect(
      useAppStore.getState().commitPolicyOverrides(externalOverrides)
    ).resolves.toBeNull();
    await expect(
      useAppStore.getState().applyExternalOverrides(externalOverrides, "connection")
    ).rejects.toThrow(/overrides boom/);

    expect(applyOverridesMock).not.toHaveBeenCalled();
    expect(useAppStore.getState().policyApplyState).toBe("idle");
    expect(useAppStore.getState().policySaved.policies.map((p) => p.id)).toEqual(["p1"]);
  });

  it("hydrateOverrides marks overrides ready and clears the load error", () => {
    useAppStore.setState({
      overridesHydrated: false,
      overridesLoadError: "overrides boom",
      policySaved: { version: 2, policies: [], rules: [] },
      policyDraft: { version: 2, policies: [], rules: [] },
    });

    useAppStore.getState().hydrateOverrides(baseOverrides);

    const state = useAppStore.getState();
    expect(state.overridesHydrated).toBe(true);
    expect(state.overridesLoadError).toBeNull();
    expect(state.policySaved.policies.map((p) => p.id)).toEqual(["p1"]);
    expect(state.policyDraft.policies.map((p) => p.id)).toEqual(["p1"]);
  });

  it("an authoritative external overrides update also clears the not-ready state", () => {
    useAppStore.setState({
      overridesHydrated: false,
      overridesLoadError: "overrides boom",
      policySaved: baseOverrides,
      policyDraft: baseOverrides,
      policyLastRevision: 5,
      policyApplyState: "idle",
    });

    useAppStore.getState().receiveOverridesUpdated({
      overrides: externalOverrides,
      revision: 6,
      source: "restore",
    });

    const state = useAppStore.getState();
    expect(state.overridesHydrated).toBe(true);
    expect(state.overridesLoadError).toBeNull();
    expect(state.policySaved.policies.map((p) => p.id)).toEqual(["p2"]);
  });
});
