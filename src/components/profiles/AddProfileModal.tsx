import { useEffect, useLayoutEffect, useRef, useState, type ClipboardEvent } from "react";
import { useTranslation } from "react-i18next";
import { Download, FileUp, Loader2, QrCode } from "lucide-react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import jsQR from "jsqr";
import {
  Badge,
  Button,
  FileButton,
  FormField,
  Icon,
  InlineAlert,
  Input,
  Modal,
  ModalFooter,
  ModalHeader,
  Num,
  SegmentedControl,
} from "@/components/ui";
import { useAsyncAction } from "@/hooks/useAsyncAction";
import { mergeUserAgentHeader } from "@/lib/profileHeaders";
import { cn } from "@/lib/cn";
import { extractHostname } from "@/lib/format";
import {
  CLASH_LINK_RE,
  CLASH_YAML_SECTION_RE,
  NODE_URI_RE,
  REMOTE_URL_RE,
  exceedsFrontendImportLimit,
  looksLikeBase64NodeList,
} from "@/lib/importPreview";
import {
  importProfileLocal,
  importProfileUrl,
  importNodesAsProfile,
  inspectImportFile,
  inspectImportInput,
  isTauriRuntime,
} from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type { ImportPreview, PendingDeepLink, ProfileFetchMode } from "@/types/vanta";
import { LocalProfileFields } from "./LocalProfileFields";
import { RemoteProfileFields } from "./RemoteProfileFields";

function readFileAsDataUrl(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === "string") resolve(reader.result);
      else reject(new Error("image read failed"));
    };
    reader.onerror = () => reject(new Error("image read failed"));
    reader.readAsDataURL(file);
  });
}

async function decodeQrImage(file: File): Promise<string | null> {
  // Use a data: URL so release CSP (`img-src 'self' data:`) covers QR decoding
  // without widening policy to blob:.
  const dataUrl = await readFileAsDataUrl(file);
  const img = await new Promise<HTMLImageElement>((resolve, reject) => {
    const el = new Image();
    el.onload = () => resolve(el);
    el.onerror = () => reject(new Error("image load failed"));
    el.src = dataUrl;
  });
  const maxDim = 1600;
  const scale = Math.min(1, maxDim / Math.max(img.width, img.height, 1));
  const width = Math.max(1, Math.round(img.width * scale));
  const height = Math.max(1, Math.round(img.height * scale));
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext("2d");
  if (!ctx) return null;
  ctx.drawImage(img, 0, 0, width, height);
  const imageData = ctx.getImageData(0, 0, width, height);
  const result = jsQR(imageData.data, width, height);
  return result?.data?.trim() || null;
}

type AddSourceTab = "remote" | "local";

const MAX_QR_IMAGE_BYTES = 16 * 1024 * 1024;

const BROWSER_NODE_LIST_FALLBACK_YAML = `# Imported node list (browser preview)
mode: rule
rules:
  - MATCH,DIRECT
`;

const DEFAULT_LOCAL_YAML = `mixed-port: 7897
allow-lan: false
mode: rule
log-level: info

proxies: []

proxy-groups:
  - name: "PROXY"
    type: select
    proxies:
      - DIRECT

rules:
  - MATCH,DIRECT
`;

function isPartialLocalYamlEdit(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLTextAreaElement) || target.id !== "profile-local-yaml") {
    return false;
  }
  const hasExisting = target.value.length > 0;
  const allSelected = target.selectionStart === 0 && target.selectionEnd === target.value.length;
  return hasExisting && !allSelected;
}

function previewBadgeLabel(
  t: (
    key:
      | "profiles.preview.deepLinkBadge"
      | "profiles.preview.remoteBadge"
      | "profiles.preview.yamlBadge"
      | "profiles.preview.nodeListBadge"
  ) => string,
  preview: ImportPreview | null,
  fromDeepLink: boolean
): string {
  if (fromDeepLink) return t("profiles.preview.deepLinkBadge");
  if (!preview) return "";
  switch (preview.kind) {
    case "remoteUrl":
      return t("profiles.preview.remoteBadge");
    case "clashYaml":
      return t("profiles.preview.yamlBadge");
    case "nodeList":
      return t("profiles.preview.nodeListBadge");
    default:
      return "";
  }
}

