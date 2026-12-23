import type {
  AppUpdateProgress,
  AppUpdateStatus,
  ApplyOverridesResult,
  ApplyRuntimeError,
  ComposeDiagnostics,
  ConnectionItem,
  CoreUpdateStatus,
  FindProcessMode,
  GeodataStatus,
  GlobalShortcutSettings,
  ImportPreview,
  CoreLogLevel,
  LanguagePreference,
  LocalizedDiagnostic,
  LogEntry,
  MihomoConnectionsSnapshot,
  OverrideFileV2,
  OverridesUpdatedEvent,
  PageId,
  PendingDeepLink,
  PolicyWorkspace,
  ProfileComposition,
  ProfileFetchMode,
  ProfileMeta,
  ProxyGroup,
  ProxyMode,
  ProxyNode,
  ProxyProviderSummary,
  RuleItem,
  RuntimeStatus,
  SettingsPatch,
  ThemeMode,
  TunDnsPolicy,
  TunStack,
  BypassEntry,
  ToastItem,
  TrafficPoint,
} from "@/types/vanta";
import type { PolicyDraftCommand } from "@/lib/policyDraft";

export type SettingsSectionId = "traffic-data" | "software-update" | "find-process-mode";

export type AutoDelayTestReason = "startup" | "enter" | "interval";

export interface UiSliceState {
  activePage: PageId;
  settingsSectionFocus: SettingsSectionId | null;
  sidebarCollapsed: boolean;
  onboardingCompleted: boolean;
  onboardingOpen: boolean;
  commandOpen: boolean;
  targetDiagnostics: { open: boolean; target: string; probeNode: string | null };
  addProfileModal: {
    open: boolean;
    initialDeepLink: PendingDeepLink | null;
    initialImportPreview: ImportPreview | null;
  };
  theme: ThemeMode;
  language: LanguagePreference;
  hydrated: boolean;
  profilesHydrated: boolean;
  /** True only after a successful overrides load (or an authoritative external update). */
  overridesHydrated: boolean;
  overridesLoadError: string | null;
  toasts: ToastItem[];

  hydrateFromBackend: () => Promise<void>;
  /** Re-fetch overrides after a failed hydration; keeps editing blocked until it succeeds. */
  retryHydrateOverrides: () => Promise<void>;
  setActivePage: (page: PageId) => void;
  openSettingsSection: (section: SettingsSectionId) => void;
  clearSettingsSectionFocus: () => void;
  toggleSidebar: () => void;
  setOnboardingOpen: (open: boolean) => void;
  setOnboardingCompleted: (completed: boolean) => void;
  setCommandOpen: (open: boolean) => void;
  openTargetDiagnostics: (target?: string, probeNode?: string | null) => void;
  closeTargetDiagnostics: () => void;
  openAddProfileModal: (options?: {
    initialDeepLink?: PendingDeepLink | null;
    initialImportPreview?: ImportPreview | null;
  }) => void;
  closeAddProfileModal: () => void;
  setTheme: (theme: ThemeMode) => void;
  setLanguage: (language: LanguagePreference) => void;
  pushToast: (toast: Omit<ToastItem, "id">) => void;
  dismissToast: (id: string) => void;
}

export interface CoreSliceState {
  coreRunning: boolean;
  coreStartedAt: number | null;
  coreVersion: string;
  binaryFound: boolean;
  lastError: string | null;
  storageWarning: string | null;
  mode: ProxyMode;
  desiredMode: ProxyMode;
  systemProxy: boolean;
  desiredSystemProxy: boolean;
  tunEnabled: boolean;
  tunSupported: boolean;
  leakProtectionEnabled: boolean;
  leakProtectionStrict: boolean;
  serviceInstalled: boolean;
  serviceRunning: boolean;
  serviceVersion: string | null;
  serviceCompatible: boolean;
  serviceCoreOutdated: boolean;
  serviceBusy: boolean;
  mixedPort: number;
  allowLan: boolean;
  ipv6: boolean;
  controllerPort: number;
  controllerAddr: string;
  bypassList: string;
  filterInfoNodes: boolean;
  infoNodeBlocklist: string[];
  autostart: boolean;
  silentStart: boolean;
  traySpeed: boolean;
  findProcessMode: FindProcessMode;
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
  geodataStatus: GeodataStatus | null;
  geodataUpdating: boolean;
  geodataImporting: boolean;
  coreUpdateStatus: CoreUpdateStatus | null;
  coreUpdating: boolean;
  appUpdateStatus: AppUpdateStatus | null;
  appUpdateChecking: boolean;
  appUpdateInstalling: boolean;
  appUpdateProgress: AppUpdateProgress | null;

  applyRuntimeStatus: (status: RuntimeStatus) => void;
  setMode: (mode: ProxyMode) => Promise<void>;
  toggleSystemProxy: (next?: boolean) => Promise<void>;
  toggleTun: (next?: boolean) => Promise<void>;
  toggleLeakProtection: (next?: boolean) => Promise<void>;
  toggleLeakProtectionStrict: (next?: boolean) => Promise<void>;
  installService: () => Promise<boolean>;
  uninstallService: () => Promise<void>;
  startCore: () => Promise<void>;
  stopCore: () => Promise<void>;
  restartCore: () => Promise<void>;
  updateSettings: (patch: SettingsPatch) => Promise<void>;
  applyGeodataStatus: (status: GeodataStatus) => void;
  refreshGeodata: () => Promise<void>;
  importLocalGeodataFile: (sourcePath: string) => Promise<boolean>;
  applyCoreUpdateStatus: (status: CoreUpdateStatus) => void;
  updateCore: () => Promise<void>;
  applyAppUpdateStatus: (status: AppUpdateStatus) => void;
  applyAppUpdateProgress: (progress: AppUpdateProgress | null) => void;
  checkAppUpdate: () => Promise<void>;
  installAppUpdate: () => Promise<void>;
  restartApp: () => Promise<void>;
}

