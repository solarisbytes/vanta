import { canonicalizeOverrides } from "@/lib/policyDraft";
import type {
  ApplyOverridesResult,
  AppSettings,
  AppUpdateProgress,
  AppUpdateStatus,
  BackgroundError,
  HealthFailoverEvent,
  CliProxyStatus,
  CoreUpdateStatus,
  DnsQueryResponse,
  EffectiveConfigPreview,
  DiagnosticEgressIpStage,
  GeodataStatus,
  GlobalShortcutActionStatus,
  ImportPreview,
  LanAddress,
  LeakCheckReport,
  LeakProtectionStatus,
  NodeHealthReport,
  NodeHealthSeries,
  LocalGeodataImportResult,
  NetworkDiagnosticsReport,
  NetworkSensorStatus,
  PendingDeepLink,
  ProfileAlertEvent,
  RemotePackPreview,
  RemoteSourceAlertEvent,
  RemoteSourceView,
  ProfileDiffSummary,
  ProtectionOverview,
  LogExport,
  MihomoConnectionsSnapshot,
  OverrideFileV2,
  OverridesUpdatedEvent,
  PolicyWorkspace,
  ComposeDiagnostics,
  ProfileComposition,
  ProfileFetchMode,
  ProfileMeta,
  MihomoProxiesView,
  ProxyMode,
  ProxyProviderSummary,
  RemoteSnapshotInfo,
  RestorePreview,
  RestoreResult,
  Rule,
  RuleProviderSummary,
  RuleItem,
  RuleTestPair,
  RuleTestResult,
  RuleVerifyReport,
  RuleWorkspace,
  RunningAppInfo,
  TargetRef,
  MihomoTrafficRate,
  MihomoMemoryUsage,
  RuntimeStatus,
  SettingsPatch,
  LogRecord,
  TrafficDay,
  TrafficDimensionRow,
  TrafficQuarter,
  TrafficQuarters,
  TrafficStats,
  UiState,
  UiStatePatch,
  BackupBackendConfig,
  BackupConfig,
  BackupConfigPatch,
  BackupResult,
  GDriveAuthResult,
} from "@/types/vanta";
import { localDateKey, parseLocalDateKey } from "@/lib/date";
import {
  CLASH_LINK_RE,
  REMOTE_URL_RE,
  decodeBase64Lines,
  summarizeNodeLines,
} from "@/lib/importPreview";
import type { TrayProxySummary } from "@/lib/traySummary";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

async function invokeCmd<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(cmd, args);
}

export async function getRuntimeStatus(): Promise<RuntimeStatus | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RuntimeStatus>("get_runtime_status");
}

export async function reportFrontendError(message: string): Promise<void> {
  if (!isTauriRuntime()) return;
  await invokeCmd<void>("report_frontend_error", { message });
}

export async function clearSafeMode(): Promise<RuntimeStatus | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RuntimeStatus>("clear_safe_mode");
}

export async function getNodeHealthReport(windowHours?: number): Promise<NodeHealthReport | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<NodeHealthReport>("get_node_health_report", { windowHours });
}

export async function getNodeHealthSamples(
  node: string,
  windowHours?: number,
  limit?: number
): Promise<NodeHealthSeries | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<NodeHealthSeries>("get_node_health_samples", { node, windowHours, limit });
}

/** Re-check system proxy/core state after sleep/wake or resume. */
export async function reconcileRuntime(): Promise<RuntimeStatus | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RuntimeStatus>("reconcile_runtime");
}

/** Push the selected leaf node and its observed latency to the native tray menu. */
export async function syncTraySummary(summary: TrayProxySummary): Promise<void> {
  if (!isTauriRuntime()) return;
  await invokeCmd<void>("update_tray_summary", {
    nodeName: summary.nodeName,
    delayMs: summary.delayMs,
  });
}

export async function startCore(): Promise<RuntimeStatus | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RuntimeStatus>("start_core");
}

export async function stopCore(): Promise<RuntimeStatus | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RuntimeStatus>("stop_core");
}

export async function restartCore(): Promise<RuntimeStatus | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RuntimeStatus>("restart_core");
}

export async function getSettings(): Promise<AppSettings | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<AppSettings>("get_settings");
}

export async function listRemoteSources(): Promise<RemoteSourceView[]> {
  if (!isTauriRuntime()) return [];
  return invokeCmd<RemoteSourceView[]>("list_remote_sources");
}

export async function previewRemotePack(url: string): Promise<RemotePackPreview | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RemotePackPreview>("preview_remote_pack", { url });
}

export async function previewRemoteSourceUpdate(id: string): Promise<RemotePackPreview | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RemotePackPreview>("preview_remote_source_update", { id });
}

export async function addRemoteSource(
  url: string,
  bindings: Record<string, TargetRef>,
  name?: string | null,
  priority?: number | null
): Promise<RemoteSourceView> {
  if (!isTauriRuntime()) throw new Error("Remote rule packs require the desktop app");
  return invokeCmd<RemoteSourceView>("add_remote_source", {
    url,
    name: name ?? null,
    bindings,
    priority: priority ?? null,
  });
}

export async function updateRemoteSource(
  id: string,
  bindings?: Record<string, TargetRef> | null
): Promise<RemoteSourceView> {
  if (!isTauriRuntime()) throw new Error("Remote rule packs require the desktop app");
  return invokeCmd<RemoteSourceView>("update_remote_source", {
    id,
    bindings: bindings ?? null,
  });
}

export async function setRemoteSourceBindings(
  id: string,
  bindings: Record<string, TargetRef>
): Promise<RemoteSourceView> {
  if (!isTauriRuntime()) throw new Error("Remote rule packs require the desktop app");
  return invokeCmd<RemoteSourceView>("set_remote_source_bindings", { id, bindings });
}

