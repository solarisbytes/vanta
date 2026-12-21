import { useEffect, useState, type ReactNode } from "react";
import { Check, Copy, Search } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Button,
  DrawerSection,
  DrawerSections,
  Icon,
  Num,
  RightDrawer,
  Table,
} from "@/components/ui";
import { parseKeyValuePairs, parseLogDetails, type LogDetails } from "@/lib/logDetail";
import { showErrorToast } from "@/lib/toast";
import { useAppStore } from "@/stores/useAppStore";
import type { LogEntry } from "@/types/vanta";

function DetailField({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex items-start justify-between gap-4 border-b border-line pb-2.5 last:border-b-0 last:pb-0">
      <span className="shrink-0 text-fg-muted">{label}</span>
      <span className="flex min-w-0 items-center justify-end gap-1.5 text-right">{children}</span>
    </div>
  );
}

function diagnosticTargetFor(parsed: LogDetails | null): string {
  if (!parsed) return "";
  if (parsed.kind === "dns") return parsed.domain;
  return parsed.destination.replace(/:\d+$/, "");
}

export function LogDetailDrawer({
  entry,
  onClose,
}: {
  entry: LogEntry | null;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const pushToast = useAppStore((s) => s.pushToast);
  const openTargetDiagnostics = useAppStore((s) => s.openTargetDiagnostics);
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    setCopied(false);
  }, [entry?.id]);

  useEffect(() => {
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(false), 1500);
    return () => window.clearTimeout(timer);
  }, [copied]);

  const handleCopy = async () => {
    if (!entry) return;
    try {
      await navigator.clipboard.writeText(entry.payload);
      setCopied(true);
      pushToast({ title: t("logs.detail.copied"), variant: "success" });
    } catch (error) {
      showErrorToast(pushToast, t("logs.detail.copyFailed"), error);
    }
  };

  const parsed = entry ? parseLogDetails(entry.payload) : null;
  const pairs = entry ? parseKeyValuePairs(entry.payload) : [];
  const diagnosticTarget = diagnosticTargetFor(parsed);

  return (
    <RightDrawer
      open={!!entry}
      onClose={onClose}
      title={t("logs.detail.title")}
      ariaLabel={t("logs.detail.ariaLabel")}
      closeLabel={t("logs.detail.closeLabel")}
      className="max-w-md"
      footer={
        entry ? (
          <div className="flex flex-wrap items-center gap-2">
            <Button size="sm" variant="secondary" onClick={() => void handleCopy()}>
              <Icon icon={copied ? Check : Copy} />
              {copied ? t("logs.detail.copied") : t("logs.detail.copy")}
            </Button>
            {diagnosticTarget && (
              <Button
                size="sm"
                variant="ghost"
                onClick={() => openTargetDiagnostics(diagnosticTarget, null)}
              >
                <Icon icon={Search} />
                {t("targetDiagnostics.diagnoseTarget")}
              </Button>
            )}
          </div>
        ) : undefined
      }
    >
      {entry && (
        <DrawerSections>
          {parsed?.kind === "connection" && (
            <DrawerSection title={t("logs.detail.sections.parsed")}>
              <div className="space-y-3 text-xs">
                <DetailField label={t("logs.detail.fields.source")}>
                  <Num className="font-medium break-all text-fg">{parsed.source}</Num>
                </DetailField>
                <DetailField label={t("logs.detail.fields.destination")}>
                  <Num className="font-medium break-all text-fg">{parsed.destination}</Num>
                </DetailField>
                <DetailField label={t("logs.detail.fields.rule")}>
                  <Num className="font-medium break-all text-fg">
                    {parsed.ruleType}
                    {parsed.rulePayload ? `(${parsed.rulePayload})` : ""}
                  </Num>
                </DetailField>
                <DetailField label={t("logs.detail.fields.chain")}>
                  <Num className="font-medium break-all text-fg">
                    {parsed.chains.length > 0 ? parsed.chains.join(" ← ") : "—"}
                  </Num>
                </DetailField>
              </div>
            </DrawerSection>
          )}

          {parsed?.kind === "dns" && (
            <DrawerSection title={t("logs.detail.sections.parsed")}>
              <div className="space-y-3 text-xs">
                <DetailField label={t("logs.detail.fields.domain")}>
                  <Num className="font-medium break-all text-fg">{parsed.domain}</Num>
                </DetailField>
                <DetailField label={t("logs.detail.fields.address")}>
                  <Num className="font-medium break-all text-fg">{parsed.address}</Num>
                </DetailField>
                {parsed.elapsedMs !== null && (
                  <DetailField label={t("logs.detail.fields.elapsed")}>
                    <Num className="font-medium text-fg">
                      {t("logs.detail.values.elapsedMs", { ms: parsed.elapsedMs })}
                    </Num>
                  </DetailField>
                )}
                <DetailField label={t("logs.detail.fields.cached")}>
                  <Num className="font-medium text-fg">
                    {parsed.cached ? t("logs.detail.values.yes") : t("logs.detail.values.no")}
                  </Num>
                </DetailField>
              </div>
            </DrawerSection>
          )}

          <DrawerSection>
            {pairs.length > 0 ? (
              <Table>
                <colgroup>
                  <col className="w-[28%]" />
                </colgroup>
                <tbody>
                  {pairs.map((pair, index) => (
                    <tr
                      key={`${pair.key}-${index}`}
                      className="border-b border-line align-top last:border-b-0"
                    >
                      <td className="py-2 pr-2 break-all text-fg-muted">
                        <Num>{pair.key}</Num>
                      </td>
                      <td className="py-2 break-all text-fg">
                        <Num>{pair.value || "—"}</Num>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </Table>
            ) : (
              <Num
                as="pre"
                className="m-0 rounded-md border border-line bg-subtle/30 p-3 text-xs leading-relaxed break-all whitespace-pre-wrap text-fg select-text"
              >
                {entry.payload}
              </Num>
            )}
          </DrawerSection>
        </DrawerSections>
      )}
    </RightDrawer>
  );
}
