import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

const { saveSettings } = vi.hoisted(() => ({ saveSettings: vi.fn() }));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return { ...actual, saveSettings };
});

import { useAppStore } from "@/stores/useAppStore";
import { InfoNodeBlocklistDrawer } from "./InfoNodeBlocklistDrawer";

beforeEach(() => {
  saveSettings.mockReset();
  saveSettings.mockResolvedValue(null);
  useAppStore.setState({ infoNodeBlocklist: ["倍率"], toasts: [] });
});

describe("InfoNodeBlocklistDrawer", () => {
  it("adds a keyword on Enter", async () => {
    const user = userEvent.setup();
    render(<InfoNodeBlocklistDrawer open onClose={() => {}} />);

    const input = screen.getByRole("textbox", { name: "输入屏蔽词" });
    await user.type(input, "测试{Enter}");

    await waitFor(() =>
      expect(saveSettings).toHaveBeenCalledWith({ infoNodeBlocklist: ["倍率", "测试"] })
    );
    expect(useAppStore.getState().infoNodeBlocklist).toEqual(["倍率", "测试"]);
    expect(input).toHaveProperty("value", "");
  });

  it("rejects case-insensitive duplicates", async () => {
    const user = userEvent.setup();
    useAppStore.setState({ infoNodeBlocklist: ["Traffic"] });
    render(<InfoNodeBlocklistDrawer open onClose={() => {}} />);

    await user.type(screen.getByRole("textbox", { name: "输入屏蔽词" }), "traffic{Enter}");

    expect(screen.getByText("已存在相同屏蔽词")).toBeTruthy();
    expect(saveSettings).not.toHaveBeenCalled();
  });

  it("removes a saved keyword immediately", async () => {
    const user = userEvent.setup();
    render(<InfoNodeBlocklistDrawer open onClose={() => {}} />);

    await user.click(screen.getByRole("button", { name: "移除屏蔽词 倍率" }));

    await waitFor(() => expect(saveSettings).toHaveBeenCalledWith({ infoNodeBlocklist: [] }));
    expect(useAppStore.getState().infoNodeBlocklist).toEqual([]);
  });

  it("rejects keywords longer than 64 code points but accepts 64 astral characters", async () => {
    const user = userEvent.setup();
    render(<InfoNodeBlocklistDrawer open onClose={() => {}} />);
    const input = screen.getByRole("textbox", { name: "输入屏蔽词" });

    await user.type(input, `${"a".repeat(65)}{Enter}`);
    expect(screen.getByText("屏蔽词不能超过 64 个字符")).toBeTruthy();
    expect(saveSettings).not.toHaveBeenCalled();

    await user.clear(input);
    const astral = "😀".repeat(64);
    fireEvent.change(input, { target: { value: astral } });
    await user.click(screen.getByRole("button", { name: "添加" }));
    await waitFor(() =>
      expect(saveSettings).toHaveBeenCalledWith({ infoNodeBlocklist: ["倍率", astral] })
    );
  });

  it("rejects C1 control characters inline", async () => {
    render(<InfoNodeBlocklistDrawer open onClose={() => {}} />);
    const input = screen.getByRole("textbox", { name: "输入屏蔽词" });

    fireEvent.change(input, { target: { value: "bad\u0085word" } });
    fireEvent.click(screen.getByRole("button", { name: "添加" }));

    expect(screen.getByText("屏蔽词不能为空或包含控制字符")).toBeTruthy();
    expect(saveSettings).not.toHaveBeenCalled();
  });

  it("keeps the input and shows an inline error when saving fails", async () => {
    const user = userEvent.setup();
    saveSettings.mockRejectedValueOnce(new Error("boom"));
    render(<InfoNodeBlocklistDrawer open onClose={() => {}} />);
    const input = screen.getByRole("textbox", { name: "输入屏蔽词" });

    await user.type(input, "新词{Enter}");

    expect(await screen.findByText("保存失败，请重试")).toBeTruthy();
    expect(input).toHaveProperty("value", "新词");
    expect(useAppStore.getState().infoNodeBlocklist).toEqual(["倍率"]);
  });

  it("ignores Enter while an IME composition is active", async () => {
    const user = userEvent.setup();
    render(<InfoNodeBlocklistDrawer open onClose={() => {}} />);
    const input = screen.getByRole("textbox", { name: "输入屏蔽词" });

    await user.type(input, "候选");
    fireEvent.keyDown(input, { key: "Enter", isComposing: true });

    expect(saveSettings).not.toHaveBeenCalled();
    expect(input).toHaveProperty("value", "候选");
  });
});