export async function setRemoteSourceEnabled(
  id: string,
  enabled: boolean
): Promise<RemoteSourceView> {
  if (!isTauriRuntime()) throw new Error("Remote rule packs require the desktop app");
  return invokeCmd<RemoteSourceView>("set_remote_source_enabled", { id, enabled });
}

export async function setRemoteSetEnabled(
  id: string,
  setId: string,
  enabled: boolean
): Promise<RemoteSourceView> {
  if (!isTauriRuntime()) throw new Error("Remote rule packs require the desktop app");
  return invokeCmd<RemoteSourceView>("set_remote_set_enabled", { id, setId, enabled });
}

export async function setRemoteSourcePriority(
  id: string,
  priority: number
): Promise<RemoteSourceView> {
  if (!isTauriRuntime()) throw new Error("Remote rule packs require the desktop app");
  return invokeCmd<RemoteSourceView>("set_remote_source_priority", { id, priority });
}

export async function removeRemoteSource(id: string): Promise<void> {
  if (!isTauriRuntime()) throw new Error("Remote rule packs require the desktop app");
  await invokeCmd<void>("remove_remote_source", { id });
}

export async function onRemoteSourcesChanged(
  handler: (sources: RemoteSourceView[]) => void
): Promise<() => void> {
  if (!isTauriRuntime()) return () => {};
  return listenEvent("remote-sources-changed", handler);
}

export async function onRemoteSourceAlert(
  handler: (alert: RemoteSourceAlertEvent) => void
): Promise<() => void> {
  if (!isTauriRuntime()) return () => {};
  return listenEvent("remote-source-alert", handler);
}

export async function getProtectionOverview(): Promise<ProtectionOverview | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<ProtectionOverview>("get_protection_overview");
}

export async function getLeakProtectionStatus(): Promise<LeakProtectionStatus | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<LeakProtectionStatus>("get_leak_protection_status");
}

export async function getEffectiveConfig(): Promise<EffectiveConfigPreview | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<EffectiveConfigPreview>("get_effective_config");
}

function demoGeodataStatus(): GeodataStatus {
  const updatedAt = Date.now() - 3 * 60 * 60 * 1000;
  return {
    autoUpdate: true,
    updateIntervalHours: 24,
    source: "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest",
    files: [
      {
        name: "geoip.metadb",
        label: "GeoIP",
        present: true,
        optional: false,
        sizeBytes: 8_518_834,
        updatedAt,
      },
      {
        name: "geosite.dat",
        label: "GeoSite",
        present: true,
        optional: false,
        sizeBytes: 4_375_652,
        updatedAt,
      },
      {
        name: "ASN.mmdb",
        label: "ASN",
        present: true,
        optional: true,
        sizeBytes: 9_112_934,
        updatedAt,
      },
    ],
  };
}

export async function getGeodataStatus(): Promise<GeodataStatus | null> {
  if (!isTauriRuntime()) return import.meta.env.DEV ? demoGeodataStatus() : null;
  return invokeCmd<GeodataStatus>("get_geodata_status");
}

export async function updateGeodata(): Promise<GeodataStatus | null> {
  if (!isTauriRuntime()) return import.meta.env.DEV ? demoGeodataStatus() : null;
  return invokeCmd<GeodataStatus>("update_geodata");
}

export async function importLocalGeodata(
  sourcePath: string
): Promise<LocalGeodataImportResult | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<LocalGeodataImportResult>("import_local_geodata", { sourcePath });
}

export async function getGlobalShortcutStatus(): Promise<GlobalShortcutActionStatus[]> {
  if (!isTauriRuntime()) return [];
  return invokeCmd<GlobalShortcutActionStatus[]>("get_global_shortcut_status");
}

function demoLeakCheckReport(): LeakCheckReport {
  return {
    checkedAt: Date.now(),
    tunEnabled: true,
    items: [
      { id: "tunMode", status: "pass", detail: null },
      { id: "systemDns", status: "pass", detail: "198.18.0.28" },
      {
        id: "upstreamDns",
        status: "pass",
        detail: "92.60.43.4 · JP · AS3258 xTom Japan Corporation",
      },
      {
        id: "ipv4Exit",
        status: "pass",
        detail: "194.50.154.129 · JP Tokyo · AS3258 xTom Japan Corporation",
      },
      { id: "ipv6Leak", status: "pass", detail: null },
    ],
  };
}

export async function runLeakCheck(): Promise<LeakCheckReport | null> {
  if (!isTauriRuntime()) return import.meta.env.DEV ? demoLeakCheckReport() : null;
  return invokeCmd<LeakCheckReport>("run_leak_check");
}

function demoNetworkSensorStatus(): NetworkSensorStatus {
  return {
    mixedPort: 7899,
    systemProxy: {
      available: true,
      enabled: true,
      host: "127.0.0.1",
      port: 7899,
      matchesVanta: true,
    },
    tun: {
      configured: false,
      coreRunning: false,
      runtimeEnabled: false,
      interfaceFound: false,
      interfaceName: null,
      interfaceAddress: null,
      supported: true,
    },
    terminal: {
      shell: "zsh",
      rcPath: "/Users/demo/.zshrc",
      rcExists: true,
      hasProxyExports: false,
      managedBlock: false,
    },
    tools: [
      {
        id: "git",
        state: "synced",
        supported: true,
        managed: true,
        configPath: "/Users/demo/.gitconfig",
        httpProxy: "http://127.0.0.1:7899",
        httpsProxy: "http://127.0.0.1:7899",
        detail: null,
      },
      {
        id: "npm",
        state: "off",
        supported: true,
        managed: false,
        configPath: "/Users/demo/.npmrc",
        httpProxy: null,
        httpsProxy: null,
        detail: null,
      },
      {
        id: "docker",
        state: "external",
        supported: true,
        managed: false,
        configPath: "/Users/demo/.docker/config.json",
        httpProxy: "http://127.0.0.1:8080",
        httpsProxy: "http://127.0.0.1:8080",
        detail: null,
      },
      {
        id: "homebrew",
        state: "off",
        supported: true,
        managed: false,
        configPath: "/Users/demo/.zshrc",
        httpProxy: null,
        httpsProxy: null,
        detail: null,
      },
    ],
    ownershipError: null,
    capturedAt: Date.now(),
  };
}

