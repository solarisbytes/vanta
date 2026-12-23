import { useEffect, useRef, useState, type ReactNode } from "react";
import type { TFunction } from "i18next";
import { AlertCircle, CheckCircle2, Circle, Loader2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Badge, Button, Icon, ListGroup, ListRow, Num } from "@/components/ui";
import { runEgressDiagnostics } from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";

export interface FirstConnectionChecklistProps {
  compact?: boolean;
  onBeforeOpenImport?: () => void;
}

type ChecklistStatus = "ready" | "pending" | "error";

type ConnectivityState =
  | { kind: "idle" }
  | { kind: "verified"; ip: string; asnOrg: string | null }
  | { kind: "failed"; message: string };

function StatusMark({ status }: { status: ChecklistStatus }) {
  if (status === "ready") {
    return <Icon icon={CheckCircle2} size="md" className="mt-0.5 shrink-0 text-success" />;
  }
  if (status === "error") {
    return <Icon icon={AlertCircle} size="md" className="mt-0.5 shrink-0 text-danger" />;
  }
  return <Icon icon={Circle} size="md" className="mt-0.5 shrink-0 text-fg-muted" />;
}

function ChecklistItem({
  dense,
  status,
  title,
  description,
  truncateDescription = false,
  actionsClassName = "gap-2",
  actions,
}: {
  dense: boolean;
  status: ChecklistStatus;
  title: string;
  description: ReactNode;
  truncateDescription?: boolean;
  actionsClassName?: string;
  actions: ReactNode;
}) {
  return (
    <ListRow dense={dense}>
      <div className="flex min-w-0 items-start gap-2.5">
        <StatusMark status={status} />
        <div className="min-w-0">
          <div className="text-body font-medium text-fg">{title}</div>
          <div
            className={
              truncateDescription
                ? "mt-0.5 truncate text-caption text-fg-secondary"
                : "mt-0.5 text-caption text-fg-secondary"
            }
          >
            {description}
          </div>
        </div>
      </div>
      <div className={`flex shrink-0 items-center ${actionsClassName}`}>{actions}</div>
    </ListRow>
  );
}

function resolveProfileDescription(
  profileCount: number,
  activeProfileName: string,
  t: TFunction
): string {
  if (profileCount === 0) return t("checklist.profile.pending");
  if (profileCount === 1) return t("checklist.profile.readySingle", { name: activeProfileName });
  return t("checklist.profile.readyMultiple", { count: profileCount, name: activeProfileName });
}

function resolveCoreDescription(coreRunning: boolean, binaryFound: boolean, t: TFunction): string {
  if (coreRunning) return t("checklist.core.ready");
  if (!binaryFound) return t("checklist.core.missingBinary");
  return t("checklist.core.pending");
}

function resolveCoreActionLabel(startingCore: boolean, binaryFound: boolean, t: TFunction): string {
  if (startingCore) return t("checklist.core.starting");
  if (!binaryFound) return t("checklist.core.downloadAndStart");
  return t("checklist.core.action");
}

function resolveTakeoverDescription(
  coreRunning: boolean,
  systemProxy: boolean,
  tunEnabled: boolean,
  t: TFunction
): string {
  if (systemProxy && tunEnabled) return t("checklist.takeover.activeBoth");
  if (tunEnabled) return t("checklist.takeover.activeTun");
  if (systemProxy) return t("checklist.takeover.activeSystemProxy");
  if (!coreRunning) return t("checklist.takeover.needCore");
  return t("checklist.takeover.pending");
}

function resolveConnectivityStatus(connectivity: ConnectivityState): ChecklistStatus {
  if (connectivity.kind === "verified") return "ready";
  if (connectivity.kind === "failed") return "error";
  return "pending";
}

function resolveConnectivityActionLabel(kind: ConnectivityState["kind"], t: TFunction): string {
  if (kind === "verified") return t("checklist.connectivity.recheck");
  if (kind === "failed") return t("checklist.connectivity.retry");
  return t("checklist.connectivity.action");
}

function renderConnectivityDescription(
  checking: boolean,
  coreRunning: boolean,
  connectivity: ConnectivityState,
  t: TFunction
): ReactNode {
  if (checking) return t("checklist.connectivity.checking");
  if (connectivity.kind === "verified") {
    return (
      <span className="inline-flex flex-wrap items-center gap-1">
        <span>{t("checklist.connectivity.verifiedPrefix")}</span>
        <Num className="text-fg">{connectivity.ip}</Num>
        {connectivity.asnOrg ? <span>· {connectivity.asnOrg}</span> : null}
      </span>
    );
  }
  if (connectivity.kind === "failed") {
    return <span className="text-danger">{connectivity.message}</span>;
  }
  if (!coreRunning) return t("checklist.connectivity.needCore");
  return t("checklist.connectivity.idle");
}

