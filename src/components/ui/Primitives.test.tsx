import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { MenuItemButton } from "./MenuItemButton";
import { SelectableCard, ToggleChip } from "./Choice";
import { TextButton } from "./TextButton";
import { FileButton } from "./FileButton";

describe("TextButton", () => {
  it("renders a button and respects disabled state", async () => {
    const user = userEvent.setup();
    const onClick = vi.fn();
    const { rerender } = render(<TextButton onClick={onClick}>操作</TextButton>);
    await user.click(screen.getByRole("button", { name: "操作" }));
    expect(onClick).toHaveBeenCalledTimes(1);

    rerender(
      <TextButton disabled onClick={onClick}>
        操作
      </TextButton>
    );
    await user.click(screen.getByRole("button", { name: "操作" }));
    expect(onClick).toHaveBeenCalledTimes(1);
  });
});

describe("MenuItemButton", () => {
  it("exposes menuitem semantics and fires onClick", async () => {
    const user = userEvent.setup();
    const onClick = vi.fn();
    render(<MenuItemButton label="复制" onClick={onClick} />);
    const item = screen.getByRole("menuitem", { name: "复制" });
    await user.click(item);
    expect(onClick).toHaveBeenCalledTimes(1);
  });
});

describe("ToggleChip and SelectableCard", () => {
  it("reflects active state through aria-pressed", () => {
    const { rerender } = render(<ToggleChip active>标签</ToggleChip>);
    expect(screen.getByRole("button", { name: "标签" }).getAttribute("aria-pressed")).toBe("true");

    rerender(<ToggleChip active={false}>标签</ToggleChip>);
    expect(screen.getByRole("button", { name: "标签" }).getAttribute("aria-pressed")).toBe("false");
  });

  it("reflects active state on selectable cards", () => {
    render(<SelectableCard active>卡片</SelectableCard>);
    expect(screen.getByRole("button", { name: "卡片" }).getAttribute("aria-pressed")).toBe("true");
  });
});

describe("FileButton", () => {
  it("opens the hidden file input and reports the chosen file", async () => {
    const user = userEvent.setup();
    const onFileChange = vi.fn();
    const { container } = render(
      <FileButton accept=".yaml" onFileChange={onFileChange}>
        导入
      </FileButton>
    );
    const input = container.querySelector('input[type="file"]') as HTMLInputElement;
    const clickSpy = vi.spyOn(input, "click");

    await user.click(screen.getByRole("button", { name: "导入" }));
    expect(clickSpy).toHaveBeenCalledTimes(1);

    const file = new File(["rules: []"], "a.yaml", { type: "text/yaml" });
    await user.upload(input, file);
    expect(onFileChange).toHaveBeenCalledWith(file);
    expect(input.value).toBe("");
  });

  it("supports the same file being selected twice after reset", async () => {
    const user = userEvent.setup();
    const onFileChange = vi.fn();
    const { container } = render(<FileButton onFileChange={onFileChange}>导入</FileButton>);
    const input = container.querySelector('input[type="file"]') as HTMLInputElement;
    const file = new File(["rules: []"], "a.yaml", { type: "text/yaml" });

    await user.upload(input, file);
    await user.upload(input, file);
    expect(onFileChange).toHaveBeenCalledTimes(2);
  });
});
