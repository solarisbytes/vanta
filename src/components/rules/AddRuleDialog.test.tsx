import { useState } from "react";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { RuleDraftInput, RulePreflight } from "@/lib/ruleMatching";
import type { Policy, PolicyTopology, TargetRef } from "@/types/vanta";
import { AddRuleDialog, type AddRuleInitialRule, type AddRuleInitialValues } from "./AddRuleDialog";

const { listRunningApps } = vi.hoisted(() => ({ listRunningApps: vi.fn() }));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return { ...actual, listRunningApps };
});

beforeEach(() => {
  listRunningApps.mockReset();
  listRunningApps.mockResolvedValue([]);
});

const defaultTopology: PolicyTopology = {
  mainGroup: "PROXY",
  sources: [],
  syntheticGroups: [{ name: "PROXY", kind: "primary" }],
  groupNames: ["PROXY"],
  validTargets: ["PROXY", "DIRECT", "REJECT"],
  staticNodes: [],
  hasProxyProviders: false,
  proxyProviderKeys: [],
  groupMembers: {},
  profileRulesByTarget: {},
};

function Harness({
  initialValues,
  initialRule,
  topology = defaultTopology,
  policies = [],
  onAdd,
  preflight,
  existingRuleFor,
  closeExistingOption = false,
}: {
  initialValues?: AddRuleInitialValues;
  initialRule?: AddRuleInitialRule;
  topology?: PolicyTopology | null;
  policies?: Policy[];
  onAdd: (draft: RuleDraftInput, note: string, replaceId?: string, closeExisting?: boolean) => void;
  preflight?: (draft: RuleDraftInput) => Promise<RulePreflight | null>;
  existingRuleFor?: (type: string, payload: string) => { id: string; target: TargetRef } | null;
  closeExistingOption?: boolean;
}) {
  const [open, setOpen] = useState(true);
  return (
    <AddRuleDialog
      open={open}
      topology={topology}
      policies={policies}
      initialValues={initialValues}
      initialRule={initialRule}
      preflight={preflight}
      existingRuleFor={existingRuleFor}
      closeExistingOption={closeExistingOption}
      onClose={() => setOpen(false)}
      onAdd={(draft, note, replaceId, closeExisting) => {
        onAdd(draft, note, replaceId, closeExisting);
        setOpen(false);
      }}
    />
  );
}