export async function getNetworkSensor(): Promise<NetworkSensorStatus | null> {
  if (!isTauriRuntime()) return import.meta.env.DEV ? demoNetworkSensorStatus() : null;
  return invokeCmd<NetworkSensorStatus>("get_network_sensor");
}

export async function applyCliProxy(
  tool: string,
  host: string
): Promise<NetworkSensorStatus | null> {
  if (!isTauriRuntime()) {
    if (!import.meta.env.DEV) return null;
    const status = demoNetworkSensorStatus();
    const url = `http://${host}:${status.mixedPort}`;
    return {
      ...status,
      tools: status.tools.map((item): CliProxyStatus =>
        item.id === tool
          ? {
              ...item,
              state: "synced",
              managed: true,
              httpProxy: url,
              httpsProxy: url,
              detail: null,
            }
          : item
      ),
    };
  }
  return invokeCmd<NetworkSensorStatus>("apply_cli_proxy", { tool, host });
}

export async function clearCliProxy(tool: string): Promise<NetworkSensorStatus | null> {
  if (!isTauriRuntime()) {
    if (!import.meta.env.DEV) return null;
    const status = demoNetworkSensorStatus();
    return {
      ...status,
      tools: status.tools.map((item): CliProxyStatus =>
        item.id === tool
          ? {
              ...item,
              state: "off",
              managed: false,
              httpProxy: null,
              httpsProxy: null,
              detail: null,
            }
          : item
      ),
    };
  }
  return invokeCmd<NetworkSensorStatus>("clear_cli_proxy", { tool });
}

export async function openLeakTestPage(): Promise<void> {
  if (!isTauriRuntime()) {
    window.open("https://ipleak.net/", "_blank", "noopener,noreferrer");
    return;
  }
  // External URLs are opened via the OS browser; the webview blocks new windows/navigation.
  await invokeCmd<void>("open_leak_test_page");
}

function demoCoreUpdateStatus(): CoreUpdateStatus {
  return {
    currentVersion: "v1.19.2",
    latestVersion: "v1.19.35",
    updateAvailable: true,
    autoUpdate: true,
    updateIntervalHours: 24,
    lastCheckedAt: Date.now() - 2 * 60 * 60 * 1000,
    managed: false,
    source: "https://api.github.com/repos/MetaCubeX/mihomo/releases/latest",
  };
}

export async function getCoreUpdateStatus(): Promise<CoreUpdateStatus | null> {
  if (!isTauriRuntime()) return import.meta.env.DEV ? demoCoreUpdateStatus() : null;
  return invokeCmd<CoreUpdateStatus>("get_core_update_status");
}

export async function updateCore(): Promise<CoreUpdateStatus | null> {
  if (!isTauriRuntime()) return import.meta.env.DEV ? demoCoreUpdateStatus() : null;
  return invokeCmd<CoreUpdateStatus>("update_core");
}

let demoAppUpdateInstalled = false;

function demoAppUpdateStatus(): AppUpdateStatus {
  return {
    currentVersion: "0.4.0",
    latestVersion: "0.4.1",
    updateAvailable: !demoAppUpdateInstalled,
    autoCheck: true,
    updateIntervalHours: 24,
    lastCheckedAt: Date.now() - 5 * 60 * 1000,
    releaseNotes:
      "- Added in-app software updates\n- Improved connection stability\n- Refined settings layout",
    releaseDate: Math.floor(Date.now() / 1000) - 24 * 60 * 60,
    restartRequired: demoAppUpdateInstalled,
    source: "https://github.com/solarisbytes/vanta/releases/latest/download/latest.json",
  };
}

export async function getAppUpdateStatus(): Promise<AppUpdateStatus | null> {
  if (!isTauriRuntime()) return import.meta.env.DEV ? demoAppUpdateStatus() : null;
  return invokeCmd<AppUpdateStatus>("get_app_update_status");
}

export async function checkAppUpdate(): Promise<AppUpdateStatus | null> {
  if (!isTauriRuntime()) return import.meta.env.DEV ? demoAppUpdateStatus() : null;
  return invokeCmd<AppUpdateStatus>("check_app_update");
}

export async function installAppUpdate(): Promise<AppUpdateStatus | null> {
  if (!isTauriRuntime()) {
    if (!import.meta.env.DEV) return null;
    demoAppUpdateInstalled = true;
    return demoAppUpdateStatus();
  }
  return invokeCmd<AppUpdateStatus>("install_app_update");
}

export async function restartApp(): Promise<void> {
  if (!isTauriRuntime()) {
    if (import.meta.env.DEV) demoAppUpdateInstalled = false;
    return;
  }
  await invokeCmd<void>("restart_app");
}

export async function saveSettings(patch: SettingsPatch): Promise<RuntimeStatus | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RuntimeStatus>("save_settings", { patch });
}

export async function getUiState(): Promise<UiState | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<UiState>("get_ui_state");
}

export async function patchUiState(patch: UiStatePatch): Promise<UiState | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<UiState>("patch_ui_state", { patch });
}

export async function syncProxyMode(mode: ProxyMode): Promise<RuntimeStatus | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RuntimeStatus>("set_proxy_mode", { mode });
}

