import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { AlertTriangle, ChevronDown, ChevronRight, Plus, RefreshCw } from "lucide-react";
import { ProfileDialogs, useProfileDialogs } from "@/components/profiles/ProfileDialogs";
import { ProfileRow } from "@/components/profiles/ProfileRow";
import {
  Button,
  EmptyState,
  Icon,
  InlineAlert,
  ListGroup,
  Modal,
  ModalFooter,
  ModalHeader,
  Num,
  PageContainer,
  PageHeader,
  SegmentedControl,
  TextButton,
  Toolbar,
} from "@/components/ui";
import { cn } from "@/lib/cn";
import { useAppStore } from "@/stores/useAppStore";
import type { CompositionSourceMode, GroupTargetRef, LocalizedDiagnostic } from "@/types/vanta";

type FilterTab = "all" | "remote" | "local";

const EMPTY_TAB_KEY = {
  all: "profiles.empty.all",
  remote: "profiles.empty.remote",
  local: "profiles.empty.local",
} as const;

interface CompositionSummaryBannerProps {
  summaryCounts: { sources: number; proxies: number; groups: number; rules: number };
  fullCount: number;
  renames: Array<{ kind: string; sourceLabel: string; original: string; renamed: string }>;
  warnings: LocalizedDiagnostic[];
}

function CompositionSummaryBanner({
  summaryCounts,
  fullCount,
  renames,
  warnings,
}: CompositionSummaryBannerProps) {
  const { t } = useTranslation();
  const [renamesOpen, setRenamesOpen] = useState(false);

  return (
    <section className="rounded-lg border border-line bg-card px-3.5 py-2.5 text-xs">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <Num className="text-fg">{t("profiles.composition.summaryLine", summaryCounts)}</Num>
        {renames.length > 0 && (
          <TextButton
            tone="muted"
            aria-expanded={renamesOpen}
            onClick={() => setRenamesOpen((v) => !v)}
            className="gap-1 text-caption"
          >
            {renamesOpen ? <Icon icon={ChevronDown} /> : <Icon icon={ChevronRight} />}
            {t("profiles.composition.renamedCount", { count: renames.length })}
          </TextButton>
        )}
      </div>

      {fullCount >= 2 && (
        <div className="mt-2 flex items-start gap-2 rounded-md border border-warning/30 bg-warning-soft px-2.5 py-1.5 text-caption text-warning">
          <Icon icon={AlertTriangle} className="mt-0.5 shrink-0" />
          <span>{t("profiles.composition.multiFullWarning")}</span>
        </div>
      )}

      {warnings.length > 0 && (
        <div className="mt-2 space-y-1.5">
          {warnings.map((warning, idx) => (
            <InlineAlert key={`${warning.code}-${warning.owner.id}-${idx}`} variant="warning">
              {warning.message}
            </InlineAlert>
          ))}
        </div>
      )}

      {renamesOpen && renames.length > 0 && (
        <Num
          as="ul"
          className="mt-2 space-y-1 border-t border-line pt-2 text-caption text-fg-muted"
        >
          {renames.map((item, idx) => (
            <li key={`${item.kind}-${item.renamed}-${idx}`} className="truncate">
              [{item.sourceLabel}] {item.original} → <span className="text-fg">{item.renamed}</span>
            </li>
          ))}
        </Num>
      )}
    </section>
  );
}

