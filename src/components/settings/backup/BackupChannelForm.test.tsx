import { createRef } from "react";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import type { BackupChannel } from "@/types/vanta";
import {
  BackupChannelForm,
  type ChannelFormHandle,
  type ChannelFormState,
} from "./BackupChannelForm";
import type { BackupConfigController } from "./useBackupConfig";

const channel: BackupChannel = {
  id: "c1",
  name: "Drive",
  backend: {
    kind: "gdrive",
    folderId: "folder_1",
    accountEmail: "user@example.com",
    clientId: "",
  },
  hasSecret: true,
  lastBackupAt: 0,
  lastError: null,
};

function makeConfig(saveChannel: ReturnType<typeof vi.fn>): BackupConfigController {
  return {
    config: { gdriveBuiltinClient: true },
    busyAction: null,
    saveChannel,
  } as unknown as BackupConfigController;
}

describe("BackupChannelForm Google Drive disconnect", () => {
  it("persists only the cleared credential and saved channel fields", async () => {
    const user = userEvent.setup();
    const saveChannel = vi.fn().mockResolvedValue(channel);
    render(
      <BackupChannelForm
        config={makeConfig(saveChannel)}
        kind="gdrive"
        channel={channel}
        onStateChange={vi.fn()}
        onSaved={vi.fn()}
      />
    );

    const nameInput = screen.getByLabelText("备份渠道名称");
    await user.clear(nameInput);
    await user.type(nameInput, "Renamed");

    await user.click(screen.getByRole("button", { name: "取消授权" }));

    await waitFor(() => expect(saveChannel).toHaveBeenCalledTimes(1));
    expect(saveChannel).toHaveBeenCalledWith({
      id: "c1",
      name: "Drive",
      backend: {
        kind: "gdrive",
        folderId: "folder_1",
        accountEmail: "",
        clientId: "",
      },
      secret: "",
      clearSecret: true,
      isNew: false,
    });
    expect(screen.getByText("尚未连接")).toBeTruthy();
  });

  it("keeps the clear-secret flag after a failed disconnect save so save can retry", async () => {
    const user = userEvent.setup();
    const saveChannel = vi.fn().mockResolvedValueOnce(null);
    const ref = createRef<ChannelFormHandle>();
    const onStateChange = vi.fn();
    render(
      <BackupChannelForm
        ref={ref}
        config={makeConfig(saveChannel)}
        kind="gdrive"
        channel={channel}
        onStateChange={onStateChange}
        onSaved={vi.fn()}
      />
    );

    await user.click(screen.getByRole("button", { name: "取消授权" }));
    await waitFor(() => {
      const last = onStateChange.mock.calls.at(-1)?.[0] as ChannelFormState | undefined;
      expect(last?.canSave).toBe(true);
    });

    saveChannel.mockResolvedValueOnce(channel);
    ref.current?.submit();

    await waitFor(() => expect(saveChannel).toHaveBeenCalledTimes(2));
    expect(saveChannel.mock.calls[1][0]).toMatchObject({
      id: "c1",
      backend: { kind: "gdrive", accountEmail: "" },
      secret: "",
      clearSecret: true,
    });
  });
});
