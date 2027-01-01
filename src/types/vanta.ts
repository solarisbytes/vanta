export type PageId =
  | "dashboard"
  | "proxies"
  | "policies"
  | "profiles"
  | "connections"
  | "traffic"
  | "rules"
  | "logs"
  | "settings";

export type ProxyMode = "rule" | "global" | "direct";
export type ThemeMode = "system" | "light" | "dark";
export type LanguagePreference = "system" | "zh-CN" | "en-US";
export type AppLanguage = Exclude<LanguagePreference, "system">;
export type LogLevel = "debug" | "info" | "warning" | "error";
export type CoreLogLevel = "error" | "warning" | "info" | "debug";

export interface AppMeta {
  appName: string;
  version: string;
  platform: string;
  arch: string;
  mihomoBundled: boolean;
  mihomoPath?: string | null;
}

export type CompositionSourceMode = "full" | "nodes-only";

export interface CompositionSource {
  profileId: string;
  mode: CompositionSourceMode;
  dialerProxy?: GroupTargetRef | null;
}

export interface ProfileComposition {
  sources: CompositionSource[];
}

export interface ComposeRename {
  kind: string;
  sourceProfileId: string;
  sourceLabel: string;
  original: string;
  renamed: string;
}

export interface ComposeDiagnostics {
  sourceCount: number;
  proxyCount: number;
  groupCount: number;
  ruleCount: number;
  renames: ComposeRename[];
  multiFullWarning: boolean;
  syntheticGroups: SyntheticGroup[];
  warnings?: LocalizedDiagnostic[];
}

export interface AppSettings {
  mixedPort: number;
  allowLan: boolean;
  ipv6: boolean;
  mode: ProxyMode;
  systemProxy: boolean;
  tunEnabled: boolean;
  leakProtectionEnabled: boolean;
  leakProtectionStrict: boolean;
  controllerPort: number;
  bypassList: string;
  autostart: boolean;
  silentStart: boolean;
  traySpeed: boolean;
  findProcessMode: FindProcessMode;
  activeProfileId?: string | null;
  composition?: ProfileComposition;
  filterInfoNodes: boolean;
  infoNodeBlocklist: string[];
  autoTestOnStartup: boolean;
  autoTestOnEnter: boolean;
  autoTestIntervalMin: number;
  autoUpdateProfiles: boolean;
  profileUpdateIntervalHours: number;
  geodataAutoUpdate: boolean;
  geodataUpdateIntervalHours: number;
  coreAutoUpdate: boolean;
  coreUpdateIntervalHours: number;
  remoteRulesAutoUpdate: boolean;
  remoteRulesUpdateIntervalHours: number;
  appAutoCheck: boolean;
  appAutoCheckIntervalHours: number;
  logRetentionDays: number;
  coreLogLevel: CoreLogLevel;
  autoSelectFastest: boolean;
  autoFailoverEnabled: boolean;
  tunDnsPolicy: TunDnsPolicy;
  tunDnsNameservers: string;
  tunStack: TunStack;
  tunStrictRoute: boolean;
  bypassEntries: BypassEntry[];
  delayTestUrl: string;
  pinnedTrayGroups: string[];
  globalShortcuts: GlobalShortcutSettings;
}

export interface GlobalShortcutSettings {
  toggleSystemProxy: string | null;
  toggleTun: string | null;
  cycleMode: string | null;
  toggleWindow: string | null;
}

export interface GlobalShortcutActionStatus {
  action: keyof GlobalShortcutSettings;
  shortcut: string | null;
  registered: boolean;
  error: string | null;
}

export interface ProfileAlertEvent {
  profileId: string;
  profileName: string;
  kind: "usage" | "expiry";
  title: string;
  body: string;
}

export interface RemoteSourceAlertEvent {
  sourceId: string;
  sourceName: string;
  category: string;
  title: string;
  body: string;
}

