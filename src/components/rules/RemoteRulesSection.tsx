import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Plus, RefreshCw, SlidersHorizontal, Trash2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  ConfirmDialog,
  EmptyState,
  Icon,
  InlineAlert,
  Input,
  Modal,
  ModalFooter,
  ModalHeader,
  Num,
  Select,
  Switch,
} from "@/components/ui";
import {
  addRemoteSource,
  isTauriRuntime,
  listRemoteSources,
  onRemoteSourcesChanged,
  previewRemotePack,
  previewRemoteSourceUpdate,
  removeRemoteSource,
  setRemoteSetEnabled,
  setRemoteSourceBindings,
  setRemoteSourceEnabled,
  setRemoteSourcePriority,
  updateRemoteSource,
} from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type {
  BuiltinTarget,
  LocalizedDiagnostic,
  RemotePackPreview,
  RemoteSlot,
  RemoteSourceView,
  TargetRef,
} from "@/types/vanta";

const PRIORITY_OPTIONS = 16;

type SlotBindings = Record<string, TargetRef | undefined>;

interface BindingOption {
  value: string;
  label: string;
}

function defaultBinding(slotId: string): TargetRef | undefined {
  const lower = slotId.toLowerCase();
  if (lower === "proxy" || lower === "default") return { kind: "mainGroup" };
  if (lower === "direct") return { kind: "builtin", name: "DIRECT" };
  if (lower === "reject") return { kind: "builtin", name: "REJECT" };
  return undefined;
}

function bindingValue(binding: TargetRef): string {
  switch (binding.kind) {
    case "mainGroup":
      return "mainGroup";
    case "profileDefault":
      return `profileDefault:${binding.profileId}`;
    case "profileGroup":
      return `profileGroup:${binding.profileId}:${binding.group}`;
    case "policy":
      return `policy:${binding.id}`;
    case "builtin":
      return `builtin:${binding.name}`;
  }
}

function decodeBinding(value: string): TargetRef | undefined {
  if (!value) return undefined;
  if (value === "mainGroup") return { kind: "mainGroup" };
  if (value.startsWith("policy:")) return { kind: "policy", id: value.slice(7) };
  if (value.startsWith("builtin:")) {
    return { kind: "builtin", name: value.slice(8) as BuiltinTarget };
  }
  if (value.startsWith("profileDefault:")) {
    return { kind: "profileDefault", profileId: value.slice(15) };
  }
  if (value.startsWith("profileGroup:")) {
    const rest = value.slice(13);
    const separator = rest.indexOf(":");
    if (separator > 0) {
      return {
        kind: "profileGroup",
        profileId: rest.slice(0, separator),
        group: rest.slice(separator + 1),
      };
    }
  }
  return undefined;
}

function statusTone(status: RemoteSourceView["status"]) {
  switch (status) {
    case "ok":
      return "success" as const;
    case "stale":
      return "warning" as const;
    case "error":
      return "danger" as const;
    default:
      return "neutral" as const;
  }
}

function diagnosticVariant(diag: LocalizedDiagnostic) {
  return diag.severity === "error" ? ("error" as const) : ("warning" as const);
}

function isDiagnosticForSet(diag: LocalizedDiagnostic, sourceId: string, setId: string) {
  return diag.owner.kind === "remoteSet" && diag.owner.id === `${sourceId}/${setId}`;
}

