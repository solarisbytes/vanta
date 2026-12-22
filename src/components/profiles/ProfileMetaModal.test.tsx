import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useAppStore } from "@/stores/useAppStore";
import type { ProfileMeta } from "@/types/vanta";
import { ProfileMetaModal } from "./ProfileMetaModal";

const getProfileEditMetaMock = vi.fn();

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return {
    ...actual,
    isTauriRuntime: () => true,
    getProfileEditMeta: (id: string) => getProfileEditMetaMock(id),
  };
});

const profile: ProfileMeta = {
  id: "prof-remote",
  name: "Remote",
  url: "https://example.com",
  headers: {},
  type: "remote",
  updatedAt: 0,
  usedBytes: 0,
  totalBytes: 0,
  nodeCount: 0,
  ruleCount: 0,
  yamlPreview: "",
};

beforeEach(() => {
  getProfileEditMetaMock.mockReset();
});

describe("ProfileMetaModal load failure", () => {
  it("blocks saving when full remote metadata cannot be loaded", async () => {
    const updateProfileMeta = vi.fn().mockResolvedValue({ ok: true });
    useAppStore.setState({ updateProfileMeta });
    getProfileEditMetaMock.mockRejectedValue(new Error("load boom"));
    const user = userEvent.setup();

    render(<ProfileMetaModal profile={profile} onClose={vi.fn()} />);

    await waitFor(() => expect(screen.getByRole("alert").textContent).toContain("load boom"));
    const urlInput = screen.getByLabelText("订阅链接") as HTMLInputElement;
    expect(urlInput.value).toBe("https://example.com");
    expect(urlInput.disabled).toBe(true);
    const save = screen.getByRole("button", { name: "保存" }) as HTMLButtonElement;
    expect(save.disabled).toBe(true);

    await user.click(save);
    expect(updateProfileMeta).not.toHaveBeenCalled();
  });
});