export type RemoteRuleBehavior = "domain" | "ipcidr" | "classical";
export type RemoteRuleFormat = "yaml" | "text" | "mrs";
export type RemoteSourceStatus = "idle" | "ok" | "stale" | "error";

export interface RemoteSlot {
  id: string;
  name?: string | null;
}

export interface RemoteSourceError {
  code: string;
  message: string;
  at: number;
}

export interface RemoteSetView {
  id: string;
  name?: string | null;
  behavior: RemoteRuleBehavior;
  format: RemoteRuleFormat;
  intent: string;
  enabled: boolean;
  intervalHours?: number | null;
  entryCount?: number | null;
  snapshotSha256?: string | null;
  previousSha256?: string | null;
  snapshotBytes?: number | null;
  fetchedAt?: number | null;
  url: string;
}

export interface RemoteSourceView {
  id: string;
  name: string;
  manifestUrl: string;
  enabled: boolean;
  priority: number;
  bindings: Record<string, TargetRef>;
  slots: RemoteSlot[];
  status: RemoteSourceStatus;
  lastError?: RemoteSourceError | null;
  lastCheckedAt?: number | null;
  lastSuccessAt?: number | null;
  sets: RemoteSetView[];
  diagnostics: LocalizedDiagnostic[];
}

export interface RemoteSetPreview {
  id: string;
  name?: string | null;
  behavior: RemoteRuleBehavior;
  format: RemoteRuleFormat;
  intent: string;
  intervalHours?: number | null;
  pinnedSha256?: string | null;
  url: string;
}

export interface RemotePackPreview {
  name: string;
  version?: string | null;
  updatedAt?: string | null;
  slots: RemoteSlot[];
  sets: RemoteSetPreview[];
  diagnostics: LocalizedDiagnostic[];
}

/** Payload of the `background-error` event emitted by scheduler/background tasks. */
export interface BackgroundError {
  source: string;
  message: string;
}

export interface HealthFailoverEvent {
  group: string;
  from: string;
  to: string;
}

export type TunDnsPolicy = "leak_safe" | "custom" | "profile";

export type TunStack = "mixed" | "system" | "gvisor";

export type BypassEntry = { kind: "cidr"; value: string } | { kind: "domainSuffix"; value: string };

export type ProfileFetchMode = "direct" | "proxy" | "auto";

export type ImportKind = "remoteUrl" | "clashYaml" | "nodeList" | "invalid";

export interface ImportPreview {
  kind: ImportKind;
  sourceLabel?: string | null;
  remoteUrl?: string | null;
  suggestedName?: string | null;
  yamlContent?: string | null;
  importToken?: string | null;
  nodeCount: number;
  groupCount: number;
  ruleCount: number;
  protocolCounts: Record<string, number>;
  error?: string | null;
}

export interface PendingDeepLink {
  url: string;
  name?: string | null;
  sourceLabel: string;
}

export type FindProcessMode = "off" | "strict" | "always";

export type SettingsPatch = Partial<
  Omit<
    AppSettings,
    "activeProfileId" | "composition" | "leakProtectionEnabled" | "leakProtectionStrict"
  >
>;

export interface UiState {
  theme: ThemeMode;
  language: LanguagePreference;
  sidebarCollapsed: boolean;
  activePage: PageId;
  onboardingCompleted: boolean;
}

export type UiStatePatch = Partial<UiState>;

export interface GeodataFileStatus {
  name: string;
  label: string;
  present: boolean;
  /** Optional databases are downloaded on demand when a profile references them. */
  optional: boolean;
  sizeBytes: number;
  /** epoch ms, 0 when the file is missing */
  updatedAt: number;
}

export interface GeodataStatus {
  files: GeodataFileStatus[];
  autoUpdate: boolean;
  updateIntervalHours: number;
  source: string;
}

export interface LocalGeodataImportResult {
  fileName: string;
  status: GeodataStatus;
}

