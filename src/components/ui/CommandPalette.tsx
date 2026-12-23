import { useEffect, useMemo, useState } from "react";
import {
  Activity,
  ChartNoAxesColumn,
  Compass,
  FileCode2,
  GitBranch,
  Globe,
  LayoutDashboard,
  Moon,
  RefreshCw,
  ScrollText,
  Search,
  Settings,
  Shield,
  SlidersHorizontal,
  Sun,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { Modal } from "@/components/ui";
import { proxyModeLabel } from "@/lib/proxyModes";
import { useAppStore } from "@/stores/useAppStore";
import { Icon } from "./Icon";
import { FOCUS_RING_CLASS } from "./interaction";
import { cn } from "@/lib/cn";
import { Num } from "./Num";

interface CommandAction {
  id: string;
  label: string;
  group: string;
  icon: typeof Search;
  run: () => void;
}

export function CommandPalette() {
  const { t } = useTranslation();
  const open = useAppStore((s) => s.commandOpen);
  const setOpen = useAppStore((s) => s.setCommandOpen);
  const setActivePage = useAppStore((s) => s.setActivePage);
  const setMode = useAppStore((s) => s.setMode);
  const toggleSystemProxy = useAppStore((s) => s.toggleSystemProxy);
  const toggleTun = useAppStore((s) => s.toggleTun);
  const setTheme = useAppStore((s) => s.setTheme);
  const openSettingsSection = useAppStore((s) => s.openSettingsSection);
  const checkAppUpdate = useAppStore((s) => s.checkAppUpdate);
  const setOnboardingOpen = useAppStore((s) => s.setOnboardingOpen);

  const [query, setQuery] = useState("");

  useEffect(() => {
    if (!open) setQuery("");
  }, [open]);

  const actions = useMemo<CommandAction[]>(
    () => [
      {
        id: "nav-dashboard",
        label: t("commandPalette.nav.dashboard"),
        group: t("commandPalette.groups.navigation"),
        icon: LayoutDashboard,
        run: () => setActivePage("dashboard"),
      },
      {
        id: "nav-proxies",
        label: t("commandPalette.nav.proxies"),
        group: t("commandPalette.groups.navigation"),
        icon: Globe,
        run: () => setActivePage("proxies"),
      },
      {
        id: "nav-policies",
        label: t("commandPalette.nav.policies"),
        group: t("commandPalette.groups.navigation"),
        icon: SlidersHorizontal,
        run: () => setActivePage("policies"),
      },
      {
        id: "nav-profiles",
        label: t("commandPalette.nav.profiles"),
        group: t("commandPalette.groups.navigation"),
        icon: FileCode2,
        run: () => setActivePage("profiles"),
      },
      {
        id: "nav-connections",
        label: t("commandPalette.nav.connections"),
        group: t("commandPalette.groups.navigation"),
        icon: Activity,
        run: () => setActivePage("connections"),
      },
      {
        id: "nav-traffic",
        label: t("commandPalette.nav.traffic"),
        group: t("commandPalette.groups.navigation"),
        icon: ChartNoAxesColumn,
        run: () => setActivePage("traffic"),
      },
      {
        id: "nav-rules",
        label: t("commandPalette.nav.rules"),
        group: t("commandPalette.groups.navigation"),
        icon: GitBranch,
        run: () => setActivePage("rules"),
      },
      {
        id: "nav-logs",
        label: t("commandPalette.nav.logs"),
        group: t("commandPalette.groups.navigation"),
        icon: ScrollText,
        run: () => setActivePage("logs"),
      },
      {
        id: "nav-settings",
        label: t("commandPalette.nav.settings"),
        group: t("commandPalette.groups.navigation"),
        icon: Settings,
        run: () => setActivePage("settings"),
      },
      {
        id: "open-onboarding",
        label: t("commandPalette.openOnboarding"),
        group: t("commandPalette.groups.navigation"),
        icon: Compass,
        run: () => setOnboardingOpen(true),
      },
      {
        id: "check-app-update",
        label: t("commandPalette.checkAppUpdate"),
        group: t("commandPalette.groups.navigation"),
        icon: RefreshCw,
        run: () => {
          openSettingsSection("software-update");
          void checkAppUpdate();
        },
      },
      {
        id: "mode-rule",
        label: t("commandPalette.switchMode", { mode: proxyModeLabel("rule") }),
        group: t("commandPalette.groups.proxyControl"),
        icon: Globe,
        run: () => setMode("rule"),
      },
      {
        id: "mode-global",
        label: t("commandPalette.switchMode", { mode: proxyModeLabel("global") }),
        group: t("commandPalette.groups.proxyControl"),
        icon: Globe,
        run: () => setMode("global"),
      },
      {
        id: "mode-direct",
        label: t("commandPalette.switchMode", { mode: proxyModeLabel("direct") }),
        group: t("commandPalette.groups.proxyControl"),
        icon: Globe,
        run: () => setMode("direct"),
      },
      {
        id: "toggle-sysproxy",
        label: t("commandPalette.toggleSystemProxy"),
        group: t("commandPalette.groups.proxyControl"),
        icon: Globe,
        run: () => toggleSystemProxy(),
      },
      {
        id: "toggle-tun",
        label: t("commandPalette.toggleTun"),
        group: t("commandPalette.groups.proxyControl"),
        icon: Shield,
        run: () => toggleTun(),
      },
      {
        id: "theme-dark",
        label: t("commandPalette.themeDark"),
        group: t("commandPalette.groups.appearance"),
        icon: Moon,
        run: () => setTheme("dark"),
      },
      {
        id: "theme-light",
        label: t("commandPalette.themeLight"),
        group: t("commandPalette.groups.appearance"),
        icon: Sun,
        run: () => setTheme("light"),
      },
    ],
    [
      setActivePage,
      setMode,
      toggleSystemProxy,
      toggleTun,
      setTheme,
      openSettingsSection,
      checkAppUpdate,
      setOnboardingOpen,
      t,
    ]
  );

  const filtered = useMemo(() => {
    const normalizedQuery = query.trim().toLowerCase();
    if (!normalizedQuery) return actions;
    return actions.filter(
      (a) =>
        a.label.toLowerCase().includes(normalizedQuery) ||
        a.group.toLowerCase().includes(normalizedQuery)
    );
  }, [actions, query]);

  return (
    <Modal
      open={open}
      onClose={() => setOpen(false)}
      align="top"
      ariaLabel={t("nav.quickCommand")}
      className="w-full max-w-lg overflow-hidden"
    >
      <div className="flex items-center gap-2.5 border-b border-line px-4 py-3">
        <Icon icon={Search} size="md" className="text-fg-muted" />
        <input
          autoFocus
          aria-label={t("commandPalette.searchLabel")}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && filtered[0]) {
              filtered[0].run();
              setOpen(false);
            }
          }}
          placeholder={t("commandPalette.placeholder")}
          className="flex-1 bg-transparent text-title text-fg outline-none placeholder:text-fg-muted"
        />
        <Num as="kbd" className="rounded bg-subtle px-1.5 py-0.5 text-caption text-fg-muted">
          ESC
        </Num>
      </div>

      <div className="h-80 overflow-y-auto p-2">
        {filtered.length === 0 ? (
          <div className="flex h-full items-center justify-center text-xs text-fg-muted">
            {t("commandPalette.empty")}
          </div>
        ) : (
          filtered.map((item) => {
            const ItemIcon = item.icon;
            return (
              <button
                key={item.id}
                type="button"
                onClick={() => {
                  item.run();
                  setOpen(false);
                }}
                className={cn(
                  "flex w-full cursor-pointer items-center justify-between rounded-md px-3 py-2 text-left text-xs text-fg-secondary transition hover:bg-subtle hover:text-fg",
                  FOCUS_RING_CLASS
                )}
              >
                <span className="flex items-center gap-2.5 font-medium">
                  <Icon icon={ItemIcon} className="text-fg-muted" />
                  {item.label}
                </span>
                <span className="text-caption text-fg-muted">{item.group}</span>
              </button>
            );
          })
        )}
      </div>
    </Modal>
  );
}
