import { act, renderHook, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { BackupConfig } from "@/types/vanta";
import { useBackupConfigSnapshot } from "./backupConfigStore";

const mocks = vi.hoisted(() => ({
  getBackupConfig: vi.fn(),
  listenBackupStatus: vi.fn(),
}));

vi.mock("@/services/tauri", () => ({
  getBackupConfig: mocks.getBackupConfig,
  listenBackupStatus: mocks.listenBackupStatus,
  isTauriRuntime: () => true,
}));
vi.mock("@/lib/toast", () => ({ showErrorToast: vi.fn() }));
vi.mock("@/stores/useAppStore", () => ({
  useAppStore: { getState: () => ({ pushToast: vi.fn() }) },
}));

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
  const promise = new Promise<T>((res) => {
    resolve = res;
  });
  return { promise, resolve };
}

describe("backupConfigStore", () => {
  it("does not let the initial read overwrite a newer pushed snapshot", async () => {
    const initial = deferred<BackupConfig>();
    let push: ((next: BackupConfig) => void) | null = null;
    mocks.getBackupConfig.mockReturnValueOnce(initial.promise);
    mocks.listenBackupStatus.mockImplementation((callback: (next: BackupConfig) => void) => {
      push = callback;
      return Promise.resolve(() => {});
    });

    const { result, unmount } = renderHook(() => useBackupConfigSnapshot());
    expect(result.current).toBeNull();
    await waitFor(() => expect(push).not.toBeNull());

    act(() => push?.(makeConfig({ autoBackup: true })));
    expect(result.current?.autoBackup).toBe(true);

    await act(async () => {
      initial.resolve(makeConfig({ autoBackup: false }));
      await Promise.resolve();
    });
    expect(result.current?.autoBackup).toBe(true);
    unmount();
  });
});