export interface EffectiveDnsConfig {
  mode: "disabled" | "fake-ip" | "redir-host" | string;
  ipv6: boolean;
  tunHijack: boolean;
  tunStack: string | null;
  tunDnsMode: string | null;
  nameservers: string[];
  dnsPolicy: TunDnsPolicy | "profile";
  /** TUN has replaced profile DNS with the leak-safe resolver. */
  policyOverridden: boolean;
  /** Validated custom upstreams applied under the `custom` policy. */
  customApplied: string[];
  /** Custom entries dropped because they are not encrypted DNS or exceed the 8-entry cap. */
  customRejected: string[];
  /** `custom` policy is selected but every entry was rejected, so leak-safe upstreams are used. */
  customFallback: boolean;
  /** DNS-only YAML, without proxy credentials or controller secrets. */
  dnsYaml: string;
}

export interface EffectiveConfigField {
  key: string;
  effective: string;
  profile: string | null;
  source: "app_setting" | "profile" | "leak_protection" | "custom_override" | string;
  overridden: boolean;
}

export interface EffectiveTunConfig {
  enabled: boolean;
  stack: string | null;
  autoRoute: boolean;
  autoDetectInterface: boolean;
  strictRoute: boolean;
  routeExcludeAddress: string[];
  dnsMode: string | null;
  dnsHijack: string[];
}

export interface EffectiveRuleSummary {
  custom: number;
  remote: number;
  profile: number;
  implicit: number;
  /** Leak-protection guard rules injected ahead of custom rules. */
  guard: number;
  total: number;
}

export interface EffectiveOverrideSummary {
  customGroups: string[];
  customRules: number;
}

export interface EffectiveConfigPreview {
  fields: EffectiveConfigField[];
  tun: EffectiveTunConfig;
  dns: EffectiveDnsConfig;
  rules: EffectiveRuleSummary;
  overrides: EffectiveOverrideSummary;
  redactedYaml: string;
}

export interface CoreUpdateStatus {
  /** Version tag of the binary in use (from `mihomo -v`), null when not executable. */
  currentVersion: string | null;
  /** Latest version tag seen in the last successful release check. */
  latestVersion: string | null;
  updateAvailable: boolean;
  autoUpdate: boolean;
  updateIntervalHours: number;
  /** Epoch ms of the last successful check, 0 when never checked. */
  lastCheckedAt: number;
  /** True when the active binary is the self-updated copy in the app data dir. */
  managed: boolean;
  source: string;
}

export interface AppUpdateStatus {
  currentVersion: string;
  latestVersion: string | null;
  updateAvailable: boolean;
  autoCheck: boolean;
  updateIntervalHours: number;
  /** Epoch ms of the last successful check, 0 when never checked. */
  lastCheckedAt: number;
  releaseNotes: string | null;
  /** Release publication time, epoch seconds. */
  releaseDate: number | null;
  restartRequired: boolean;
  source: string;
}

export interface AppUpdateProgress {
  stage: "downloading" | "installing";
  version: string;
  downloaded: number;
  total: number | null;
}

export interface RuntimeStatus {
  coreRunning: boolean;
  /** Epoch ms when the current core process started; null while stopped. */
  coreStartedAt?: number | null;
  coreVersion: string;
  binaryFound: boolean;
  binaryPath?: string | null;
  /** Observed mode from Mihomo, or the desired mode when the core is stopped. */
  observedMode: ProxyMode;
  /** User-desired proxy mode persisted in settings. */
  desiredMode: ProxyMode;
  systemProxy: boolean;
  /** User-desired system proxy intent persisted in settings. */
  desiredSystemProxy?: boolean;
  tunEnabled: boolean;
  tunSupported: boolean;
  leakProtectionEnabled: boolean;
  serviceInstalled: boolean;
  serviceRunning: boolean;
  serviceVersion: string | null;
  serviceCompatible: boolean;
  /** Installed service core differs from the app-managed core; reinstall to sync. */
  serviceCoreOutdated?: boolean;
  mixedPort: number;
  controllerAddr: string;
  lastError?: string | null;
  storageWarning?: string | null;
}

export type NodeHealthSource = "scheduled" | "group" | "manual";

