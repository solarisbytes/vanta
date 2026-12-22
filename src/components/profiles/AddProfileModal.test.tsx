import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useAppStore } from "@/stores/useAppStore";
import { AddProfileModal } from "./AddProfileModal";

const { importNodesAsProfile, inspectImportInput } = vi.hoisted(() => ({
  importNodesAsProfile: vi.fn(),
  inspectImportInput: vi.fn(),
}));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return {
    ...actual,
    importNodesAsProfile,
    inspectImportInput: (text: string) => inspectImportInput(text),
  };
});

beforeEach(async () => {
  const actual = await vi.importActual<typeof import("@/services/tauri")>("@/services/tauri");
  importNodesAsProfile.mockReset();
  inspectImportInput.mockReset();
  inspectImportInput.mockImplementation((text: string) => actual.inspectImportInput(text));
});

function pasteInto(target: Element, text: string): boolean {
  const event = new Event("paste", { bubbles: true, cancelable: true });
  Object.defineProperty(event, "clipboardData", { value: { getData: () => text } });
  fireEvent(target, event);
  return event.defaultPrevented;
}

describe("AddProfileModal deep link and fetch options", () => {
  it("prefills deep link preview without auto-importing and merges User-Agent into headers", async () => {
    const addSpy = vi.fn().mockResolvedValue({ ok: true });
    useAppStore.setState({ addProfile: addSpy });

    render(
      <AddProfileModal
        open
        initialDeepLink={{
          url: "https://example.com/sub?token=secret-token",
          name: "Deep Link Profile",
          sourceLabel: "https://example.com",
        }}
        onClose={vi.fn()}
      />
    );

    expect(screen.getByText("clash:// 深链接")).toBeTruthy();
    expect(screen.getByText("https://example.com")).toBeTruthy();
    expect(addSpy).not.toHaveBeenCalled();

    fireEvent.change(screen.getByLabelText("User-Agent（选填）"), {
      target: { value: "CustomAgent/1.0" },
    });
    fireEvent.click(screen.getByRole("button", { name: "拉取并导入" }));

    await waitFor(() => {
      expect(addSpy).toHaveBeenCalledWith(
        "Deep Link Profile",
        "https://example.com/sub?token=secret-token",
        undefined,
        { "User-Agent": "CustomAgent/1.0" },
        "auto"
      );
    });
  });

  it("cancels pasted Clash YAML synchronously and prefills the local editor", async () => {
    useAppStore.setState({ addProfile: vi.fn().mockResolvedValue({ ok: true }) });
    render(<AddProfileModal open onClose={vi.fn()} />);

    const urlInput = screen.getByLabelText(/订阅链接/) as HTMLInputElement;
    const yaml = "proxies: []\nrules:\n  - MATCH,DIRECT\n";
    expect(pasteInto(urlInput, yaml)).toBe(true);
    expect(urlInput.value).toBe("");
    await waitFor(() => {
      expect((screen.getByLabelText("YAML 内容") as HTMLTextAreaElement).value).toBe(yaml.trim());
    });
  });

  it("recognizes pasted Base64 node lists without polluting the form", async () => {
    useAppStore.setState({ addProfile: vi.fn().mockResolvedValue({ ok: true }) });
    render(<AddProfileModal open onClose={vi.fn()} />);

    const urlInput = screen.getByLabelText(/订阅链接/) as HTMLInputElement;
    const encoded = btoa("ss://YWJj@1.2.3.4:443#HK\nvless://uuid@5.6.7.8:443#US");
    expect(pasteInto(urlInput, encoded)).toBe(true);
    expect(urlInput.value).toBe("");
    await waitFor(() => {
      expect(screen.getByText("节点列表")).toBeTruthy();
    });
  });

  it("imports a pasted node list through the opaque token and never echoes credentials", async () => {
    const reloadProfiles = vi.fn().mockResolvedValue(undefined);
    importNodesAsProfile.mockReset();
    importNodesAsProfile.mockResolvedValue({ id: "node-profile", name: "My Nodes" });
    inspectImportInput.mockReset();
    inspectImportInput.mockResolvedValue({
      kind: "nodeList",
      importToken: "tok-node-1",
      nodeCount: 2,
      groupCount: 1,
      ruleCount: 1,
      protocolCounts: { ss: 1, vless: 1 },
    });
    useAppStore.setState({ reloadProfiles });
    Object.defineProperty(window, "__TAURI_INTERNALS__", {
      value: {},
      configurable: true,
    });
    const onClose = vi.fn();
    try {
      render(<AddProfileModal open onClose={onClose} />);

      const urlInput = screen.getByLabelText(/订阅链接/) as HTMLInputElement;
      const encoded = btoa("ss://YWJj@1.2.3.4:443#HK\nvless://uuid@5.6.7.8:443#US");
      expect(pasteInto(urlInput, encoded)).toBe(true);
      await waitFor(() => expect(screen.getByText("节点列表")).toBeTruthy());

      expect(screen.queryByLabelText("YAML 内容")).toBeNull();
      expect(screen.queryByLabelText(/订阅链接/)).toBeNull();
      fireEvent.change(screen.getByLabelText("配置名称"), { target: { value: "My Nodes" } });
      fireEvent.click(screen.getByRole("button", { name: "导入节点" }));

      await waitFor(() =>
        expect(importNodesAsProfile).toHaveBeenCalledWith("My Nodes", undefined, "tok-node-1")
      );
      expect(reloadProfiles).toHaveBeenCalled();
      expect(onClose).toHaveBeenCalled();
    } finally {
      delete (window as Window & { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
    }
  });

  it("falls back to the store addProfile path for node lists in plain browser mode", async () => {
    const addSpy = vi.fn().mockResolvedValue({ ok: true });
    const reloadProfiles = vi.fn().mockResolvedValue(undefined);
    importNodesAsProfile.mockReset();
    useAppStore.setState({ addProfile: addSpy, reloadProfiles });
    const onClose = vi.fn();
    render(<AddProfileModal open onClose={onClose} />);

    const urlInput = screen.getByLabelText(/订阅链接/) as HTMLInputElement;
    const encoded = btoa("ss://YWJj@1.2.3.4:443#HK\nvless://uuid@5.6.7.8:443#US");
    expect(pasteInto(urlInput, encoded)).toBe(true);
    await waitFor(() => expect(screen.getByText("节点列表")).toBeTruthy());

    fireEvent.change(screen.getByLabelText("配置名称"), { target: { value: "Browser Nodes" } });
    fireEvent.click(screen.getByRole("button", { name: "导入节点" }));

    await waitFor(() => expect(addSpy).toHaveBeenCalledWith("Browser Nodes", undefined, encoded));
    expect(importNodesAsProfile).not.toHaveBeenCalled();
    expect(reloadProfiles).toHaveBeenCalled();
    expect(onClose).toHaveBeenCalled();
  });

  it("prefills a Clash YAML file preview passed from the drag-drop pipeline", async () => {
    useAppStore.setState({ addProfile: vi.fn().mockResolvedValue({ ok: true }) });
    const yaml = "proxies: []\nrules:\n  - MATCH,DIRECT\n";
    render(
      <AddProfileModal
        open
        initialImportPreview={{
          kind: "clashYaml",
          sourceLabel: "my-config.yaml",
          suggestedName: "my-config",
          yamlContent: yaml,
          nodeCount: 0,
          groupCount: 0,
          ruleCount: 1,
          protocolCounts: {},
        }}
        onClose={vi.fn()}
      />
    );

    expect((screen.getByLabelText("YAML 内容") as HTMLTextAreaElement).value).toBe(yaml);
    expect((screen.getByLabelText("配置名称") as HTMLInputElement).value).toBe("my-config");
    expect(screen.getByText("my-config.yaml")).toBeTruthy();
  });

  it("preserves partial paste inside the local YAML editor instead of overwriting it", async () => {
    render(<AddProfileModal open onClose={vi.fn()} />);

    fireEvent.click(screen.getByRole("radio", { name: "本地文件 / YAML" }));
    const textarea = screen.getByLabelText("YAML 内容") as HTMLTextAreaElement;
    textarea.setSelectionRange(0, 0);
    const snippet = "rules:\n  - DOMAIN,example.com,DIRECT\n";
    expect(pasteInto(textarea, snippet)).toBe(false);
  });

  it("names each fetch-mode radio after its visible option label", () => {
    render(<AddProfileModal open onClose={vi.fn()} />);

    expect(
      screen.getByRole("radio", { name: "自动（代理优先）" }).getAttribute("aria-checked")
    ).toBe("true");
    expect(screen.getByRole("radio", { name: "仅代理" })).toBeTruthy();
    expect(screen.getByRole("radio", { name: "仅直连" })).toBeTruthy();
  });
});
