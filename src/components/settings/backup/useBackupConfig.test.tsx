import { act, renderHook, waitFor } from "@testing-library/react";
import type { TFunction } from "i18next";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import type { BackupConfig } from "@/types/vanta";
import { setBackupConfigSnapshot } from "./backupConfigStore";
import { useBackupConfig } from "./useBackupConfig";

const mocks = vi.hoisted(() => ({
  getBackupConfig: vi.fn(),
  saveBackupConfig: vi.fn(),
  backupNow: vi.fn(),
  testBackupConnection: vi.fn(),
  isTauriRuntime: vi.fn(() => false),
  listenBackupStatus: vi.fn(() => Promise.resolve(() => {})),
  pushToast: vi.fn(),
}));

vi.mock("@/services/tauri", () => ({
  getBackupConfig: mocks.getBackupConfig,
  saveBackupConfig: mocks.saveBackupConfig,
  backupNow: mocks.backupNow,
  testBackupConnection: mocks.testBackupConnection,
  isTauriRuntime: mocks.isTauriRuntime,
  listenBackupStatus: mocks.listenBackupStatus,
}));

vi.mock("@/stores/useAppStore", () => ({
  useAppStore: (selector: (state: { pushToast: typeof mocks.pushToast }) => unknown) =>
    selector({ pushToast: mocks.pushToast }),
}));

const t = i18n.t.bind(i18n) as unknown as TFunction;

function makeConfig(overrides: Partial<BackupConfig> = {}): BackupConfig {
  return {
    channels: [],
    autoBackup: false,
    intervalHours: 24,
    keepSnapshots: 3,
    deviceId: "device",
    lastBackupAt: 0,
    lastError: null,
    lastRestoreAt: 0,
    lastRestoreSnapshotAt: 0,
    lastRestoreChannelId: "",
    platformHints: { icloudDriveAvailable: false, icloudDrivePath: null },
    gdriveBuiltinClient: true,
    encryptionEnabled: false,
    allowPlaintextRestore: false,
    hasEncryptionPassphrase: false,
    passphraseChangedAt: 0,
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
  mocks.isTauriRuntime.mockReturnValue(false);
  mocks.listenBackupStatus.mockImplementation(() => Promise.resolve(() => {}));
  mocks.getBackupConfig.mockResolvedValue(undefined);
  setBackupConfigSnapshot(makeConfig());
});

describe("useBackupConfig request ordering", () => {
  it("serializes writes so a slow older response cannot overwrite a newer view", async () => {
    const first = deferred<BackupConfig>();
    const second = deferred<BackupConfig>();
    mocks.saveBackupConfig.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
    const { result } = renderHook(() => useBackupConfig(t));

    let firstResult!: Promise<boolean>;
    let secondResult!: Promise<boolean>;
    act(() => {
      firstResult = result.current.persistGlobal({ autoBackup: true });
      secondResult = result.current.persistGlobal({ autoBackup: false });
    });
    // Writes are queued through a promise chain, so the first request starts
    // on the next microtask.
    await waitFor(() => expect(mocks.saveBackupConfig).toHaveBeenCalledTimes(1));
    expect(mocks.saveBackupConfig).toHaveBeenNthCalledWith(1, { autoBackup: true });

    await act(async () => {
      first.resolve(makeConfig({ autoBackup: true }));
      await firstResult;
    });
    expect(result.current.autoBackup).toBe(true);
    expect(mocks.saveBackupConfig).toHaveBeenCalledTimes(2);
    expect(mocks.saveBackupConfig).toHaveBeenNthCalledWith(2, { autoBackup: false });

    await act(async () => {
      second.resolve(makeConfig({ autoBackup: false }));
      await secondResult;
    });
    expect(result.current.autoBackup).toBe(false);
  });

  it("ignores a config read that resolves after a newer write", async () => {
    const read = deferred<BackupConfig>();
    mocks.getBackupConfig.mockReturnValueOnce(read.promise);
    mocks.saveBackupConfig.mockResolvedValueOnce(makeConfig({ autoBackup: true }));
    const { result } = renderHook(() => useBackupConfig(t));

    let refresh!: Promise<void>;
    act(() => {
      refresh = result.current.refreshConfig();
    });
    expect(mocks.getBackupConfig).toHaveBeenCalledTimes(1);

    await act(async () => {
      await result.current.persistGlobal({ autoBackup: true });
    });
    expect(result.current.autoBackup).toBe(true);

    await act(async () => {
      read.resolve(makeConfig({ autoBackup: false }));
      await refresh;
    });
    expect(result.current.autoBackup).toBe(true);
  });

  it("does not let a failed older field change revert a newer optimistic value", async () => {
    setBackupConfigSnapshot(makeConfig({ intervalHours: 24 }));
    const first = deferred<BackupConfig>();
    const second = deferred<BackupConfig>();
    mocks.saveBackupConfig.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
    const { result } = renderHook(() => useBackupConfig(t));

    act(() => {
      result.current.changeIntervalHours(12);
      result.current.changeIntervalHours(48);
    });
    expect(result.current.intervalHours).toBe(48);

    await act(async () => {
      first.reject(new Error("save failed"));
      await Promise.resolve();
    });
    await waitFor(() => expect(mocks.saveBackupConfig).toHaveBeenCalledTimes(2));
    expect(result.current.intervalHours).toBe(48);

    await act(async () => {
      second.resolve(makeConfig({ intervalHours: 48 }));
      await Promise.resolve();
    });
    await waitFor(() => expect(result.current.intervalHours).toBe(48));
  });

  it("serializes writes across hook instances sharing the snapshot", async () => {
    const first = deferred<BackupConfig>();
    const second = deferred<BackupConfig>();
    mocks.saveBackupConfig.mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
    const firstHook = renderHook(() => useBackupConfig(t));
    const secondHook = renderHook(() => useBackupConfig(t));

    let firstResult!: Promise<boolean>;
    let secondResult!: Promise<boolean>;
    act(() => {
      firstResult = firstHook.result.current.persistGlobal({ autoBackup: true });
      secondResult = secondHook.result.current.persistGlobal({ keepSnapshots: 5 });
    });
    await waitFor(() => expect(mocks.saveBackupConfig).toHaveBeenCalledTimes(1));
    expect(mocks.saveBackupConfig).toHaveBeenNthCalledWith(1, { autoBackup: true });

    await act(async () => {
      first.resolve(makeConfig({ autoBackup: true }));
      await firstResult;
    });
    await waitFor(() => expect(mocks.saveBackupConfig).toHaveBeenCalledTimes(2));
    expect(mocks.saveBackupConfig).toHaveBeenNthCalledWith(2, { keepSnapshots: 5 });

    await act(async () => {
      second.resolve(makeConfig({ autoBackup: true, keepSnapshots: 5 }));
      await secondResult;
    });
    await waitFor(() => {
      expect(firstHook.result.current.autoBackup).toBe(true);
      expect(firstHook.result.current.keepSnapshots).toBe(5);
      expect(secondHook.result.current.keepSnapshots).toBe(5);
    });
  });
});