export interface NodeHealthGroupShare {
  group: string;
  sampleCount: number;
  /** 0..1 */
  successRate: number;
}

export interface NodeHealthNode {
  node: string;
  sampleCount: number;
  /** 0..1 */
  successRate: number;
  lastDelayMs: number | null;
  p95DelayMs: number | null;
  jitterMs: number | null;
  /** Epoch ms. */
  lastOkAt: number | null;
  consecutiveFailures: number;
  groups: NodeHealthGroupShare[];
}

export interface NodeHealthReport {
  generatedAt: number;
  windowHours: number;
  /** Already sorted worst-first by the backend. */
  nodes: NodeHealthNode[];
}

export interface NodeHealthSample {
  /** Epoch ms. */
  ts: number;
  delayMs: number | null;
  ok: boolean;
  source: NodeHealthSource;
  /** A manual node test uses the literal group "manual". */
  group: string;
}

export interface NodeHealthSeries {
  node: string;
  windowHours: number;
  /** Samples in the window before downsampling. */
  total: number;
  /** Ascending ts, server-downsampled to <= limit. */
  samples: NodeHealthSample[];
  /** Most recent first, capped at 20. */
  failures: NodeHealthSample[];
}

export type CliProxyState = "off" | "synced" | "external" | "unsupported";

export interface CliProxyStatus {
  id: string;
  state: CliProxyState;
  supported: boolean;
  managed: boolean;
  configPath: string | null;
  httpProxy: string | null;
  httpsProxy: string | null;
  detail: string | null;
}

export interface SystemProxyObserved {
  available: boolean;
  enabled: boolean;
  host: string;
  port: number;
  matchesVanta: boolean;
}

export interface TunSensorStatus {
  configured: boolean;
  coreRunning: boolean;
  runtimeEnabled: boolean;
  interfaceFound: boolean;
  interfaceName: string | null;
  interfaceAddress: string | null;
  supported: boolean;
}

export interface TerminalEnvStatus {
  shell: string;
  rcPath: string | null;
  rcExists: boolean;
  hasProxyExports: boolean;
  managedBlock: boolean;
}

export interface NetworkSensorStatus {
  mixedPort: number;
  systemProxy: SystemProxyObserved;
  tun: TunSensorStatus;
  terminal: TerminalEnvStatus;
  tools: CliProxyStatus[];
  ownershipError: string | null;
  capturedAt: number;
}

export type LeakCheckStatus = "pass" | "warn" | "fail" | "info";
export type LeakCheckItemId = "tunMode" | "systemDns" | "upstreamDns" | "ipv4Exit" | "ipv6Leak";

export interface LeakCheckItem {
  id: LeakCheckItemId;
  status: LeakCheckStatus;
  /** Technical values (IPs, regions, resolver hosts) for display. */
  detail?: string | null;
}

export interface LeakCheckReport {
  /** Epoch ms when the check completed. */
  checkedAt: number;
  tunEnabled: boolean;
  items: LeakCheckItem[];
}

export type LeakProtectionState = "off" | "active" | "degraded";
export type LeakProtectionCheckId = "core" | "tun" | "dns" | "rules" | "strictRoute" | "bypass";

export interface LeakProtectionCheck {
  id: LeakProtectionCheckId;
  passed: boolean;
}

export interface LeakProtectionStatus {
  enabled: boolean;
  state: LeakProtectionState;
  /** Local evidence from the running core and synthesized runtime config. */
  checks: LeakProtectionCheck[];
}

export interface ProtectionOverview {
  dns: EffectiveDnsConfig;
  protection: LeakProtectionStatus;
}

export type BuiltinTarget = "DIRECT" | "REJECT" | "REJECT-DROP" | "PASS" | "COMPATIBLE" | "GLOBAL";

export type ProfileGroupRef =
  | { kind: "mainGroup" }
  | { kind: "profileDefault"; profileId: string }
  | { kind: "profileGroup"; profileId: string; group: string };

