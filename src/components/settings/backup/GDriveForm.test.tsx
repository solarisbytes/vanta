import { useState } from "react";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { BackupBackendConfig } from "@/types/vanta";
import { GDriveForm } from "./GDriveForm";

const { signInGoogleDrive } = vi.hoisted(() => ({ signInGoogleDrive: vi.fn() }));

vi.mock("@/services/tauri", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/services/tauri")>();
  return { ...actual, signInGoogleDrive };
});

function Harness({
  onSecret,
  builtinClientAvailable,
  onDisconnect,
}: {
  onSecret?: (value: string) => void;
  builtinClientAvailable?: boolean;
  onDisconnect?: (next: BackupBackendConfig) => void;
}) {
  const [backend, setBackend] = useState<BackupBackendConfig>({
    kind: "gdrive",
    folderId: "",
    accountEmail: "",
    clientId: "",
  });
  const [secret, setSecret] = useState("");
  if (backend.kind !== "gdrive") return null;
  return (
    <GDriveForm
      backend={backend}
      onChange={setBackend}
      secret={secret}
      onSecretChange={(value) => {
        setSecret(value);
        onSecret?.(value);
      }}
      onDisconnect={(next) => {
        onDisconnect?.(next);
        setBackend(next);
        setSecret("");
      }}
      savedSecretMatchesBackend={false}
      builtinClientAvailable={builtinClientAvailable}
    />
  );
}

beforeEach(() => {
  signInGoogleDrive.mockReset();
});

describe("GDriveForm", () => {
  it("signs in and stores only the opaque credential handle", async () => {
    signInGoogleDrive.mockResolvedValue({
      accountEmail: "user@example.com",
      credentialToken: "opaque-123",
    });
    const user = userEvent.setup();
    const onSecret = vi.fn();
    render(<Harness onSecret={onSecret} />);

    await user.click(screen.getByRole("button", { name: "连接 Google 账号" }));

    await waitFor(() => {
      expect(screen.getByText("已连接：user@example.com")).toBeTruthy();
    });
    expect(signInGoogleDrive).toHaveBeenCalledWith(undefined, undefined);
    expect(onSecret).toHaveBeenCalledWith("vanta-gdrive-token:opaque-123");
    expect(onSecret.mock.calls[0][0]).not.toContain("refreshToken");
    expect(screen.getByRole("button", { name: "取消授权" })).toBeTruthy();
  });

  it("disconnects and clears the credential", async () => {
    signInGoogleDrive.mockResolvedValue({
      accountEmail: "user@example.com",
      credentialToken: "opaque-789",
    });
    const user = userEvent.setup();
    const onDisconnect = vi.fn();
    render(<Harness onDisconnect={onDisconnect} />);

    await user.click(screen.getByRole("button", { name: "连接 Google 账号" }));
    await waitFor(() => {
      expect(screen.getByText("已连接：user@example.com")).toBeTruthy();
    });

    await user.click(screen.getByRole("button", { name: "取消授权" }));

    expect(onDisconnect).toHaveBeenCalledWith(expect.objectContaining({ accountEmail: "" }));
    expect(screen.getByText("尚未连接")).toBeTruthy();
    expect(screen.getByRole("button", { name: "连接 Google 账号" })).toBeTruthy();
  });

  it("passes bring-your-own client credentials when provided", async () => {
    signInGoogleDrive.mockResolvedValue({
      accountEmail: "user@example.com",
      credentialToken: "opaque-456",
    });
    const user = userEvent.setup();
    const onSecret = vi.fn();
    render(<Harness onSecret={onSecret} />);

    await user.click(screen.getByRole("button", { name: "高级选项" }));
    await user.type(
      screen.getByLabelText("Google OAuth Client ID"),
      "123.apps.googleusercontent.com"
    );
    await user.type(screen.getByLabelText("Google OAuth Client Secret"), "secret");
    await user.click(screen.getByRole("button", { name: "连接 Google 账号" }));

    await waitFor(() => {
      expect(onSecret).toHaveBeenCalledWith("vanta-gdrive-token:opaque-456");
    });
    expect(signInGoogleDrive).toHaveBeenCalledWith("123.apps.googleusercontent.com", "secret");
    expect(onSecret.mock.calls[0][0]).not.toContain("secret");
    expect((screen.getByLabelText("Google OAuth Client Secret") as HTMLInputElement).value).toBe(
      ""
    );
  });

  it("requires a client secret when a custom client id is entered", async () => {
    const user = userEvent.setup();
    render(<Harness />);

    await user.click(screen.getByRole("button", { name: "高级选项" }));
    await user.type(
      screen.getByLabelText("Google OAuth Client ID"),
      "123.apps.googleusercontent.com"
    );
    await user.click(screen.getByRole("button", { name: "连接 Google 账号" }));

    expect(signInGoogleDrive).not.toHaveBeenCalled();
    expect(screen.getByRole("alert").textContent).toContain("OAuth Client Secret");
  });

  it("shows an inline error when authorization fails", async () => {
    signInGoogleDrive.mockRejectedValue(new Error("已取消 Google 账号授权"));
    const user = userEvent.setup();
    render(<Harness />);

    await user.click(screen.getByRole("button", { name: "连接 Google 账号" }));

    await waitFor(() => {
      expect(screen.getByRole("alert").textContent).toContain("已取消 Google 账号授权");
    });
    expect(screen.getByRole("button", { name: "连接 Google 账号" })).toBeTruthy();
  });

  it("reveals the custom client fields when the build has no built-in client", async () => {
    const user = userEvent.setup();
    render(<Harness builtinClientAvailable={false} />);

    expect(screen.getByLabelText("Google OAuth Client ID")).toBeTruthy();
    expect(screen.getByText(/Google Cloud Console/)).toBeTruthy();

    await user.click(screen.getByRole("button", { name: "连接 Google 账号" }));

    expect(signInGoogleDrive).not.toHaveBeenCalled();
    expect(screen.getByRole("alert").textContent).toContain("Client ID");
  });

  it("reveals the custom client fields when the flag flips after mount", () => {
    const { rerender } = render(<Harness builtinClientAvailable />);
    expect(screen.queryByLabelText("Google OAuth Client ID")).toBeNull();

    rerender(<Harness builtinClientAvailable={false} />);
    expect(screen.getByLabelText("Google OAuth Client ID")).toBeTruthy();
  });
});
