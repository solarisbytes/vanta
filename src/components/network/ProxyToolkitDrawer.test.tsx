import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useAppStore } from "@/stores/useAppStore";
import { ProxyToolkitDrawer } from "./ProxyToolkitDrawer";

const qrToDataURLMock = vi.fn(
  async (_text: string, _opts?: unknown) => "data:image/png;base64,fake"
);
const listLanAddressesMock = vi.fn(async () => [{ interface: "en0", ip: "192.168.1.25" }]);

vi.mock("qrcode", () => ({
  default: {
    toDataURL: (text: string, opts?: unknown) => qrToDataURLMock(text, opts),
  },
}));

vi.mock("@/services/tauri", async () => {
  const actual = await vi.importActual<typeof import("@/services/tauri")>("@/services/tauri");
  return {
    ...actual,
    listLanAddresses: () => listLanAddressesMock(),
  };
});

describe("ProxyToolkitDrawer", () => {
  beforeEach(() => {
    qrToDataURLMock.mockClear();
    listLanAddressesMock.mockClear();
    useAppStore.setState({
      mixedPort: 7899,
      allowLan: true,
      controllerPort: 9090,
      toasts: [],
    });
  });

  it("switches shell templates with live port and generates secret-free LAN QR code", async () => {
    const user = userEvent.setup();
    render(<ProxyToolkitDrawer open onClose={() => {}} />);

    expect(screen.getByText(/export https_proxy=http:\/\/127\.0\.0\.1:7899/)).toBeTruthy();

    await waitFor(() => {
      expect(qrToDataURLMock).toHaveBeenCalledWith(
        "http://192.168.1.25:7899",
        expect.objectContaining({ width: 168 })
      );
    });
    const img = await screen.findByRole("img");
    expect(img.getAttribute("src")).toBe("data:image/png;base64,fake");
    expect(img.getAttribute("alt") ?? "").not.toContain("9090");

    await user.selectOptions(screen.getByLabelText("命令模板"), "fish");
    expect(screen.getByText(/set -gx https_proxy http:\/\/127\.0\.0\.1:7899/)).toBeTruthy();
  });

  it("falls back to loopback when a LAN refresh removes the selected host", async () => {
    listLanAddressesMock.mockResolvedValueOnce([{ interface: "en0", ip: "192.168.1.25" }]);
    listLanAddressesMock.mockResolvedValueOnce([{ interface: "en1", ip: "10.0.0.5" }]);
    const user = userEvent.setup();
    render(<ProxyToolkitDrawer open onClose={() => {}} />);

    await waitFor(() =>
      expect((screen.getByLabelText("代理地址") as HTMLSelectElement).textContent).toContain(
        "192.168.1.25"
      )
    );
    await user.selectOptions(screen.getByLabelText("代理地址"), "192.168.1.25");
    expect(screen.getByText(/export https_proxy=http:\/\/192\.168\.1\.25:7899/)).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "刷新局域网地址" }));

    await waitFor(() =>
      expect(screen.getByText(/export https_proxy=http:\/\/127\.0\.0\.1:7899/)).toBeTruthy()
    );
    expect(screen.queryByText(/192\.168\.1\.25/)).toBeNull();
    expect((screen.getByLabelText("代理地址") as HTMLSelectElement).value).toBe("127.0.0.1");
  });
});
