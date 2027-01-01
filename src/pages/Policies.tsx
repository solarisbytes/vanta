import { useEffect, useMemo, useState } from "react";
import { Plus, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Button,
  Icon,
  InlineAlert,
  PageContainer,
  PageHeader,
  ToolbarGroup,
} from "@/components/ui";
import { PolicyEditorView } from "@/components/policies/PolicyEditorView";
import { PolicyListView } from "@/components/policies/PolicyListView";
import { applyDraftCommand } from "@/lib/policyDraft";
import { collectRuntimePreviewNodes } from "@/lib/policyModel";
import { useAppStore } from "@/stores/useAppStore";
import type { LocalizedDiagnostic, OverrideFileV2 } from "@/types/vanta";

export function PoliciesPage() {
  const { t } = useTranslation();
  const policySaved = useAppStore((s) => s.policySaved);
  const selectedPolicyId = useAppStore((s) => s.selectedPolicyId);
  const policyApplyState = useAppStore((s) => s.policyApplyState);
  const workspace = useAppStore((s) => s.policyWorkspace);
  const workspaceError = useAppStore((s) => s.policyWorkspaceError);
  const lastApplyDiagnostics = useAppStore((s) => s.policyLastApplyDiagnostics);
  const runtimeError = useAppStore((s) => s.policyLastRuntimeError);
  const externalConflict = useAppStore((s) => s.policyExternalConflict);

  const loadPolicyWorkspace = useAppStore((s) => s.loadPolicyWorkspace);
  const commitPolicyOverrides = useAppStore((s) => s.commitPolicyOverrides);
  const dismissMigrationReport = useAppStore((s) => s.dismissMigrationReport);
  const setSelectedPolicyId = useAppStore((s) => s.setSelectedPolicyId);
  const clearPolicyRuntimeError = useAppStore((s) => s.clearPolicyRuntimeError);
  const resolveExternalConflict = useAppStore((s) => s.resolveExternalConflict);

  const coreRunning = useAppStore((s) => s.coreRunning);
  const runtimeNodes = useAppStore((s) => s.nodes);
  const runtimeGroups = useAppStore((s) => s.groups);
  const composition = useAppStore((s) => s.composition);
  const profiles = useAppStore((s) => s.profiles);
  const filterInfoNodes = useAppStore((s) => s.filterInfoNodes);

  const [creating, setCreating] = useState(false);
  const [editorServerDiags, setEditorServerDiags] = useState<LocalizedDiagnostic[] | null>(null);

  const profileFingerprint = useMemo(
    () => profiles.map((p) => `${p.id}:${p.updatedAt}`).join("|"),
    [profiles]
  );

  useEffect(() => {
    void loadPolicyWorkspace();
  }, [loadPolicyWorkspace, composition, profileFingerprint]);

  // If another page deep-links into an existing policy, leave create mode cleanly.
  useEffect(() => {
    if (selectedPolicyId) setCreating(false);
  }, [selectedPolicyId]);

  const topology = workspace?.topology ?? null;
  const previewNodes = useMemo(
    () =>
      collectRuntimePreviewNodes(
        coreRunning,
        runtimeNodes,
        runtimeGroups,
        topology,
        filterInfoNodes
      ),
    [coreRunning, runtimeNodes, runtimeGroups, topology, filterInfoNodes]
  );

  const activeDiagnostics = useMemo(
    () => lastApplyDiagnostics ?? workspace?.diagnostics ?? [],
    [lastApplyDiagnostics, workspace?.diagnostics]
  );

  const editingPolicy = useMemo(
    () =>
      !creating && selectedPolicyId
        ? (policySaved.policies.find((p) => p.id === selectedPolicyId) ?? null)
        : null,
    [creating, selectedPolicyId, policySaved.policies]
  );

  const inEditor = creating || Boolean(editingPolicy);
  const applying = policyApplyState === "applying";
  const migrationReport = workspace?.migrationReport ?? null;

  const closeEditor = () => {
    setCreating(false);
    setSelectedPolicyId(null);
    setEditorServerDiags(null);
    clearPolicyRuntimeError();
  };

  const openCreateEditor = () => {
    setEditorServerDiags(null);
    setSelectedPolicyId(null);
    setCreating(true);
  };

  const handleTogglePolicy = async (id: string, enabled: boolean) => {
    await commitPolicyOverrides(
      (state) => applyDraftCommand(state.policySaved, { type: "togglePolicy", id, enabled }),
      { silentSuccess: true }
    );
  };

  const handleMovePolicy = async (id: string, delta: -1 | 1) => {
    await commitPolicyOverrides(
      (state) => applyDraftCommand(state.policySaved, { type: "movePolicy", id, delta }),
      { silentSuccess: true }
    );
  };

  const handleDeletePolicy = async (id: string) => {
    const res = await commitPolicyOverrides((state) =>
      applyDraftCommand(state.policySaved, { type: "deletePolicy", id })
    );
    if (res?.applied && selectedPolicyId === id) {
      closeEditor();
    }
  };

  const handleSaveEditor = async (nextOverrides: OverrideFileV2) => {
    setEditorServerDiags(null);
    const res = await commitPolicyOverrides(nextOverrides);
    if (res?.applied) {
      closeEditor();
    } else if (res) {
      setEditorServerDiags(res.diagnostics);
    }
  };

  return (
    <PageContainer className="space-y-3">
      {!inEditor && (
        <PageHeader
          title={t("policies.page.title")}
          actions={
            <Button variant="primary" size="sm" disabled={applying} onClick={openCreateEditor}>
              <Icon icon={Plus} />
              {t("policies.list.create")}
            </Button>
          }
        />
      )}

      {workspaceError && (
        <InlineAlert
          variant="error"
          action={
            <Button size="xs" variant="secondary" onClick={() => void loadPolicyWorkspace()}>
              {t("policies.workspace.retry")}
            </Button>
          }
        >
          {t("policies.workspace.loadError", { error: workspaceError })}
        </InlineAlert>
      )}

      {migrationReport && migrationReport.length > 0 && (
        <InlineAlert
          variant="warning"
          action={
            <Button size="xs" variant="secondary" onClick={() => void dismissMigrationReport()}>
              {t("policies.migration.dismiss")}
            </Button>
          }
        >
          <div className="space-y-1">
            <p className="font-medium">
              {t("policies.migration.title", { count: migrationReport.length })}
            </p>
            <ul className="list-disc space-y-0.5 pl-4 text-caption">
              {migrationReport.slice(0, 6).map((item, idx) => (
                <li key={`${item.code}-${idx}`}>{item.message}</li>
              ))}
            </ul>
          </div>
        </InlineAlert>
      )}

      {externalConflict && (
        <InlineAlert
          variant="warning"
          action={
            <ToolbarGroup>
              <Button
                size="xs"
                variant="secondary"
                onClick={() => resolveExternalConflict("reload")}
              >
                {t("policies.conflict.reload")}
              </Button>
              <Button size="xs" variant="ghost" onClick={() => resolveExternalConflict("keep")}>
                {t("policies.conflict.keep")}
              </Button>
            </ToolbarGroup>
          }
        >
          {t("policies.conflict.message")}
        </InlineAlert>
      )}

      {runtimeError && (
        <InlineAlert
          variant="error"
          action={
            <Button
              size="icon-xs"
              variant="ghost"
              aria-label={t("policies.page.dismissErrorAria")}
              onClick={clearPolicyRuntimeError}
            >
              <Icon icon={X} />
            </Button>
          }
        >
          {runtimeError.message}
        </InlineAlert>
      )}

      {inEditor ? (
        <PolicyEditorView
          key={creating ? "new" : editingPolicy?.id}
          mode={creating ? "create" : "edit"}
          initialPolicy={creating ? null : editingPolicy}
          baseOverrides={policySaved}
          topology={topology}
          previewNodes={previewNodes}
          runtimeNodes={runtimeNodes}
          coreRunning={coreRunning}
          applying={applying}
          serverDiagnostics={editorServerDiags}
          onSave={handleSaveEditor}
          onDelete={creating ? undefined : handleDeletePolicy}
          onCancel={closeEditor}
          onClearServerDiagnostics={() => {
            if (editorServerDiags) setEditorServerDiags(null);
          }}
        />
      ) : (
        <PolicyListView
          overrides={policySaved}
          topology={topology}
          previewNodes={previewNodes}
          diagnostics={activeDiagnostics}
          summaries={workspace?.summaries ?? []}
          applying={applying}
          onEditPolicy={(id) => {
            setEditorServerDiags(null);
            setCreating(false);
            setSelectedPolicyId(id);
          }}
          onTogglePolicy={(id, enabled) => void handleTogglePolicy(id, enabled)}
          onMovePolicy={(id, delta) => void handleMovePolicy(id, delta)}
          onDeletePolicy={(id) => void handleDeletePolicy(id)}
        />
      )}
    </PageContainer>
  );
}
