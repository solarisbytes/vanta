import React, { useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  Activity,
  ChartNoAxesColumn,
  FileCode2,
  GitBranch,
  Globe,
  LayoutDashboard,
  PanelLeftClose,
  PanelLeftOpen,
  ScrollText,
  Search,
  Settings,
  SlidersHorizontal,
} from "lucide-react";
import {
  Button,
  Icon,
  iconClass,
  Num,
  TitlebarPortalContext,
  UnstyledButton,
} from "@/components/ui";
import { cn } from "@/lib/cn";
import { useAppStore } from "@/stores/useAppStore";
import type { PageId } from "@/types/vanta";
import { SidebarTelemetry } from "./SidebarTelemetry";
import type { LucideIcon } from "lucide-react";

type NavItemDef = {
  id: PageId;
  labelKey:
    | "nav.dashboard"
    | "nav.proxies"
    | "nav.policies"
    | "nav.profiles"
    | "nav.connections"
    | "nav.traffic"
    | "nav.rules"
    | "nav.logs"
    | "nav.settings";
  icon: LucideIcon;
};

const ROUTING_NAV_ITEMS: NavItemDef[] = [
  { id: "dashboard", labelKey: "nav.dashboard", icon: LayoutDashboard },
  { id: "proxies", labelKey: "nav.proxies", icon: Globe },
  { id: "policies", labelKey: "nav.policies", icon: SlidersHorizontal },
  { id: "rules", labelKey: "nav.rules", icon: GitBranch },
  { id: "profiles", labelKey: "nav.profiles", icon: FileCode2 },
];

const SYSTEM_NAV_ITEMS: NavItemDef[] = [
  { id: "connections", labelKey: "nav.connections", icon: Activity },
  { id: "traffic", labelKey: "nav.traffic", icon: ChartNoAxesColumn },
  { id: "logs", labelKey: "nav.logs", icon: ScrollText },
  { id: "settings", labelKey: "nav.settings", icon: Settings },
];

function SidebarQuickCommandButton({
  collapsed,
  label,
  title,
  onClick,
}: {
  collapsed: boolean;
  label: string;
  title: string;
  onClick: () => void;
}) {
  return (
    <UnstyledButton
      onClick={onClick}
      title={title}
      className={cn(
        "flex h-7 w-full cursor-pointer items-center rounded-md border border-line bg-sidebar-control text-xs text-fg-secondary transition-colors hover:border-line-strong hover:bg-sidebar-control-hover hover:text-fg",
        collapsed ? "justify-center px-0" : "justify-between px-2"
      )}
    >
      <span className="flex items-center gap-1.5 truncate">
        <Icon icon={Search} className="shrink-0" />
        {!collapsed && <span>{label}</span>}
      </span>
      {!collapsed && (
        <Num
          as="kbd"
          className="rounded border border-line bg-sidebar-keycap px-1 py-0.5 text-caption text-fg-secondary"
        >
          ⌘K
        </Num>
      )}
    </UnstyledButton>
  );
}

function SidebarNavButton({
  active,
  collapsed,
  label,
  title,
  icon: IconGlyph,
  showUpdateBadge,
  updateSrLabel,
  onClick,
}: {
  active: boolean;
  collapsed: boolean;
  label: string;
  title?: string;
  icon: LucideIcon;
  showUpdateBadge: boolean;
  updateSrLabel: string;
  onClick: () => void;
}) {
  return (
    <UnstyledButton
      aria-current={active ? "page" : undefined}
      onClick={onClick}
      title={title}
      className={cn(
        "flex w-full cursor-pointer items-center gap-2.5 rounded-md px-2.5 py-1.5 text-body font-medium transition-colors duration-150",
        collapsed && "justify-center px-0",
        active
          ? "bg-sidebar-item-active text-fg"
          : "text-fg-secondary hover:bg-sidebar-item-hover hover:text-fg"
      )}
    >
      <span className="relative shrink-0">
        <Icon
          icon={IconGlyph}
          size="md"
          className={active ? "text-accent dark:text-fg" : "text-fg-muted"}
        />
        {showUpdateBadge && (
          <span
            className="absolute -top-0.5 -right-0.5 h-1.5 w-1.5 rounded-full bg-accent ring-2 ring-sidebar"
            aria-hidden="true"
          />
        )}
      </span>
      {!collapsed && <span className="truncate">{label}</span>}
      {showUpdateBadge && <span className="sr-only">{updateSrLabel}</span>}
    </UnstyledButton>
  );
}

