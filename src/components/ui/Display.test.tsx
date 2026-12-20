import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Search } from "lucide-react";
import { describe, expect, it, vi } from "vitest";
import { DetailRow, DetailSwitchRow } from "./DetailRow";
import { DrawerSection } from "./DrawerSection";
import { EmptyState } from "./EmptyState";
import { Input } from "./Input";
import { Icon, iconClass } from "./Icon";
import { ListHeaderRow, ListRow } from "./List";
import { LatencyValue, Num } from "./Num";
import { TextButton } from "./TextButton";
import { Toolbar, ToolbarGroup } from "./Toolbar";
import { UnstyledButton } from "./UnstyledButton";
import { Badge } from "./Badge";

describe("Icon", () => {
  it("is decorative by default and exposes the shared size tiers", () => {
    const { container } = render(<Icon icon={Search} size="md" />);
    const svg = container.querySelector("svg");
    expect(svg?.getAttribute("aria-hidden")).toBe("true");
    expect(svg?.getAttribute("class")).toContain("h-4");
    expect(iconClass("sm", "text-danger")).toContain("text-danger");
    expect(iconClass("sm", "text-danger")).toContain("h-3.5");
  });
});

describe("Num and LatencyValue", () => {
  it("renders numeric text and latency labels with shared tone thresholds", () => {
    const { rerender } = render(<Num>123 ms</Num>);
    expect(screen.getByText("123 ms").className).toContain("font-mono-num");

    rerender(<LatencyValue delay={42} timeoutLabel="超时" />);
    expect(screen.getByText("42 ms").className).toContain("text-success");

    rerender(<LatencyValue delay={0} timeoutLabel="超时" />);
    expect(screen.getByText("超时").className).toContain("text-danger");

    rerender(<LatencyValue delay={null} timeoutLabel="超时" pendingLabel="未测试" />);
    expect(screen.getByText("未测试").className).toContain("text-fg-muted");

    rerender(<LatencyValue delay={null} timeoutLabel="超时" fallback="—" />);
    expect(screen.getByText("—")).toBeTruthy();
  });
});

describe("Num as", () => {
  it("renders block elements with the shared numeric face", () => {
    const { container } = render(
      <Num as="pre" className="text-caption">
        {"rules: [- MATCH,DIRECT]"}
      </Num>
    );
    const pre = container.querySelector("pre");
    expect(pre?.className).toContain("font-mono-num");
    expect(pre?.className).toContain("text-caption");
  });
});

describe("mono prop", () => {
  it("applies the numeric face to fields and badges", () => {
    render(
      <>
        <Input aria-label="端口" mono />
        <Badge mono>7</Badge>
        <TextButton mono>DOMAIN,example.com</TextButton>
      </>
    );
    expect(screen.getByRole("textbox", { name: "端口" }).className).toContain("font-mono-num");
    expect(screen.getByText("7").className).toContain("font-mono-num");
    expect(screen.getByRole("button", { name: "DOMAIN,example.com" }).className).toContain(
      "font-mono-num"
    );
  });
});

describe("UnstyledButton", () => {
  it("defaults to type=button and forwards clicks", async () => {
    const user = userEvent.setup();
    const onClick = vi.fn();
    render(<UnstyledButton onClick={onClick}>导航</UnstyledButton>);
    const button = screen.getByRole("button", { name: "导航" });
    expect(button.getAttribute("type")).toBe("button");
    await user.click(button);
    expect(onClick).toHaveBeenCalledTimes(1);
  });
});

describe("EmptyState", () => {
  it("renders message and action", async () => {
    const user = userEvent.setup();
    const onClick = vi.fn();
    render(
      <EmptyState icon={Search} action={<button onClick={onClick}>添加</button>}>
        暂无数据
      </EmptyState>
    );
    expect(screen.getByText("暂无数据")).toBeTruthy();
    await user.click(screen.getByRole("button", { name: "添加" }));
    expect(onClick).toHaveBeenCalledTimes(1);
  });
});

describe("Toolbar", () => {
  it("groups controls", () => {
    render(
      <Toolbar>
        <ToolbarGroup>
          <span>筛选</span>
        </ToolbarGroup>
      </Toolbar>
    );
    expect(screen.getByText("筛选")).toBeTruthy();
  });
});

describe("DetailRow", () => {
  it("renders a button row when clickable", async () => {
    const user = userEvent.setup();
    const onClick = vi.fn();
    render(
      <DetailRow title="混合端口" description="7890" onClick={onClick}>
        <span>尾部</span>
      </DetailRow>
    );
    await user.click(screen.getByRole("button", { name: /混合端口/ }));
    expect(onClick).toHaveBeenCalledTimes(1);
  });

  it("toggles through DetailSwitchRow", async () => {
    const user = userEvent.setup();
    const onCheckedChange = vi.fn();
    render(<DetailSwitchRow title="自动启动" checked={false} onCheckedChange={onCheckedChange} />);
    await user.click(screen.getByRole("switch", { name: "自动启动" }));
    expect(onCheckedChange).toHaveBeenCalledWith(true);
  });
});

describe("List surface", () => {
  it("renders header and rows with list semantics", () => {
    render(
      <div>
        <ListHeaderRow>
          <span>列</span>
        </ListHeaderRow>
        <ListRow dense>行</ListRow>
      </div>
    );
    expect(screen.getByText("列")).toBeTruthy();
    expect(screen.getByText("行")).toBeTruthy();
  });
});

describe("DrawerSection", () => {
  it("renders heading, badge and description", () => {
    render(
      <DrawerSection title="分组" badge={<span>2</span>} description="说明">
        内容
      </DrawerSection>
    );
    expect(screen.getByRole("heading", { name: "分组" })).toBeTruthy();
    expect(screen.getByText("2")).toBeTruthy();
    expect(screen.getByText("说明")).toBeTruthy();
  });
});