describe("AddRuleDialog", () => {
  it("requires an explicit policy instead of defaulting to DIRECT", async () => {
    const user = userEvent.setup();
    const onAdd = vi.fn();
    render(<Harness onAdd={onAdd} />);

    const submit = screen.getByRole("button", { name: "添加规则" });
    expect((screen.getByLabelText("目标策略") as HTMLSelectElement).value).toBe("");
    expect((submit as HTMLButtonElement).disabled).toBe(true);

    await user.type(screen.getByLabelText("匹配内容"), "example.com");
    expect((submit as HTMLButtonElement).disabled).toBe(true);

    await user.selectOptions(
      screen.getByLabelText("目标策略"),
      JSON.stringify({ kind: "mainGroup" })
    );
    expect((submit as HTMLButtonElement).disabled).toBe(false);
    await user.click(submit);
    expect(onAdd).toHaveBeenCalledWith(
      {
        condition: "DOMAIN-SUFFIX,example.com",
        target: { kind: "mainGroup" },
        modifiers: [],
      },
      "",
      undefined,
      true
    );
  });

  it("prefills candidates from the connection and switches condition on selection", async () => {
    const user = userEvent.setup();
    const onAdd = vi.fn();
    render(
      <Harness
        onAdd={onAdd}
        initialValues={{
          type: "DOMAIN-SUFFIX",
          payload: "www.example.com",
          target: "PROXY",
          candidates: [
            { kind: "domainSuffix", type: "DOMAIN-SUFFIX", payload: "www.example.com" },
            { kind: "domain", type: "DOMAIN", payload: "www.example.com" },
            { kind: "process", type: "PROCESS-NAME", payload: "Telegram" },
            { kind: "destinationIp", type: "IP-CIDR", payload: "1.1.1.1/32" },
          ],
        }}
      />
    );

    const candidateSelect = screen.getByLabelText("匹配依据");
    expect((candidateSelect as HTMLSelectElement).value).toBe("0");
    await user.selectOptions(candidateSelect, "2");
    expect((screen.getByLabelText("规则类型") as HTMLSelectElement).value).toBe("PROCESS-NAME");
    expect((screen.getByLabelText("匹配内容") as HTMLInputElement).value).toBe("Telegram");

    await user.click(screen.getByRole("button", { name: "添加规则" }));
    expect(onAdd).toHaveBeenCalledWith(
      {
        condition: "PROCESS-NAME,Telegram",
        target: { kind: "mainGroup" },
        modifiers: [],
      },
      "",
      undefined,
      true
    );
  });

  it("blocks invalid CIDR input before the rule reaches the core", async () => {
    const onAdd = vi.fn();
    render(
      <Harness
        onAdd={onAdd}
        initialValues={{ type: "IP-CIDR", payload: "1.2.3.4/33", target: "DIRECT" }}
      />
    );

    expect(screen.getByRole("alert").textContent).toContain("CIDR");
    expect((screen.getByRole("button", { name: "添加规则" }) as HTMLButtonElement).disabled).toBe(
      true
    );
  });

  it("blocks submission when an earlier rule shadows the new one", async () => {
    const onAdd = vi.fn();
    const preflight = vi.fn().mockResolvedValue({
      expectedPosition: null,
      shadowedBy: {
        position: 3,
        ruleId: "custom:r1",
        line: "DOMAIN-KEYWORD,example,DIRECT",
        source: "custom",
        ruleType: "DOMAIN-KEYWORD",
        payload: "example",
        target: "DIRECT",
      },
      approximate: false,
      skippedUnsupported: 0,
      verifiable: true,
    } satisfies RulePreflight);
    render(
      <Harness
        onAdd={onAdd}
        preflight={preflight}
        initialValues={{ type: "DOMAIN-SUFFIX", payload: "example.com", target: "PROXY" }}
      />
    );

    await screen.findByText(/会被第 3 条 DOMAIN-KEYWORD,example,DIRECT 优先命中/);
    expect(preflight).toHaveBeenCalledWith(
      {
        condition: "DOMAIN-SUFFIX,example.com",
        target: { kind: "mainGroup" },
        modifiers: [],
      },
      undefined
    );
    expect((screen.getByRole("button", { name: "添加规则" }) as HTMLButtonElement).disabled).toBe(
      true
    );
  });

  it("switches to modify mode for an existing condition and passes its id", async () => {
    const user = userEvent.setup();
    const onAdd = vi.fn();
    const preflight = vi.fn().mockResolvedValue({
      expectedPosition: 12,
      shadowedBy: null,
      approximate: false,
      skippedUnsupported: 0,
      verifiable: true,
    } satisfies RulePreflight);
    render(
      <Harness
        onAdd={onAdd}
        preflight={preflight}
        existingRuleFor={(type, payload) =>
          type === "DOMAIN-SUFFIX" && payload === "example.com"
            ? { id: "r1", target: { kind: "mainGroup" } }
            : null
        }
        initialValues={{
          type: "DOMAIN-SUFFIX",
          payload: "example.com",
          target: "PROXY",
          candidates: [
            { kind: "domainSuffix", type: "DOMAIN-SUFFIX", payload: "example.com" },
            { kind: "domain", type: "DOMAIN", payload: "example.com" },
          ],
        }}
      />
    );

    expect(screen.getByText("修改规则")).toBeTruthy();
    await waitFor(() =>
      expect(preflight).toHaveBeenCalledWith(
        {
          condition: "DOMAIN-SUFFIX,example.com",
          target: { kind: "mainGroup" },
          modifiers: [],
        },
        "r1"
      )
    );
    await screen.findByText("将生效为第 12 条规则");
    await user.click(screen.getByRole("button", { name: "保存修改" }));
    expect(onAdd).toHaveBeenCalledWith(
      {
        condition: "DOMAIN-SUFFIX,example.com",
        target: { kind: "mainGroup" },
        modifiers: [],
      },
      "",
      "r1",
      true
    );
  });

  it("lets the user opt out of closing existing connections before verification", async () => {
    const user = userEvent.setup();
    const onAdd = vi.fn();
    render(
      <Harness
        onAdd={onAdd}
        closeExistingOption
        initialValues={{ type: "DOMAIN-SUFFIX", payload: "example.com", target: "PROXY" }}
      />
    );

    const toggle = screen.getByRole("switch", { name: "同时断开该主机的现有连接" });
    expect(toggle.getAttribute("aria-checked")).toBe("true");
    await user.click(toggle);
    expect(toggle.getAttribute("aria-checked")).toBe("false");
    await user.click(screen.getByRole("button", { name: "添加规则" }));
    expect(onAdd).toHaveBeenCalledWith(
      {
        condition: "DOMAIN-SUFFIX,example.com",
        target: { kind: "mainGroup" },
        modifiers: [],
      },
      "",
      undefined,
      false
    );
  });

  it("edits MATCH rules in raw mode and preserves a structured target", async () => {
    const user = userEvent.setup();
    const onAdd = vi.fn();
    const topology: PolicyTopology = {
      ...defaultTopology,
      groupNames: ["PROXY", "DIRECT", "REJECT"],
    };
    render(
      <Harness
        onAdd={onAdd}
        topology={topology}
        initialRule={{
          id: "r-match",
          condition: "MATCH",
          target: { kind: "mainGroup" },
          modifiers: [],
          note: "fallback",
        }}
      />
    );

    const rawInput = screen.getByDisplayValue("MATCH,PROXY") as HTMLInputElement;
    expect(rawInput.value).toBe("MATCH,PROXY");
    const save = screen.getByRole("button", { name: "保存修改" }) as HTMLButtonElement;
    expect(save.disabled).toBe(false);
    await user.click(save);
    expect(onAdd).toHaveBeenCalledWith(
      {
        condition: "MATCH",
        target: { kind: "mainGroup" },
        modifiers: [],
      },
      "fallback",
      "r-match",
      true
    );
  });

  it("edits logical rules with multiple modifiers in raw mode", async () => {
    const user = userEvent.setup();
    const onAdd = vi.fn();
    render(
      <Harness
        onAdd={onAdd}
        initialRule={{
          id: "r-logic",
          condition: "AND,((NETWORK,UDP),(DST-PORT,443))",
          target: { kind: "builtin", name: "REJECT" },
          modifiers: ["no-resolve", "src"],
          note: "",
        }}
      />
    );

    expect(
      (
        screen.getByDisplayValue(
          "AND,((NETWORK,UDP),(DST-PORT,443)),REJECT,no-resolve,src"
        ) as HTMLInputElement
      ).value
    ).toBe("AND,((NETWORK,UDP),(DST-PORT,443)),REJECT,no-resolve,src");
    await user.click(screen.getByRole("button", { name: "保存修改" }));
    expect(onAdd).toHaveBeenCalledWith(
      {
        condition: "AND,((NETWORK,UDP),(DST-PORT,443))",
        target: { kind: "builtin", name: "REJECT" },
        modifiers: ["no-resolve", "src"],
      },
      "",
      "r-logic",
      true
    );
  });

  it("hides the close-existing option when not offered", () => {
    render(<Harness onAdd={vi.fn()} />);
    expect(screen.queryByRole("switch")).toBeNull();
  });

  it("warns and links to settings when process detection is off for process rules", async () => {
    const user = userEvent.setup();
    const { useAppStore } = await import("@/stores/useAppStore");
    const openSettingsSection = vi.fn();
    useAppStore.setState({ findProcessMode: "off", openSettingsSection });

    render(<Harness onAdd={vi.fn()} initialValues={{ type: "PROCESS-NAME", payload: "" }} />);

    expect(screen.getByText(/进程识别当前已关闭/)).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "前往开启" }));
    expect(openSettingsSection).toHaveBeenCalledWith("find-process-mode");

    useAppStore.setState({ findProcessMode: "strict" });
  });

  it("only offers apps with a verified path for PROCESS-PATH rules", async () => {
    const user = userEvent.setup();
    const { useAppStore } = await import("@/stores/useAppStore");
    useAppStore.setState({ findProcessMode: "strict" });
    listRunningApps.mockResolvedValue([
      { processName: "PathlessApp", connectionCount: 3 },
      { processName: "PathedApp", processPath: "/usr/bin/pathed", connectionCount: 1 },
    ]);

    render(
      <Harness
        onAdd={vi.fn()}
        initialValues={{ type: "PROCESS-PATH", payload: "", target: "PROXY" }}
      />
    );

    const pathed = await screen.findByRole("button", { name: /PathedApp/ });
    expect(screen.queryByText("PathlessApp")).toBeNull();
    await user.click(pathed);
    expect((screen.getByLabelText("匹配内容") as HTMLInputElement).value).toBe("/usr/bin/pathed");
  });

  it("shows a load error instead of an empty app list when listing running apps fails", async () => {
    const { useAppStore } = await import("@/stores/useAppStore");
    useAppStore.setState({ findProcessMode: "strict" });
    listRunningApps.mockRejectedValueOnce(new Error("list failed"));

    render(
      <Harness
        onAdd={vi.fn()}
        initialValues={{ type: "PROCESS-NAME", payload: "", target: "PROXY" }}
      />
    );

    expect(await screen.findByText("list failed")).toBeTruthy();
    expect(screen.queryByText("暂无包含进程信息的活跃连接")).toBeNull();
  });
});