export function ProfilesPage() {
  const { t } = useTranslation();
  const profiles = useAppStore((s) => s.profiles);
  const composition = useAppStore((s) => s.composition);
  const compositionDiagnostics = useAppStore((s) => s.compositionDiagnostics);
  const policyWorkspace = useAppStore((s) => s.policyWorkspace);
  const policySaved = useAppStore((s) => s.policySaved);
  const loadPolicyWorkspace = useAppStore((s) => s.loadPolicyWorkspace);
  const updateComposition = useAppStore((s) => s.updateComposition);
  const refreshCompositionDiagnostics = useAppStore((s) => s.refreshCompositionDiagnostics);
  const refreshProfile = useAppStore((s) => s.refreshProfile);
  const dialogs = useProfileDialogs();
  const pendingRepair = useAppStore((s) => s.pendingRepair);
  const confirmRepair = useAppStore((s) => s.confirmRepair);
  const cancelRepair = useAppStore((s) => s.cancelRepair);
  const setActivePage = useAppStore((s) => s.setActivePage);
  const openAddProfileModal = useAppStore((s) => s.openAddProfileModal);

  const [filterTab, setFilterTab] = useState<FilterTab>("all");
  const [refreshingAll, setRefreshingAll] = useState(false);

  useEffect(() => {
    void refreshCompositionDiagnostics();
    void loadPolicyWorkspace();
  }, [refreshCompositionDiagnostics, loadPolicyWorkspace, composition]);

  const remoteCount = useMemo(() => profiles.filter((p) => p.type === "remote").length, [profiles]);
  const localCount = profiles.length - remoteCount;

  const sourceIndexMap = useMemo(() => {
    const map = new Map<string, { index: number; mode: CompositionSourceMode }>();
    composition.sources.forEach((source, index) => {
      map.set(source.profileId, { index, mode: source.mode });
    });
    return map;
  }, [composition.sources]);

  // Display enabled sources in priority order first, followed by inactive profiles.
  const visibleProfiles = useMemo(() => {
    const base = filterTab === "all" ? profiles : profiles.filter((p) => p.type === filterTab);
    return [...base].sort((a, b) => {
      const aInfo = sourceIndexMap.get(a.id);
      const bInfo = sourceIndexMap.get(b.id);
      if (aInfo && bInfo) return aInfo.index - bInfo.index;
      if (aInfo) return -1;
      if (bInfo) return 1;
      return 0;
    });
  }, [profiles, filterTab, sourceIndexMap]);

  const fullCount = useMemo(
    () => composition.sources.filter((s) => s.mode === "full").length,
    [composition.sources]
  );

  const showCompositionSummary =
    composition.sources.length >= 2 ||
    (composition.sources.length === 1 && composition.sources[0].mode === "nodes-only");

  const summaryCounts = useMemo(() => {
    if (
      compositionDiagnostics &&
      compositionDiagnostics.sourceCount === composition.sources.length
    ) {
      return {
        sources: compositionDiagnostics.sourceCount,
        proxies: compositionDiagnostics.proxyCount,
        groups: compositionDiagnostics.groupCount,
        rules: compositionDiagnostics.ruleCount,
      };
    }
    const enabledProfiles = composition.sources
      .map((s) => profiles.find((p) => p.id === s.profileId))
      .filter((p): p is NonNullable<typeof p> => Boolean(p));
    return {
      sources: enabledProfiles.length,
      proxies: enabledProfiles.reduce((acc, p) => acc + p.nodeCount, 0),
      groups: 0,
      rules: enabledProfiles.reduce((acc, p) => acc + p.ruleCount, 0),
    };
  }, [compositionDiagnostics, composition.sources, profiles]);

  const renames = compositionDiagnostics?.renames ?? [];
  const composeWarnings = compositionDiagnostics?.warnings ?? [];

  const dialerOptionsByProfile = useMemo(() => {
    const map = new Map<string, Array<{ label: string; value: GroupTargetRef }>>();
    const enabledSources = policyWorkspace?.topology.sources ?? [];
    const enabledPolicies = policySaved.policies.filter((p) => p.enabled && p.name.trim());
    const mainGroup = policyWorkspace?.topology.mainGroup?.trim() ?? "";
    const fullCount = composition.sources.filter((s) => s.mode === "full").length;

    for (const source of composition.sources) {
      const options: Array<{ label: string; value: GroupTargetRef }> = [];
      const isSoleFull = source.mode === "full" && fullCount === 1;
      if (mainGroup && !isSoleFull) {
        options.push({
          label: t("profiles.composition.dialerMainGroup", { name: mainGroup }),
          value: { kind: "mainGroup" },
        });
      }
      for (const other of enabledSources) {
        if (other.profileId === source.profileId) continue;
        if (other.exitGroup) {
          options.push({
            label: `${other.label} · ${other.exitGroup}`,
            value: { kind: "profileDefault", profileId: other.profileId },
          });
        }
        if (other.mode === "full") {
          for (const g of other.groups) {
            if (g.resolved === other.exitGroup) continue;
            options.push({
              label: `${other.label} · ${g.original}`,
              value: { kind: "profileGroup", profileId: other.profileId, group: g.original },
            });
          }
        }
      }
      for (const policy of enabledPolicies) {
        options.push({
          label: t("profiles.composition.dialerPolicy", { name: policy.name }),
          value: { kind: "policy", id: policy.id },
        });
      }
      map.set(source.profileId, options);
    }
    return map;
  }, [composition.sources, policyWorkspace, policySaved.policies, t]);

  const handleToggleProfile = async (profileId: string) => {
    const existing = composition.sources.find((s) => s.profileId === profileId);
    if (existing) {
      const remaining = composition.sources
        .filter((s) => s.profileId !== profileId)
        .map((s) => {
          const d = s.dialerProxy;
          if (
            d &&
            (d.kind === "profileDefault" || d.kind === "profileGroup") &&
            d.profileId === profileId
          ) {
            return { ...s, dialerProxy: null };
          }
          return s;
        });
      await updateComposition({ sources: remaining });
    } else {
      // First enabled source defaults to `full`; subsequent additions default to `nodes-only`.
      const defaultMode: CompositionSourceMode =
        composition.sources.length === 0 ? "full" : "nodes-only";
      await updateComposition({
        sources: [...composition.sources, { profileId, mode: defaultMode }],
      });
    }
  };

  const handleChangeMode = async (profileId: string, mode: CompositionSourceMode) => {
    await updateComposition({
      sources: composition.sources.map((s) => (s.profileId === profileId ? { ...s, mode } : s)),
    });
  };

  const handleChangeDialerProxy = async (profileId: string, dialerProxy: GroupTargetRef | null) => {
    await updateComposition({
      sources: composition.sources.map((s) =>
        s.profileId === profileId ? { ...s, dialerProxy } : s
      ),
    });
  };

  const handleMove = async (index: number, delta: -1 | 1) => {
    const target = index + delta;
    if (target < 0 || target >= composition.sources.length) return;
    const next = [...composition.sources];
    const [moved] = next.splice(index, 1);
    next.splice(target, 0, moved);
    await updateComposition({ sources: next });
  };

  const handleRefreshAllRemote = async () => {
    const remotes = profiles.filter((p) => p.type === "remote");
    if (refreshingAll || remotes.length === 0) return;
    setRefreshingAll(true);
    try {
      for (const p of remotes) {
        await refreshProfile(p.id);
      }
    } finally {
      setRefreshingAll(false);
    }
  };

  return (
    <PageContainer className="space-y-4">
      <PageHeader
        title={t("profiles.pageTitle")}
        actions={
          <Button variant="primary" size="sm" onClick={() => openAddProfileModal()}>
            <Icon icon={Plus} />
            {t("profiles.actions.add")}
          </Button>
        }
      />

      {(showCompositionSummary || composeWarnings.length > 0) && (
        <CompositionSummaryBanner
          summaryCounts={summaryCounts}
          fullCount={fullCount}
          renames={renames}
          warnings={composeWarnings}
        />
      )}

      <Toolbar className="justify-between gap-x-3">
        <SegmentedControl
          value={filterTab}
          ariaLabel={t("profiles.filters.ariaLabel")}
          options={[
            {
              id: "all",
              label: t("profiles.filters.all", { total: profiles.length }),
            },
            {
              id: "remote",
              label: t("profiles.filters.remote", { total: remoteCount }),
            },
            {
              id: "local",
              label: t("profiles.filters.local", { total: localCount }),
            },
          ]}
          onChange={setFilterTab}
        />

        {remoteCount > 0 && filterTab !== "local" && (
          <Button
            size="sm"
            variant="ghost"
            disabled={refreshingAll}
            onClick={() => void handleRefreshAllRemote()}
          >
            <Icon icon={RefreshCw} className={cn(refreshingAll && "animate-spin text-accent")} />
            {refreshingAll ? t("profiles.refreshAll.refreshing") : t("profiles.refreshAll.label")}
          </Button>
        )}
      </Toolbar>

      {visibleProfiles.length === 0 ? (
        <EmptyState
          className="border-y border-line py-16"
          action={
            filterTab === "all" ? (
              <Button size="sm" variant="secondary" onClick={() => openAddProfileModal()}>
                <Icon icon={Plus} />
                {t("profiles.actions.add")}
              </Button>
            ) : undefined
          }
        >
          {t(EMPTY_TAB_KEY[filterTab])}
        </EmptyState>
      ) : (
        <ListGroup>
          {visibleProfiles.map((profile) => {
            const info = sourceIndexMap.get(profile.id);
            const activeSource = info ? composition.sources[info.index] : undefined;
            return (
              <ProfileRow
                key={profile.id}
                profile={profile}
                isActive={Boolean(info)}
                sourceMode={info?.mode}
                dialerProxy={activeSource?.dialerProxy ?? null}
                dialerOptions={info ? (dialerOptionsByProfile.get(profile.id) ?? []) : []}
                priorityIndex={info?.index ?? -1}
                enabledCount={composition.sources.length}
                onToggleEnabled={() => handleToggleProfile(profile.id)}
                onChangeMode={(mode) => handleChangeMode(profile.id, mode)}
                onChangeDialerProxy={(dialerProxy) =>
                  handleChangeDialerProxy(profile.id, dialerProxy)
                }
                onMoveUp={info ? () => handleMove(info.index, -1) : undefined}
                onMoveDown={info ? () => handleMove(info.index, 1) : undefined}
                onEditMeta={dialogs.openMeta}
                onEditYaml={dialogs.openYaml}
                onDelete={dialogs.requestDelete}
                onRollback={dialogs.requestRollback}
              />
            );
          })}
        </ListGroup>
      )}

      <ProfileDialogs dialogs={dialogs} />
      <Modal
        open={!!pendingRepair}
        onClose={cancelRepair}
        ariaLabel={t("profiles.targetRepair.title")}
        className="w-full max-w-md"
      >
        <ModalHeader title={t("profiles.targetRepair.title")} onClose={cancelRepair} />
        <div className="px-5 py-4 text-xs leading-relaxed text-fg-secondary">
          {t("profiles.targetRepair.description")}
        </div>
        <ModalFooter>
          <Button variant="ghost" onClick={cancelRepair}>
            {t("ui.cancel")}
          </Button>
          <Button
            variant="secondary"
            onClick={() => {
              cancelRepair();
              setActivePage("rules");
            }}
          >
            {t("profiles.targetRepair.editTargets")}
          </Button>
          <Button variant="primary" onClick={() => confirmRepair()}>
            {t("profiles.targetRepair.confirm")}
          </Button>
        </ModalFooter>
      </Modal>
    </PageContainer>
  );
}