export async function syncSystemProxy(enabled: boolean): Promise<RuntimeStatus | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RuntimeStatus>("set_system_proxy", { enabled });
}

export async function syncTunEnabled(enabled: boolean): Promise<RuntimeStatus | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RuntimeStatus>("set_tun_enabled", { enabled });
}

export async function syncLeakProtection(enabled: boolean): Promise<RuntimeStatus | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RuntimeStatus>("set_leak_protection", { enabled });
}

export async function syncLeakProtectionStrict(strict: boolean): Promise<RuntimeStatus | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RuntimeStatus>("set_leak_protection_strict", { strict });
}

export async function installService(): Promise<RuntimeStatus | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RuntimeStatus>("install_service");
}

export async function uninstallService(): Promise<RuntimeStatus | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RuntimeStatus>("uninstall_service");
}

type RawProfileMeta = Omit<ProfileMeta, "yamlPreview">;

function withYamlPreview(row: RawProfileMeta, yamlPreview = ""): ProfileMeta {
  return { ...row, yamlPreview };
}

export async function listProfiles(): Promise<ProfileMeta[] | null> {
  if (!isTauriRuntime()) return null;
  const rows = await invokeCmd<RawProfileMeta[]>("list_profiles");
  return rows.map((row) => withYamlPreview(row));
}

export async function inspectImportInput(text: string): Promise<ImportPreview | null> {
  if (!isTauriRuntime()) {
    const trimmed = text.trim();
    const invalid = (error: string): ImportPreview => ({
      kind: "invalid",
      nodeCount: 0,
      groupCount: 0,
      ruleCount: 0,
      protocolCounts: {},
      error,
    });
    const redact = (raw: string): string | null => {
      try {
        return new URL(raw).origin;
      } catch {
        return null;
      }
    };
    if (!trimmed) return invalid("Import input cannot be empty");
    if (CLASH_LINK_RE.test(trimmed)) {
      try {
        const parsed = new URL(trimmed);
        const target = parsed.searchParams.get("url");
        const sourceLabel = target ? redact(target) : null;
        if (target && REMOTE_URL_RE.test(target) && sourceLabel) {
          return {
            kind: "remoteUrl",
            remoteUrl: target,
            suggestedName: parsed.searchParams.get("name")?.trim() || undefined,
            sourceLabel,
            nodeCount: 0,
            groupCount: 0,
            ruleCount: 0,
            protocolCounts: {},
          };
        }
      } catch {
        // fall through to invalid
      }
      return invalid("Invalid clash:// deep link");
    }
    if (REMOTE_URL_RE.test(trimmed)) {
      const sourceLabel = redact(trimmed);
      if (!sourceLabel) return invalid("Invalid profile URL");
      return {
        kind: "remoteUrl",
        remoteUrl: trimmed,
        sourceLabel,
        nodeCount: 0,
        groupCount: 0,
        ruleCount: 0,
        protocolCounts: {},
      };
    }
    const nodeList = (lines: string[]): ImportPreview | null => {
      const summary = summarizeNodeLines(lines);
      if (!summary) return null;
      return {
        kind: "nodeList",
        nodeCount: summary.nodeCount,
        groupCount: 0,
        ruleCount: 0,
        protocolCounts: summary.protocolCounts,
      };
    };
    const base64NodeList = nodeList(decodeBase64Lines(trimmed));
    if (base64NodeList) return base64NodeList;
    const rawLines = trimmed
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter(Boolean);
    const rawNodeList = nodeList(rawLines);
    if (rawNodeList) return rawNodeList;
    return {
      kind: "clashYaml",
      yamlContent: text,
      nodeCount: 0,
      groupCount: 0,
      ruleCount: 0,
      protocolCounts: {},
    };
  }
  return invokeCmd<ImportPreview>("inspect_import_input", { text });
}

export async function inspectImportFile(path: string): Promise<ImportPreview | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<ImportPreview>("inspect_import_file", { path });
}

export async function takePendingDeepLink(): Promise<PendingDeepLink | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<PendingDeepLink | null>("take_pending_deep_link");
}

export async function importProfileUrl(
  url: string,
  name?: string,
  headers?: Record<string, string>,
  fetchMode?: ProfileFetchMode,
  importToken?: string | null
): Promise<ProfileMeta | null> {
  if (!isTauriRuntime()) return null;
  const row = await invokeCmd<RawProfileMeta>("import_profile_url", {
    url,
    name: name ?? null,
    headers: headers ?? null,
    fetchMode: fetchMode ?? null,
    importToken: importToken && importToken.length > 0 ? importToken : null,
  });
  return withYamlPreview(row);
}

export async function importProfileLocal(
  name: string,
  yaml: string,
  importToken?: string | null
): Promise<ProfileMeta | null> {
  if (!isTauriRuntime()) return null;
  const row = await invokeCmd<RawProfileMeta>("import_profile_local", {
    name,
    yaml,
    importToken: importToken && importToken.length > 0 ? importToken : null,
  });
  return withYamlPreview(row, yaml);
}

export async function importNodesAsProfile(
  name: string,
  input?: string,
  importToken?: string
): Promise<ProfileMeta | null> {
  if (!isTauriRuntime()) return null;
  const row = await invokeCmd<RawProfileMeta>("import_nodes_as_profile", {
    name,
    input: input && input.length > 0 ? input : null,
    importToken: importToken && importToken.length > 0 ? importToken : null,
  });
  return withYamlPreview(row);
}

export async function refreshProfile(id: string): Promise<ProfileMeta | null> {
  if (!isTauriRuntime()) return null;
  const row = await invokeCmd<RawProfileMeta>("refresh_profile", { id });
  return withYamlPreview(row);
}

