import { tauriDemo, type DemoRuleWorkspaceContext } from "@/dev/tauriDemo";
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
import { localDateKey } from "@/lib/date";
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
  if (!isTauriRuntime()) throw new Error("Remote rules require the desktop app");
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
  if (!isTauriRuntime()) throw new Error("Remote rules require the desktop app");
  return invokeCmd<RemoteSourceView>("update_remote_source", {
    id,
    bindings: bindings ?? null,
  });
}

export async function setRemoteSourceBindings(
  id: string,
  bindings: Record<string, TargetRef>
): Promise<RemoteSourceView> {
  if (!isTauriRuntime()) throw new Error("Remote rules require the desktop app");
  return invokeCmd<RemoteSourceView>("set_remote_source_bindings", { id, bindings });
}

export async function setRemoteSourceEnabled(
  id: string,
  enabled: boolean
): Promise<RemoteSourceView> {
  if (!isTauriRuntime()) throw new Error("Remote rules require the desktop app");
  return invokeCmd<RemoteSourceView>("set_remote_source_enabled", { id, enabled });
}

export async function setRemoteSetEnabled(
  id: string,
  setId: string,
  enabled: boolean
): Promise<RemoteSourceView> {
  if (!isTauriRuntime()) throw new Error("Remote rules require the desktop app");
  return invokeCmd<RemoteSourceView>("set_remote_set_enabled", { id, setId, enabled });
}

export async function setRemoteSourcePriority(
  id: string,
  priority: number
): Promise<RemoteSourceView> {
  if (!isTauriRuntime()) throw new Error("Remote rules require the desktop app");
  return invokeCmd<RemoteSourceView>("set_remote_source_priority", { id, priority });
}

export async function removeRemoteSource(id: string): Promise<void> {
  if (!isTauriRuntime()) throw new Error("Remote rules require the desktop app");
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

export async function getGeodataStatus(): Promise<GeodataStatus | null> {
  if (!isTauriRuntime()) return import.meta.env.DEV ? tauriDemo.geodataStatus() : null;
  return invokeCmd<GeodataStatus>("get_geodata_status");
}

export async function updateGeodata(): Promise<GeodataStatus | null> {
  if (!isTauriRuntime()) return import.meta.env.DEV ? tauriDemo.geodataStatus() : null;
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

export async function runLeakCheck(): Promise<LeakCheckReport | null> {
  if (!isTauriRuntime()) return import.meta.env.DEV ? tauriDemo.leakCheckReport() : null;
  return invokeCmd<LeakCheckReport>("run_leak_check");
}

export async function getNetworkSensor(): Promise<NetworkSensorStatus | null> {
  if (!isTauriRuntime()) return import.meta.env.DEV ? tauriDemo.networkSensorStatus() : null;
  return invokeCmd<NetworkSensorStatus>("get_network_sensor");
}

export async function applyCliProxy(
  tool: string,
  host: string
): Promise<NetworkSensorStatus | null> {
  if (!isTauriRuntime()) {
    if (!import.meta.env.DEV) return null;
    const status = tauriDemo.networkSensorStatus();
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
    const status = tauriDemo.networkSensorStatus();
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

export async function getCoreUpdateStatus(): Promise<CoreUpdateStatus | null> {
  if (!isTauriRuntime()) return import.meta.env.DEV ? tauriDemo.coreUpdateStatus() : null;
  return invokeCmd<CoreUpdateStatus>("get_core_update_status");
}

export async function updateCore(): Promise<CoreUpdateStatus | null> {
  if (!isTauriRuntime()) return import.meta.env.DEV ? tauriDemo.coreUpdateStatus() : null;
  return invokeCmd<CoreUpdateStatus>("update_core");
}

export async function getAppUpdateStatus(): Promise<AppUpdateStatus | null> {
  if (!isTauriRuntime()) return import.meta.env.DEV ? tauriDemo.appUpdateStatus() : null;
  return invokeCmd<AppUpdateStatus>("get_app_update_status");
}

export async function checkAppUpdate(): Promise<AppUpdateStatus | null> {
  if (!isTauriRuntime()) return import.meta.env.DEV ? tauriDemo.appUpdateStatus() : null;
  return invokeCmd<AppUpdateStatus>("check_app_update");
}

export async function installAppUpdate(): Promise<AppUpdateStatus | null> {
  if (!isTauriRuntime()) {
    if (!import.meta.env.DEV) return null;
    tauriDemo.setAppUpdateInstalled(true);
    return tauriDemo.appUpdateStatus();
  }
  return invokeCmd<AppUpdateStatus>("install_app_update");
}

export async function restartApp(): Promise<void> {
  if (!isTauriRuntime()) {
    if (import.meta.env.DEV) tauriDemo.setAppUpdateInstalled(false);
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

export async function getOverrides(): Promise<OverrideFileV2 | null> {
  if (!isTauriRuntime()) return tauriDemo.overrides();
  const raw = await invokeCmd<OverrideFileV2>("get_overrides");
  return raw ? canonicalizeOverrides(raw) : null;
}

export async function getRuleWorkspace(): Promise<RuleWorkspace | null> {
  if (!isTauriRuntime()) return null;
  return invokeCmd<RuleWorkspace>("get_rule_workspace");
}

export async function getPolicyWorkspace(
  demoContext?: DemoRuleWorkspaceContext
): Promise<PolicyWorkspace | null> {
  if (!isTauriRuntime()) return tauriDemo.policyWorkspace(demoContext);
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
    const revision = tauriDemo.applyOverrides(draft);
    const ws = tauriDemo.policyWorkspace();
    return {
      applied: true,
      status: null,
      diagnostics: ws.diagnostics,
      summaries: ws.summaries,
      runtimeError: null,
      revision,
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

export async function getTrafficStats(days = 30): Promise<TrafficStats> {
  if (!isTauriRuntime()) {
    return import.meta.env.DEV
      ? tauriDemo.trafficStats(days)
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
      ? tauriDemo.trafficQuarters(day)
      : { day: day ?? localDateKey(new Date()), quarters: [], totalUpload: 0, totalDownload: 0 };
  }
  return invokeCmd<TrafficQuarters>("get_traffic_quarters", { day: day ?? null });
}

export async function clearTrafficStats(): Promise<void> {
  if (!isTauriRuntime()) {
    if (import.meta.env.DEV) tauriDemo.clearTrafficStats();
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
