import { act, renderHook } from "@testing-library/react";
import type { TFunction } from "i18next";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import type { RestorePreview } from "@/types/vanta";
import { useBackupRestore } from "./useBackupRestore";

const mocks = vi.hoisted(() => ({
  previewBackupRestore: vi.fn(),
  restoreBackupSnapshot: vi.fn(),
  listBackupSnapshots: vi.fn(),
  getBackupConfig: vi.fn(),
  getOverrides: vi.fn(),
  pushToast: vi.fn(),
  hydrateFromBackend: vi.fn(),
  reloadProfiles: vi.fn(),
  hydrateOverrides: vi.fn(),
  loadPolicyWorkspace: vi.fn(),
  syncMihomoData: vi.fn(),
}));

vi.mock("@/services/tauri", () => ({
  previewBackupRestore: mocks.previewBackupRestore,
  restoreBackupSnapshot: mocks.restoreBackupSnapshot,
  listBackupSnapshots: mocks.listBackupSnapshots,
  getBackupConfig: mocks.getBackupConfig,
  getOverrides: mocks.getOverrides,
}));

vi.mock("@/stores/useAppStore", () => ({
  useAppStore: (selector: (state: typeof mocks) => unknown) => selector(mocks),
}));

const t = i18n.t.bind(i18n) as unknown as TFunction;

function makePreview(overrides: Partial<RestorePreview> = {}): RestorePreview {
  return {
    fileName: "snap.json",
    deviceId: "device",
    createdAt: 1,
    appVersion: "1.0.0",
    overwriteExisting: true,
    profiles: [{ id: "p1", name: "Profile", type: "local", action: "add" }],
    diagnostics: [],
    ...overrides,
  };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

beforeEach(() => {
  for (const fn of Object.values(mocks)) fn.mockReset();
  mocks.getBackupConfig.mockResolvedValue(undefined);
  mocks.getOverrides.mockResolvedValue(undefined);
  mocks.hydrateFromBackend.mockResolvedValue(undefined);
  mocks.reloadProfiles.mockResolvedValue(undefined);
  mocks.loadPolicyWorkspace.mockResolvedValue(undefined);
  mocks.syncMihomoData.mockResolvedValue(undefined);
  mocks.hydrateOverrides.mockReturnValue(undefined);
});

describe("useBackupRestore preview validity", () => {
  it("invalidates the preview and closes confirmation when the passphrase changes", async () => {
    mocks.previewBackupRestore.mockResolvedValue(makePreview());
    const { result } = renderHook(() => useBackupRestore(vi.fn(), "c1", t));

    act(() => result.current.selectFile("snap.json"));
    await act(async () => {
      await result.current.handlePreview();
    });
    expect(result.current.preview).not.toBeNull();

    act(() => result.current.setConfirmRestoreOpen(true));
    expect(result.current.confirmRestoreOpen).toBe(true);

    act(() => result.current.setPassphrase("new-passphrase"));
    expect(result.current.preview).toBeNull();
    expect(result.current.confirmRestoreOpen).toBe(false);

    // The next preview must be produced with the new passphrase.
    await act(async () => {
      await result.current.handlePreview();
    });
    expect(mocks.previewBackupRestore).toHaveBeenLastCalledWith(
      "c1",
      "snap.json",
      true,
      "new-passphrase"
    );
  });

  it("clears the old preview while loading and refuses to restore without a fresh preview", async () => {
    const pendingPreview = deferred<RestorePreview>();
    mocks.previewBackupRestore.mockReturnValueOnce(pendingPreview.promise);
    const { result } = renderHook(() => useBackupRestore(vi.fn(), "c1", t));

    act(() => result.current.selectFile("snap.json"));
    let previewPromise!: Promise<void>;
    act(() => {
      previewPromise = result.current.handlePreview();
    });
    expect(result.current.preview).toBeNull();
    expect(result.current.previewLoading).toBe(true);

    await act(async () => {
      await result.current.handleRestore();
    });
    expect(mocks.restoreBackupSnapshot).not.toHaveBeenCalled();

    await act(async () => {
      pendingPreview.resolve(makePreview());
      await previewPromise;
    });
    expect(result.current.preview).not.toBeNull();

    act(() => result.current.setPassphrase("other"));
    expect(result.current.preview).toBeNull();
    await act(async () => {
      await result.current.handleRestore();
    });
    expect(mocks.restoreBackupSnapshot).not.toHaveBeenCalled();
  });

  it("restores only after a valid preview and drops the preview afterwards", async () => {
    mocks.previewBackupRestore.mockResolvedValue(makePreview());
    mocks.restoreBackupSnapshot.mockResolvedValue({
      applied: 1,
      skipped: 0,
      reloaded: true,
      validatedWithMihomo: true,
    });
    const { result } = renderHook(() => useBackupRestore(vi.fn(), "c1", t));

    act(() => result.current.selectFile("snap.json"));
    await act(async () => {
      await result.current.handlePreview();
    });
    act(() => result.current.setConfirmRestoreOpen(true));

    await act(async () => {
      await result.current.handleRestore();
    });
    expect(mocks.restoreBackupSnapshot).toHaveBeenCalledWith("c1", "snap.json", true, undefined);
    expect(mocks.hydrateFromBackend).toHaveBeenCalledTimes(1);
    expect(result.current.preview).toBeNull();
    expect(result.current.confirmRestoreOpen).toBe(false);
  });
});
