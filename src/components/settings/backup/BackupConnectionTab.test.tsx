import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { BackupChannel } from "@/types/vanta";
import { BackupConnectionTab } from "./BackupConnectionTab";
import type { BackupConfigController } from "./useBackupConfig";

const channel: BackupChannel = {
  id: "c1",
  name: "坚果云",
  backend: {
    kind: "webdav",
    serverUrl: "https://dav.example.com/dav/",
    username: "user",
    remotePath: "backups",
  },
  hasSecret: true,
  lastBackupAt: 1_700_000_000_000,
  lastError: null,
};

function makeConfig(): BackupConfigController {
  return {
    channels: [channel],
    busyAction: null,
    backingUpChannelId: null,
    backupChannel: vi.fn().mockResolvedValue(undefined),
  } as unknown as BackupConfigController;
}

describe("BackupConnectionTab", () => {
  it("keeps keyboard activation of the backup button separate from row navigation", async () => {
    const user = userEvent.setup();
    const onViewChange = vi.fn();
    const config = makeConfig();
    render(<BackupConnectionTab config={config} onViewChange={onViewChange} />);

    const backupButton = screen.getByRole("button", { name: "备份到 坚果云" });
    backupButton.focus();
    await user.keyboard("{Enter}");
    expect(config.backupChannel).toHaveBeenCalledWith("c1");
    expect(onViewChange).not.toHaveBeenCalled();

    const rowButton = screen.getByRole("button", { name: "坚果云" });
    rowButton.focus();
    await user.keyboard("{Enter}");
    expect(onViewChange).toHaveBeenCalledWith({ mode: "edit", channelId: "c1" });
  });
});
