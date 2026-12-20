import { afterEach, describe, expect, it, vi } from "vitest";

const tauriState = vi.hoisted(() => ({ runtime: false }));

const windowState = vi.hoisted(() => ({
  visible: true,
  minimized: false,
}));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return { ...actual, isTauriRuntime: () => tauriState.runtime };
});

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    isVisible: () => Promise.resolve(windowState.visible),
    isMinimized: () => Promise.resolve(windowState.minimized),
  }),
}));

import { isMainWindowActive } from "./windowActivity";

const originalHidden = Object.getOwnPropertyDescriptor(document, "hidden");

afterEach(() => {
  tauriState.runtime = false;
  windowState.visible = true;
  windowState.minimized = false;
  if (originalHidden) Object.defineProperty(document, "hidden", originalHidden);
});

function setDocumentHidden(hidden: boolean) {
  Object.defineProperty(document, "hidden", { configurable: true, value: hidden });
}

describe("isMainWindowActive", () => {
  it("reports false while the webview document is hidden", async () => {
    setDocumentHidden(true);
    tauriState.runtime = true;
    await expect(isMainWindowActive()).resolves.toBe(false);
  });

  it("uses the native window state in Tauri", async () => {
    setDocumentHidden(false);
    tauriState.runtime = true;
    await expect(isMainWindowActive()).resolves.toBe(true);

    windowState.visible = false;
    await expect(isMainWindowActive()).resolves.toBe(false);

    windowState.visible = true;
    windowState.minimized = true;
    await expect(isMainWindowActive()).resolves.toBe(false);
  });

  it("treats plain browser previews as active when visible", async () => {
    setDocumentHidden(false);
    tauriState.runtime = false;
    await expect(isMainWindowActive()).resolves.toBe(true);
  });
});
