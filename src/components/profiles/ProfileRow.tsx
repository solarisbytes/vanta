import { useState } from "react";
import { Trans, useTranslation } from "react-i18next";
import { ArrowDown, ArrowUp, CheckCircle2, Circle, Loader2 } from "lucide-react";
import { Button, Icon, Num, Select, UnstyledButton } from "@/components/ui";
import { cn } from "@/lib/cn";
import { extractHostname, formatBytes, formatExpireDate, formatRelativeTime } from "@/lib/format";
import { useAppStore } from "@/stores/useAppStore";
import type { CompositionSourceMode, GroupTargetRef, ProfileMeta } from "@/types/vanta";
import { ProfileRowActions } from "./ProfileRowActions";

function encodeDialerRef(ref: GroupTargetRef | null | undefined): string {
  if (!ref) return "";
  switch (ref.kind) {
    case "mainGroup":
      return "main";
    case "policy":
      return `policy:${ref.id}`;
    case "profileDefault":
      return `default:${ref.profileId}`;
    case "profileGroup":
      return `group:${ref.profileId}\u0000${ref.group}`;
  }
}

function decodeDialerRef(value: string): GroupTargetRef | null {
  if (!value) return null;
  if (value === "main") return { kind: "mainGroup" };
  if (value.startsWith("policy:")) return { kind: "policy", id: value.slice(7) };
  if (value.startsWith("default:")) return { kind: "profileDefault", profileId: value.slice(8) };
  if (value.startsWith("group:")) {
    const rest = value.slice(6);
    const sep = rest.indexOf("\u0000");
    if (sep > 0) {
      return { kind: "profileGroup", profileId: rest.slice(0, sep), group: rest.slice(sep + 1) };
    }
  }
  return null;
}