function SlotBindingRow({
  slot,
  binding,
  options,
  issue,
  onChange,
}: {
  slot: RemoteSlot;
  binding: TargetRef | undefined;
  options: BindingOption[];
  issue: string | null;
  onChange: (binding: TargetRef | undefined) => void;
}) {
  const { t } = useTranslation();
  return (
    <div className="flex flex-col gap-1">
      <div className="flex items-center gap-2">
        <span className="w-28 shrink-0 truncate text-body text-fg" title={slot.name ?? slot.id}>
          {slot.name ?? slot.id}
        </span>
        <Select
          className="w-auto flex-1"
          aria-label={t("rules.remote.bindingFor", { slot: slot.id })}
          value={binding ? bindingValue(binding) : ""}
          onChange={(event) => onChange(decodeBinding(event.target.value))}
        >
          {options.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </Select>
      </div>
      {issue && <span className="text-caption text-danger">{issue}</span>}
    </div>
  );
}

export function RemoteRulesSection() {
  const { t } = useTranslation();
  const policies = useAppStore((s) => s.policySaved.policies);
  const profiles = useAppStore((s) => s.profiles);
  const pushToast = useAppStore((s) => s.pushToast);
  const [sources, setSources] = useState<RemoteSourceView[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [busyIds, setBusyIds] = useState<Set<string>>(() => new Set());
  const [deleteId, setDeleteId] = useState<string | null>(null);
  const [deleteError, setDeleteError] = useState<string | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [addOpen, setAddOpen] = useState(false);
  const [url, setUrl] = useState("");
  const [previewedUrl, setPreviewedUrl] = useState<string | null>(null);
  const [preview, setPreview] = useState<RemotePackPreview | null>(null);
  const [bindings, setBindings] = useState<SlotBindings>({});
  const [previewing, setPreviewing] = useState(false);
  const [adding, setAdding] = useState(false);
  const [addError, setAddError] = useState<string | null>(null);
  const [bindingModal, setBindingModal] = useState<{
    source: RemoteSourceView;
    preview: RemotePackPreview;
    bindings: SlotBindings;
    mode: "edit" | "update";
  } | null>(null);
  const [bindingModalError, setBindingModalError] = useState<string | null>(null);
  const [savingBindings, setSavingBindings] = useState(false);
  const requestSeq = useRef(0);
  const previewSeq = useRef(0);
  const desktop = isTauriRuntime();

  const refresh = useCallback(async (showLoading = false) => {
    const seq = ++requestSeq.current;
    if (showLoading) setLoading(true);
    try {
      const rows = await listRemoteSources();
      if (seq !== requestSeq.current) return;
      setSources(rows);
      setError(null);
    } catch (err) {
      if (seq !== requestSeq.current) return;
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      if (seq === requestSeq.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    void onRemoteSourcesChanged((rows) => {
      requestSeq.current++;
      setSources(rows);
      setLoading(false);
      setError(null);
    })
      .then((fn) => {
        if (cancelled) fn();
        else unlisten = fn;
      })
      .catch(() => {});
    void refresh();
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [refresh]);

  const enabledPolicies = useMemo(() => policies.filter((policy) => policy.enabled), [policies]);

  const bindingOptions = useMemo<BindingOption[]>(
    () => [
      { value: "", label: t("rules.remote.bindings.select") },
      { value: "mainGroup", label: t("rules.remote.bindings.mainGroup") },
      { value: "builtin:DIRECT", label: "DIRECT" },
      { value: "builtin:REJECT", label: "REJECT" },
      ...enabledPolicies.map((policy) => ({
        value: `policy:${policy.id}`,
        label: policy.name,
      })),
    ],
    [enabledPolicies, t]
  );

  const resolveBindingLabel = useCallback(
    (binding: TargetRef | undefined): string => {
      if (!binding) return t("rules.remote.bindings.unbound");
      switch (binding.kind) {
        case "mainGroup":
          return t("rules.remote.bindings.mainGroup");
        case "builtin":
          return binding.name;
        case "policy": {
          const policy = policies.find((candidate) => candidate.id === binding.id);
          if (!policy) return t("rules.remote.bindings.unresolved");
          return policy.enabled
            ? policy.name
            : `${policy.name} · ${t("rules.remote.bindings.disabled")}`;
        }
        case "profileDefault": {
          const profile = profiles.find((candidate) => candidate.id === binding.profileId);
          return profile
            ? t("rules.remote.bindings.profileDefault", { profile: profile.name })
            : t("rules.remote.bindings.unresolved");
        }
        case "profileGroup": {
          const profile = profiles.find((candidate) => candidate.id === binding.profileId);
          return profile
            ? t("rules.remote.bindings.profileGroup", {
                profile: profile.name,
                group: binding.group,
              })
            : t("rules.remote.bindings.unresolved");
        }
      }
    },
    [policies, profiles, t]
  );

  const bindingIssue = useCallback(
    (binding: TargetRef | undefined): string | null => {
      if (!binding) return t("rules.remote.bindings.unbound");
      if (binding.kind === "policy") {
        const policy = policies.find((candidate) => candidate.id === binding.id);
        if (!policy) return t("rules.remote.bindings.unresolved");
        if (!policy.enabled) return t("rules.remote.bindings.disabled");
      }
      return null;
    },
    [policies, t]
  );

  const optionsFor = useCallback(
    (current: SlotBindings, slots: RemoteSlot[]): BindingOption[] => {
      const options = [...bindingOptions];
      const seen = new Set(options.map((option) => option.value));
      for (const slot of slots) {
        const binding = current[slot.id];
        if (!binding) continue;
        const value = bindingValue(binding);
        if (seen.has(value)) continue;
        seen.add(value);
        options.push({ value, label: resolveBindingLabel(binding) });
      }
      return options;
    },
    [bindingOptions, resolveBindingLabel]
  );

  const bindingsReady = useCallback(
    (current: SlotBindings, slots: RemoteSlot[]) =>
      slots.every((slot) => {
        const binding = current[slot.id];
        return binding != null && bindingIssue(binding) === null;
      }),
    [bindingIssue]
  );

  const bindingsForSlots = useCallback((slots: RemoteSlot[], existing: SlotBindings) => {
    const next: SlotBindings = {};
    for (const slot of slots) {
      next[slot.id] = existing[slot.id] ?? defaultBinding(slot.id);
    }
    return next;
  }, []);

  const priorityValues = useMemo(() => {
    const values = Array.from({ length: PRIORITY_OPTIONS }, (_, index) => index);
    for (const source of sources) {
      if (!values.includes(source.priority)) values.push(source.priority);
    }
    return values.sort((a, b) => a - b);
  }, [sources]);

  const setSourceBusy = (id: string, busy: boolean) => {
    setBusyIds((prev) => {
      const next = new Set(prev);
      if (busy) next.add(id);
      else next.delete(id);
      return next;
    });
  };

  const runSourceAction = async (id: string, action: () => Promise<unknown>) => {
    setSourceBusy(id, true);
    setError(null);
    try {
      await action();
      await refresh();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSourceBusy(id, false);
    }
  };

  const openBindingEditor = (source: RemoteSourceView) => {
    setBindingModalError(null);
    setBindingModal({
      source,
      preview: {
        name: source.name,
        version: null,
        updatedAt: null,
        slots: source.slots,
        sets: [],
        diagnostics: source.diagnostics,
      },
      bindings: bindingsForSlots(source.slots, source.bindings),
      mode: "edit",
    });
  };

  const handleRefreshSource = async (source: RemoteSourceView) => {
    setSourceBusy(source.id, true);
    setError(null);
    try {
      await updateRemoteSource(source.id, null);
      await refresh();
    } catch (err) {
      const message = err instanceof Error ? err.message : String(err);
      try {
        const nextPreview = await previewRemoteSourceUpdate(source.id);
        if (nextPreview && nextPreview.slots.some((slot) => !source.bindings[slot.id])) {
          setBindingModalError(null);
          setBindingModal({
            source,
            preview: nextPreview,
            bindings: bindingsForSlots(nextPreview.slots, source.bindings),
            mode: "update",
          });
          return;
        }
      } catch {}
      setError(message);
    } finally {
      setSourceBusy(source.id, false);
    }
  };

  const closeBindingModal = () => {
    if (savingBindings) return;
    setBindingModal(null);
    setBindingModalError(null);
  };

  const confirmBindingModal = async () => {
    if (
      !bindingModal ||
      savingBindings ||
      !bindingsReady(bindingModal.bindings, bindingModal.preview.slots)
    ) {
      return;
    }
    const payload: Record<string, TargetRef> = {};
    for (const slot of bindingModal.preview.slots) {
      const binding = bindingModal.bindings[slot.id];
      if (binding) payload[slot.id] = binding;
    }
    setSavingBindings(true);
    setBindingModalError(null);
    try {
      if (bindingModal.mode === "update") {
        await updateRemoteSource(bindingModal.source.id, payload);
      } else {
        await setRemoteSourceBindings(bindingModal.source.id, payload);
      }
      setBindingModal(null);
      setBindingModalError(null);
      pushToast({ title: t("rules.remote.toasts.bindingsSaved"), variant: "success" });
      await refresh();
    } catch (err) {
      setBindingModalError(err instanceof Error ? err.message : String(err));
    } finally {
      setSavingBindings(false);
    }
  };

  const resetAddState = () => {
    previewSeq.current++;
    setUrl("");
    setPreview(null);
    setPreviewedUrl(null);
    setBindings({});
    setAddError(null);
    setPreviewing(false);
  };

  const closeAddModal = () => {
    if (adding) return;
    setAddOpen(false);
    resetAddState();
  };

  const openAddModal = () => {
    if (!desktop) return;
    resetAddState();
    setAddOpen(true);
  };

  const handleUrlChange = (value: string) => {
    previewSeq.current++;
    setUrl(value);
    setPreview(null);
    setPreviewedUrl(null);
    setBindings({});
    setAddError(null);
    setPreviewing(false);
  };

  const handlePreview = async () => {
    const trimmed = url.trim();
    if (!trimmed || previewing || adding) return;
    const seq = ++previewSeq.current;
    setPreviewing(true);
    setAddError(null);
    setPreview(null);
    setPreviewedUrl(null);
    setBindings({});
    try {
      const result = await previewRemotePack(trimmed);
      if (seq !== previewSeq.current) return;
      if (!result) {
        setAddError(t("rules.remote.errors.desktopOnly"));
        return;
      }
      setPreview(result);
      setPreviewedUrl(trimmed);
      setBindings(bindingsForSlots(result.slots, {}));
    } catch (err) {
      if (seq === previewSeq.current) {
        setAddError(err instanceof Error ? err.message : String(err));
      }
    } finally {
      if (seq === previewSeq.current) setPreviewing(false);
    }
  };

  const handleAdd = async () => {
    const trimmedUrl = url.trim();
    if (
      !preview ||
      !previewedUrl ||
      previewedUrl !== trimmedUrl ||
      adding ||
      !bindingsReady(bindings, preview.slots)
    ) {
      return;
    }
    const payload: Record<string, TargetRef> = {};
    for (const slot of preview.slots) {
      const binding = bindings[slot.id];
      if (binding) payload[slot.id] = binding;
    }
    setAdding(true);
    setAddError(null);
    try {
      await addRemoteSource(previewedUrl, payload, preview.name);
      setAddOpen(false);
      resetAddState();
      pushToast({ title: t("rules.remote.toasts.added"), variant: "success" });
      await refresh();
    } catch (err) {
      setAddError(err instanceof Error ? err.message : String(err));
    } finally {
      setAdding(false);
    }
  };

  const confirmDelete = async () => {
    if (!deleteId || deleting) return;
    setDeleting(true);
    setDeleteError(null);
    try {
      await removeRemoteSource(deleteId);
      setDeleteId(null);
      setDeleteError(null);
      await refresh();
    } catch (err) {
      setDeleteError(err instanceof Error ? err.message : String(err));
    } finally {
      setDeleting(false);
    }
  };

  const addReady =
    preview != null &&
    previewedUrl === url.trim() &&
    bindingsReady(bindings, preview.slots) &&
    !adding;
  const modalBindingsReady =
    bindingModal != null &&
    bindingsReady(bindingModal.bindings, bindingModal.preview.slots) &&
    !savingBindings;
  const addBindingOptions = preview ? optionsFor(bindings, preview.slots) : [];
  const bindingModalOptions = bindingModal
    ? optionsFor(bindingModal.bindings, bindingModal.preview.slots)
    : [];

  return (
    <section className="flex flex-col gap-2" aria-label={t("rules.remote.section")}>
      <div className="flex items-center justify-between gap-2">
        <div className="text-caption text-fg-muted">
          {!loading && t("rules.remote.summary", { count: sources.length })}
        </div>
        <Button size="sm" variant="secondary" disabled={!desktop} onClick={openAddModal}>
          <Icon icon={Plus} />
          {t("rules.remote.add")}
        </Button>
      </div>

      {error && (
        <InlineAlert
          variant="error"
          action={
            !loading ? (
              <Button size="xs" variant="secondary" onClick={() => void refresh(true)}>
                {t("rules.remote.retry")}
              </Button>
            ) : undefined
          }
        >
          {error}
        </InlineAlert>
      )}
      {!desktop && <InlineAlert variant="info">{t("rules.remote.errors.desktopOnly")}</InlineAlert>}

      {loading ? (
        <div className="rounded-lg border border-line bg-card px-3 py-4 text-caption text-fg-muted">
          {t("rules.remote.loading")}
        </div>
      ) : sources.length === 0 ? (
        error ? null : (
          <EmptyState>
            <div className="text-body font-medium text-fg">{t("rules.remote.emptyTitle")}</div>
            <div className="mt-1 text-caption text-fg-muted">{t("rules.remote.emptyHint")}</div>
          </EmptyState>
        )
      ) : (
        <div className="flex flex-col gap-2">
          {sources.map((source) => {
            const busy = busyIds.has(source.id);
            const sourceDiagnostics = source.diagnostics.filter(
              (diag) => !source.sets.some((set) => isDiagnosticForSet(diag, source.id, set.id))
            );
            return (
              <div
                key={source.id}
                className="flex flex-col gap-2 rounded-lg border border-line bg-card px-3 py-2.5"
              >
                <div className="flex items-center gap-2">
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2">
                      <span className="truncate text-body font-medium text-fg" title={source.name}>
                        {source.name}
                      </span>
                      <Badge variant={statusTone(source.status)}>
                        {t(`rules.remote.status.${source.status}`)}
                      </Badge>
                    </div>
                    {source.slots.length > 0 && (
                      <div className="flex flex-wrap items-center gap-1.5 text-caption text-fg-muted">
                        {source.slots.map((slot) => {
                          const label = resolveBindingLabel(source.bindings[slot.id]);
                          return (
                            <span
                              key={slot.id}
                              title={`${slot.name ?? slot.id} → ${label}`}
                              className="max-w-full break-all rounded bg-subtle px-1.5 py-0.5"
                            >
                              {slot.name ?? slot.id} → {label}
                            </span>
                          );
                        })}
                      </div>
                    )}
                    {source.lastError && (
                      <div className="text-caption text-danger">{source.lastError.message}</div>
                    )}
                  </div>
                  <Switch
                    label={t("rules.remote.enableSource", { name: source.name })}
                    checked={source.enabled}
                    disabled={busy}
                    onCheckedChange={(checked) =>
                      void runSourceAction(source.id, () =>
                        setRemoteSourceEnabled(source.id, checked)
                      )
                    }
                  />
                  <Select
                    className="w-auto shrink-0"
                    aria-label={t("rules.remote.priorityFor", { name: source.name })}
                    value={String(source.priority)}
                    disabled={busy}
                    onChange={(event) =>
                      void runSourceAction(source.id, () =>
                        setRemoteSourcePriority(source.id, Number(event.target.value))
                      )
                    }
                  >
                    {priorityValues.map((value) => (
                      <option key={value} value={String(value)}>
                        {value}
                      </option>
                    ))}
                  </Select>
                  <Button
                    size="icon-xs"
                    variant="ghost"
                    aria-label={t("rules.remote.editBindings", { name: source.name })}
                    disabled={busy}
                    onClick={() => openBindingEditor(source)}
                  >
                    <Icon icon={SlidersHorizontal} />
                  </Button>
                  <Button
                    size="icon-xs"
                    variant="ghost"
                    aria-label={t("rules.remote.refresh", { name: source.name })}
                    disabled={busy}
                    onClick={() => void handleRefreshSource(source)}
                  >
                    <Icon icon={RefreshCw} />
                  </Button>
                  <Button
                    size="icon-xs"
                    variant="ghost"
                    aria-label={t("rules.remote.delete", { name: source.name })}
                    disabled={busy}
                    onClick={() => {
                      setDeleteError(null);
                      setDeleteId(source.id);
                    }}
                  >
                    <Icon icon={Trash2} />
                  </Button>
                </div>

                {sourceDiagnostics.map((diag, index) => (
                  <InlineAlert key={`${diag.code}-${index}`} variant={diagnosticVariant(diag)}>
                    {diag.message}
                  </InlineAlert>
                ))}
                {source.sets.length > 0 && (
                  <div className="flex flex-col gap-1 pl-1">
                    {source.sets.map((set) => {
                      const setLabel = set.name ?? set.id;
                      const targetLabel = resolveBindingLabel(source.bindings[set.intent]);
                      const setDiags = source.diagnostics.filter((diag) =>
                        isDiagnosticForSet(diag, source.id, set.id)
                      );
                      return (
                        <div key={set.id} className="flex flex-col gap-1">
                          <div className="flex items-center gap-2 text-caption text-fg-secondary">
                            <Switch
                              label={t("rules.remote.enableSet", {
                                setId: setLabel,
                                source: source.name,
                              })}
                              checked={set.enabled}
                              disabled={busy}
                              onCheckedChange={(checked) =>
                                void runSourceAction(source.id, () =>
                                  setRemoteSetEnabled(source.id, set.id, checked)
                                )
                              }
                            />
                            <span
                              className="min-w-0 flex-1 truncate"
                              title={`${setLabel} · ${set.behavior}/${set.format} · ${set.intent} → ${targetLabel}`}
                            >
                              {setLabel} · {set.behavior}/{set.format} · {set.intent} →{" "}
                              {targetLabel}
                            </span>
                            <Num className="text-fg-muted">
                              {set.entryCount != null
                                ? set.entryCount
                                : t("rules.remote.unknownCount")}
                            </Num>
                          </div>
                          {setDiags.map((diag, index) => (
                            <InlineAlert
                              key={`${diag.code}-${index}`}
                              variant={diagnosticVariant(diag)}
                            >
                              {diag.message}
                            </InlineAlert>
                          ))}
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>
            );
          })}
        </div>
      )}

      <Modal
        open={addOpen}
        onClose={closeAddModal}
        ariaLabel={t("rules.remote.add")}
        className="w-full max-w-lg overflow-hidden"
      >
        <ModalHeader title={t("rules.remote.add")} onClose={closeAddModal} closeDisabled={adding} />
        <div className="flex flex-col gap-3 p-4">
          <div className="flex gap-2">
            <Input
              value={url}
              onChange={(event) => handleUrlChange(event.target.value)}
              placeholder="https://example.com/vanta-rules.yaml"
              aria-label={t("rules.remote.urlLabel")}
              disabled={adding}
              mono
            />
            <Button
              size="sm"
              variant="secondary"
              disabled={!url.trim() || previewing || adding}
              onClick={() => void handlePreview()}
            >
              {previewing ? t("rules.remote.previewing") : t("rules.remote.preview")}
            </Button>
          </div>
          {addError && <InlineAlert variant="error">{addError}</InlineAlert>}
          {preview && (
            <div className="flex flex-col gap-2">
              <div className="text-body text-fg">
                {preview.name}
                {preview.version ? ` · ${preview.version}` : ""}
              </div>
              <div className="text-caption text-fg-muted">
                {t("rules.remote.setCount", { count: preview.sets.length })}
              </div>
              {preview.diagnostics.map((diag, index) => (
                <InlineAlert key={`${diag.code}-${index}`} variant={diagnosticVariant(diag)}>
                  {diag.message}
                </InlineAlert>
              ))}
              {preview.sets.length > 0 && (
                <div className="flex flex-col gap-1">
                  <div className="text-caption text-fg-muted">{t("rules.remote.previewSets")}</div>
                  {preview.sets.map((set) => (
                    <div
                      key={set.id}
                      className="truncate text-caption text-fg-secondary"
                      title={`${set.name ?? set.id} · ${set.behavior}/${set.format} · ${set.intent}`}
                    >
                      {set.name ?? set.id} · {set.behavior}/{set.format} · {set.intent}
                    </div>
                  ))}
                </div>
              )}
              {preview.slots.map((slot) => {
                const binding = bindings[slot.id];
                return (
                  <SlotBindingRow
                    key={slot.id}
                    slot={slot}
                    binding={binding}
                    options={addBindingOptions}
                    issue={bindingIssue(binding)}
                    onChange={(next) => setBindings((prev) => ({ ...prev, [slot.id]: next }))}
                  />
                );
              })}
            </div>
          )}
        </div>
        <ModalFooter>
          <Button variant="secondary" disabled={adding} onClick={closeAddModal}>
            {t("ui.cancel")}
          </Button>
          <Button variant="primary" disabled={!addReady} onClick={() => void handleAdd()}>
            {adding ? t("rules.remote.adding") : t("rules.remote.confirmAdd")}
          </Button>
        </ModalFooter>
      </Modal>

      <Modal
        open={bindingModal !== null}
        onClose={closeBindingModal}
        ariaLabel={t("rules.remote.bindingsTitle")}
        className="w-full max-w-lg overflow-hidden"
      >
        <ModalHeader
          title={t("rules.remote.bindingsTitle")}
          onClose={closeBindingModal}
          closeDisabled={savingBindings}
        />
        <div className="flex flex-col gap-2 p-4">
          {bindingModalError && <InlineAlert variant="error">{bindingModalError}</InlineAlert>}
          {bindingModal &&
            bindingModal.preview.slots.map((slot) => {
              const binding = bindingModal.bindings[slot.id];
              return (
                <SlotBindingRow
                  key={slot.id}
                  slot={slot}
                  binding={binding}
                  options={bindingModalOptions}
                  issue={bindingIssue(binding)}
                  onChange={(next) => {
                    setBindingModalError(null);
                    setBindingModal((prev) =>
                      prev ? { ...prev, bindings: { ...prev.bindings, [slot.id]: next } } : prev
                    );
                  }}
                />
              );
            })}
        </div>
        <ModalFooter>
          <Button variant="secondary" disabled={savingBindings} onClick={closeBindingModal}>
            {t("ui.cancel")}
          </Button>
          <Button
            variant="primary"
            disabled={!modalBindingsReady}
            onClick={() => void confirmBindingModal()}
          >
            {savingBindings ? t("rules.remote.savingBindings") : t("rules.remote.saveBindings")}
          </Button>
        </ModalFooter>
      </Modal>

      <ConfirmDialog
        open={deleteId !== null}
        title={t("rules.remote.deleteTitle")}
        description={t("rules.remote.deleteDescription")}
        confirmText={t("rules.remote.deleteConfirm")}
        loading={deleting}
        error={deleteError}
        onCancel={() => {
          if (deleting) return;
          setDeleteId(null);
          setDeleteError(null);
        }}
        onConfirm={confirmDelete}
      />
    </section>
  );
}
