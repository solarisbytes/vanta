import { useState } from "react";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { Input } from "./Input";
import { SearchInput } from "./SearchInput";

describe("Input clear button", () => {
  it("clears an uncontrolled input and hides the button when empty", async () => {
    const user = userEvent.setup();
    render(<Input aria-label="备注" defaultValue="hello" />);

    const input = screen.getByRole("textbox", { name: "备注" }) as HTMLInputElement;
    const clear = screen.getByRole("button", { name: "清空输入" });

    await user.click(clear);

    expect(input.value).toBe("");
    expect(screen.queryByRole("button", { name: "清空输入" })).toBeNull();
  });

  it("clears a controlled input through its onChange handler", async () => {
    const user = userEvent.setup();
    function Controlled() {
      const [value, setValue] = useState("abc");
      return <Input aria-label="名称" value={value} onChange={(e) => setValue(e.target.value)} />;
    }
    render(<Controlled />);

    const input = screen.getByRole("textbox", { name: "名称" }) as HTMLInputElement;
    await user.click(screen.getByRole("button", { name: "清空输入" }));

    expect(input.value).toBe("");
    expect(screen.queryByRole("button", { name: "清空输入" })).toBeNull();
  });

  it("shows the button only after typing into an empty input", async () => {
    const user = userEvent.setup();
    render(<Input aria-label="搜索" />);

    expect(screen.queryByRole("button", { name: "清空输入" })).toBeNull();
    await user.type(screen.getByRole("textbox", { name: "搜索" }), "a");
    expect(screen.getByRole("button", { name: "清空输入" })).toBeTruthy();
  });

  it("clears a number input", async () => {
    const user = userEvent.setup();
    render(<Input aria-label="数量" type="number" defaultValue="12" />);

    const input = screen.getByRole("spinbutton", { name: "数量" }) as HTMLInputElement;
    await user.click(screen.getByRole("button", { name: "清空输入" }));
    expect(input.value).toBe("");
  });

  it("does not add the button to password, read-only, disabled, or opted-out inputs", () => {
    const { rerender } = render(<Input aria-label="密码" type="password" defaultValue="secret" />);
    expect(screen.queryByRole("button", { name: "清空输入" })).toBeNull();

    rerender(<Input aria-label="密码" defaultValue="secret" readOnly />);
    expect(screen.queryByRole("button", { name: "清空输入" })).toBeNull();

    rerender(<Input aria-label="密码" defaultValue="secret" disabled />);
    expect(screen.queryByRole("button", { name: "清空输入" })).toBeNull();

    rerender(<Input aria-label="密码" defaultValue="secret" clearable={false} />);
    expect(screen.queryByRole("button", { name: "清空输入" })).toBeNull();
  });

  it("is keyboard operable", async () => {
    const user = userEvent.setup();
    render(<Input aria-label="备注" defaultValue="hello" />);

    const input = screen.getByRole("textbox", { name: "备注" }) as HTMLInputElement;
    screen.getByRole("button", { name: "清空输入" }).focus();
    await user.keyboard("{Enter}");

    expect(input.value).toBe("");
  });
});

describe("SearchInput clear button", () => {
  it("clears the search value", async () => {
    const user = userEvent.setup();
    function Search() {
      const [value, setValue] = useState("openai");
      return <SearchInput value={value} onChange={setValue} ariaLabel="搜索" />;
    }
    render(<Search />);

    await user.click(screen.getByRole("button", { name: "清空输入" }));
    expect((screen.getByRole("textbox", { name: "搜索" }) as HTMLInputElement).value).toBe("");
  });
});
