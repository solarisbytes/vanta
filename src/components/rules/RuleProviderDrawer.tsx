import { useRef, useState } from "react";
import { Info, Loader2, RefreshCw } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Badge, Button, Icon, Num, RightDrawer } from "@/components/ui";
import { useAsyncAction } from "@/hooks/useAsyncAction";
import { formatDateTime, formatRelativeTime } from "@/lib/format";
import { showErrorToast } from "@/lib/toast";
import { updateMihomoRuleProvider } from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type { RuleProviderSummary } from "@/types/vanta";

const PREVIEW_LIMIT = 500;

export function RuleProviderDrawer({
  name,
  provider,
  providerUnavailable,
  fetchedAt,
  onUpdated,
  onClose,
}: {
  name: string | null;
  provider: RuleProviderSummary | undefined;
  providerUnavailable: boolean;
  fetchedAt: number | null;
  onUpdated?: () => Promise<void> | void;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const pushToast = useAppStore((s) => s.pushToast);
  const { pending, run } = useAsyncAction();
  const [updatingName, setUpdatingName] = useState<string | null>(null);
  const nameRef = useRef(name);
  nameRef.current = name;
  if (!name) return null;
  // The async action is global to the drawer instance; only present it as
  // "updating" for the provider it actually belongs to.
  const updating = pending && updatingName === name;
  const payload = provider?.payload;
  const isInline =
    provider?.vehicleType.toLowerCase() === "inline" || provider?.type.toLowerCase() === "inline";

  const handleUpdate = () => {
    if (!provider || isInline || pending) return;
    const targetName = provider.name;
    setUpdatingName(targetName);
    void run(async () => {
      try {
        await updateMihomoRuleProvider(targetName);
        if (nameRef.current !== targetName) return;
        pushToast({
          title: t("rules.providerDrawer.updated"),
          description: targetName,
          variant: "success",
        });
        await onUpdated?.();
      } catch (err) {
        if (nameRef.current === targetName) {
          showErrorToast(pushToast, t("rules.providerDrawer.updateFailed"), err);
        }
      } finally {
        setUpdatingName((current) => (current === targetName ? null : current));
      }
    });
  };

  return (
    <RightDrawer
      open
      onClose={onClose}
      title={t("rules.providerDrawer.title")}
      subtitle={<Num className="block truncate">{name}</Num>}
      closeLabel={t("rules.providerDrawer.closeLabel")}
      ariaLabel={t("rules.providerDrawer.ariaLabel", { name })}
      className="max-w-[480px]"
      footer={
        provider ? (
          <Button variant="secondary" disabled={isInline || pending} onClick={handleUpdate}>
            {updating ? (
              <Icon icon={Loader2} className="animate-spin" />
            ) : (
              <Icon icon={RefreshCw} />
            )}
            {updating ? t("rules.providerDrawer.updating") : t("rules.providerDrawer.updateNow")}
          </Button>
        ) : undefined
      }
    >
      {!provider ? (
        <div className="mt-1 rounded-md border border-line bg-subtle/30 p-3 text-xs text-fg-muted">
          {providerUnavailable
            ? t("rules.providerDrawer.unavailable")
            : t("rules.providerDrawer.missing")}
        </div>
      ) : (
        <>
          <dl className="grid grid-cols-2 gap-x-4 gap-y-3 text-xs">
            {[
              [t("rules.providerDrawer.fields.ruleCount"), provider.ruleCount.toLocaleString()],
              [t("rules.providerDrawer.fields.behavior"), provider.behavior],
              [t("rules.providerDrawer.fields.format"), provider.format],
              [t("rules.providerDrawer.fields.vehicleType"), provider.vehicleType],
              [
                t("rules.providerDrawer.fields.updatedAt"),
                provider.updatedAt
                  ? t("rules.providerDrawer.updatedAtValue", {
                      date: formatDateTime(provider.updatedAt, "locale"),
                      relative: formatRelativeTime(provider.updatedAt),
                    })
                  : provider.ruleCount > 0
                    ? t("rules.common.unknown")
                    : t("rules.common.notLoaded"),
              ],
            ].map(([label, value]) => (
              <div key={label} className="min-w-0">
                <dt className="text-caption text-fg-muted">{label}</dt>
                <Num as="dd" className="mt-0.5 truncate font-medium text-fg">
                  {value}
                </Num>
              </div>
            ))}
          </dl>

          <div className="mt-4 flex items-center justify-between gap-2 border-t border-line pt-3">
            <h4 className="text-xs font-medium text-fg">{t("rules.providerDrawer.entries")}</h4>
            <Badge variant="neutral" mono>
              {t("rules.providerDrawer.entryCount", {
                count: provider.ruleCount,
                formatted: provider.ruleCount.toLocaleString(),
              })}
            </Badge>
          </div>

          {payload ? (
            <>
              <div className="mt-2 min-h-0 flex-1 overflow-y-auto rounded-md border border-line bg-subtle/30 p-2">
                {payload.length === 0 ? (
                  <div className="px-1 py-3 text-xs text-fg-muted">
                    {t("rules.providerDrawer.empty")}
                  </div>
                ) : (
                  <Num as="ol" className="space-y-1 text-caption text-fg-secondary">
                    {payload.slice(0, PREVIEW_LIMIT).map((entry, index) => (
                      <li key={`${index}-${entry}`} className="break-all px-1 py-0.5">
                        <span className="mr-2 inline-block w-7 text-right text-fg-muted">
                          {index + 1}
                        </span>
                        {entry}
                      </li>
                    ))}
                  </Num>
                )}
              </div>
              {payload.length > PREVIEW_LIMIT && (
                <p className="mt-2 text-caption text-fg-muted">
                  {t("rules.providerDrawer.previewLimit", {
                    limit: PREVIEW_LIMIT,
                    total: payload.length.toLocaleString(),
                  })}
                </p>
              )}
            </>
          ) : (
            <div className="mt-2 flex items-start gap-2 rounded-md border border-line bg-subtle/30 p-3 text-xs leading-relaxed text-fg-muted">
              <Icon icon={Info} className="mt-0.5 shrink-0" />
              <p>{t("rules.providerDrawer.externalOnly")}</p>
            </div>
          )}

          {fetchedAt && (
            <p className="mt-2 text-caption text-fg-muted">
              {t("rules.providerDrawer.fetchedAt", {
                time: formatDateTime(fetchedAt, "locale"),
              })}
            </p>
          )}
        </>
      )}
    </RightDrawer>
  );
}
