import { useMemo, useState } from "react";
import { List as ListIcon, Waypoints, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { ConnectionDetailDrawer } from "@/components/connections/ConnectionDetailDrawer";
import { ConnectionFlow } from "@/components/connections/ConnectionFlow";
import {
  Button,
  ConfirmDialog,
  EmptyState,
  Icon,
  LIST_GRID_ROW_CLASS,
  ListHeaderRow,
  Num,
  PageContainer,
  PageHeader,
  RowOverlayButton,
  SearchInput,
  SegmentedControl,
  Select,
  Toolbar,
  ToolbarGroup,
  VirtualList,
} from "@/components/ui";
import { formatBytes, formatSpeed } from "@/lib/format";
import { useAppStore } from "@/stores/useAppStore";
import type { ConnectionItem } from "@/types/vanta";
import { cn } from "@/lib/cn";

const GRID_COLS =
  "grid-cols-[minmax(180px,2fr)_110px_minmax(130px,1.2fr)_minmax(140px,1.3fr)_92px_84px_40px]";

export function ConnectionsPage() {
  const { t } = useTranslation();
  const connections = useAppStore((s) => s.connections);
  const closeConnection = useAppStore((s) => s.closeConnection);
  const closeAllConnections = useAppStore((s) => s.closeAllConnections);
  const findProcessMode = useAppStore((s) => s.findProcessMode);
  const openSettingsSection = useAppStore((s) => s.openSettingsSection);

  const [view, setView] = useState<"list" | "flow">("list");
  const [tab, setTab] = useState<"active" | "closed">("active");
  const [query, setQuery] = useState("");
  const [sortBy, setSortBy] = useState<"default" | "speed" | "total">("default");
  const [selected, setSelected] = useState<ConnectionItem | null>(null);
  const [confirmCloseAll, setConfirmCloseAll] = useState(false);

  const filtered = useMemo(() => {
    const normalizedQuery = query.trim().toLowerCase();
    const rows = connections.filter((c) => {
      if (tab === "active" && c.closed) return false;
      if (tab === "closed" && !c.closed) return false;
      if (!normalizedQuery) return true;
      return (
        c.host.toLowerCase().includes(normalizedQuery) ||
        c.rule.toLowerCase().includes(normalizedQuery) ||
        c.rulePayload.toLowerCase().includes(normalizedQuery) ||
        c.chains.join(" ").toLowerCase().includes(normalizedQuery)
      );
    });
    if (sortBy === "speed") {
      rows.sort((a, b) => b.uploadSpeed + b.downloadSpeed - (a.uploadSpeed + a.downloadSpeed));
    } else if (sortBy === "total") {
      rows.sort((a, b) => b.upload + b.download - (a.upload + a.download));
    }
    return rows;
  }, [connections, tab, query, sortBy]);

  const activeCount = connections.filter((c) => !c.closed).length;
  const closedCount = connections.length - activeCount;

  return (
    <PageContainer className="flex h-full flex-col space-y-3.5">
      <PageHeader
        title={t("connections.pageTitle")}
        actions={
          <>
            <Button
              variant="ghost"
              size="sm"
              className="text-danger hover:bg-danger-soft"
              onClick={() => setConfirmCloseAll(true)}
              disabled={activeCount === 0}
            >
              {t("connections.disconnectAll", { count: activeCount })}
            </Button>
            <SegmentedControl
              value={view}
              ariaLabel={t("connections.view.ariaLabel")}
              options={[
                { id: "list", label: t("connections.view.list"), icon: ListIcon },
                { id: "flow", label: t("connections.view.flow"), icon: Waypoints },
              ]}
              onChange={setView}
            />
          </>
        }
      />

      {view === "list" ? (
        <>
          <Toolbar>
            <SegmentedControl
              value={tab}
              ariaLabel={t("connections.tabsAriaLabel")}
              options={[
                { id: "active", label: t("connections.tab.active", { count: activeCount }) },
                { id: "closed", label: t("connections.tab.closed", { count: closedCount }) },
              ]}
              onChange={setTab}
            />

            <ToolbarGroup className="flex-1 justify-end">
              <SearchInput
                value={query}
                onChange={setQuery}
                ariaLabel={t("connections.filterAriaLabel")}
                placeholder={t("connections.filterPlaceholder")}
                className="min-w-[220px] max-w-sm flex-1"
              />
              <Select
                value={sortBy}
                aria-label={t("connections.sortAriaLabel")}
                onChange={(e) => setSortBy(e.target.value as "default" | "speed" | "total")}
                className="w-auto shrink-0"
              >
                <option value="default">{t("connections.sort.default")}</option>
                <option value="speed">{t("connections.sort.speed")}</option>
                <option value="total">{t("connections.sort.total")}</option>
              </Select>
            </ToolbarGroup>
          </Toolbar>

          <div className="flex min-h-0 flex-1 flex-col border-t border-line">
            <ListHeaderRow className={cn("shrink-0 gap-2 px-3", GRID_COLS)}>
              <span>{t("connections.columns.host")}</span>
              <span>{t("connections.columns.protocol")}</span>
              <span>{t("connections.columns.rule")}</span>
              <span>{t("connections.columns.chain")}</span>
              <span className="text-right">{t("connections.columns.speed")}</span>
              <span className="text-right">{t("connections.columns.traffic")}</span>
              <span />
            </ListHeaderRow>

            <VirtualList
              items={filtered}
              estimateSize={40}
              overscan={10}
              className="min-h-0 flex-1 overflow-y-auto"
              rowClassName={cn(LIST_GRID_ROW_CLASS, "group gap-2 px-3", GRID_COLS)}
              empty={<EmptyState className="py-16">{t("connections.empty")}</EmptyState>}
              renderItem={(conn) => (
                <>
                  <RowOverlayButton
                    className="z-10"
                    aria-label={t("connections.viewDetailAria", { host: conn.host })}
                    onClick={() => setSelected(conn)}
                  />
                  <span className="pointer-events-none truncate font-medium text-fg">
                    {conn.host}
                  </span>
                  <span className="pointer-events-none truncate text-caption text-fg-muted">
                    <Num>{conn.network}</Num> · {conn.type}
                  </span>
                  <span className="pointer-events-none truncate text-fg-secondary">
                    {conn.rule}
                    {conn.rulePayload ? (
                      <span className="text-fg-muted">({conn.rulePayload})</span>
                    ) : null}
                  </span>
                  <span className="pointer-events-none truncate text-fg-secondary">
                    {conn.chains.join(" ← ")}
                  </span>
                  <Num className="pointer-events-none text-right text-fg-secondary">
                    ↓ {formatSpeed(conn.downloadSpeed)}
                  </Num>
                  <Num className="pointer-events-none text-right text-fg-muted">
                    {formatBytes(conn.download + conn.upload)}
                  </Num>
                  <span className="relative z-20 flex justify-end opacity-0 transition-opacity group-hover:opacity-100 focus-within:opacity-100">
                    {!conn.closed && (
                      <Button
                        size="icon"
                        variant="ghost"
                        title={t("connections.disconnectTitle")}
                        aria-label={t("connections.disconnectAria", { host: conn.host })}
                        className="text-fg-muted hover:text-danger"
                        onClick={() => void closeConnection(conn.id)}
                      >
                        <Icon icon={X} />
                      </Button>
                    )}
                  </span>
                </>
              )}
            />
          </div>
        </>
      ) : (
        <ConnectionFlow
          connections={connections}
          findProcessMode={findProcessMode}
          onOpenSettings={() => openSettingsSection("find-process-mode")}
          onOpenConnectionDetail={setSelected}
          onCloseConnection={(conn) => void closeConnection(conn.id)}
        />
      )}

      <ConnectionDetailDrawer connection={selected} onClose={() => setSelected(null)} />
      <ConfirmDialog
        open={confirmCloseAll}
        title={t("connections.disconnectAllConfirm.title", { count: activeCount })}
        description={t("connections.disconnectAllConfirm.description")}
        confirmText={t("connections.disconnectAllConfirm.confirm")}
        onCancel={() => setConfirmCloseAll(false)}
        onConfirm={() => {
          closeAllConnections();
          setConfirmCloseAll(false);
        }}
      />
    </PageContainer>
  );
}
