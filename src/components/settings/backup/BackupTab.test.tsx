import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { BackupConfig } from "@/types/vanta";
import { BackupTab } from "./BackupTab";
import type { BackupConfigController } from "./useBackupConfig";

function makeConfig(overrides: Partial<BackupConfig> = {}) {
  const persistGlobal = vi.fn().mockResolvedValue(true);
  const view: BackupConfig = {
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
    encryptionEnabled: true,
    allowPlaintextRestore: false,
    hasEncryptionPassphrase: true,
    ...overrides,
  };
  const config = {
    config: view,
    hydrated: true,
    busyAction: null,
    actionError: null,
    anyChannelReady: false,
    handleBackupNow: vi.fn(),
    persistGlobal,
  } as unknown as BackupConfigController;
  return { config, persistGlobal };
}

describe("BackupTab encryption confirmations", () => {
  it("confirms before clearing the passphrase and disabling encryption", async () => {
    const user = userEvent.setup();
    const { config, persistGlobal } = makeConfig();
    render(<BackupTab config={config} />);

    await user.click(screen.getByRole("button", { name: "清除口令并关闭" }));
    const dialog = screen.getByRole("dialog");
    expect(within(dialog).getByText("若遗忘加密口令，已上传的加密快照将无法恢复。")).toBeTruthy();
    expect(persistGlobal).not.toHaveBeenCalled();

    await user.click(within(dialog).getByRole("button", { name: "取消" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(persistGlobal).not.toHaveBeenCalled();

    await user.click(screen.getByRole("button", { name: "清除口令并关闭" }));
    await user.click(
      within(screen.getByRole("dialog")).getByRole("button", { name: "清除口令并关闭" })
    );
    await waitFor(() =>
      expect(persistGlobal).toHaveBeenCalledWith({
        encryptionEnabled: false,
        clearEncryptionPassphrase: true,
      })
    );
  });

  it("confirms before turning encryption off through the switch", async () => {
    const user = userEvent.setup();
    const { config, persistGlobal } = makeConfig();
    render(<BackupTab config={config} />);

    const toggle = screen.getByRole("switch", { name: "端到端加密（E2EE）" });
    expect(toggle.getAttribute("aria-checked")).toBe("true");

    await user.click(toggle);
    expect(screen.getByRole("dialog")).toBeTruthy();
    expect(persistGlobal).not.toHaveBeenCalled();
    expect(toggle.getAttribute("aria-checked")).toBe("true");

    await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: "取消" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(persistGlobal).not.toHaveBeenCalled();
    expect(toggle.getAttribute("aria-checked")).toBe("true");

    await user.click(toggle);
    await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: "确认" }));
    await waitFor(() => expect(persistGlobal).toHaveBeenCalledWith({ encryptionEnabled: false }));
  });

  it("enables encryption without a confirmation dialog", async () => {
    const user = userEvent.setup();
    const { config, persistGlobal } = makeConfig({ encryptionEnabled: false });
    render(<BackupTab config={config} />);

    await user.click(screen.getByRole("switch", { name: "端到端加密（E2EE）" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(persistGlobal).toHaveBeenCalledWith({ encryptionEnabled: true });
  });

  it("warns when remote backups would be stored without encryption", () => {
    const { config } = makeConfig({ encryptionEnabled: false, hasEncryptionPassphrase: false });
    render(<BackupTab config={config} />);
    expect(screen.getByText(/远端备份会以明文包含/)).toBeTruthy();
  });

  it("warns while an existing passphrase is being changed", async () => {
    const user = userEvent.setup();
    const { config } = makeConfig();
    render(<BackupTab config={config} />);

    expect(screen.queryByRole("status")).toBeNull();
    await user.type(screen.getByLabelText("加密口令"), "new-passphrase");
    expect(screen.getByRole("status").textContent).toContain("若遗忘加密口令");
  });
});