export type GroupTargetRef = { kind: "policy"; id: string } | ProfileGroupRef;

export type TargetRef = GroupTargetRef | { kind: "builtin"; name: BuiltinTarget };

export type NodeRef = { kind: "node"; name: string } | { kind: "policy"; id: string };

export type Egress =
  | {
      kind: "filter";
      include: string[];
      exclude: string[];
      customFilter?: string | null;
      customExclude?: string | null;
    }
  | { kind: "manual"; nodes: NodeRef[] };

export type Scheduler =
  | { kind: "select" }
  | { kind: "url-test"; interval: number; tolerance: number; url?: string | null }
  | { kind: "fallback"; interval: number; url?: string | null }
  | { kind: "load-balance"; interval: number; url?: string | null };

export type PlacementPosition =
  { kind: "first" } | { kind: "last" } | { kind: "index"; index: number };

export interface Placement {
  parent: GroupTargetRef;
  position: PlacementPosition;
}

export interface ProfileRuleBinding {
  condition: string;
  modifiers: string[];
}

export interface Policy {
  id: string;
  name: string;
  enabled: boolean;
  egress: Egress;
  scheduler: Scheduler;
  mergedGroups: ProfileGroupRef[];
  matchedRules: ProfileRuleBinding[];
  placements: Placement[];
}

export interface Rule {
  id: string;
  condition: string;
  target: TargetRef;
  modifiers: string[];
  enabled: boolean;
  note?: string | null;
}

export interface OverrideFileV2 {
  version: 2;
  policies: Policy[];
  rules: Rule[];
}

export type DiagnosticSeverity = "error" | "warning";

export interface DiagnosticOwner {
  kind: "policy" | "rule" | "runtime" | string;
  id: string;
}

export interface LocalizedDiagnostic {
  code: string;
  severity: DiagnosticSeverity;
  owner: DiagnosticOwner;
  field?: string | null;
  params: Record<string, string>;
  message: string;
}

export interface ProfileRuleEntry {
  condition: string;
  modifiers: string[];
}

/** A group that exists only because the composer synthesized it. */
export interface SyntheticGroup {
  name: string;
  kind: "primary" | "dedicated" | string;
  profileId?: string | null;
  label?: string | null;
}

/** A source-relative group name and the final composed name it resolved to. */
export interface InspectedGroup {
  original: string;
  resolved: string;
}

export interface InspectedSource {
  profileId: string;
  label: string;
  mode: CompositionSourceMode;
  exitGroup: string | null;
  groups: InspectedGroup[];
  proxies: string[];
}

export interface PolicyTopology {
  mainGroup: string;
  sources: InspectedSource[];
  syntheticGroups: SyntheticGroup[];
  groupNames: string[];
  validTargets: string[];
  staticNodes: string[];
  hasProxyProviders: boolean;
  proxyProviderKeys: string[];
  groupMembers: Record<string, string[]>;
  profileRulesByTarget: Record<string, ProfileRuleEntry[]>;
}

export interface ShadowedBinding {
  kind: "mergedGroup" | "matchedRule" | "customRule" | string;
  label: string;
  shadowedByPolicyId: string;
  shadowedByPolicyName: string;
}

export interface CompiledPolicySummary {
  id: string;
  name: string;
  enabled: boolean;
  matchedStaticNodes: string[];
  matchedStaticCount: number;
  ruleCount: number;
  matchedRuleCount: number;
  inheritedRuleCount: number;
  mergedGroupTargets: string[];
  placementParents: string[];
  referencedByPolicies: string[];
  shadowedBindings: ShadowedBinding[];
  fullyShadowed: boolean;
  unused: boolean;
}

export interface PolicyWorkspace {
  topology: PolicyTopology;
  diagnostics: LocalizedDiagnostic[];
  summaries: CompiledPolicySummary[];
  claimedGroups: Record<string, string>;
  migrationReport?: LocalizedDiagnostic[] | null;
  ruleWorkspace?: RuleWorkspace;
}

