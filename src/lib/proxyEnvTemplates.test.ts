import { describe, expect, it } from "vitest";
import { buildLanProxyQrPayload, buildProxyEnvSnippet } from "./proxyEnvTemplates";

describe("proxyEnvTemplates", () => {
  it("builds shell snippets linked to host and port", () => {
    expect(buildProxyEnvSnippet("sh", "127.0.0.1", 7897)).toContain(
      "export https_proxy=http://127.0.0.1:7897"
    );
    expect(buildProxyEnvSnippet("fish", "192.168.1.10", 7898)).toContain(
      "set -gx https_proxy http://192.168.1.10:7898"
    );
    expect(buildProxyEnvSnippet("powershell", "127.0.0.1", 7897)).toContain(
      '$env:HTTPS_PROXY="http://127.0.0.1:7897"'
    );
    expect(buildProxyEnvSnippet("git", "127.0.0.1", 7897)).toContain(
      "git config --global http.proxy http://127.0.0.1:7897"
    );
    expect(buildProxyEnvSnippet("npm", "127.0.0.1", 7897)).toContain(
      "npm config set proxy http://127.0.0.1:7897"
    );
    expect(buildProxyEnvSnippet("curl", "127.0.0.1", 7897)).toContain(
      "curl -x http://127.0.0.1:7897"
    );
  });

  it("builds LAN QR payload with host and port only (no secrets)", () => {
    const payload = buildLanProxyQrPayload("192.168.1.20", 7897);
    expect(payload).toBe("http://192.168.1.20:7897");
    expect(payload).not.toContain("secret");
    expect(payload).not.toContain("token");
  });
});
