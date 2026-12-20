import { useEffect, useRef, useState } from "react";
import { CloudUpload, Loader2, Plus } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  Icon,
  ListGroup,
  ListRow,
  MenuItemButton,
  RowOverlayButton,
  SectionLabel,
} from "@/components/ui";
import { formatRelativeTime } from "@/lib/format";
import type { BackupBackendConfig } from "@/types/vanta";
import { SettingsRowChevron } from "../SettingsRow";
import {
  backendLabel,
  BACKUP_BACKENDS,
  channelDisplayName,
  getChannelFailureBadge,
  isChannelSavedConfigured,
  type ConnectionView,
} from "./backupViewModel";
import type { BackupConfigController } from "./useBackupConfig";

export function BackupConnectionTab({
  config,
  onViewChange,
}: {
  config: BackupConfigController;
  onViewChange: (view: ConnectionView) => void;
}) {
  const { t } = useTranslation();
  const [addMenuOpen, setAddMenuOpen] = useState(false);
  const addMenuRef = useRef<HTMLDivElement>(null);
  const channels = config.channels;

  useEffect(() => {
    if (!addMenuOpen) return;
    const onPointerDown = (event: MouseEvent) => {
      if (addMenuRef.current && !addMenuRef.current.contains(event.target as Node)) {
        setAddMenuOpen(false);
      }
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setAddMenuOpen(false);
    };
    window.addEventListener("mousedown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("mousedown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [addMenuOpen]);

  return (
    <div className="space-y-3">
      <div className="flex items-center justify-between gap-3">
        <SectionLabel as="h4">{t("settings.backup.channels.listTitle")}</SectionLabel>
        <div ref={addMenuRef} className="relative">
          <Button
            variant="secondary"
            aria-haspopup="menu"
            aria-expanded={addMenuOpen}
            onClick={() => setAddMenuOpen((value) => !value)}
          >
            <Icon icon={Plus} />
            {t("settings.backup.channels.add")}
          </Button>
          {addMenuOpen && (
            <div
              role="menu"
              className="popover-surface absolute top-full right-0 z-30 mt-1 w-40 p-1 shadow-lg"
            >
              {BACKUP_BACKENDS.map((kind: BackupBackendConfig["kind"]) => (
                <MenuItemButton
                  key={kind}
                  label={backendLabel(kind, t)}
                  onClick={() => {
                    setAddMenuOpen(false);
                    onViewChange({ mode: "new", kind });
                  }}
                />
              ))}
            </div>
          )}
        </div>
      </div>

      {channels.length === 0 ? (
        <p className="text-caption leading-relaxed text-fg-muted">
          {t("settings.backup.channels.empty")}
        </p>
      ) : (
        <ListGroup>
          {channels.map((channel) => {
            const failureBadge = getChannelFailureBadge(channel, t);
            const ready = isChannelSavedConfigured(channel);
            const backingUp = config.backingUpChannelId === channel.id;
            const displayName = channelDisplayName(channel, t);
            const typeLabel = backendLabel(channel.backend.kind, t);
            return (
              <ListRow key={channel.id} hoverable>
                <RowOverlayButton
                  aria-label={displayName}
                  onClick={() => onViewChange({ mode: "edit", channelId: channel.id })}
                />
                <span className="pointer-events-none relative z-0 min-w-0 flex-1">
                  <span className="flex min-w-0 items-center gap-2">
                    <span className="truncate text-body leading-5 font-medium text-fg">
                      {displayName}
                    </span>
                    {displayName !== typeLabel && (
                      <Badge variant="neutral" className="shrink-0">
                        {typeLabel}
                      </Badge>
                    )}
                  </span>
                  {channel.lastError ? (
                    <span className="mt-0.5 block truncate text-caption leading-4 text-danger">
                      {channel.lastError}
                    </span>
                  ) : (
                    <span className="mt-0.5 block truncate text-caption leading-4 text-fg-muted">
                      {channel.lastBackupAt
                        ? t("settings.backup.backup.lastBackupAt", {
                            time: formatRelativeTime(channel.lastBackupAt),
                          })
                        : t("settings.backup.backup.neverBackedUp")}
                    </span>
                  )}
                </span>
                <span className="pointer-events-none relative z-10 flex shrink-0 items-center gap-1">
                  {failureBadge && (
                    <Badge variant={failureBadge.variant}>{failureBadge.label}</Badge>
                  )}
                  <Button
                    size="icon-md"
                    variant="ghost"
                    className="pointer-events-auto opacity-0 transition-opacity duration-150 group-hover:opacity-100 focus-visible:opacity-100"
                    disabled={!ready || config.busyAction !== null}
                    title={t("settings.backup.channels.backupAria", { name: displayName })}
                    aria-label={t("settings.backup.channels.backupAria", { name: displayName })}
                    onClick={() => void config.backupChannel(channel.id)}
                  >
                    {backingUp ? (
                      <Icon icon={Loader2} size="md" className="animate-spin" />
                    ) : (
                      <Icon icon={CloudUpload} size="md" />
                    )}
                  </Button>
                  <SettingsRowChevron />
                </span>
              </ListRow>
            );
          })}
        </ListGroup>
      )}
    </div>
  );
}