export interface ApplyRuntimeError {
  code: "runtime-config-invalid" | "overrides-write-failed" | "reload-failed" | string;
  message: string;
}

export interface ApplyOverridesResult {
  applied: boolean;
  status?: RuntimeStatus | null;
  diagnostics: LocalizedDiagnostic[];
  summaries: CompiledPolicySummary[];
  runtimeError?: ApplyRuntimeError | null;
  revision?: number | null;
}

export interface OverridesUpdatedEvent {
  overrides: OverrideFileV2;
  revision: number;
  source: string;
}

export type RuleSource = "custom" | "remote" | "profile" | "implicit" | "guard";

export interface PlannedRule {
  id: string;
  line: string;
  source: RuleSource;
  sourceProfileId?: string | null;
  sourceProfileName?: string | null;
  /** Original target name when a custom group took over this profile rule. */
  rewrittenFrom?: string | null;
}

export interface RuleWorkspace {
  profileId: string | null;
  profileName: string | null;
  profileUpdatedAt: number;
  profileRules: PlannedRule[];
  /** Non-empty when any enabled profile YAML could not be read. */
  profileRulesError?: string | null;
  expectedRules: PlannedRule[];
  /** Non-empty when composition failed, leaving `expectedRules` unavailable. */
  expectedRulesError?: string | null;
}

export type RuleVerifyStatus =
  "verified" | "mismatched" | "notObserved" | "notLoaded" | "loaded" | "unavailable";

export interface RuleVerifyReport {
  status: RuleVerifyStatus;
  /** 1-based position of the applied rule in the core's runtime rule table. */
  rulePosition: number | null;
  closedConnections: number;
  matchedType: string | null;
  matchedPayload: string | null;
  matchedTarget: string | null;
  chains: string[];
  probeMs: number | null;
  probeHost: string | null;
}

export interface RuleTestResult {
  input: string;
  kind: "domain" | "ip" | string;
  matched: RuleTestMatch | null;
  skippedUnsupported: number;
  approximate: boolean;
}

export interface RuleTestPair {
  own: RuleTestResult;
  full: RuleTestResult;
}

export interface RuleTestMatch {
  position: number;
  ruleId: string;
  line: string;
  source: RuleSource;
  ruleType: string;
  payload: string;
  target: string;
}

export interface ProxyNode {
  name: string;
  type: string;
  udp: boolean;
  delay: number | null; // null = untested, 0 = timeout
  testing?: boolean;
}

export interface ProxyGroup {
  name: string;
  type: string;
  now: string;
  all: string[];
  icon?: string;
  /** URLTest manual pin exposed by Mihomo; empty string means auto selection. */
  fixed?: string | null;
}

/** Snapshot of the controller's proxy map. */
export interface MihomoProxiesView {
  groups: ProxyGroup[];
  nodes: Record<string, ProxyNode>;
  /**
   * The live GLOBAL selector, when the controller exposes it. GLOBAL is kept
   * out of `groups` (it is a mode-dependent entry, not a rule target) but the
   * frontend still needs it to resolve the route chain in global mode.
   */
  globalGroup?: ProxyGroup | null;
}

export interface ProfileMeta {
  id: string;
  name: string;
  url?: string;
  headers?: Record<string, string>;
  fetchMode?: ProfileFetchMode;
  type: "remote" | "local";
  updatedAt: number;
  usedBytes: number;
  totalBytes: number;
  expireAt?: number; // epoch ms
  nodeCount: number;
  ruleCount: number;
  hasPreviousVersion?: boolean;
  yamlPreview: string;
}

export interface ProfileDiffSummary {
  profileId: string;
  profileName: string;
  addedNodes: string[];
  removedNodes: string[];
  addedGroups: string[];
  removedGroups: string[];
  previousNodeCount: number;
  currentNodeCount: number;
  ruleCountDelta: number;
  nodeDropWarning: boolean;
}