export async function rollbackProfileToPrevious(
  id: string,
  disableAutoUpdate = false
): Promise<ProfileMeta | null> {
  if (!isTauriRuntime()) return null;
  const row = await invokeCmd<RawProfileMeta>("rollback_profile_to_previous", {
    id,
    disableAutoUpdate,
  });
  return withYamlPreview(row);
}

export async function listLanAddresses(): Promise<LanAddress[]> {
  if (!isTauriRuntime()) return [];
  return invokeCmd<LanAddress[]>("list_lan_addresses");
}

export async function activateProfile(id: string): Promise<RuntimeStatus | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RuntimeStatus>("activate_profile", { id });
}

export async function updateComposition(
  composition: ProfileComposition
): Promise<RuntimeStatus | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RuntimeStatus>("update_composition", { composition });
}

export async function getCompositionDiagnostics(): Promise<ComposeDiagnostics | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<ComposeDiagnostics>("get_composition_diagnostics");
}

export async function getProfileEditMeta(id: string): Promise<ProfileMeta | null> {
  if (!isTauriRuntime()) return null;
  const row = await invokeCmd<RawProfileMeta>("get_profile_edit_meta", { id });
  return withYamlPreview(row);
}

export async function getProfileYaml(id: string): Promise<string | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<string>("get_profile_yaml", { id });
}

export async function saveProfileYaml(id: string, yaml: string): Promise<ProfileMeta | null> {
  if (!isTauriRuntime()) return null;
  const row = await invokeCmd<RawProfileMeta>("save_profile_yaml", {
    id,
    yaml,
  });
  return withYamlPreview(row, yaml);
}

export async function deleteProfile(id: string): Promise<void> {
  if (!isTauriRuntime()) return;
  await invokeCmd<void>("delete_profile", { id });
}

export async function cloneProfileToLocal(id: string, name?: string): Promise<ProfileMeta | null> {
  if (!isTauriRuntime()) return null;
  const row = await invokeCmd<RawProfileMeta>("clone_profile_to_local", {
    id,
    name: name ?? null,
  });
  return withYamlPreview(row);
}

export async function updateProfileMeta(
  id: string,
  name: string,
  url?: string,
  headers?: Record<string, string>,
  fetchMode?: ProfileFetchMode
): Promise<ProfileMeta | null> {
  if (!isTauriRuntime()) return null;
  const row = await invokeCmd<RawProfileMeta>("update_profile_meta", {
    id,
    name,
    url: url ?? null,
    headers: headers ?? null,
    fetchMode: fetchMode ?? null,
  });
  return withYamlPreview(row);
}

let demoOverridesV2: OverrideFileV2 = { version: 2, policies: [], rules: [] };
let demoRevision = 0;

function demoPolicyWorkspace(): PolicyWorkspace {
  return {
    topology: {
      mainGroup: "PROXY",
      sources: [],
      syntheticGroups: [{ name: "PROXY", kind: "primary" }],
      groupNames: ["PROXY"],
      validTargets: ["COMPATIBLE", "DIRECT", "GLOBAL", "PASS", "PROXY", "REJECT", "REJECT-DROP"],
      staticNodes: ["HK 01", "HK 02", "JP 01", "SG 01", "US 01"],
      hasProxyProviders: false,
      proxyProviderKeys: [],
      groupMembers: { PROXY: ["HK 01", "JP 01", "SG 01", "US 01", "DIRECT"] },
      profileRulesByTarget: {
        PROXY: [{ condition: "MATCH", modifiers: [] }],
      },
    },
    diagnostics: [],
    claimedGroups: {},
    summaries: demoOverridesV2.policies.map((policy) => ({
      id: policy.id,
      name: policy.name,
      enabled: policy.enabled,
      matchedStaticNodes: [],
      matchedStaticCount: 0,
      ruleCount: demoOverridesV2.rules.filter(
        (rule) => rule.enabled && rule.target.kind === "policy" && rule.target.id === policy.id
      ).length,
      matchedRuleCount: policy.matchedRules?.length ?? 0,
      inheritedRuleCount: 0,
      mergedGroupTargets: [],
      placementParents: [],
      referencedByPolicies: [],
      shadowedBindings: [],
      fullyShadowed: false,
      unused: false,
    })),
    migrationReport: null,
  };
}

export async function getOverrides(): Promise<OverrideFileV2 | null> {
  if (!isTauriRuntime()) return canonicalizeOverrides(demoOverridesV2);
  const raw = await invokeCmd<OverrideFileV2>("get_overrides");
  return raw ? canonicalizeOverrides(raw) : null;
}

export async function getRuleWorkspace(): Promise<RuleWorkspace | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RuleWorkspace>("get_rule_workspace");
}

export async function getPolicyWorkspace(): Promise<PolicyWorkspace | null> {
  if (!isTauriRuntime()) return demoPolicyWorkspace();
  return invokeCmd<PolicyWorkspace>("get_policy_workspace");
}

export async function dismissMigrationReport(): Promise<void> {
  if (!isTauriRuntime()) return;
  await invokeCmd<void>("dismiss_migration_report");
}

export async function applyOverrides(
  draft: OverrideFileV2,
  source?: string
): Promise<ApplyOverridesResult | null> {
  if (!isTauriRuntime()) {
    demoOverridesV2 = draft;
    demoRevision += 1;
    const ws = demoPolicyWorkspace();
    return {
      applied: true,
      status: null,
      diagnostics: ws.diagnostics,
      summaries: ws.summaries,
      runtimeError: null,
      revision: demoRevision,
    };
  }
  return invokeCmd<ApplyOverridesResult>("apply_overrides", {
    draft,
    source: source ?? null,
  });
}