export function ProfileRow({
  profile,
  isActive,
  showActiveState = true,
  sourceMode,
  dialerProxy = null,
  dialerOptions = [],
  priorityIndex = -1,
  enabledCount = 0,
  onToggleEnabled,
  onChangeMode,
  onChangeDialerProxy,
  onMoveUp,
  onMoveDown,
  onEditMeta,
  onEditYaml,
  onDelete,
  onRollback,
}: {
  profile: ProfileMeta;
  isActive: boolean;
  /** When false, suppress the selected highlight and active indicator (e.g. single active row on Dashboard). */
  showActiveState?: boolean;
  sourceMode?: CompositionSourceMode;
  dialerProxy?: GroupTargetRef | null;
  dialerOptions?: Array<{ label: string; value: GroupTargetRef }>;
  priorityIndex?: number;
  enabledCount?: number;
  onToggleEnabled?: () => Promise<void> | void;
  onChangeMode?: (mode: CompositionSourceMode) => Promise<void> | void;
  onChangeDialerProxy?: (dialerProxy: GroupTargetRef | null) => Promise<void> | void;
  onMoveUp?: () => Promise<void> | void;
  onMoveDown?: () => Promise<void> | void;
  onEditMeta: (profile: ProfileMeta) => void;
  onEditYaml: (profile: ProfileMeta) => void;
  onDelete: (profile: ProfileMeta) => void;
  onRollback?: (profile: ProfileMeta) => void;
}) {
  const { t } = useTranslation();
  const activateProfile = useAppStore((s) => s.activateProfile);
  const refreshProfile = useAppStore((s) => s.refreshProfile);

  const [busy, setBusy] = useState(false);
  const [refreshing, setRefreshing] = useState(false);

  const isRemote = profile.type === "remote";
  const host = extractHostname(profile.url);
  const showHost = isRemote && host && host !== profile.name;
  const usedPercent =
    profile.totalBytes > 0
      ? Math.min(100, Math.max(0, (profile.usedBytes / profile.totalBytes) * 100))
      : 0;
  const expireDate = profile.expireAt ? formatExpireDate(profile.expireAt) : null;
  const daysLeft = profile.expireAt
    ? Math.max(0, Math.ceil((profile.expireAt - Date.now()) / (1000 * 60 * 60 * 24)))
    : null;
  const expireSummary =
    expireDate !== null && daysLeft !== null ? (
      <Trans
        i18nKey="profiles.row.expireSummary"
        values={{ date: expireDate, days: daysLeft }}
        components={{
          date: <Num />,
          days: <Num />,
        }}
      />
    ) : null;

  const handleToggle = async () => {
    if (busy) return;
    setBusy(true);
    try {
      if (onToggleEnabled) {
        await onToggleEnabled();
      } else if (!isActive) {
        await activateProfile(profile.id);
      }
    } finally {
      setBusy(false);
    }
  };

  const handleModeCycle = async () => {
    if (busy || !onChangeMode || !sourceMode) return;
    setBusy(true);
    try {
      await onChangeMode(sourceMode === "full" ? "nodes-only" : "full");
    } finally {
      setBusy(false);
    }
  };

  const handleMove = async (fn?: () => Promise<void> | void) => {
    if (busy || !fn) return;
    setBusy(true);
    try {
      await fn();
    } finally {
      setBusy(false);
    }
  };

  const handleRefresh = async () => {
    if (refreshing) return;
    setRefreshing(true);
    try {
      await refreshProfile(profile.id);
    } finally {
      setRefreshing(false);
    }
  };

  const handleOpenDetail = () => {
    if (isRemote) onEditMeta(profile);
    else onEditYaml(profile);
  };

  const dialerValue = encodeDialerRef(dialerProxy);
  const hasStaleDialer =
    Boolean(dialerValue) &&
    !dialerOptions.some((opt) => encodeDialerRef(opt.value) === dialerValue);

  function renderSubtitle() {
    if (!isRemote) return t("profiles.row.localYaml");
    if (showHost) {
      return (
        <>
          <Num>{host}</Num>
          {expireSummary ? <> · {expireSummary}</> : null}
        </>
      );
    }
    if (!host) {
      return (
        <>
          {t("profiles.row.noUrl")}
          {expireSummary ? <> · {expireSummary}</> : null}
        </>
      );
    }
    return expireSummary ?? t("profiles.row.remoteProfile");
  }

  function renderCheckboxIcon() {
    if (busy) return <Icon icon={Loader2} size="md" className="animate-spin text-accent" />;
    if (isActive) return <Icon icon={CheckCircle2} size="md" className="text-accent" />;
    return <Icon icon={Circle} size="md" className="text-fg-muted/50 hover:text-fg-secondary" />;
  }

  const infoContent = (
    <UnstyledButton
      onClick={handleOpenDetail}
      title={isRemote ? t("profiles.actions.editMeta") : t("profiles.actions.editYaml")}
      className="min-w-0 max-w-full rounded text-left transition-colors hover:text-fg"
    >
      <span className="flex items-center gap-2">
        {isActive && showActiveState && enabledCount > 1 && priorityIndex >= 0 && (
          <Num className="shrink-0 text-caption font-medium text-accent">#{priorityIndex + 1}</Num>
        )}
        <span className="truncate text-body font-medium text-fg underline-offset-2 hover:underline">
          {profile.name}
        </span>
        <span className="shrink-0 text-caption text-fg-muted">
          {isRemote ? t("profiles.badges.remote") : t("profiles.badges.local")}
        </span>
      </span>
      <span className="mt-0.5 block truncate text-caption text-fg-muted">{renderSubtitle()}</span>
    </UnstyledButton>
  );

  return (
    <div
      className={cn(
        "group grid grid-cols-[minmax(0,1fr)_auto_140px_56px] items-center gap-3 px-3 py-2.5 transition-colors md:grid-cols-[minmax(0,1fr)_auto_150px_80px_56px]",
        isActive && showActiveState ? "bg-subtle/40" : "hover:bg-subtle/50"
      )}
    >
      {showActiveState ? (
        <div className="flex min-w-0 items-center gap-2">
          <UnstyledButton
            role="checkbox"
            aria-checked={isActive}
            aria-label={
              isActive
                ? t("profiles.row.activeAria", { name: profile.name })
                : t("profiles.row.activateAria", { name: profile.name })
            }
            disabled={busy}
            onClick={() => void handleToggle()}
            className="-ml-1 flex h-7 w-7 shrink-0 items-center justify-center rounded-md transition-colors hover:bg-subtle disabled:cursor-wait"
          >
            {renderCheckboxIcon()}
          </UnstyledButton>
          {infoContent}
        </div>
      ) : (
        <div className="flex min-w-0 items-center gap-2.5">{infoContent}</div>
      )}

      <div className="flex items-center justify-end gap-1">
        {isActive &&
          showActiveState &&
          onChangeDialerProxy &&
          (dialerOptions.length > 0 || dialerProxy) && (
            <Select
              size="xs"
              aria-label={t("profiles.composition.dialerAria", { name: profile.name })}
              title={t("profiles.composition.dialerTitle")}
              disabled={busy}
              value={dialerValue}
              onChange={(e) => {
                const next = decodeDialerRef(e.target.value);
                void handleMove(() => onChangeDialerProxy(next));
              }}
              className="w-28"
            >
              <option value="">{t("profiles.composition.dialerNone")}</option>
              {hasStaleDialer && (
                <option value={dialerValue}>{t("profiles.composition.dialerMissing")}</option>
              )}
              {dialerOptions.map((opt) => {
                const val = encodeDialerRef(opt.value);
                return (
                  <option key={val} value={val}>
                    {t("profiles.composition.dialerOption", { target: opt.label })}
                  </option>
                );
              })}
            </Select>
          )}
        {isActive &&
          showActiveState &&
          sourceMode &&
          onChangeMode &&
          (enabledCount > 1 || sourceMode === "nodes-only") && (
            <Button
              size="xs"
              variant="secondary"
              disabled={busy}
              onClick={() => void handleModeCycle()}
              title={t("profiles.composition.toggleModeTitle")}
            >
              {sourceMode === "full"
                ? t("profiles.composition.modeFull")
                : t("profiles.composition.modeNodesOnly")}
            </Button>
          )}
        {isActive && showActiveState && enabledCount > 1 && (
          <div className="flex items-center">
            <Button
              size="icon-xs"
              variant="ghost"
              disabled={busy || priorityIndex <= 0}
              aria-label={t("profiles.composition.moveUpAria", { name: profile.name })}
              className="text-fg-muted"
              onClick={() => void handleMove(onMoveUp)}
            >
              <Icon icon={ArrowUp} />
            </Button>
            <Button
              size="icon-xs"
              variant="ghost"
              disabled={busy || priorityIndex < 0 || priorityIndex >= enabledCount - 1}
              aria-label={t("profiles.composition.moveDownAria", { name: profile.name })}
              className="text-fg-muted"
              onClick={() => void handleMove(onMoveDown)}
            >
              <Icon icon={ArrowDown} />
            </Button>
          </div>
        )}
      </div>

      <div className="text-right text-caption">
        {profile.totalBytes > 0 ? (
          <div className="space-y-1">
            <div className="flex items-baseline justify-between gap-2">
              <Num className="text-fg-secondary">{formatBytes(profile.usedBytes)}</Num>
              <Num className="text-fg-muted">{formatBytes(profile.totalBytes)}</Num>
            </div>
            <div
              role="progressbar"
              aria-label={t("profiles.row.usageAria")}
              aria-valuemin={0}
              aria-valuemax={profile.totalBytes}
              aria-valuenow={Math.min(profile.usedBytes, profile.totalBytes)}
              aria-valuetext={`${formatBytes(profile.usedBytes)} / ${formatBytes(profile.totalBytes)}`}
              className="h-1 overflow-hidden rounded-full bg-progress-track"
            >
              <div className="h-full rounded-full bg-accent" style={{ width: `${usedPercent}%` }} />
            </div>
          </div>
        ) : (
          <div className="text-fg-muted">
            {t("profiles.row.nodeRuleSummary", {
              nodes: profile.nodeCount,
              rules: profile.ruleCount,
            })}
          </div>
        )}
      </div>

      <div className="hidden text-right text-caption text-fg-muted md:block">
        {formatRelativeTime(profile.updatedAt)}
      </div>

      <div className="flex justify-end">
        <ProfileRowActions
          profile={profile}
          isRemote={isRemote}
          refreshing={refreshing}
          onRefresh={() => void handleRefresh()}
          onEditMeta={() => onEditMeta(profile)}
          onEditYaml={() => onEditYaml(profile)}
          onDelete={() => onDelete(profile)}
          onRollback={onRollback ? () => onRollback(profile) : undefined}
        />
      </div>
    </div>
  );
}