export interface ConnectionItem {
  id: string;
  host: string;
  network: string;
  type: string;
  sourceIP: string;
  destinationIP: string;
  rule: string;
  rulePayload: string;
  chains: string[];
  upload: number;
  download: number;
  uploadSpeed: number;
  downloadSpeed: number;
  startTime: number;
  closed?: boolean;
  process?: string;
  processPath?: string;
}

export interface MihomoConnectionsSnapshot {
  downloadTotal: number;
  uploadTotal: number;
  active: ConnectionItem[];
}

export interface RuleHitExtra {
  disabled?: boolean;
  hitCount?: number;
  hitAt?: string;
  missCount?: number;
  missAt?: string;
}

export interface RuleItem {
  id: number;
  type: string;
  payload: string;
  proxy: string;
  size?: number;
  /** Present when the running core exposes per-rule match statistics. */
  extra?: RuleHitExtra;
}

export interface RuleProviderSummary {
  name: string;
  behavior: string;
  format: string;
  ruleCount: number;
  type: string;
  vehicleType: string;
  updatedAt: number | null;
  /** Only inline providers expose their entries through the controller API. */
  payload?: string[];
}

export interface ProxyProviderSubscriptionInfo {
  upload: number;
  download: number;
  total: number;
  expire?: number | null;
}

export interface ProxyProviderSummary {
  name: string;
  type: string;
  vehicleType: string;
  proxyCount: number;
  updatedAt: number | null;
  subscriptionInfo?: ProxyProviderSubscriptionInfo | null;
}

export interface DnsQueryAnswer {
  name: string;
  type: number;
  ttl: number;
  data: string;
}

export interface DnsQueryResponse {
  name: string;
  recordType: string;
  status: number;
  isFakeIp: boolean;
  answers: DnsQueryAnswer[];
}

export interface DiagnosticDnsStage {
  skipped: boolean;
  queryName: string;
  recordType: string;
  status: number | null;
  isFakeIp: boolean;
  elapsedMs: number | null;
  answers: DnsQueryAnswer[];
  error: string | null;
}

export interface DiagnosticConnectivityStage {
  nodeName: string;
  targetUrl: string;
  delayMs: number | null;
  reachable: boolean;
  error: string | null;
}

export interface DiagnosticEgressIpStage {
  ip: string | null;
  asn: number | null;
  asnOrg: string | null;
  asnDbAvailable: boolean;
  endpoint: string;
  error: string | null;
}

export interface NetworkDiagnosticsReport {
  target: string;
  normalizedHost: string;
  kind: "domain" | "ip";
  coreRunning: boolean;
  mode: ProxyMode;
  routeChain: string[];
  dns: DiagnosticDnsStage | null;
  ruleMatch: RuleTestResult | null;
  connectivity: DiagnosticConnectivityStage | null;
}

export interface LanAddress {
  interface: string;
  ip: string;
}

export interface MihomoTrafficRate {
  upload: number;
  download: number;
}

export interface MihomoMemoryUsage {
  inuse: number;
}

export interface LogEntry {
  id: string;
  timestamp: string;
  level: LogLevel;
  payload: string;
}

export interface LogRecord {
  timestamp: string;
  level: LogLevel;
  source: string;
  message: string;
}

export interface LogExport {
  filename: string;
  content: string;
  count: number;
}

export interface TrafficPoint {
  time: string;
  upload: number;
  download: number;
}

export interface TrafficDay {
  /** Local calendar day, formatted as YYYY-MM-DD. */
  day: string;
  upload: number;
  download: number;
}

export interface TrafficDimensionRow {
  key: string;
  upload: number;
  download: number;
}

export interface TrafficQuarter {
  /** Start of the 15-minute bucket, in minutes since local midnight (0–1425). */
  startMinute: number;
  upload: number;
  download: number;
}

export interface TrafficStats {
  days: TrafficDay[];
  host: TrafficDimensionRow[];
  egress: TrafficDimensionRow[];
  rule?: TrafficDimensionRow[];
  process?: TrafficDimensionRow[];
  totalUpload: number;
  totalDownload: number;
}

