import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import { useAppStore } from "@/stores/useAppStore";
import { NetworkSection } from "./NetworkSection";

beforeEach(() => {
  useAppStore.setState({
    tunEnabled: false,
    tunSupported: true,
    serviceBusy: false,
    mixedPort: 7897,
    controllerPort: 9097,
    allowLan: false,
    ipv6: false,
    bypassList: "",
    tunStack: "mixed",
    bypassEntries: [],
  });
});

describe("NetworkSection", () => {
  it("renders the toolkit row without a subtitle and opens the toolkit drawer", async () => {
    const user = userEvent.setup();
    render(<NetworkSection />);

    const toolkitRow = screen.getByRole("button", { name: "终端代理与局域网共享" });
    expect(toolkitRow.textContent?.trim()).toBe("终端代理与局域网共享");

    await user.click(toolkitRow);
    expect(screen.getByRole("dialog", { name: "开发者代理工具箱" })).toBeTruthy();
  });
});
