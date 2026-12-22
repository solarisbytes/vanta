import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ProfileMeta } from "@/types/vanta";
import { ProfileYamlModal } from "./ProfileYamlModal";

const getProfileYamlMock = vi.fn();

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return {
    ...actual,
    isTauriRuntime: () => true,
    getProfileYaml: (id: string) => getProfileYamlMock(id),
  };
});

const profile: ProfileMeta = {
  id: "profile-local",
  name: "Local profile",
  type: "local",
  updatedAt: 0,
  usedBytes: 0,
  totalBytes: 0,
  nodeCount: 0,
  ruleCount: 0,
  yamlPreview: "stale: true",
};

beforeEach(() => {
  getProfileYamlMock.mockReset();
});

describe("ProfileYamlModal load failure", () => {
  it("clears the stale preview, disables editing, and retries", async () => {
    getProfileYamlMock
      .mockRejectedValueOnce(new Error("load boom"))
      .mockResolvedValueOnce("proxies: []\nrules:\n  - MATCH,DIRECT\n");
    const user = userEvent.setup();

    render(<ProfileYamlModal profile={profile} onClose={vi.fn()} />);

    await waitFor(() => expect(screen.getByRole("alert")).toBeTruthy());
    const textarea = screen.getByLabelText("YAML 内容") as HTMLTextAreaElement;
    expect(textarea.value).toBe("");
    expect(textarea.disabled).toBe(true);
    expect((screen.getByRole("button", { name: "校验并保存" }) as HTMLButtonElement).disabled).toBe(
      true
    );

    await user.click(screen.getByRole("button", { name: "重试" }));

    await waitFor(() => expect(textarea.value).toBe("proxies: []\nrules:\n  - MATCH,DIRECT\n"));
    expect(textarea.disabled).toBe(false);
    expect(screen.queryByRole("alert")).toBeNull();
  });
});