export async function testRuleMatch(input: string, rules?: Rule[]): Promise<RuleTestResult | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RuleTestResult>("test_rule_match", {
    input,
    rules: rules ?? null,
  });
}

/** One IPC round-trip for the rule preflight: the candidate rule alone and in the full draft. */
export async function testRuleMatchPreflight(
  input: string,
  ownRule: Rule,
  rules?: Rule[]
): Promise<RuleTestPair | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RuleTestPair>("test_rule_match_preflight", {
    input,
    ownRule,
    rules: rules ?? null,
  });
}

/** Probe the core's data plane to confirm a freshly applied structured rule actually matches connections. */
export async function verifyRuleEffect(
  rule: { condition: string; target: TargetRef; modifiers: string[] },
  probeHost?: string,
  closeExisting = true
): Promise<RuleVerifyReport | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RuleVerifyReport>("verify_rule_effect", {
    condition: rule.condition,
    target: rule.target,
    modifiers: rule.modifiers,
    probeHost: probeHost && probeHost.length > 0 ? probeHost : null,
    closeExisting,
  });
}

let demoTrafficCleared = false;

const DEMO_HOUR_WEIGHTS = [
  0.03, 0.02, 0.01, 0.01, 0.02, 0.08, 0.32, 0.75, 1.05, 1.2, 1.3, 1.45, 1.2, 0.95, 0.85, 0.9, 1.05,
  1.25, 1.45, 1.65, 1.8, 1.55, 1.05, 0.48,
];
const DEMO_QUARTER_SHAPE = [0.78, 0.94, 1.16, 1.12];

function demoTrafficStats(days: number): TrafficStats {
  const count = Math.max(1, Math.min(365, Math.floor(days)));
  const now = new Date();
  if (demoTrafficCleared) {
    return {
      days: Array.from({ length: count }, (_, index) => {
        const offset = count - 1 - index;
        return {
          day: localDateKey(new Date(now.getFullYear(), now.getMonth(), now.getDate() - offset)),
          upload: 0,
          download: 0,
        };
      }),
      host: [],
      egress: [],
      totalUpload: 0,
      totalDownload: 0,
    };
  }
  const dates: TrafficDay[] = [];
  for (let offset = count - 1; offset >= 0; offset -= 1) {
    const date = new Date(now.getFullYear(), now.getMonth(), now.getDate() - offset);
    const factor = 0.72 + ((offset * 37) % 13) / 24;
    dates.push({
      day: localDateKey(date),
      upload: Math.round(26_000_000 * factor),
      download: Math.round(382_000_000 * factor),
    });
  }
  const totalUpload = dates.reduce((sum, day) => sum + day.upload, 0);
  const totalDownload = dates.reduce((sum, day) => sum + day.download, 0);

  const dimensionRows = (seeds: Array<[string, number]>): TrafficDimensionRow[] =>
    seeds.map(([key, share]) => ({
      key,
      upload: Math.round(totalUpload * share),
      download: Math.round(totalDownload * share),
    }));

  return {
    days: dates,
    totalUpload,
    totalDownload,
    host: dimensionRows([
      ["cdn.example.com", 0.34],
      ["updates.example.net", 0.21],
      ["media.example.org", 0.16],
      ["api.example.com", 0.1],
      ["Other", 0.07],
    ]),
    egress: dimensionRows([
      ["Node A · Tokyo", 0.41],
      ["Node B · Singapore", 0.27],
      ["DIRECT", 0.13],
      ["Node C · Los Angeles", 0.09],
    ]),
    rule: dimensionRows([
      ["DOMAIN-SUFFIX,example.com", 0.44],
      ["DOMAIN-SUFFIX,example.net", 0.21],
      ["MATCH", 0.25],
    ]),
    process: dimensionRows([
      ["Google Chrome", 0.52],
      ["Terminal", 0.19],
      ["curl", 0.09],
    ]),
  };
}

function demoTrafficQuarters(day?: string): TrafficQuarters {
  const now = new Date();
  const today = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  const targetKey = day ?? localDateKey(today);
  const target = parseLocalDateKey(targetKey);
  const emptyQuarters = (): TrafficQuarter[] =>
    Array.from({ length: 96 }, (_, index) => ({
      startMinute: index * 15,
      upload: 0,
      download: 0,
    }));
  if (!target) {
    return { day: targetKey, quarters: emptyQuarters(), totalUpload: 0, totalDownload: 0 };
  }
  if (demoTrafficCleared || target > today) {
    return { day: targetKey, quarters: emptyQuarters(), totalUpload: 0, totalDownload: 0 };
  }

  const offset = Math.round((today.getTime() - target.getTime()) / 86_400_000);
  const factor = 0.72 + ((offset * 37) % 13) / 24;
  const dayUpload = Math.round(26_000_000 * factor);
  const dayDownload = Math.round(382_000_000 * factor);
  const lastActiveMinute = offset === 0 ? now.getHours() * 60 + now.getMinutes() : 23 * 60 + 45;
  const weights = Array.from({ length: 96 }, (_, index) => {
    if (index * 15 > lastActiveMinute) return 0;
    return DEMO_HOUR_WEIGHTS[Math.floor(index / 4)] * DEMO_QUARTER_SHAPE[index % 4];
  });
  const weightSum = weights.reduce((sum, weight) => sum + weight, 0);
  const quarters = emptyQuarters().map((item, index) => {
    if (weights[index] === 0 || weightSum === 0) return item;
    return {
      ...item,
      upload: Math.round((dayUpload * weights[index]) / weightSum),
      download: Math.round((dayDownload * weights[index]) / weightSum),
    };
  });
  return {
    day: targetKey,
    quarters,
    totalUpload: quarters.reduce((sum, item) => sum + item.upload, 0),
    totalDownload: quarters.reduce((sum, item) => sum + item.download, 0),
  };
}