export function FirstConnectionChecklist({
  compact = false,
  onBeforeOpenImport,
}: FirstConnectionChecklistProps) {
  const { t } = useTranslation();
  const profiles = useAppStore((s) => s.profiles);
  const activeProfileId = useAppStore((s) => s.activeProfileId);
  const composition = useAppStore((s) => s.composition);
  const coreRunning = useAppStore((s) => s.coreRunning);
  const binaryFound = useAppStore((s) => s.binaryFound);
  const systemProxy = useAppStore((s) => s.systemProxy);
  const tunEnabled = useAppStore((s) => s.tunEnabled);
  const startCore = useAppStore((s) => s.startCore);
  const toggleSystemProxy = useAppStore((s) => s.toggleSystemProxy);
  const openAddProfileModal = useAppStore((s) => s.openAddProfileModal);
  const openTargetDiagnostics = useAppStore((s) => s.openTargetDiagnostics);

  const [startingCore, setStartingCore] = useState(false);
  const [enablingTakeover, setEnablingTakeover] = useState(false);
  const [checking, setChecking] = useState(false);
  const [connectivity, setConnectivity] = useState<ConnectivityState>({ kind: "idle" });

  const mountedRef = useRef(true);
  const verifySeqRef = useRef(0);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      verifySeqRef.current += 1;
    };
  }, []);

  useEffect(() => {
    if (!coreRunning) {
      verifySeqRef.current += 1;
      setChecking(false);
      setConnectivity({ kind: "idle" });
    }
  }, [coreRunning]);

  const hasProfile = profiles.length > 0;
  const primaryProfileId = composition.sources[0]?.profileId ?? activeProfileId;
  const activeProfile = profiles.find((p) => p.id === primaryProfileId) ?? profiles[0];
  const takeoverActive = systemProxy || tunEnabled;

  const handleOpenImport = () => {
    onBeforeOpenImport?.();
    openAddProfileModal();
  };

  const handleStartCore = async () => {
    if (startingCore) return;
    setStartingCore(true);
    try {
      await startCore();
    } finally {
      if (mountedRef.current) setStartingCore(false);
    }
  };

  const handleEnableSystemProxy = async () => {
    if (enablingTakeover || !coreRunning) return;
    setEnablingTakeover(true);
    try {
      await toggleSystemProxy(true);
    } finally {
      if (mountedRef.current) setEnablingTakeover(false);
    }
  };

  const handleVerifyConnectivity = async () => {
    const seq = ++verifySeqRef.current;
    setChecking(true);
    try {
      const result = await runEgressDiagnostics();
      if (!mountedRef.current || seq !== verifySeqRef.current) return;
      if (result && result.ip && !result.error) {
        setConnectivity({
          kind: "verified",
          ip: result.ip,
          asnOrg: result.asnOrg ?? null,
        });
      } else {
        setConnectivity({
          kind: "failed",
          message: result?.error || t("checklist.connectivity.unavailable"),
        });
      }
    } catch (err) {
      if (!mountedRef.current || seq !== verifySeqRef.current) return;
      setConnectivity({
        kind: "failed",
        message: err instanceof Error ? err.message : String(err),
      });
    } finally {
      if (mountedRef.current && seq === verifySeqRef.current) {
        setChecking(false);
      }
    }
  };

  const profileDescription = resolveProfileDescription(
    profiles.length,
    activeProfile?.name ?? "",
    t
  );
  const coreDescription = resolveCoreDescription(coreRunning, binaryFound, t);
  const takeoverDescription = resolveTakeoverDescription(coreRunning, systemProxy, tunEnabled, t);
  const connectivityStatus = resolveConnectivityStatus(connectivity);

  return (
    <ListGroup>
      <ChecklistItem
        dense={compact}
        status={hasProfile ? "ready" : "pending"}
        title={t("checklist.profile.title")}
        description={profileDescription}
        truncateDescription
        actions={
          hasProfile ? (
            <Badge variant="success">{t("checklist.status.ready")}</Badge>
          ) : (
            <Button size="xs" variant="secondary" onClick={handleOpenImport}>
              {t("checklist.profile.action")}
            </Button>
          )
        }
      />

      <ChecklistItem
        dense={compact}
        status={coreRunning ? "ready" : "pending"}
        title={t("checklist.core.title")}
        description={coreDescription}
        actions={
          coreRunning ? (
            <Badge variant="success">{t("checklist.status.ready")}</Badge>
          ) : (
            <Button
              size="xs"
              variant="secondary"
              disabled={startingCore}
              onClick={() => void handleStartCore()}
            >
              {resolveCoreActionLabel(startingCore, binaryFound, t)}
            </Button>
          )
        }
      />

      <ChecklistItem
        dense={compact}
        status={takeoverActive ? "ready" : "pending"}
        title={t("checklist.takeover.title")}
        description={takeoverDescription}
        actions={
          takeoverActive ? (
            <Badge variant="success">{t("checklist.status.ready")}</Badge>
          ) : (
            <Button
              size="xs"
              variant="secondary"
              disabled={!coreRunning || enablingTakeover}
              onClick={() => void handleEnableSystemProxy()}
            >
              {t("checklist.takeover.action")}
            </Button>
          )
        }
      />

      <ChecklistItem
        dense={compact}
        status={connectivityStatus}
        title={t("checklist.connectivity.title")}
        description={renderConnectivityDescription(checking, coreRunning, connectivity, t)}
        actionsClassName="gap-1.5"
        actions={
          <>
            {connectivity.kind === "failed" && (
              <Button size="xs" variant="ghost" onClick={() => openTargetDiagnostics()}>
                {t("checklist.connectivity.diagnose")}
              </Button>
            )}
            {connectivity.kind === "verified" && (
              <Badge variant="success">{t("checklist.status.verified")}</Badge>
            )}
            <Button
              size="xs"
              variant={connectivity.kind === "verified" ? "ghost" : "secondary"}
              disabled={!coreRunning || checking}
              onClick={() => void handleVerifyConnectivity()}
            >
              {checking ? (
                <>
                  <Icon icon={Loader2} size="xs" className="animate-spin" />
                  {t("checklist.connectivity.checkingShort")}
                </>
              ) : (
                resolveConnectivityActionLabel(connectivity.kind, t)
              )}
            </Button>
          </>
        }
      />
    </ListGroup>
  );
}
