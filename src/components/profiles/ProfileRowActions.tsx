import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  Code2,
  Copy,
  CopyPlus,
  Download,
  History,
  MoreHorizontal,
  Pencil,
  RefreshCw,
  Trash2,
} from "lucide-react";
import { Button, Icon, MenuItemButton } from "@/components/ui";
import { cn } from "@/lib/cn";
import { showErrorToast } from "@/lib/toast";
import { getProfileEditMeta, getProfileYaml, isTauriRuntime } from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type { ProfileMeta } from "@/types/vanta";

export function ProfileRowActions({
  profile,
  isRemote,
  refreshing,
  onRefresh,
  onEditMeta,
  onEditYaml,
  onDelete,
  onRollback,
}: {
  profile: ProfileMeta;
  isRemote: boolean;
  refreshing: boolean;
  onRefresh: () => void;
  onEditMeta: () => void;
  onEditYaml: () => void;
  onDelete: () => void;
  onRollback?: () => void;
}) {
  const { t } = useTranslation();
  const cloneProfileToLocal = useAppStore((s) => s.cloneProfileToLocal);
  const pushToast = useAppStore((s) => s.pushToast);
  const [menuOpen, setMenuOpen] = useState(false);
  const [openUpward, setOpenUpward] = useState(false);
  const menuRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLDivElement>(null);

  const toggleMenu = () => {
    if (menuOpen) {
      setMenuOpen(false);
      return;
    }
    const rect = triggerRef.current?.getBoundingClientRect();
    if (rect) {
      const spaceBelow = window.innerHeight - rect.bottom;
      const spaceAbove = rect.top;
      setOpenUpward(spaceBelow < 220 && spaceAbove > spaceBelow);
    }
    setMenuOpen(true);
  };

  useEffect(() => {
    if (!menuOpen) return;
    const onPointerDown = (event: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(event.target as Node)) {
        setMenuOpen(false);
      }
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setMenuOpen(false);
    };
    window.addEventListener("mousedown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("mousedown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [menuOpen]);

  const handleCopyUrl = async () => {
    try {
      const inTauri = isTauriRuntime();
      const full = inTauri ? await getProfileEditMeta(profile.id) : null;
      const url = inTauri ? full?.url : profile.url;
      if (!url) {
        pushToast({ title: t("profiles.toasts.copyFailed"), variant: "error" });
        return;
      }
      await navigator.clipboard.writeText(url);
      pushToast({ title: t("profiles.toasts.copiedUrl"), variant: "success" });
    } catch {
      pushToast({ title: t("profiles.toasts.copyFailed"), variant: "error" });
    }
  };

  const handleExportYaml = async () => {
    try {
      const content = (await getProfileYaml(profile.id)) ?? profile.yamlPreview;
      const blob = new Blob([content], { type: "text/yaml;charset=utf-8" });
      const url = URL.createObjectURL(blob);
      const anchor = document.createElement("a");
      anchor.href = url;
      anchor.download = `${profile.name.replace(/[^\w\u4e00-\u9fa5.-]/g, "_")}.yaml`;
      anchor.click();
      URL.revokeObjectURL(url);
      pushToast({
        title: t("profiles.toasts.exportedYaml"),
        description: anchor.download,
        variant: "success",
      });
    } catch (err) {
      showErrorToast(pushToast, t("profiles.toasts.exportFailed"), err);
    }
  };

  const withAction = (action: () => void | Promise<void>) => () => {
    setMenuOpen(false);
    void action();
  };

  return (
    <div className="flex items-center gap-0.5" ref={menuRef}>
      {isRemote && (
        <Button
          size="icon"
          variant="ghost"
          title={t("profiles.actions.refresh")}
          aria-label={t("profiles.actions.refreshAria", { name: profile.name })}
          disabled={refreshing}
          onClick={onRefresh}
        >
          <Icon icon={RefreshCw} className={cn(refreshing && "animate-spin text-accent")} />
        </Button>
      )}

      <div ref={triggerRef} className="relative">
        <Button
          size="icon"
          variant="ghost"
          title={t("profiles.actions.more")}
          aria-label={t("profiles.actions.moreAria", { name: profile.name })}
          aria-haspopup="menu"
          aria-expanded={menuOpen}
          onClick={toggleMenu}
        >
          <Icon icon={MoreHorizontal} />
        </Button>

        {menuOpen && (
          <div
            role="menu"
            className={cn(
              "popover-surface absolute right-0 z-30 w-44 p-1 shadow-lg",
              openUpward ? "bottom-full mb-1" : "top-full mt-1"
            )}
          >
            {isRemote ? (
              <>
                <MenuItemButton
                  icon={Copy}
                  label={t("profiles.actions.copyUrl")}
                  onClick={withAction(handleCopyUrl)}
                />
                <MenuItemButton
                  icon={CopyPlus}
                  label={t("profiles.actions.saveLocalCopy")}
                  onClick={withAction(() => cloneProfileToLocal(profile.id))}
                />
                <MenuItemButton
                  icon={Pencil}
                  label={t("profiles.actions.editMeta")}
                  onClick={withAction(onEditMeta)}
                />
                <MenuItemButton
                  icon={Code2}
                  label={t("profiles.actions.viewYaml")}
                  onClick={withAction(onEditYaml)}
                />
                {profile.hasPreviousVersion && onRollback && (
                  <MenuItemButton
                    icon={History}
                    label={t("profiles.actions.rollback")}
                    onClick={withAction(onRollback)}
                  />
                )}
              </>
            ) : (
              <>
                <MenuItemButton
                  icon={Download}
                  label={t("profiles.actions.exportYaml")}
                  onClick={withAction(handleExportYaml)}
                />
                <MenuItemButton
                  icon={Pencil}
                  label={t("profiles.actions.rename")}
                  onClick={withAction(onEditMeta)}
                />
                <MenuItemButton
                  icon={Code2}
                  label={t("profiles.actions.editYaml")}
                  onClick={withAction(onEditYaml)}
                />
              </>
            )}
            <div className="my-1 h-px bg-line" />
            <MenuItemButton
              icon={Trash2}
              label={t("profiles.actions.delete")}
              danger
              onClick={withAction(onDelete)}
            />
          </div>
        )}
      </div>
    </div>
  );
}