export async function getTrafficStats(days = 30): Promise<TrafficStats> {
  if (!isTauriRuntime()) {
    return import.meta.env.DEV
      ? demoTrafficStats(days)
      : { days: [], host: [], egress: [], rule: [], process: [], totalUpload: 0, totalDownload: 0 };
  }
  return invokeCmd<TrafficStats>("get_traffic_stats", { days });
}

export async function listRunningApps(): Promise<RunningAppInfo[]> {
  if (!isTauriRuntime()) {
    return [];
  }
  return invokeCmd<RunningAppInfo[]>("list_running_apps");
}

export async function getTrafficQuarters(day?: string): Promise<TrafficQuarters> {
  if (!isTauriRuntime()) {
    return import.meta.env.DEV
      ? demoTrafficQuarters(day)
      : { day: day ?? localDateKey(new Date()), quarters: [], totalUpload: 0, totalDownload: 0 };
  }
  return invokeCmd<TrafficQuarters>("get_traffic_quarters", { day: day ?? null });
}

export async function clearTrafficStats(): Promise<void> {
  if (!isTauriRuntime()) {
    if (import.meta.env.DEV) demoTrafficCleared = true;
    return;
  }
  await invokeCmd<void>("clear_traffic_stats");
}

export async function getRecentLogs(limit = 500): Promise<LogRecord[] | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<LogRecord[]>("get_recent_logs", { limit });
}

export async function exportLogs(): Promise<LogExport | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<LogExport>("export_logs");
}

export async function clearLogs(): Promise<void> {
  if (!isTauriRuntime()) return;
  await invokeCmd<void>("clear_logs");
}

export async function getMihomoProxies(): Promise<MihomoProxiesView | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<MihomoProxiesView>("get_mihomo_proxies");
}

export async function getMihomoRules(): Promise<RuleItem[] | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RuleItem[]>("get_mihomo_rules");
}

export async function getMihomoRuleProviders(): Promise<RuleProviderSummary[] | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RuleProviderSummary[]>("get_mihomo_rule_providers");
}

export async function getMihomoProxyProviders(): Promise<ProxyProviderSummary[] | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<ProxyProviderSummary[]>("get_mihomo_proxy_providers");
}

export async function updateMihomoProxyProvider(name: string): Promise<void> {
  if (!isTauriRuntime()) return;
  await invokeCmd<void>("update_mihomo_proxy_provider", { name });
}

export async function healthcheckMihomoProxyProvider(name: string): Promise<void> {
  if (!isTauriRuntime()) return;
  await invokeCmd<void>("healthcheck_mihomo_proxy_provider", { name });
}

export async function updateMihomoRuleProvider(name: string): Promise<void> {
  if (!isTauriRuntime()) return;
  await invokeCmd<void>("update_mihomo_rule_provider", { name });
}

export async function unfixMihomoProxyGroup(groupName: string): Promise<void> {
  if (!isTauriRuntime()) return;
  await invokeCmd<void>("unfix_mihomo_proxy_group", { groupName });
}

export async function flushMihomoFakeipCache(): Promise<void> {
  if (!isTauriRuntime()) return;
  await invokeCmd<void>("flush_mihomo_fakeip_cache");
}

export async function queryMihomoDns(
  name: string,
  recordType = "A"
): Promise<DnsQueryResponse | null> {
  if (!isTauriRuntime()) {
    return import.meta.env.DEV
      ? {
          name,
          recordType,
          status: 0,
          isFakeIp: false,
          answers: [{ name, type: 1, ttl: 60, data: "1.1.1.1" }],
        }
      : null;
  }
  return invokeCmd<DnsQueryResponse>("query_mihomo_dns", { name, recordType });
}

export async function runNetworkDiagnostics(params: {
  target: string;
  probeNode?: string | null;
  skipDns?: boolean;
  skipRules?: boolean;
}): Promise<NetworkDiagnosticsReport | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<NetworkDiagnosticsReport>("run_network_diagnostics", {
    target: params.target,
    probeNode: params.probeNode ?? null,
    skipDns: params.skipDns ?? false,
    skipRules: params.skipRules ?? false,
  });
}

export async function runEgressDiagnostics(): Promise<DiagnosticEgressIpStage | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<DiagnosticEgressIpStage>("run_egress_diagnostics");
}

export async function selectMihomoProxy(groupName: string, nodeName: string): Promise<void> {
  if (!isTauriRuntime()) return;
  await invokeCmd<void>("select_mihomo_proxy", { groupName, nodeName });
}

export async function testMihomoNodeDelay(nodeName: string): Promise<number> {
  if (!isTauriRuntime()) return 0;
  return invokeCmd<number>("test_mihomo_node_delay", { nodeName });
}

export async function testMihomoGroupDelay(groupName: string): Promise<Record<string, number>> {
  if (!isTauriRuntime()) return {};
  return invokeCmd<Record<string, number>>("test_mihomo_group_delay", { groupName });
}

export async function closeMihomoConnection(id: string): Promise<void> {
  if (!isTauriRuntime()) return;
  await invokeCmd<void>("close_mihomo_connection", { id });
}

export async function closeAllMihomoConnections(): Promise<void> {
  if (!isTauriRuntime()) return;
  await invokeCmd<void>("close_all_mihomo_connections");
}

export async function getBackupConfig(): Promise<BackupConfig | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<BackupConfig>("get_backup_config");
}

export async function saveBackupConfig(patch: BackupConfigPatch): Promise<BackupConfig | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<BackupConfig>("save_backup_config", { patch });
}

export async function testBackupConnection(
  backend: BackupBackendConfig,
  secret?: string,
  channelId?: string
): Promise<void> {
  if (!isTauriRuntime()) return;
  await invokeCmd<void>("test_backup_connection", {
    channelId: channelId && channelId.length > 0 ? channelId : null,
    backend,
    secret: secret && secret.length > 0 ? secret : null,
  });
}

