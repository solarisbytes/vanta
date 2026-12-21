export type ProxyShellTemplateId = "sh" | "fish" | "powershell" | "git" | "npm" | "curl";

export const PROXY_SHELL_TEMPLATES = [
  { id: "sh", labelKey: "toolkit.templates.sh" },
  { id: "fish", labelKey: "toolkit.templates.fish" },
  { id: "powershell", labelKey: "toolkit.templates.powershell" },
  { id: "git", labelKey: "toolkit.templates.git" },
  { id: "npm", labelKey: "toolkit.templates.npm" },
  { id: "curl", labelKey: "toolkit.templates.curl" },
] as const;

export function buildProxyEnvSnippet(
  template: ProxyShellTemplateId,
  host: string,
  port: number
): string {
  const safeHost = host.trim() || "127.0.0.1";
  switch (template) {
    case "fish":
      return `set -gx https_proxy http://${safeHost}:${port}; set -gx http_proxy http://${safeHost}:${port}; set -gx all_proxy socks5://${safeHost}:${port}`;
    case "powershell":
      return `$env:HTTPS_PROXY="http://${safeHost}:${port}"; $env:HTTP_PROXY="http://${safeHost}:${port}"; $env:ALL_PROXY="socks5://${safeHost}:${port}"`;
    case "git":
      return `git config --global http.proxy http://${safeHost}:${port} && git config --global https.proxy http://${safeHost}:${port}`;
    case "npm":
      return `npm config set proxy http://${safeHost}:${port} && npm config set https-proxy http://${safeHost}:${port}`;
    case "curl":
      return `curl -x http://${safeHost}:${port} https://api.ipify.org`;
    case "sh":
    default:
      return `export https_proxy=http://${safeHost}:${port} http_proxy=http://${safeHost}:${port} all_proxy=socks5://${safeHost}:${port}`;
  }
}

/**
 * Build the LAN QR code payload containing strictly the proxy host and port.
 * Never includes controller addresses or bearer secrets.
 */
export function buildLanProxyQrPayload(host: string, port: number): string {
  const safeHost = host.trim();
  return `http://${safeHost}:${port}`;
}
