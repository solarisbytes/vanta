import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

const { saveSettings } = vi.hoisted(() => ({ saveSettings: vi.fn() }));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return { ...actual, saveSettings };
});

import { useAppStore } from "@/stores/useAppStore";
import { BypassDrawer } from "./BypassDrawer";

function renderDrawer() {
  const onClose = vi.fn();
  render(<BypassDrawer open onClose={onClose} />);
  return { onClose };
}

beforeEach(() => {
  saveSettings.mockReset();
  saveSettings.mockResolvedValue(null);
  useAppStore.setState({ bypassList: "127.0.0.1, localhost" });
});

describe("BypassDrawer", () => {
  it("adds a rule on Enter and returns the row to text mode", async () => {
    const user = userEvent.setup();
    renderDrawer();

    await user.click(screen.getByRole("button", { name: "添加规则" }));
    const input = screen.getByRole("textbox", { name: "绕过规则 3" });
    await user.type(input, "*.local{Enter}");

    await waitFor(() =>
      expect(saveSettings).toHaveBeenCalledWith({
        bypassList: "127.0.0.1, localhost, *.local",
      })
    );
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(screen.getByRole("button", { name: "编辑第 3 条绕过规则" }).textContent).toBe("*.local");
  });

  it("cancels edits and removes a cancelled new row without saving", async () => {
    const user = userEvent.setup();
    renderDrawer();

    await user.click(screen.getByRole("button", { name: "编辑第 1 条绕过规则" }));
    const input = screen.getByRole("textbox", { name: "绕过规则 1" });
    await user.clear(input);
    await user.type(input, "10.0.0.1");
    await user.click(screen.getByRole("button", { name: "取消编辑第 1 条绕过规则" }));

    expect(screen.getByRole("button", { name: "编辑第 1 条绕过规则" }).textContent).toBe(
      "127.0.0.1"
    );
    expect(saveSettings).not.toHaveBeenCalled();

    await user.click(screen.getByRole("button", { name: "添加规则" }));
    await user.type(screen.getByRole("textbox", { name: "绕过规则 3" }), "example.com");
    await user.click(screen.getByRole("button", { name: "取消编辑第 3 条绕过规则" }));

    expect(screen.queryByRole("textbox")).toBeNull();
    expect(screen.queryByRole("button", { name: "编辑第 3 条绕过规则" })).toBeNull();
    expect(saveSettings).not.toHaveBeenCalled();
  });

  it("deletes a saved rule immediately", async () => {
    const user = userEvent.setup();
    renderDrawer();

    await user.click(screen.getByRole("button", { name: "删除第 2 条绕过规则" }));

    await waitFor(() => expect(saveSettings).toHaveBeenCalledWith({ bypassList: "127.0.0.1" }));
    expect(screen.queryByRole("button", { name: "编辑第 2 条绕过规则" })).toBeNull();
  });

  it("dedupes case-insensitively when confirming an edited rule", async () => {
    const user = userEvent.setup();
    renderDrawer();

    await user.click(screen.getByRole("button", { name: "编辑第 2 条绕过规则" }));
    const input = screen.getByRole("textbox", { name: "绕过规则 2" });
    await user.clear(input);
    await user.type(input, "127.0.0.1{Enter}");

    await waitFor(() => expect(saveSettings).toHaveBeenCalledWith({ bypassList: "127.0.0.1" }));
    expect(screen.queryByRole("button", { name: "编辑第 2 条绕过规则" })).toBeNull();
  });

  it("cancels the active edit on Escape without closing the drawer", async () => {
    const user = userEvent.setup();
    const { onClose } = renderDrawer();

    await user.click(screen.getByRole("button", { name: "编辑第 1 条绕过规则" }));
    await user.keyboard("{Escape}");

    expect(onClose).not.toHaveBeenCalled();
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(screen.getByRole("button", { name: "编辑第 1 条绕过规则" }).textContent).toBe(
      "127.0.0.1"
    );
    expect(saveSettings).not.toHaveBeenCalled();
  });

  it("commits a valid pending edit when the drawer closes", async () => {
    const user = userEvent.setup();
    const { onClose } = renderDrawer();

    await user.click(screen.getByRole("button", { name: "编辑第 1 条绕过规则" }));
    const input = screen.getByRole("textbox", { name: "绕过规则 1" });
    await user.clear(input);
    await user.type(input, "10.0.0.1");
    await user.click(screen.getByRole("button", { name: "关闭" }));

    expect(onClose).toHaveBeenCalled();
    await waitFor(() =>
      expect(saveSettings).toHaveBeenCalledWith({
        bypassList: "10.0.0.1, localhost",
      })
    );
  });

  it("treats confirming an empty existing rule as cancel", async () => {
    const user = userEvent.setup();
    renderDrawer();

    await user.click(screen.getByRole("button", { name: "编辑第 1 条绕过规则" }));
    const input = screen.getByRole("textbox", { name: "绕过规则 1" });
    await user.clear(input);
    await user.click(screen.getByRole("button", { name: "确认第 1 条绕过规则" }));

    expect(screen.queryByRole("textbox")).toBeNull();
    expect(screen.getByRole("button", { name: "编辑第 1 条绕过规则" }).textContent).toBe(
      "127.0.0.1"
    );
    expect(saveSettings).not.toHaveBeenCalled();
  });
});
