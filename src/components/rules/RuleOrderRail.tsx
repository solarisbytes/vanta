import type { ReactNode } from "react";
import { ChevronRight } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Icon, Num, TextButton } from "@/components/ui";
import { cn } from "@/lib/cn";

export type RuleOrderTab = "mine" | "remote" | "profile" | "runtime";

interface RailStepProps {
  label: string;
  count: number | null;
  active: boolean;
  onSelect: () => void;
}

function RailStep({ label, count, active, onSelect }: RailStepProps) {
  return (
    <TextButton
      onClick={onSelect}
      aria-current={active ? "true" : undefined}
      className={cn(
        "text-caption",
        active ? "font-medium text-fg" : "text-fg-secondary hover:text-fg"
      )}
    >
      {label}
      {count !== null && <Num className="ml-1 text-fg-muted">{count}</Num>}
    </TextButton>
  );
}

function RailArrow() {
  return <Icon icon={ChevronRight} size="xs" className="shrink-0 text-fg-muted/70" />;
}

/**
 * Page-level strip on the rules page: the fixed matching order across rule
 * sources (custom → remote → profile → fallback MATCH). Doubles as navigation
 * between the tabs and replaces the per-tab duplicate title rows.
 */
export function RuleOrderRail({
  activeTab,
  mineCount,
  remoteCount,
  profileCount,
  onSelectTab,
  trailing,
}: {
  activeTab: RuleOrderTab;
  mineCount: number | null;
  remoteCount: number | null;
  profileCount: number | null;
  onSelectTab: (tab: RuleOrderTab) => void;
  trailing?: ReactNode;
}) {
  const { t } = useTranslation();

  return (
    <nav
      aria-label={t("rules.page.rail.ariaLabel")}
      className="flex min-w-0 flex-wrap items-center justify-between gap-x-3 gap-y-1 border-b border-line pb-2"
    >
      <ol className="flex min-w-0 flex-wrap items-center gap-x-1 gap-y-1">
        <li className="text-caption text-fg-muted">{t("rules.page.rail.label")}</li>
        <li>
          <RailStep
            label={t("rules.page.rail.mine")}
            count={mineCount}
            active={activeTab === "mine"}
            onSelect={() => onSelectTab("mine")}
          />
        </li>
        <li aria-hidden="true">
          <RailArrow />
        </li>
        <li>
          <RailStep
            label={t("rules.page.rail.remote")}
            count={remoteCount}
            active={activeTab === "remote"}
            onSelect={() => onSelectTab("remote")}
          />
        </li>
        <li aria-hidden="true">
          <RailArrow />
        </li>
        <li>
          <RailStep
            label={t("rules.page.rail.profile")}
            count={profileCount}
            active={activeTab === "profile"}
            onSelect={() => onSelectTab("profile")}
          />
        </li>
        <li aria-hidden="true">
          <RailArrow />
        </li>
        <li className="text-caption text-fg-muted">{t("rules.page.rail.fallback")}</li>
      </ol>
      {trailing && (
        <div className="flex shrink-0 items-center text-caption text-fg-muted">{trailing}</div>
      )}
    </nav>
  );
}
