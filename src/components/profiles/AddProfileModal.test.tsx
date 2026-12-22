import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ImportPreview } from "@/types/vanta";
import { useAppStore } from "@/stores/useAppStore";
import { AddProfileModal } from "./AddProfileModal";

const { importNodesAsProfile, importProfileLocal, importProfileUrl, inspectImportInput } =
  vi.hoisted(() => ({
    importNodesAsProfile: vi.fn(),
    importProfileLocal: vi.fn(),
    importProfileUrl: vi.fn(),
    inspectImportInput: vi.fn(),
  }));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return {
    ...actual,
    importNodesAsProfile,
    importProfileLocal,
    importProfileUrl,
    inspectImportInput: (text: string) => inspectImportInput(text),
  };
});

beforeEach(async () => {
  const actual = await vi.importActual<typeof import("@/services/tauri")>("@/services/tauri");
  importNodesAsProfile.mockReset();
  importProfileLocal.mockReset();
  importProfileUrl.mockReset();
  inspectImportInput.mockReset();
  inspectImportInput.mockImplementation((text: string) => actual.inspectImportInput(text));
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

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

  it("ignores an older paste inspection that resolves after a newer one", async () => {
    const first = deferred<ImportPreview>();
    const second = deferred<ImportPreview>();
    inspectImportInput.mockReset();
    inspectImportInput.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
    render(<AddProfileModal open onClose={vi.fn()} />);

    const urlInput = screen.getByLabelText(/订阅链接/) as HTMLInputElement;
    const yamlOne = "proxies: []\nrules:\n  - MATCH,DIRECT\n";
    const yamlTwo = "proxies: []\nrules:\n  - DOMAIN,second.example,DIRECT\n";
    expect(pasteInto(urlInput, yamlOne)).toBe(true);
    expect(pasteInto(urlInput, yamlTwo)).toBe(true);

    second.resolve({
      kind: "clashYaml",
      yamlContent: yamlTwo.trim(),
      nodeCount: 0,
      groupCount: 0,
      ruleCount: 1,
      protocolCounts: {},
    });
    await waitFor(() =>
      expect((screen.getByLabelText("YAML 内容") as HTMLTextAreaElement).value).toBe(yamlTwo.trim())
    );

    await act(async () => {
      first.resolve({
        kind: "clashYaml",
        yamlContent: yamlOne.trim(),
        nodeCount: 0,
        groupCount: 0,
        ruleCount: 1,
        protocolCounts: {},
      });
      await Promise.resolve();
    });
    expect((screen.getByLabelText("YAML 内容") as HTMLTextAreaElement).value).toBe(yamlTwo.trim());
  });

  it("invalidates an in-flight inspection and clears the preview on a source tab switch", async () => {
    const pending = deferred<ImportPreview>();
    inspectImportInput.mockReset();
    inspectImportInput.mockReturnValueOnce(pending.promise);
    render(<AddProfileModal open onClose={vi.fn()} />);

    const urlInput = screen.getByLabelText(/订阅链接/) as HTMLInputElement;
    expect(pasteInto(urlInput, "proxies: []\nrules:\n  - MATCH,DIRECT\n")).toBe(true);
    fireEvent.click(screen.getByRole("radio", { name: "本地文件 / YAML" }));

    await act(async () => {
      pending.resolve({
        kind: "clashYaml",
        yamlContent: "proxies: []\nrules:\n  - DOMAIN,stale.example,DIRECT\n",
        nodeCount: 0,
        groupCount: 0,
        ruleCount: 1,
        protocolCounts: {},
      });
      await Promise.resolve();
    });

    expect((screen.getByLabelText("YAML 内容") as HTMLTextAreaElement).value).not.toContain(
      "stale.example"
    );
    expect(screen.queryByText("Clash YAML")).toBeNull();
  });

  it("submits a token-validated local YAML preview without showing raw content", async () => {
    Object.defineProperty(window, "__TAURI_INTERNALS__", { value: {}, configurable: true });
    const reloadProfiles = vi.fn().mockResolvedValue(undefined);
    const onClose = vi.fn();
    importProfileLocal.mockResolvedValue({ id: "tok-profile", name: "TokYaml" });
    inspectImportInput.mockReset();
    inspectImportInput.mockResolvedValue({
      kind: "clashYaml",
      importToken: "tok-yaml",
      suggestedName: "TokYaml",
      nodeCount: 3,
      groupCount: 1,
      ruleCount: 2,
      protocolCounts: { ss: 2, vless: 1 },
    });
    useAppStore.setState({ reloadProfiles });
    try {
      render(<AddProfileModal open onClose={onClose} />);

      const urlInput = screen.getByLabelText(/订阅链接/) as HTMLInputElement;
      expect(pasteInto(urlInput, "proxies: []\nrules:\n  - MATCH,DIRECT\n")).toBe(true);
      await waitFor(() => expect(screen.getByText("Clash YAML")).toBeTruthy());

      expect((screen.getByLabelText("YAML 内容") as HTMLTextAreaElement).value).toBe("");
      expect((screen.getByLabelText("配置名称") as HTMLInputElement).value).toBe("TokYaml");
      const submit = screen.getByRole("button", { name: "校验并创建" }) as HTMLButtonElement;
      expect(submit.disabled).toBe(false);

      fireEvent.click(submit);
      await waitFor(() =>
        expect(importProfileLocal).toHaveBeenCalledWith("TokYaml", "", "tok-yaml")
      );
      expect(reloadProfiles).toHaveBeenCalled();
      expect(onClose).toHaveBeenCalled();
    } finally {
      delete (window as Window & { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
    }
  });

  it("submits a token-validated remote preview without exposing the raw URL", async () => {
    Object.defineProperty(window, "__TAURI_INTERNALS__", { value: {}, configurable: true });
    const reloadProfiles = vi.fn().mockResolvedValue(undefined);
    const onClose = vi.fn();
    importProfileUrl.mockResolvedValue({ id: "tok-remote-profile", name: "RemoteTok" });
    inspectImportInput.mockReset();
    inspectImportInput.mockResolvedValue({
      kind: "remoteUrl",
      importToken: "tok-remote",
      sourceLabel: "https://example.com",
      suggestedName: "RemoteTok",
      nodeCount: 0,
      groupCount: 0,
      ruleCount: 0,
      protocolCounts: {},
    });
    useAppStore.setState({ reloadProfiles });
    try {
      render(<AddProfileModal open onClose={onClose} />);

      const urlInput = screen.getByLabelText(/订阅链接/) as HTMLInputElement;
      expect(pasteInto(urlInput, "https://example.com/sub?token=super-secret")).toBe(true);
      await waitFor(() => expect(screen.getByText("远程链接")).toBeTruthy());

      expect((screen.getByLabelText(/订阅链接/) as HTMLInputElement).value).toBe("");
      expect(screen.queryByDisplayValue(/super-secret/)).toBeNull();
      const submit = screen.getByRole("button", { name: "拉取并导入" }) as HTMLButtonElement;
      expect(submit.disabled).toBe(false);

      fireEvent.click(submit);
      await waitFor(() =>
        expect(importProfileUrl).toHaveBeenCalledWith("", "RemoteTok", {}, "auto", "tok-remote")
      );
      expect(reloadProfiles).toHaveBeenCalled();
      expect(onClose).toHaveBeenCalled();
    } finally {
      delete (window as Window & { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
    }
  });

  it("clears the token and falls back to manual YAML after editing a token preview", async () => {
    Object.defineProperty(window, "__TAURI_INTERNALS__", { value: {}, configurable: true });
    const addSpy = vi.fn().mockResolvedValue({ ok: true });
    inspectImportInput.mockReset();
    inspectImportInput.mockResolvedValue({
      kind: "clashYaml",
      importToken: "tok-yaml",
      suggestedName: "TokYaml",
      nodeCount: 1,
      groupCount: 0,
      ruleCount: 1,
      protocolCounts: { ss: 1 },
    });
    useAppStore.setState({ addProfile: addSpy });
    try {
      render(<AddProfileModal open onClose={vi.fn()} />);

      const urlInput = screen.getByLabelText(/订阅链接/) as HTMLInputElement;
      expect(pasteInto(urlInput, "proxies: []\nrules:\n  - MATCH,DIRECT\n")).toBe(true);
      await waitFor(() => expect(screen.getByText("Clash YAML")).toBeTruthy());

      const edited = "proxies: []\nrules:\n  - MATCH,DIRECT\n";
      fireEvent.change(screen.getByLabelText("YAML 内容"), { target: { value: edited } });
      expect(screen.queryByText("Clash YAML")).toBeNull();

      fireEvent.click(screen.getByRole("button", { name: "校验并创建" }));
      await waitFor(() => expect(addSpy).toHaveBeenCalledWith("TokYaml", undefined, edited));
      expect(importProfileLocal).not.toHaveBeenCalled();
    } finally {
      delete (window as Window & { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
    }
  });

  it("rejects a pasted payload over the frontend size cap before inspecting it", () => {
    render(<AddProfileModal open onClose={vi.fn()} />);

    const urlInput = screen.getByLabelText(/订阅链接/) as HTMLInputElement;
    const huge = `ss://${"a".repeat(1024 * 1024)}`;
    expect(pasteInto(urlInput, huge)).toBe(true);
    expect(inspectImportInput).not.toHaveBeenCalled();
  });
});