export interface RunningAppInfo {
  processName: string;
  processPath?: string;
  connectionCount: number;
}

/** Fifteen-minute totals for one selected local calendar day. */
export interface TrafficQuarters {
  day: string;
  quarters: TrafficQuarter[];
  totalUpload: number;
  totalDownload: number;
}

export interface ToastItem {
  id: string;
  title: string;
  description?: string;
  variant?: "default" | "success" | "warning" | "error";
}

export type BackupBackendKind = "webdav" | "folder" | "s3" | "gdrive";

export type S3AddressingStyle = "auto" | "path" | "virtual";

export type BackupBackendConfig =
  | {
      kind: "webdav";
      serverUrl: string;
      username: string;
      remotePath: string;
    }
  | {
      kind: "folder";
      path: string;
    }
  | {
      kind: "s3";
      endpoint: string;
      region: string;
      bucket: string;
      prefix: string;
      accessKeyId: string;
      addressingStyle: S3AddressingStyle;
    }
  | {
      kind: "gdrive";
      folderId: string;
      accountEmail: string;
      clientId: string;
    };

export interface GDriveAuthResult {
  accountEmail: string;
  /** Opaque, short-lived Rust-side credential handle (never the refresh token). */
  credentialToken: string;
}

export interface BackupPlatformHints {
  icloudDriveAvailable: boolean;
  icloudDrivePath?: string | null;
}

export interface BackupChannel {
  id: string;
  name: string;
  backend: BackupBackendConfig;
  hasSecret: boolean;
  secretInPlaintext?: boolean;
  lastBackupAt: number;
  lastError?: string | null;
}

export interface BackupConfig {
  channels: BackupChannel[];
  autoBackup: boolean;
  intervalHours: number;
  keepSnapshots: number;
  deviceId: string;
  lastBackupAt: number;
  lastError?: string | null;
  lastRestoreAt: number;
  lastRestoreSnapshotAt: number;
  lastRestoreChannelId: string;
  platformHints: BackupPlatformHints;
  /** Whether this build has a built-in Google Drive OAuth client. */
  gdriveBuiltinClient: boolean;
  encryptionEnabled: boolean;
  allowPlaintextRestore: boolean;
  hasEncryptionPassphrase: boolean;
  passphraseChangedAt: number;
}

export interface BackupChannelPatch {
  id: string;
  name: string;
  backend: BackupBackendConfig;
  secret?: string;
  clearSecret?: boolean;
}

export interface BackupConfigPatch {
  upsertChannel?: BackupChannelPatch;
  deleteChannelIds?: string[];
  autoBackup?: boolean;
  intervalHours?: number;
  keepSnapshots?: number;
  encryptionEnabled?: boolean;
  allowPlaintextRestore?: boolean;
  encryptionPassphrase?: string;
  clearEncryptionPassphrase?: boolean;
}

export interface RemoteSnapshotInfo {
  fileName: string;
  deviceId: string;
  createdAt: number;
  revision: string;
  isCurrentDevice: boolean;
  encrypted: boolean;
}

export interface RestoreProfilePreview {
  id: string;
  name: string;
  type: "local" | "remote";
  action: "add" | "overwrite" | "skip";
}

export interface RestorePreview {
  fileName: string;
  deviceId: string;
  createdAt: number;
  appVersion: string;
  overwriteExisting: boolean;
  profiles: RestoreProfilePreview[];
  diagnostics: LocalizedDiagnostic[];
}

export interface RestoreResult {
  applied: number;
  skipped: number;
  reloaded: boolean;
  validatedWithMihomo: boolean;
  safetyBackupFile?: string | null;
}

export interface BackupChannelFailure {
  channelId: string;
  error: string;
}

export interface BackupResult {
  fileName: string;
  createdAt: number;
  sizeBytes: number;
  profileCount: number;
  pruned: number;
  succeededChannelIds: string[];
  failedChannels: BackupChannelFailure[];
}
