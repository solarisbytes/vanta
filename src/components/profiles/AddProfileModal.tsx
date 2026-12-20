import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Download, Loader2 } from "lucide-react";
import {
  Button,
  Icon,
  InlineAlert,
  Modal,
  ModalFooter,
  ModalHeader,
  SegmentedControl,
} from "@/components/ui";
import { useAsyncAction } from "@/hooks/useAsyncAction";
import { parseHeaderLines } from "@/lib/subscriptionHeaders";
import { cn } from "@/lib/cn";
import { extractHostname } from "@/lib/format";
import { useAppStore } from "@/stores/useAppStore";
import { LocalProfileFields } from "./LocalProfileFields";
import { RemoteProfileFields } from "./RemoteProfileFields";

type AddSourceTab = "remote" | "local";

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

export function AddProfileModal({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { t } = useTranslation();
  const addProfile = useAppStore((s) => s.addProfile);
  const localCount = useAppStore((s) => s.profiles.filter((p) => p.type !== "remote").length);

  const [tab, setTab] = useState<AddSourceTab>("remote");
  const [remoteUrl, setRemoteUrl] = useState("");
  const [remoteName, setRemoteName] = useState("");
  const [remoteHeaders, setRemoteHeaders] = useState("");
  const [localName, setLocalName] = useState("");
  const [localYaml, setLocalYaml] = useState(DEFAULT_LOCAL_YAML);
  const { pending: submitting, run } = useAsyncAction();
  const [formError, setFormError] = useState<string | null>(null);
  const bodyRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (open) {
      setTab("remote");
      setFormError(null);
    }
  }, [open]);

  // The two source tabs stay mounted so switching them does not resize the
  // dialog. Focus the active tab's first field explicitly instead.
  useLayoutEffect(() => {
    if (!open) return;
    const id = tab === "remote" ? "profile-remote-url" : "profile-local-name";
    bodyRef.current?.querySelector<HTMLInputElement>(`#${id}`)?.focus();
  }, [open, tab]);

  const handleSubmit = () => {
    setFormError(null);

    if (tab === "remote") {
      const trimmedUrl = remoteUrl.trim();
      if (!trimmedUrl) return;
      void run(async () => {
        const displayName =
          remoteName.trim() || extractHostname(trimmedUrl) || t("profiles.defaults.remoteName");
        const result = await addProfile(
          displayName,
          trimmedUrl,
          undefined,
          parseHeaderLines(remoteHeaders)
        );
        if (result.ok) {
          setRemoteUrl("");
          setRemoteName("");
          setRemoteHeaders("");
          onClose();
        } else {
          setFormError(result.error || t("profiles.errors.fetchFailed"));
        }
      });
      return;
    }

    if (!localYaml.trim()) return;
    void run(async () => {
      const name = localName.trim() || t("profiles.defaults.localName", { number: localCount + 1 });
      const result = await addProfile(name, undefined, localYaml);
      if (result.ok) {
        setLocalName("");
        setLocalYaml(DEFAULT_LOCAL_YAML);
        onClose();
      } else {
        setFormError(result.error || t("profiles.errors.yamlInvalid"));
      }
    });
  };

  const close = () => {
    if (!submitting) onClose();
  };

  return (
    <Modal
      open={open}
      onClose={close}
      ariaLabel={t("profiles.add.title")}
      className="flex max-h-[86vh] w-full max-w-xl flex-col overflow-hidden"
    >
      <ModalHeader title={t("profiles.add.title")} onClose={onClose} closeDisabled={submitting} />

      <div className="px-5 py-2.5">
        <SegmentedControl
          value={tab}
          ariaLabel={t("profiles.add.sourceAria")}
          options={[
            { id: "remote", label: t("profiles.add.remoteTab") },
            { id: "local", label: t("profiles.add.localTab") },
          ]}
          onChange={(next) => {
            if (submitting) return;
            setTab(next);
            setFormError(null);
          }}
        />
      </div>

      <div ref={bodyRef} className="flex-1 space-y-3.5 overflow-y-auto p-5">
        <div className="grid">
          <div
            aria-hidden={tab !== "remote"}
            inert={tab !== "remote"}
            className={cn("col-start-1 row-start-1 space-y-3.5", tab !== "remote" && "invisible")}
          >
            <RemoteProfileFields
              url={remoteUrl}
              name={remoteName}
              headersText={remoteHeaders}
              disabled={submitting}
              onUrlChange={setRemoteUrl}
              onNameChange={setRemoteName}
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
              onYamlChange={setLocalYaml}
              onError={setFormError}
            />
          </div>
        </div>

        {formError && (
          <InlineAlert className="rounded-lg p-3 [&>div]:break-all">{formError}</InlineAlert>
        )}
      </div>

      <ModalFooter>
        <Button variant="secondary" disabled={submitting} onClick={onClose}>
          {t("profiles.actions.cancel")}
        </Button>
        <Button
          variant="primary"
          disabled={submitting || (tab === "remote" ? !remoteUrl.trim() : !localYaml.trim())}
          onClick={() => void handleSubmit()}
        >
          {submitting ? (
            <>
              <Icon icon={Loader2} className="animate-spin" />
              {tab === "remote" ? t("profiles.add.fetching") : t("profiles.add.validatingCreate")}
            </>
          ) : tab === "remote" ? (
            <>
              <Icon icon={Download} />
              {t("profiles.add.fetchAndImport")}
            </>
          ) : (
            t("profiles.add.validateAndCreate")
          )}
        </Button>
      </ModalFooter>
    </Modal>
  );
}
