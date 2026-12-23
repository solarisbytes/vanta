import { lazy, Suspense, useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import { applyLanguagePreference } from "@/i18n";
import { AppShell } from "@/components/layout/AppShell";
import { AppErrorBoundary } from "@/components/ErrorBoundary";
import { TargetDiagnosticsDrawer } from "@/components/diagnostics/TargetDiagnosticsDrawer";
import { OnboardingWizardModal } from "@/components/onboarding/OnboardingWizardModal";
import { AddProfileModal } from "@/components/profiles/AddProfileModal";
import { ToastViewport } from "@/components/ui";
import { CommandPalette } from "@/components/ui/CommandPalette";
import { DashboardPage } from "@/pages/Dashboard";

// Secondary pages are code-split so the initial shell stays small; the
// Dashboard is the default landing view and ships in the entry chunk.
const ProxiesPage = lazy(() => import("@/pages/Proxies").then((m) => ({ default: m.ProxiesPage })));
const PoliciesPage = lazy(() =>
  import("@/pages/Policies").then((m) => ({ default: m.PoliciesPage }))
);
const ProfilesPage = lazy(() =>
  import("@/pages/Profiles").then((m) => ({ default: m.ProfilesPage }))
);
const ConnectionsPage = lazy(() =>
  import("@/pages/Connections").then((m) => ({ default: m.ConnectionsPage }))
);
const TrafficPage = lazy(() => import("@/pages/Traffic").then((m) => ({ default: m.TrafficPage })));
const RulesPage = lazy(() => import("@/pages/Rules").then((m) => ({ default: m.RulesPage })));
const LogsPage = lazy(() => import("@/pages/Logs").then((m) => ({ default: m.LogsPage })));
const SettingsPage = lazy(() =>
  import("@/pages/Settings").then((m) => ({ default: m.SettingsPage }))
);
import {
  inspectImportFile,
  isTauriRuntime,
  listenAppUpdateProgress,
  listenAppUpdateStatus,
  listenBackgroundError,
  listenHealthFailover,
  listenBackupFailed,
  listenConnectionsSnapshot,
  listenCoreLogs,
  listenCoreUpdateStatus,
  listenDeepLinkImport,
  listenFileDrop,
  listenGeodataUpdated,
  listenMihomoMemory,
  listenMihomoTraffic,
  listenOverridesUpdated,
  listenProfileAlert,
  listenProfileDiff,
  listenProfilesUpdated,
  listenRuntimeStatus,
  listenProfileRefreshBlocked,
  listenTrayActions,
  listenTrayError,
  reconcileRuntime,
  syncTraySummary,
  takePendingDeepLink,
} from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import { EMPTY_TRAY_SUMMARY, resolveTrayProxySummary } from "@/lib/traySummary";
import { isMainWindowActive } from "@/lib/windowActivity";

function formatRuleCountDelta(delta: number): string {
  if (delta === 0) return "0";
  if (delta > 0) return `+${delta}`;
  return String(delta);
}

export default function App() {
  const { t } = useTranslation();
  const activePage = useAppStore((s) => s.activePage);
  const theme = useAppStore((s) => s.theme);
  const language = useAppStore((s) => s.language);
  const setCommandOpen = useAppStore((s) => s.setCommandOpen);
  const pushToast = useAppStore((s) => s.pushToast);
  const tickTelemetry = useAppStore((s) => s.tickTelemetry);
  const hydrateFromBackend = useAppStore((s) => s.hydrateFromBackend);
  const hydrated = useAppStore((s) => s.hydrated);
  const profilesHydrated = useAppStore((s) => s.profilesHydrated);
  const autoTestOnStartup = useAppStore((s) => s.autoTestOnStartup);
  const autoTestIntervalMin = useAppStore((s) => s.autoTestIntervalMin);
  const runAutoDelayTest = useAppStore((s) => s.runAutoDelayTest);
  const reloadProfiles = useAppStore((s) => s.reloadProfiles);
  const syncMihomoData = useAppStore((s) => s.syncMihomoData);
  const ingestTraffic = useAppStore((s) => s.ingestTraffic);
  const ingestMemory = useAppStore((s) => s.ingestMemory);
  const ingestConnections = useAppStore((s) => s.ingestConnections);
  const applyRuntimeStatus = useAppStore((s) => s.applyRuntimeStatus);
  const receiveOverridesUpdated = useAppStore((s) => s.receiveOverridesUpdated);
  const applyGeodataStatus = useAppStore((s) => s.applyGeodataStatus);
  const applyCoreUpdateStatus = useAppStore((s) => s.applyCoreUpdateStatus);
  const applyAppUpdateStatus = useAppStore((s) => s.applyAppUpdateStatus);
  const applyAppUpdateProgress = useAppStore((s) => s.applyAppUpdateProgress);
  const appendCoreLog = useAppStore((s) => s.appendCoreLog);
  const coreRunning = useAppStore((s) => s.coreRunning);
  const profilesCount = useAppStore((s) => s.profiles.length);
  const onboardingCompleted = useAppStore((s) => s.onboardingCompleted);
  const onboardingOpen = useAppStore((s) => s.onboardingOpen);
  const setOnboardingOpen = useAppStore((s) => s.setOnboardingOpen);
  const commandOpen = useAppStore((s) => s.commandOpen);
  const targetDiagnosticsOpen = useAppStore((s) => s.targetDiagnostics.open);
  const addProfileModal = useAppStore((s) => s.addProfileModal);
  const openAddProfileModal = useAppStore((s) => s.openAddProfileModal);
  const closeAddProfileModal = useAppStore((s) => s.closeAddProfileModal);
  const autoOpenedOnboardingRef = useRef(false);

  // Hydrate persisted settings, profiles, overrides, and core status from Rust
  useEffect(() => {
    void hydrateFromBackend();
  }, [hydrateFromBackend]);

  useEffect(() => {
    if (autoOpenedOnboardingRef.current || !hydrated) return;
    autoOpenedOnboardingRef.current = true;
    if (profilesHydrated && !onboardingCompleted && profilesCount === 0 && isTauriRuntime()) {
      setOnboardingOpen(true);
    }
  }, [hydrated, profilesHydrated, onboardingCompleted, profilesCount, setOnboardingOpen]);

  // Startup + periodic delay tests; the store throttles repeat triggers
  useEffect(() => {
    if (!hydrated || !coreRunning) return;

    let cancelled = false;
    const runWhenVisible = (reason: "startup" | "interval") => {
      void isMainWindowActive().then((active) => {
        if (!cancelled && active) void runAutoDelayTest(reason);
      });
    };

    if (autoTestOnStartup) runWhenVisible("startup");

    if (autoTestIntervalMin <= 0) {
      return () => {
        cancelled = true;
      };
    }
    const timer = window.setInterval(() => {
      // Skip scheduled probes while the app lives in the tray/minimized; the
      // next visible interval (or entering Proxies) picks testing back up.
      runWhenVisible("interval");
    }, autoTestIntervalMin * 60_000);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [hydrated, coreRunning, autoTestOnStartup, autoTestIntervalMin, runAutoDelayTest]);

  // Reconcile OS proxy/core state when the window becomes visible again
  // (covers sleep/wake and long background sessions).
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let lastReconciledAt = 0;
    const reconcile = () => {
      if (document.hidden) return;
      const now = Date.now();
      // Focus fires often; skip back-to-back probes within a short window.
      if (now - lastReconciledAt < 5000) return;
      lastReconciledAt = now;
      void reconcileRuntime()
        .then((status) => {
          if (status) applyRuntimeStatus(status);
        })
        .catch(() => {
          // Best-effort reconciliation; normal polling/events still apply.
        });
    };
    const handleVisibilityChange = () => {
      if (!document.hidden) reconcile();
    };
    document.addEventListener("visibilitychange", handleVisibilityChange);
    window.addEventListener("focus", reconcile);
    return () => {
      document.removeEventListener("visibilitychange", handleVisibilityChange);
      window.removeEventListener("focus", reconcile);
    };
  }, [applyRuntimeStatus]);

  // Sync light/dark/system theme class
  useEffect(() => {
    const root = document.documentElement;
    const media = window.matchMedia("(prefers-color-scheme: dark)");

    const apply = () => {
      const dark = theme === "dark" || (theme === "system" && media.matches);
      root.classList.toggle("dark", dark);
    };

    apply();
    media.addEventListener("change", apply);
    return () => media.removeEventListener("change", apply);
  }, [theme]);

  // Sync i18n, <html lang>, and system locale resolution with the saved preference
  useEffect(() => {
    void applyLanguagePreference(language);
  }, [language]);

  // Global Cmd+K / Ctrl+K command palette shortcut
  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setCommandOpen(!useAppStore.getState().commandOpen);
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [setCommandOpen]);

  // Listen for Tauri system tray, runtime status, and core log events
  useEffect(() => {
    let disposed = false;
    const cleanups: Array<() => void> = [];
    const track = (registration: Promise<() => void>) => {
      void registration
        .then((unlisten) => {
          if (disposed) unlisten();
          else cleanups.push(unlisten);
        })
        .catch(() => {
          // Ignore listeners that were torn down before registration completed.
        });
    };

    track(
      listenTrayActions((action) => {
        if (action === "copied:env") {
          pushToast({
            title: t("app.tray.copiedEnvTitle"),
            description: t("app.tray.copiedEnvDescription"),
            variant: "success",
          });
        } else if (action === "proxy-selected") {
          void syncMihomoData();
        }
      })
    );

    const checkPendingDeepLink = () => {
      if (!isTauriRuntime()) return;
      void takePendingDeepLink()
        .then((item) => {
          if (!disposed && item) {
            openAddProfileModal({ initialDeepLink: item });
          }
        })
        .catch(() => {
          // Ignore transient deep-link pull errors.
        });
    };
    // Register first, then pull once the listener is live so a link arriving
    // during startup cannot fall between the initial take and registration.
    track(listenDeepLinkImport(checkPendingDeepLink).finally(checkPendingDeepLink));

    track(
      listenFileDrop((paths) => {
        const path = paths[0];
        if (!path) return;
        void inspectImportFile(path)
          .then((preview) => {
            if (!disposed && preview) {
              openAddProfileModal({ initialImportPreview: preview });
            }
          })
          .catch((err) => {
            if (disposed) return;
            pushToast({
              title: t("profiles.errors.fileReadFailed"),
              description: typeof err === "string" ? err : undefined,
              variant: "error",
            });
          });
      })
    );

    track(
      listenTrayError((message) => {
        pushToast({
          title: t("app.tray.actionFailedTitle"),
          description: message,
          variant: "error",
        });
      })
    );

    track(listenRuntimeStatus(applyRuntimeStatus));

    track(listenConnectionsSnapshot(ingestConnections));

    track(listenCoreLogs(appendCoreLog));

    track(
      listenMihomoTraffic((rate) => {
        ingestTraffic(rate.upload, rate.download);
      })
    );

    track(
      listenMihomoMemory((usage) => {
        ingestMemory(usage.inuse);
      })
    );

    track(
      listenProfilesUpdated(() => {
        void reloadProfiles();
      })
    );

    track(listenGeodataUpdated(applyGeodataStatus));

    track(listenCoreUpdateStatus(applyCoreUpdateStatus));

    track(listenAppUpdateStatus(applyAppUpdateStatus));

    track(listenAppUpdateProgress(applyAppUpdateProgress));

    track(listenOverridesUpdated(receiveOverridesUpdated));

    track(
      listenProfileRefreshBlocked((message) => {
        pushToast({
          title: t("store.profileRefreshBlocked.title"),
          description: message,
          variant: "warning",
        });
      })
    );

    track(
      listenProfileAlert((alert) => {
        pushToast({
          title: alert.title,
          description: alert.body,
          variant: "warning",
        });
      })
    );

    track(
      listenBackgroundError((payload) => {
        pushToast({
          title: t("app.backgroundErrorTitle"),
          description: `${payload.source}: ${payload.message}`,
          variant: "warning",
        });
      })
    );

    track(
      listenHealthFailover((payload) => {
        pushToast({
          title: t("app.healthFailoverTitle"),
          description: t("app.healthFailoverDescription", {
            group: payload.group,
            from: payload.from,
            to: payload.to,
          }),
          variant: "success",
        });
      })
    );

    track(
      listenBackupFailed((message) => {
        pushToast({
          title: t("settings.backup.toast.backupFailed"),
          description: message,
          variant: "warning",
        });
      })
    );

    track(
      listenProfileDiff((diff) => {
        const deltaText = formatRuleCountDelta(diff.ruleCountDelta);
        const summary = t("store.profileDiff.summary", {
          addedNodes: diff.addedNodes.length,
          removedNodes: diff.removedNodes.length,
          addedGroups: diff.addedGroups.length,
          removedGroups: diff.removedGroups.length,
          ruleDelta: deltaText,
        });
        pushToast({
          title: diff.nodeDropWarning
            ? t("store.profileDiff.dropWarningTitle", { name: diff.profileName })
            : t("store.profileDiff.title", { name: diff.profileName }),
          description: summary,
          variant: diff.nodeDropWarning ? "warning" : "default",
        });
      })
    );

    return () => {
      disposed = true;
      cleanups.forEach((fn) => fn());
    };
  }, [
    pushToast,
    applyRuntimeStatus,
    ingestConnections,
    ingestTraffic,
    ingestMemory,
    receiveOverridesUpdated,
    applyGeodataStatus,
    applyCoreUpdateStatus,
    applyAppUpdateStatus,
    applyAppUpdateProgress,
    appendCoreLog,
    reloadProfiles,
    syncMihomoData,
    openAddProfileModal,
    t,
  ]);

  // Keep the native tray row in sync with the overview's current exit (the
  // busiest terminal proxy among active connections) and its latest latency.
  // Subscribe directly to the store so 1Hz connection snapshots never re-render
  // the root App tree, and skip IPC when the summary signature is unchanged.
  useEffect(() => {
    if (!isTauriRuntime()) return;
    let lastSignature: string | null = null;
    const sync = (state: ReturnType<typeof useAppStore.getState>) => {
      const summary = state.coreRunning
        ? resolveTrayProxySummary(state.connections, state.nodes, state.mode)
        : EMPTY_TRAY_SUMMARY;
      const signature = `${summary.nodeName ?? ""}\u0000${summary.delayMs ?? ""}`;
      if (lastSignature === signature) return;
      lastSignature = signature;
      void syncTraySummary(summary).catch(() => {
        // Retry on the next snapshot only if no newer summary has superseded it.
        if (lastSignature === signature) lastSignature = null;
        // Tray updates are best-effort; the web UI remains authoritative.
      });
    };
    sync(useAppStore.getState());
    return useAppStore.subscribe((state, prev) => {
      if (
        state.coreRunning === prev.coreRunning &&
        state.connections === prev.connections &&
        state.nodes === prev.nodes &&
        state.mode === prev.mode
      ) {
        return;
      }
      sync(state);
    });
  }, []);

  // Mock telemetry ticker in browser preview; real traffic/memory arrive over IPC events
  useEffect(() => {
    if (isTauriRuntime()) return;
    const id = window.setInterval(() => {
      tickTelemetry();
    }, 1000);
    return () => window.clearInterval(id);
  }, [tickTelemetry]);

  // Refresh proxy groups and rules whenever the core becomes available
  useEffect(() => {
    if (!isTauriRuntime() || !coreRunning) return;
    void syncMihomoData();
  }, [coreRunning, syncMihomoData]);

  const renderPage = () => {
    switch (activePage) {
      case "dashboard":
        return <DashboardPage />;
      case "proxies":
        return <ProxiesPage />;
      case "policies":
        return <PoliciesPage />;
      case "profiles":
        return <ProfilesPage />;
      case "connections":
        return <ConnectionsPage />;
      case "traffic":
        return <TrafficPage />;
      case "rules":
        return <RulesPage />;
      case "logs":
        return <LogsPage />;
      case "settings":
        return <SettingsPage />;
    }
  };

  return (
    <>
      <AppShell>
        <AppErrorBoundary key={activePage}>
          <Suspense fallback={null}>{renderPage()}</Suspense>
        </AppErrorBoundary>
      </AppShell>
      <CommandPalette />
      <TargetDiagnosticsDrawer />
      <AddProfileModal
        open={addProfileModal.open}
        initialDeepLink={addProfileModal.initialDeepLink}
        initialImportPreview={addProfileModal.initialImportPreview}
        onClose={closeAddProfileModal}
      />
      <OnboardingWizardModal
        open={onboardingOpen}
        suspended={addProfileModal.open || targetDiagnosticsOpen || commandOpen}
        onClose={() => setOnboardingOpen(false)}
      />
      <ToastViewport />
    </>
  );
}