export interface TelemetrySliceState {
  trafficHistory: TrafficPoint[];
  currentUpload: number;
  currentDownload: number;
  memoryBytes: number;
  /** Last 60 one-second memory samples (oldest first). */
  memoryHistory: number[];
  totalUpload: number;
  totalDownload: number;
  nodes: Record<string, ProxyNode>;
  groups: ProxyGroup[];
  /** Controller's live GLOBAL selector (kept out of `groups`), for global-mode routing. */
  globalGroup: ProxyGroup | null;
  proxyProviders: ProxyProviderSummary[];
  connections: ConnectionItem[];
  rules: RuleItem[];
  logs: LogEntry[];
  logsPaused: boolean;
  lastAutoTestAt: number;
  autoTesting: boolean;

  syncMihomoData: () => Promise<void>;
  ingestTraffic: (upload: number, download: number) => void;
  ingestMemory: (memoryBytes: number) => void;
  ingestConnections: (snapshot: MihomoConnectionsSnapshot) => void;
  appendCoreLog: (line: string) => void;
  selectProxy: (groupName: string, nodeName: string) => Promise<void>;
  unfixProxyGroup: (groupName: string) => Promise<void>;
  updateProxyProvider: (name: string) => Promise<void>;
  healthcheckProxyProvider: (name: string) => Promise<void>;
  testNodeDelay: (nodeName: string) => Promise<void>;
  testGroupDelay: (groupName: string, options?: { silent?: boolean }) => Promise<void>;
  runAutoDelayTest: (reason?: AutoDelayTestReason) => Promise<void>;
  closeConnection: (id: string) => Promise<void>;
  closeAllConnections: () => Promise<void>;
  toggleLogsPaused: () => void;
  clearLogs: () => Promise<boolean>;
  tickTelemetry: () => void;
}

export type PendingRepair =
  { kind: "composition"; composition: ProfileComposition } | { kind: "delete"; id: string };

export interface ProfileSliceState {
  profiles: ProfileMeta[];
  activeProfileId: string;
  composition: ProfileComposition;
  compositionDiagnostics: ComposeDiagnostics | null;
  pendingRepair: PendingRepair | null;

  activateProfile: (id: string) => Promise<void>;
  updateComposition: (composition: ProfileComposition) => Promise<void>;
  refreshCompositionDiagnostics: () => Promise<void>;
  addProfile: (
    name: string,
    url?: string,
    yaml?: string,
    headers?: Record<string, string>,
    fetchMode?: ProfileFetchMode
  ) => Promise<{ ok: boolean; error?: string }>;
  cloneProfileToLocal: (id: string) => Promise<void>;
  updateProfileMeta: (
    id: string,
    name: string,
    url?: string,
    headers?: Record<string, string>,
    fetchMode?: ProfileFetchMode
  ) => Promise<{ ok: boolean; error?: string }>;
  refreshProfile: (id: string) => Promise<void>;
  rollbackProfile: (id: string, disableAutoUpdate: boolean) => Promise<boolean>;
  reloadProfiles: () => Promise<void>;
  deleteProfile: (id: string) => Promise<void>;
  updateProfileYaml: (id: string, yaml: string) => Promise<boolean>;
  confirmRepair: () => Promise<void>;
  cancelRepair: () => void;
}

export interface PolicyDraftSliceState {
  policySaved: OverrideFileV2;
  policyDraft: OverrideFileV2;
  selectedPolicyId: string | null;
  newlyCreatedPolicyId: string | null;
  pendingFocusRuleForPolicyId: string | null;
  policyApplyState: "idle" | "applying";
  policyWorkspace: PolicyWorkspace | null;
  policyWorkspaceLoading: boolean;
  policyWorkspaceError: string | null;
  policyLastApplyDiagnostics: LocalizedDiagnostic[] | null;
  policyLastRuntimeError: ApplyRuntimeError | null;
  policyPendingApply: { draftHash: string } | null;
  policyLastRevision: number | null;
  policyExternalConflict: boolean;
  policyQueuedExternalEvent: OverridesUpdatedEvent | null;

  hydrateOverrides: (overrides: OverrideFileV2) => void;
  loadPolicyWorkspace: () => Promise<void>;
  dispatchPolicyDraft: (cmd: PolicyDraftCommand) => void;
  discardPolicyDraft: () => void;
  applyPolicyDraft: (options?: {
    selectInParent?: { parentName: string; policyName: string };
  }) => Promise<ApplyOverridesResult | null>;
  commitPolicyOverrides: (
    next:
      | OverrideFileV2
      | ((state: { policySaved: OverrideFileV2; policyDraft: OverrideFileV2 }) => OverrideFileV2),
    options?: { silentSuccess?: boolean }
  ) => Promise<ApplyOverridesResult | null>;
  applyExternalOverrides: (
    next: OverrideFileV2,
    source?: string
  ) => Promise<ApplyOverridesResult | null>;
  dismissMigrationReport: () => Promise<void>;
  openPolicy: (policyId?: string) => void;
  setSelectedPolicyId: (id: string | null) => void;
  setPendingFocusRuleForPolicyId: (id: string | null) => void;
  clearPolicyRuntimeError: () => void;
  receiveOverridesUpdated: (event: OverridesUpdatedEvent) => void;
  resolveExternalConflict: (choice: "reload" | "keep") => void;
}

export type AppState = UiSliceState &
  CoreSliceState &
  TelemetrySliceState &
  ProfileSliceState &
  PolicyDraftSliceState;