export function AddProfileModal({
  open,
  initialDeepLink = null,
  initialImportPreview = null,
  onClose,
}: {
  open: boolean;
  initialDeepLink?: PendingDeepLink | null;
  initialImportPreview?: ImportPreview | null;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const addProfile = useAppStore((s) => s.addProfile);
  const reloadProfiles = useAppStore((s) => s.reloadProfiles);
  const localCount = useAppStore((s) => s.profiles.filter((p) => p.type !== "remote").length);

  const [tab, setTab] = useState<AddSourceTab>("remote");
  const [remoteUrl, setRemoteUrl] = useState("");
  const [remoteName, setRemoteName] = useState("");
  const [remoteUserAgent, setRemoteUserAgent] = useState("");
  const [remoteFetchMode, setRemoteFetchMode] = useState<ProfileFetchMode>("auto");
  const [remoteHeaders, setRemoteHeaders] = useState("");
  const [localName, setLocalName] = useState("");
  const [localYaml, setLocalYaml] = useState(DEFAULT_LOCAL_YAML);
  const [nodeListInput, setNodeListInput] = useState("");
  const [importToken, setImportToken] = useState<string | null>(null);
  const [nodeListName, setNodeListName] = useState("");
  const [preview, setPreview] = useState<ImportPreview | null>(null);
  const [fromDeepLink, setFromDeepLink] = useState(false);
  const { pending: submitting, run } = useAsyncAction();
  const [formError, setFormError] = useState<string | null>(null);
  const bodyRef = useRef<HTMLDivElement>(null);
  // Only the newest inspect request may touch the form, and only while open.
  const inspectSeqRef = useRef(0);
  const openRef = useRef(open);
  openRef.current = open;

  const isInspectCurrent = (seq: number) => seq === inspectSeqRef.current && openRef.current;

  const clearNodeListSource = () => {
    setNodeListInput("");
  };

  const applyImportPreview = (result: ImportPreview, deepLink: boolean, rawFallback?: string) => {
    setFromDeepLink(deepLink);
    if (result.kind === "invalid") {
      setPreview(null);
      setImportToken(null);
      clearNodeListSource();
      setFormError(result.error ?? t("profiles.errors.fetchFailed"));
      return;
    }
    setPreview(result);
    setFormError(result.error ?? null);
    if (result.kind === "remoteUrl") {
      clearNodeListSource();
      setTab("remote");
      setRemoteUrl(result.remoteUrl ?? "");
      setImportToken(result.importToken ?? null);
      if (result.suggestedName) {
        setRemoteName((prev) => prev.trim() || result.suggestedName || "");
      }
    } else if (result.kind === "clashYaml") {
      clearNodeListSource();
      setTab("local");
      // Production previews are redacted: the validated content stays behind the
      // opaque token, so the editor only shows raw YAML when the backend sent it.
      setLocalYaml(result.yamlContent ?? "");
      setImportToken(result.importToken ?? null);
      if (result.suggestedName) {
        setLocalName((prev) => prev.trim() || result.suggestedName || "");
      }
    } else if (result.kind === "nodeList") {
      const token = result.importToken ?? null;
      setImportToken(token);
      // Tauri keeps raw node credentials in Rust behind the one-shot token.
      // Only the plain-browser demo fallback needs the raw text locally.
      const browserFallback = !token && !isTauriRuntime() ? (rawFallback ?? "") : "";
      setNodeListInput(browserFallback);
      setNodeListName(result.suggestedName ?? "");
    }
  };

  const resetNodeListFields = () => {
    clearNodeListSource();
    setImportToken(null);
    setNodeListName("");
  };

  const resetRemoteFields = (url = "", name = "") => {
    setRemoteUrl(url);
    setRemoteName(name);
    setRemoteUserAgent("");
    setRemoteFetchMode("auto");
    setRemoteHeaders("");
  };

  useEffect(() => {
    // Any open/close transition invalidates in-flight inspections.
    inspectSeqRef.current += 1;
    if (!open) return;
    setFormError(null);
    if (initialDeepLink) {
      setTab("remote");
      resetRemoteFields(initialDeepLink.url, initialDeepLink.name ?? "");
      resetNodeListFields();
      setFromDeepLink(true);
      setPreview({
        kind: "remoteUrl",
        remoteUrl: initialDeepLink.url,
        suggestedName: initialDeepLink.name ?? null,
        sourceLabel: initialDeepLink.sourceLabel,
        nodeCount: 0,
        groupCount: 0,
        ruleCount: 0,
        protocolCounts: {},
      });
      return;
    }
    if (initialImportPreview) {
      resetRemoteFields();
      setLocalName("");
      setLocalYaml(DEFAULT_LOCAL_YAML);
      resetNodeListFields();
      setTab("remote");
      applyImportPreview(initialImportPreview, false);
      return;
    }
    setTab("remote");
    setFromDeepLink(false);
    resetNodeListFields();
    setPreview(null);
  }, [open, initialDeepLink, initialImportPreview]);

  // The two source tabs stay mounted so switching them does not resize the
  // dialog. Focus the active tab's first field explicitly instead.
  useLayoutEffect(() => {
    if (!open) return;
    const id = tab === "remote" ? "profile-remote-url" : "profile-local-name";
    bodyRef.current?.querySelector<HTMLInputElement>(`#${id}`)?.focus();
  }, [open, tab]);

  const handlePasteInspect = (event: ClipboardEvent<HTMLDivElement>) => {
    if (isPartialLocalYamlEdit(event.target)) return;
    const raw = event.clipboardData.getData("text") ?? "";
    if (!raw) return;
    if (exceedsFrontendImportLimit(raw)) {
      // Reject before any regex/whitespace-strip/base64 work on huge payloads.
      event.preventDefault();
      setFormError(t("profiles.errors.fileTooLarge"));
      return;
    }
    const pasted = raw.trim();
    if (!pasted) return;
    const deepLink = CLASH_LINK_RE.test(pasted);
    const remoteLike = deepLink || REMOTE_URL_RE.test(pasted);
    const yamlLike = CLASH_YAML_SECTION_RE.test(pasted);
    const nodeListLike = NODE_URI_RE.test(pasted) || looksLikeBase64NodeList(pasted);
    if (!remoteLike && !yamlLike && !nodeListLike) return;

    // Cancel the native paste synchronously; calling preventDefault from the
    // async inspection callback would be too late and would pollute whichever
    // field happened to have focus.
    event.preventDefault();
    setFormError(null);
    const seq = ++inspectSeqRef.current;
    void inspectImportInput(pasted)
      .then((result) => {
        if (!isInspectCurrent(seq) || !result) return;
        applyImportPreview(result, deepLink, pasted);
      })
      .catch(() => {
        if (isInspectCurrent(seq)) setFormError(t("profiles.errors.fetchFailed"));
      });
  };

  const handleImportFileClick = async () => {
    if (!isTauriRuntime()) return;
    setFormError(null);
    const seq = ++inspectSeqRef.current;
    try {
      const selected = await openDialog({
        multiple: false,
        filters: [{ name: "Profile", extensions: ["yaml", "yml", "txt"] }],
      });
      if (!selected || typeof selected !== "string") return;
      if (!isInspectCurrent(seq)) return;
      const result = await inspectImportFile(selected);
      if (!isInspectCurrent(seq) || !result) return;
      applyImportPreview(result, false);
    } catch (err) {
      if (isInspectCurrent(seq)) {
        setFormError(err instanceof Error ? err.message : String(err));
      }
    }
  };

  const handleQrFileSelected = async (file: File | undefined) => {
    if (!file) return;
    setFormError(null);
    if (file.size > MAX_QR_IMAGE_BYTES) {
      setFormError(t("profiles.errors.fileTooLarge"));
      return;
    }
    const seq = ++inspectSeqRef.current;
    try {
      const decoded = await decodeQrImage(file);
      if (!isInspectCurrent(seq)) return;
      if (!decoded) {
        setFormError(t("profiles.add.qrNotFound"));
        return;
      }
      if (exceedsFrontendImportLimit(decoded)) {
        setFormError(t("profiles.errors.fileTooLarge"));
        return;
      }
      const result = await inspectImportInput(decoded);
      if (!isInspectCurrent(seq) || !result) return;
      applyImportPreview(result, CLASH_LINK_RE.test(decoded), decoded);
    } catch {
      if (isInspectCurrent(seq)) setFormError(t("profiles.add.qrDecodeFailed"));
    }
  };

  const isNodeListMode =
    preview?.kind === "nodeList" && (Boolean(importToken) || nodeListInput.trim().length > 0);
  const remoteToken = preview?.kind === "remoteUrl" ? importToken : null;
  const localToken = preview?.kind === "clashYaml" ? importToken : null;

  const handleSubmit = () => {
    setFormError(null);

    if (isNodeListMode) {
      void run(async () => {
        const displayName =
          nodeListName.trim() ||
          preview?.suggestedName ||
          t("profiles.defaults.localName", { number: localCount + 1 });
        try {
          if (!isTauriRuntime()) {
            const result = await addProfile(
              displayName,
              undefined,
              nodeListInput.trim() || BROWSER_NODE_LIST_FALLBACK_YAML
            );
            if (!result.ok) {
              setFormError(result.error || t("store.profiles.createFailed"));
              return;
            }
          } else {
            const imported = await importNodesAsProfile(
              displayName,
              undefined,
              importToken ?? undefined
            );
            if (!imported) {
              setFormError(t("store.profiles.createFailed"));
              return;
            }
          }
          await reloadProfiles();
          resetNodeListFields();
          setPreview(null);
          setFromDeepLink(false);
          onClose();
        } catch (err) {
          setFormError(err instanceof Error ? err.message : String(err));
        }
      });
      return;
    }

    if (tab === "remote") {
      const trimmedUrl = remoteUrl.trim();
      if (!trimmedUrl && !remoteToken) return;
      void run(async () => {
        const displayName =
          remoteName.trim() || extractHostname(trimmedUrl) || t("profiles.defaults.remoteName");
        try {
          if (remoteToken) {
            // Token-validated preview: the raw URL never reached the frontend.
            const imported = await importProfileUrl(
              "",
              displayName,
              mergeUserAgentHeader(remoteHeaders, remoteUserAgent),
              remoteFetchMode,
              remoteToken
            );
            if (!imported) {
              setFormError(t("store.profiles.createFailed"));
              return;
            }
            await reloadProfiles();
          } else {
            const result = await addProfile(
              displayName,
              trimmedUrl,
              undefined,
              mergeUserAgentHeader(remoteHeaders, remoteUserAgent),
              remoteFetchMode
            );
            if (!result.ok) {
              setFormError(result.error || t("profiles.errors.fetchFailed"));
              return;
            }
          }
        } catch (err) {
          setFormError(err instanceof Error ? err.message : String(err));
          return;
        }
        setRemoteUrl("");
        setRemoteName("");
        setRemoteUserAgent("");
        setRemoteFetchMode("auto");
        setRemoteHeaders("");
        setImportToken(null);
        setPreview(null);
        setFromDeepLink(false);
        onClose();
      });
      return;
    }

    if (!localYaml.trim() && !localToken) return;
    void run(async () => {
      const name = localName.trim() || t("profiles.defaults.localName", { number: localCount + 1 });
      try {
        if (localToken) {
          // Token-validated preview: the raw YAML never reached the frontend.
          const imported = await importProfileLocal(name, "", localToken);
          if (!imported) {
            setFormError(t("store.profiles.createFailed"));
            return;
          }
          await reloadProfiles();
        } else {
          const result = await addProfile(name, undefined, localYaml);
          if (!result.ok) {
            setFormError(result.error || t("profiles.errors.yamlInvalid"));
            return;
          }
        }
      } catch (err) {
        setFormError(err instanceof Error ? err.message : String(err));
        return;
      }
      setLocalName("");
      setLocalYaml(DEFAULT_LOCAL_YAML);
      setImportToken(null);
      setPreview(null);
      setFromDeepLink(false);
      onClose();
    });
  };

  const close = () => {
    if (!submitting) onClose();
  };

  const protocolEntries = preview ? Object.entries(preview.protocolCounts) : [];
  const badgeLabel = previewBadgeLabel(t, preview, fromDeepLink);

  let submitLabel: string;
  if (isNodeListMode) {
    submitLabel = t("profiles.add.importNodes");
  } else if (tab === "remote") {
    submitLabel = t("profiles.add.fetchAndImport");
  } else {
    submitLabel = t("profiles.add.validateAndCreate");
  }
  const submittingLabel =
    isNodeListMode || tab === "local"
      ? t("profiles.add.validatingCreate")
      : t("profiles.add.fetching");
  let submitDisabled = submitting;
  if (!submitDisabled && !isNodeListMode) {
    submitDisabled =
      tab === "remote" ? !remoteUrl.trim() && !remoteToken : !localYaml.trim() && !localToken;
  }

  return (
    <Modal
      open={open}
      onClose={close}
      ariaLabel={t("profiles.add.title")}
      className="flex max-h-[86vh] w-full max-w-xl flex-col overflow-hidden"
    >
      <ModalHeader title={t("profiles.add.title")} onClose={onClose} closeDisabled={submitting} />

      <div className="flex flex-wrap items-center justify-between gap-2 px-5 py-2.5">
        <SegmentedControl
          value={tab}
          ariaLabel={t("profiles.add.sourceAria")}
          options={[
            { id: "remote", label: t("profiles.add.remoteTab") },
            { id: "local", label: t("profiles.add.localTab") },
          ]}
          onChange={(next) => {
            if (submitting) return;
            inspectSeqRef.current += 1;
            setTab(next);
            resetNodeListFields();
            setPreview(null);
            setFromDeepLink(false);
            setFormError(null);
          }}
        />
        <div className="flex items-center gap-1.5">
          {isTauriRuntime() && (
            <Button
              size="sm"
              variant="secondary"
              disabled={submitting}
              onClick={() => void handleImportFileClick()}
            >
              <Icon icon={FileUp} size="xs" />
              {t("profiles.add.importFile")}
            </Button>
          )}
          <FileButton
            size="sm"
            variant="secondary"
            accept="image/png,image/jpeg,image/webp"
            disabled={submitting}
            onFileChange={(file) => void handleQrFileSelected(file)}
          >
            <Icon icon={QrCode} size="xs" />
            {t("profiles.add.scanQr")}
          </FileButton>
        </div>
      </div>

      <div
        ref={bodyRef}
        onPaste={handlePasteInspect}
        className="flex-1 space-y-3.5 overflow-y-auto p-5"
      >
        {preview && preview.kind !== "invalid" && (
          <InlineAlert variant="info">
            <div className="flex flex-wrap items-center gap-2">
              {badgeLabel && <Badge variant="neutral">{badgeLabel}</Badge>}
              {preview.sourceLabel && (
                <Num className="truncate text-caption text-fg">{preview.sourceLabel}</Num>
              )}
              {(preview.kind === "clashYaml" || preview.kind === "nodeList") && (
                <Num className="text-caption text-fg-secondary">
                  {t("profiles.preview.summary", {
                    nodes: preview.nodeCount,
                    groups: preview.groupCount,
                    rules: preview.ruleCount,
                  })}
                </Num>
              )}
              {protocolEntries.map(([proto, count]) => (
                <Badge key={proto} variant="neutral" mono>
                  {proto} {count}
                </Badge>
              ))}
            </div>
          </InlineAlert>
        )}

        {isNodeListMode && (
          <FormField label={t("profiles.fields.profileName")}>
            <Input
              value={nodeListName}
              onChange={(event) => setNodeListName(event.target.value)}
              placeholder={
                preview?.suggestedName ||
                t("profiles.defaults.localName", { number: localCount + 1 })
              }
              disabled={submitting}
            />
          </FormField>
        )}

        {!isNodeListMode && (
          <div className="grid">
            <div
              aria-hidden={tab !== "remote"}
              inert={tab !== "remote"}
              className={cn("col-start-1 row-start-1 space-y-3.5", tab !== "remote" && "invisible")}
            >
              <RemoteProfileFields
                url={remoteUrl}
                name={remoteName}
                userAgent={remoteUserAgent}
                fetchMode={remoteFetchMode}
                headersText={remoteHeaders}
                disabled={submitting}
                onUrlChange={(value) => {
                  setRemoteUrl(value);
                  if (fromDeepLink) setFromDeepLink(false);
                  // Editing the source invalidates a token-validated preview.
                  if (remoteToken) {
                    setImportToken(null);
                    setPreview(null);
                  }
                }}
                onNameChange={setRemoteName}
                onUserAgentChange={setRemoteUserAgent}
                onFetchModeChange={setRemoteFetchMode}
                onHeadersChange={setRemoteHeaders}
                onError={setFormError}
                onSubmit={() => void handleSubmit()}
              />
            </div>
            <div
              aria-hidden={tab !== "local"}
              inert={tab !== "local"}
              className={cn("col-start-1 row-start-1 space-y-3.5", tab !== "local" && "invisible")}
            >
              <LocalProfileFields
                name={localName}
                yaml={localYaml}
                localCount={localCount}
                disabled={submitting}
                onNameChange={setLocalName}
                onYamlChange={(value) => {
                  setLocalYaml(value);
                  // Editing the YAML invalidates a token-validated preview.
                  if (localToken) {
                    setImportToken(null);
                    setPreview(null);
                  }
                }}
                onError={setFormError}
              />
            </div>
          </div>
        )}

        {formError && (
          <InlineAlert className="rounded-lg p-3 [&>div]:break-all">{formError}</InlineAlert>
        )}
      </div>

      <ModalFooter>
        <Button variant="secondary" disabled={submitting} onClick={onClose}>
          {t("profiles.actions.cancel")}
        </Button>
        <Button variant="primary" disabled={submitDisabled} onClick={() => void handleSubmit()}>
          {submitting ? (
            <>
              <Icon icon={Loader2} className="animate-spin" />
              {submittingLabel}
            </>
          ) : tab === "remote" && !isNodeListMode ? (
            <>
              <Icon icon={Download} />
              {submitLabel}
            </>
          ) : (
            submitLabel
          )}
        </Button>
      </ModalFooter>
    </Modal>
  );
}