export async function signInGoogleDrive(
  clientId?: string,
  clientSecret?: string
): Promise<GDriveAuthResult | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<GDriveAuthResult>("backup_gdrive_sign_in", {
    clientId: clientId && clientId.length > 0 ? clientId : null,
    clientSecret: clientSecret && clientSecret.length > 0 ? clientSecret : null,
  });
}

export async function backupNow(
  channelId?: string,
  passphrase?: string
): Promise<BackupResult | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<BackupResult>("backup_now", {
    channelId: channelId && channelId.length > 0 ? channelId : null,
    passphrase: passphrase && passphrase.length > 0 ? passphrase : null,
  });
}

export async function listBackupSnapshots(channelId: string): Promise<RemoteSnapshotInfo[] | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RemoteSnapshotInfo[]>("backup_list_snapshots", { channelId });
}

export async function previewBackupRestore(
  channelId: string,
  fileName: string,
  overwriteExisting: boolean,
  passphrase?: string
): Promise<RestorePreview | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RestorePreview>("backup_preview_restore", {
    channelId,
    fileName,
    overwriteExisting,
    passphrase: passphrase && passphrase.length > 0 ? passphrase : null,
  });
}

export async function restoreBackupSnapshot(
  channelId: string,
  fileName: string,
  overwriteExisting: boolean,
  passphrase?: string
): Promise<RestoreResult | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RestoreResult>("backup_restore", {
    channelId,
    fileName,
    overwriteExisting,
    passphrase: passphrase && passphrase.length > 0 ? passphrase : null,
  });
}

async function listenEvent<T>(
  eventName: string,
  handler: (payload: T) => void
): Promise<() => void> {
  if (!isTauriRuntime()) return () => {};
  const { listen } = await import("@tauri-apps/api/event");
  return listen<T>(eventName, (event) => handler(event.payload));
}

export function listenBackupStatus(handler: (config: BackupConfig) => void): Promise<() => void> {
  return listenEvent("backup-status-changed", handler);
}

export function listenBackupFailed(handler: (message: string) => void): Promise<() => void> {
  return listenEvent("backup-failed", handler);
}

export function listenTrayActions(handler: (action: string) => void): Promise<() => void> {
  return listenEvent("tray-action", handler);
}

export function listenTrayError(handler: (message: string) => void): Promise<() => void> {
  return listenEvent("tray-error", handler);
}

export function listenBackgroundError(
  handler: (payload: BackgroundError) => void
): Promise<() => void> {
  return listenEvent("background-error", handler);
}

export function listenRuntimeStatus(handler: (status: RuntimeStatus) => void): Promise<() => void> {
  return listenEvent("runtime-status-changed", handler);
}

export function listenHealthFailover(
  handler: (event: HealthFailoverEvent) => void
): Promise<() => void> {
  return listenEvent("health-failover", handler);
}

export function listenConnectionsSnapshot(
  handler: (snapshot: MihomoConnectionsSnapshot) => void
): Promise<() => void> {
  return listenEvent("connections-snapshot", handler);
}

export function listenCoreLogs(handler: (line: string) => void): Promise<() => void> {
  return listenEvent("core-log", handler);
}

export function listenMihomoTraffic(
  handler: (rate: MihomoTrafficRate) => void
): Promise<() => void> {
  return listenEvent("mihomo-traffic", handler);
}

export function listenMihomoMemory(
  handler: (usage: MihomoMemoryUsage) => void
): Promise<() => void> {
  return listenEvent("mihomo-memory", handler);
}

export function listenProfilesUpdated(handler: () => void): Promise<() => void> {
  return listenEvent("profiles-updated", () => handler());
}

export function listenDeepLinkImport(handler: () => void): Promise<() => void> {
  return listenEvent("deep-link-import", () => handler());
}

/** Subscribe to native file drops; the handler receives dropped filesystem paths. */
export async function listenFileDrop(handler: (paths: string[]) => void): Promise<() => void> {
  if (!isTauriRuntime()) return () => {};
  const { getCurrentWebview } = await import("@tauri-apps/api/webview");
  return getCurrentWebview().onDragDropEvent((event) => {
    if (event.payload.type === "drop" && event.payload.paths.length > 0) {
      handler(event.payload.paths);
    }
  });
}

export function listenProfileRefreshBlocked(
  handler: (message: string) => void
): Promise<() => void> {
  return listenEvent("profile-refresh-blocked", handler);
}

export function listenProfileAlert(
  handler: (alert: ProfileAlertEvent) => void
): Promise<() => void> {
  return listenEvent("profile-alert", handler);
}

export function listenProfileDiff(
  handler: (diff: ProfileDiffSummary) => void
): Promise<() => void> {
  return listenEvent("profile-diff", handler);
}

export function listenGeodataUpdated(
  handler: (status: GeodataStatus) => void
): Promise<() => void> {
  return listenEvent("geodata-updated", handler);
}

export function listenCoreUpdateStatus(
  handler: (status: CoreUpdateStatus) => void
): Promise<() => void> {
  return listenEvent("core-update-status", handler);
}

export function listenAppUpdateStatus(
  handler: (status: AppUpdateStatus) => void
): Promise<() => void> {
  return listenEvent("app-update-status", handler);
}

export function listenAppUpdateProgress(
  handler: (progress: AppUpdateProgress) => void
): Promise<() => void> {
  return listenEvent("app-update-progress", handler);
}

export function listenOverridesUpdated(
  handler: (event: OverridesUpdatedEvent) => void
): Promise<() => void> {
  return listenEvent("overrides-updated", handler);
}
