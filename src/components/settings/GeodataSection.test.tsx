import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

const { openDialogMock, importLocalGeodataMock, isTauriRuntimeMock } = vi.hoisted(() => ({
  openDialogMock: vi.fn(),
  importLocalGeodataMock: vi.fn(),
  isTauriRuntimeMock: vi.fn(() => true),
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: (...args: unknown[]) => openDialogMock(...args),
}));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return {
    ...actual,
    importLocalGeodata: (...args: unknown[]) => importLocalGeodataMock(...args),
    isTauriRuntime: () => isTauriRuntimeMock(),
  };
});

import { useAppStore } from "@/stores/useAppStore";
import { GeodataSection } from "./GeodataSection";

beforeEach(() => {
  openDialogMock.mockReset();
  importLocalGeodataMock.mockReset();
  isTauriRuntimeMock.mockReturnValue(true);
  useAppStore.setState({
    geodataAutoUpdate: true,
    geodataUpdateIntervalHours: 24,
    geodataUpdating: false,
    geodataImporting: false,
    toasts: [],
    geodataStatus: {
      autoUpdate: true,
      updateIntervalHours: 24,
      source: "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest",
      files: [
        {
          name: "geoip.metadb",
          label: "GeoIP",
          present: true,
          optional: false,
          sizeBytes: 1024,
          updatedAt: Date.now(),
        },
        {
          name: "ASN.mmdb",
          label: "ASN",
          present: false,
          optional: true,
          sizeBytes: 0,
          updatedAt: 0,
        },
      ],
    },
  });
});

describe("GeodataSection", () => {
  it("labels an absent optional database as on-demand instead of missing", () => {
    render(<GeodataSection />);

    expect(screen.getByText("按需下载")).toBeTruthy();
    expect(screen.getByText("使用 IP-ASN 规则时下载")).toBeTruthy();
    expect(screen.queryByText("缺失")).toBeNull();
  });

  it("imports a single auto-detected geodata file from the standalone row", async () => {
    const user = userEvent.setup();
    const updatedStatus = {
      ...useAppStore.getState().geodataStatus!,
      files: [
        useAppStore.getState().geodataStatus!.files[0],
        {
          name: "ASN.mmdb",
          label: "ASN",
          present: true,
          optional: true,
          sizeBytes: 2048,
          updatedAt: Date.now(),
        },
      ],
    };
    openDialogMock.mockResolvedValueOnce("/tmp/GeoLite2-ASN.mmdb");
    importLocalGeodataMock.mockResolvedValueOnce({
      fileName: "ASN.mmdb",
      status: updatedStatus,
    });

    render(<GeodataSection />);

    const chooseButtons = screen.getAllByRole("button", { name: "选择文件" });
    expect(chooseButtons).toHaveLength(1);

    await user.click(chooseButtons[0]);

    await waitFor(() => {
      expect(openDialogMock).toHaveBeenCalledWith({
        multiple: false,
        filters: [{ name: "Geo 数据库", extensions: ["metadb", "dat", "mmdb"] }],
      });
      expect(importLocalGeodataMock).toHaveBeenCalledWith("/tmp/GeoLite2-ASN.mmdb");
    });

    expect(useAppStore.getState().toasts.some((toast) => toast.title === "已导入 ASN.mmdb")).toBe(
      true
    );
    expect(
      useAppStore.getState().geodataStatus?.files.find((f) => f.name === "ASN.mmdb")?.present
    ).toBe(true);
  });

  it("handles dialog cancel, prevents double-click re-entrancy, and surfaces import errors", async () => {
    const user = userEvent.setup();
    let resolveDialog!: (value: string | null) => void;
    openDialogMock.mockImplementationOnce(
      () =>
        new Promise<string | null>((resolve) => {
          resolveDialog = resolve;
        })
    );

    render(<GeodataSection />);
    const chooseBtn = screen.getByRole("button", { name: "选择文件" }) as HTMLButtonElement;

    await user.click(chooseBtn);
    expect(chooseBtn.disabled).toBe(true);
    await user.click(chooseBtn);
    expect(openDialogMock).toHaveBeenCalledTimes(1);

    resolveDialog(null);
    await waitFor(() => expect(chooseBtn.disabled).toBe(false));
    expect(importLocalGeodataMock).not.toHaveBeenCalled();

    openDialogMock.mockResolvedValueOnce("/tmp/bad.dat");
    importLocalGeodataMock.mockRejectedValueOnce(new Error("unrecognized database"));
    await user.click(chooseBtn);

    await waitFor(() =>
      expect(
        useAppStore.getState().toasts.some((toast) => toast.title === "导入 Geo 数据失败")
      ).toBe(true)
    );
    expect(chooseBtn.disabled).toBe(false);
  });

  it("disables local import while updating and hides the row outside Tauri", () => {
    useAppStore.setState({ geodataUpdating: true });
    const { rerender } = render(<GeodataSection />);
    expect((screen.getByRole("button", { name: "选择文件" }) as HTMLButtonElement).disabled).toBe(
      true
    );

    isTauriRuntimeMock.mockReturnValue(false);
    useAppStore.setState({ geodataUpdating: false });
    rerender(<GeodataSection />);
    expect(screen.queryByRole("button", { name: "选择文件" })).toBeNull();
  });
});