export function AppShell({ children }: { children: React.ReactNode }) {
  const { t } = useTranslation();
  const activePage = useAppStore((s) => s.activePage);
  const setActivePage = useAppStore((s) => s.setActivePage);
  const sidebarCollapsed = useAppStore((s) => s.sidebarCollapsed);
  const toggleSidebar = useAppStore((s) => s.toggleSidebar);
  const setCommandOpen = useAppStore((s) => s.setCommandOpen);
  const hasAppUpdate = useAppStore(
    (s) => !!s.appUpdateStatus?.updateAvailable || !!s.appUpdateStatus?.restartRequired
  );
  const [titlebarEl, setTitlebarEl] = useState<HTMLDivElement | null>(null);
  const mainRef = useRef<HTMLElement>(null);

  // <main> is a single persistent scroll container shared by every page, so the
  // browser keeps its scrollTop when only the children change. Reset it before
  // the new page paints; page-level scroll requests (e.g. Settings deep links)
  // run later in passive effects and still win.
  useLayoutEffect(() => {
    mainRef.current?.scrollTo({ top: 0 });
  }, [activePage]);

  return (
    <div className="flex h-screen w-screen overflow-hidden text-fg">
      {/* Translucent macOS Sidebar */}
      <aside
        className={cn(
          "flex h-full shrink-0 flex-col border-r border-line bg-sidebar backdrop-blur-xl transition-[width] duration-200",
          sidebarCollapsed ? "w-[68px]" : "w-[214px]"
        )}
      >
        {/* macOS Traffic Lights Safe Area & Drag Region */}
        <div
          data-tauri-drag-region
          className="flex h-12 shrink-0 items-center justify-end px-3 pt-1"
        >
          <Button
            size="icon"
            variant="ghost"
            aria-label={sidebarCollapsed ? t("nav.expandSidebar") : t("nav.collapseSidebar")}
            onClick={toggleSidebar}
            title={sidebarCollapsed ? t("nav.expandSidebar") : t("nav.collapseSidebar")}
            className="text-fg-muted"
          >
            {sidebarCollapsed ? (
              <Icon icon={PanelLeftOpen} size="md" />
            ) : (
              <Icon icon={PanelLeftClose} size="md" />
            )}
          </Button>
        </div>

        {/* Brand */}
        <div
          className={cn(
            "mb-2.5 flex items-center gap-2.5 px-3.5",
            sidebarCollapsed && "justify-center px-0"
          )}
        >
          <div className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md border border-white/10 bg-[#17191e] shadow-xs">
            <svg viewBox="0 0 24 24" className={iconClass("md")} fill="none" aria-hidden="true">
              <rect
                x="5.2"
                y="5.2"
                width="13.6"
                height="13.6"
                rx="3.2"
                transform="rotate(45 12 12)"
                stroke="#e4e4e7"
                strokeWidth="1.65"
              />
              <path
                d="M10.4 8.6L7.3 12l3.1 3.4M13.6 8.6L16.7 12l-3.1 3.4"
                stroke="#f4f4f5"
                strokeWidth="1.5"
                strokeLinecap="round"
                strokeLinejoin="round"
              />
              <circle cx="12" cy="12" r="1.55" fill="#0a84ff" />
            </svg>
          </div>
          {!sidebarCollapsed && (
            <div className="min-w-0">
              <div className="flex items-baseline gap-1.5 text-title font-semibold tracking-tight text-fg">
                <span>Vanta</span>
                <span className="text-caption font-normal text-fg-muted">Mihomo</span>
              </div>
            </div>
          )}
        </div>

        {/* Quick Command Trigger */}
        <div className="mb-2 px-2">
          <SidebarQuickCommandButton
            collapsed={sidebarCollapsed}
            label={t("nav.quickCommand")}
            title={t("nav.quickCommandTitle")}
            onClick={() => setCommandOpen(true)}
          />
        </div>

        {/* Navigation */}
        <nav className="min-h-0 flex-1 space-y-0.5 overflow-y-auto px-2">
          {ROUTING_NAV_ITEMS.map((item) => {
            const ItemIcon = item.icon;
            const active = activePage === item.id;
            const label = t(item.labelKey);
            return (
              <SidebarNavButton
                key={item.id}
                active={active}
                collapsed={sidebarCollapsed}
                label={label}
                title={sidebarCollapsed ? label : undefined}
                icon={ItemIcon}
                showUpdateBadge={false}
                updateSrLabel={t("nav.updateAvailable")}
                onClick={() => setActivePage(item.id)}
              />
            );
          })}
          <div className="my-2 border-t border-line" aria-hidden="true" />
          {SYSTEM_NAV_ITEMS.map((item) => {
            const ItemIcon = item.icon;
            const active = activePage === item.id;
            const label = t(item.labelKey);
            return (
              <SidebarNavButton
                key={item.id}
                active={active}
                collapsed={sidebarCollapsed}
                label={label}
                title={sidebarCollapsed ? label : undefined}
                icon={ItemIcon}
                showUpdateBadge={hasAppUpdate && item.id === "settings"}
                updateSrLabel={t("nav.updateAvailable")}
                onClick={() => setActivePage(item.id)}
              />
            );
          })}
        </nav>

        <SidebarTelemetry collapsed={sidebarCollapsed} />
      </aside>

      {/* Main Content Area */}
      <div className="flex min-w-0 flex-1 flex-col bg-canvas">
        {/* Single Unified macOS Draggable Titlebar */}
        <header
          data-tauri-drag-region
          className="flex h-12 shrink-0 items-center border-b border-line px-6"
        >
          <div
            ref={setTitlebarEl}
            data-tauri-drag-region
            className="mx-auto flex w-full min-w-0 max-w-6xl flex-1 items-center justify-between gap-3"
          />
        </header>

        {/* Scrollable Page Canvas */}
        <TitlebarPortalContext.Provider value={titlebarEl}>
          <main
            ref={mainRef}
            className="flex-1 overflow-y-auto px-[18px] py-4 [scrollbar-gutter:stable_both-edges]"
          >
            {children}
          </main>
        </TitlebarPortalContext.Provider>
      </div>
    </div>
  );
}
