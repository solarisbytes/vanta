import { useEffect, useRef, useState } from "react";
import { Loader2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  DrawerSection,
  DrawerSections,
  FormField,
  Icon,
  InlineAlert,
  Input,
  ListGroup,
  ListRow,
  Num,
  RightDrawer,
  SegmentedControl,
} from "@/components/ui";
import { useAsyncAction } from "@/hooks/useAsyncAction";
import { cn } from "@/lib/cn";
import { showErrorToast } from "@/lib/toast";
import { queryMihomoDns } from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type { DnsQueryResponse } from "@/types/vanta";

const DNS_RECORD_TYPES = ["A", "AAAA", "CNAME", "TXT"] as const;

export function DnsQueryDrawer({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { t } = useTranslation();
  const coreRunning = useAppStore((s) => s.coreRunning);
  const pushToast = useAppStore((s) => s.pushToast);
  const [name, setName] = useState("");
  const [recordType, setRecordType] = useState<string>("A");
  const [lastQuery, setLastQuery] = useState<{
    name: string;
    type: string;
    response: DnsQueryResponse;
  } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const { pending: querying, run } = useAsyncAction();
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!open) return;
    const frame = requestAnimationFrame(() => inputRef.current?.focus());
    return () => cancelAnimationFrame(frame);
  }, [open]);

  const queryFor = (rawName: string, type: string) => {
    const trimmed = rawName.trim();
    if (!trimmed) return;
    setError(null);
    void run(async () => {
      try {
        const response = await queryMihomoDns(trimmed, type);
        setLastQuery(response ? { name: trimmed, type, response } : null);
      } catch (err) {
        setLastQuery(null);
        setError(t("settings.dnsProtection.ops.dnsQuery.failed"));
        showErrorToast(pushToast, t("settings.dnsProtection.ops.dnsQuery.failed"), err);
      }
    });
  };

  const handleQuery = () => queryFor(name, recordType);

  const handleRecordTypeChange = (next: string) => {
    setRecordType(next);
    if (lastQuery && coreRunning && name.trim() && !querying) queryFor(name, next);
  };

  const trimmedName = name.trim();
  const stale =
    lastQuery !== null &&
    trimmedName.length > 0 &&
    (lastQuery.name !== trimmedName || lastQuery.type !== recordType);

  return (
    <RightDrawer
      open={open}
      onClose={onClose}
      title={t("settings.dnsProtection.ops.dnsQuery.title")}
      closeLabel={t("settings.common.close")}
      className="max-w-md"
    >
      <DrawerSections>
        <DrawerSection className="space-y-3">
          <FormField label={t("settings.dnsProtection.ops.dnsQuery.domainLabel")}>
            <Input
              ref={inputRef}
              value={name}
              mono
              disabled={!coreRunning || querying}
              aria-label={t("settings.dnsProtection.ops.dnsQuery.domainAria")}
              placeholder={t("settings.dnsProtection.ops.dnsQuery.placeholder")}
              onChange={(event) => setName(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter") handleQuery();
              }}
            />
          </FormField>
          <FormField label={t("settings.dnsProtection.ops.dnsQuery.typeLabel")}>
            <SegmentedControl<string>
              value={recordType}
              disabled={!coreRunning || querying}
              className="h-8 w-full"
              ariaLabel={t("settings.dnsProtection.ops.dnsQuery.typeAria")}
              options={DNS_RECORD_TYPES.map((kind) => ({ id: kind, label: kind }))}
              onChange={handleRecordTypeChange}
            />
          </FormField>
          <Button
            variant="primary"
            className="w-full"
            disabled={!coreRunning || querying || !trimmedName}
            onClick={handleQuery}
          >
            {querying ? <Icon icon={Loader2} className="animate-spin" /> : null}
            {querying
              ? t("settings.dnsProtection.ops.dnsQuery.querying")
              : t("settings.dnsProtection.ops.dnsQuery.button")}
          </Button>
          {!coreRunning ? (
            <p className="text-caption text-fg-muted">
              {t("settings.dnsProtection.ops.dnsQuery.needsCore")}
            </p>
          ) : null}
          {error ? <InlineAlert variant="error">{error}</InlineAlert> : null}
        </DrawerSection>

        {lastQuery ? (
          <DrawerSection
            title={t("settings.dnsProtection.ops.dnsQuery.resultTitle")}
            badge={
              <Badge variant={lastQuery.response.isFakeIp ? "warning" : "success"}>
                {lastQuery.response.isFakeIp
                  ? t("settings.dnsProtection.ops.dnsQuery.fakeIpBadge")
                  : t("settings.dnsProtection.ops.dnsQuery.realIpBadge")}
              </Badge>
            }
            className="space-y-2"
          >
            <div className="flex min-w-0 items-baseline gap-2">
              <Num className="truncate text-xs font-medium text-fg">{lastQuery.response.name}</Num>
              <Num className="shrink-0 text-caption text-fg-muted">
                {lastQuery.response.recordType}
              </Num>
            </div>
            {stale ? (
              <p className="text-caption text-fg-muted">
                {t("settings.dnsProtection.ops.dnsQuery.staleHint")}
              </p>
            ) : null}
            {lastQuery.response.answers.length === 0 ? (
              <p className="text-caption text-fg-muted">
                {t("settings.dnsProtection.ops.dnsQuery.empty")}
              </p>
            ) : (
              <ListGroup as="ul" className={cn(stale && "opacity-55 transition-opacity")}>
                {lastQuery.response.answers.map((ans, index) => (
                  <ListRow key={`${ans.name}-${ans.data}-${index}`} as="li" dense>
                    <Num className="min-w-0 flex-1 truncate text-xs text-fg">{ans.data}</Num>
                    <Num className="shrink-0 text-caption text-fg-muted">TTL {ans.ttl}s</Num>
                  </ListRow>
                ))}
              </ListGroup>
            )}
          </DrawerSection>
        ) : null}
      </DrawerSections>
    </RightDrawer>
  );
}
