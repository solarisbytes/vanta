import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useAppStore } from "@/stores/useAppStore";
import { CoreTuningDrawer } from "./CoreTuningDrawer";

beforeEach(() => {
  useAppStore.setState({
    tunStack: "mixed",
    tunStrictRoute: true,
    tunSupported: true,
    bypassEntries: [],
    delayTestUrl: "https://www.gstatic.com/generate_204",
    toasts: [],
  });
});

describe("CoreTuningDrawer", () => {
  it("appends deduplicated Tailscale preset entries and rejects non-HTTPS delay URLs", () => {
    const updateSpy = vi.spyOn(useAppStore.getState(), "updateSettings").mockResolvedValue();
    useAppStore.setState({ updateSettings: updateSpy });

    render(<CoreTuningDrawer open onClose={vi.fn()} />);

    fireEvent.click(screen.getByRole("button", { name: "添加 Tailscale" }));
    expect(updateSpy).toHaveBeenCalledWith({
      bypassEntries: [
        { kind: "cidr", value: "100.64.0.0/10" },
        { kind: "cidr", value: "fd7a:115c:a1e0::/48" },
        { kind: "domainSuffix", value: "ts.net" },
      ],
    });

    const delayInput = screen.getByLabelText("全局测速 URL");
    fireEvent.change(delayInput, { target: { value: "http://example.com/204" } });
    fireEvent.click(screen.getByRole("button", { name: "保存" }));
    expect(screen.getByText("请输入有效的 https:// 地址")).toBeTruthy();
  });

  it("disables TUN stack and strict-route when TUN is unsupported and rejects IPv4 domain suffixes", () => {
    useAppStore.setState({ tunSupported: false });
    render(<CoreTuningDrawer open onClose={vi.fn()} />);

    expect((screen.getByRole("switch", { name: /严格路由/ }) as HTMLButtonElement).disabled).toBe(
      true
    );
    fireEvent.click(screen.getByRole("radio", { name: "域名后缀" }));
    fireEvent.change(screen.getByLabelText("绕过条目内容"), { target: { value: "192.168.1.1" } });
    fireEvent.click(screen.getByRole("button", { name: "添加" }));
    expect(screen.getByText(/请输入合法的域名后缀/)).toBeTruthy();
  });
});
