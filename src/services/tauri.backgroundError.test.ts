import { describe, expect, it, vi } from "vitest";
import { listenBackgroundError } from "./tauri";

describe("listenBackgroundError", () => {
  it("uses a no-op fallback outside the Tauri runtime", async () => {
    const handler = vi.fn();
    const unlisten = await listenBackgroundError(handler);

    expect(typeof unlisten).toBe("function");
    expect(() => unlisten()).not.toThrow();
    expect(handler).not.toHaveBeenCalled();
  });
});
