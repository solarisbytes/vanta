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
    passphraseChangedAt: 0,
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

describe("BackupTab encryption interactions", () => {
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
    const dialog = screen.getByRole("dialog");
    expect(dialog).toBeTruthy();
    expect(within(dialog).getByText(/钥匙串中的口令会保留/)).toBeTruthy();
    expect(persistGlobal).not.toHaveBeenCalled();
    expect(toggle.getAttribute("aria-checked")).toBe("true");

    await user.click(within(dialog).getByRole("button", { name: "取消" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(persistGlobal).not.toHaveBeenCalled();
    expect(toggle.getAttribute("aria-checked")).toBe("true");

    await user.click(toggle);
    await user.click(within(screen.getByRole("dialog")).getByRole("button", { name: "确认" }));
    await waitFor(() => expect(persistGlobal).toHaveBeenCalledWith({ encryptionEnabled: false }));
  });

  it("enables encryption directly when a passphrase is already saved", async () => {
    const user = userEvent.setup();
    const { config, persistGlobal } = makeConfig({ encryptionEnabled: false });
    render(<BackupTab config={config} />);

    await user.click(screen.getByRole("switch", { name: "端到端加密（E2EE）" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(persistGlobal).toHaveBeenCalledWith({ encryptionEnabled: true });
  });

  it("prompts for a passphrase and confirmation when enabling for the first time", async () => {
    const user = userEvent.setup();
    const { config, persistGlobal } = makeConfig({
      encryptionEnabled: false,
      hasEncryptionPassphrase: false,
    });
    render(<BackupTab config={config} />);

    const toggle = screen.getByRole("switch", { name: "端到端加密（E2EE）" });
    await user.click(toggle);
    const dialog = screen.getByRole("dialog");
    expect(within(dialog).getByText("开启端到端加密")).toBeTruthy();
    expect(toggle.getAttribute("aria-checked")).toBe("false");
    expect(persistGlobal).not.toHaveBeenCalled();

    await user.type(within(dialog).getByLabelText("加密口令"), "correct-horse");
    await user.type(within(dialog).getByLabelText("确认口令"), "different-pass");
    await user.click(within(dialog).getByRole("button", { name: "保存口令并启用" }));
    expect(within(dialog).getByRole("alert").textContent).toContain("两次输入的口令不一致");
    expect(persistGlobal).not.toHaveBeenCalled();

    await user.click(within(dialog).getByRole("button", { name: "取消" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(persistGlobal).not.toHaveBeenCalled();

    await user.click(toggle);
    const reopened = screen.getByRole("dialog");
    await user.type(within(reopened).getByLabelText("加密口令"), "correct-horse");
    await user.type(within(reopened).getByLabelText("确认口令"), "correct-horse");
    await user.click(within(reopened).getByRole("button", { name: "保存口令并启用" }));
    await waitFor(() =>
      expect(persistGlobal).toHaveBeenCalledWith({
        encryptionPassphrase: "correct-horse",
        encryptionEnabled: true,
      })
    );
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("keeps the setup dialog open when saving fails", async () => {
    const user = userEvent.setup();
    const { config, persistGlobal } = makeConfig({
      encryptionEnabled: false,
      hasEncryptionPassphrase: false,
    });
    persistGlobal.mockResolvedValueOnce(false);
    render(<BackupTab config={config} />);

    await user.click(screen.getByRole("switch", { name: "端到端加密（E2EE）" }));
    const dialog = screen.getByRole("dialog");
    await user.type(within(dialog).getByLabelText("加密口令"), "correct-horse");
    await user.type(within(dialog).getByLabelText("确认口令"), "correct-horse");
    await user.click(within(dialog).getByRole("button", { name: "保存口令并启用" }));

    await waitFor(() => expect(persistGlobal).toHaveBeenCalled());
    expect(screen.getByRole("dialog")).toBeTruthy();
  });

  it("requires acknowledgement before changing the passphrase", async () => {
    const user = userEvent.setup();
    const { config, persistGlobal } = makeConfig();
    render(<BackupTab config={config} />);

    await user.click(screen.getByRole("button", { name: "修改口令" }));
    const dialog = screen.getByRole("dialog");
    expect(within(dialog).getByText("修改加密口令")).toBeTruthy();
    expect(within(dialog).getByText(/已上传的旧加密快照仍需旧口令/)).toBeTruthy();

    await user.type(within(dialog).getByLabelText("加密口令"), "new-passphrase");
    await user.type(within(dialog).getByLabelText("确认口令"), "new-passphrase");
    const submit = within(dialog).getByRole("button", { name: "保存新口令" });
    expect((submit as HTMLButtonElement).disabled).toBe(true);

    await user.click(within(dialog).getByRole("checkbox"));
    expect((submit as HTMLButtonElement).disabled).toBe(false);
    await user.click(submit);

    await waitFor(() =>
      expect(persistGlobal).toHaveBeenCalledWith({ encryptionPassphrase: "new-passphrase" })
    );
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("warns when remote backups would be stored without encryption", () => {
    const { config } = makeConfig({ encryptionEnabled: false, hasEncryptionPassphrase: false });
    render(<BackupTab config={config} />);
    expect(screen.getByText(/远端备份会以明文包含/)).toBeTruthy();
  });
});
