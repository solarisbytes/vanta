import { useEffect, useState } from "react";
import { ChevronDown } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Icon, Num, RightDrawer, Table, TableHeaderCell, TextButton } from "@/components/ui";
import { cn } from "@/lib/cn";
import { getEffectiveConfig, isTauriRuntime } from "@/services/tauri";
import { useAppStore } from "@/stores/useAppStore";
import type { EffectiveConfigPreview } from "@/types/vanta";
import { SettingsSection } from "./SettingsSection";
import { SettingsRow, SettingsRowChevron } from "./SettingsRow";

const SOURCE_LABEL_KEY = {
  app_setting: "settings.effectiveConfig.sources.appSetting",
  profile: "settings.effectiveConfig.sources.profile",
  leak_protection: "settings.effectiveConfig.sources.leakProtection",
  custom_override: "settings.effectiveConfig.sources.customOverride",
} as const;

type SourceLabelKey = (typeof SOURCE_LABEL_KEY)[keyof typeof SOURCE_LABEL_KEY];

function sourceLabelKey(source: string): SourceLabelKey {
  return SOURCE_LABEL_KEY[source as keyof typeof SOURCE_LABEL_KEY] ?? SOURCE_LABEL_KEY.profile;
}

type FieldGroupId = "general" | "tun" | "dns";

type FieldGroupLabelKey =
  | "settings.effectiveConfig.fields.groups.general"
  | "settings.effectiveConfig.fields.groups.tun"
  | "settings.effectiveConfig.fields.groups.dns";

const FIELD_GROUPS: Array<{
  id: FieldGroupId;
  labelKey: FieldGroupLabelKey;
  matches: (key: string) => boolean;
}> = [
  {
    id: "general",
    labelKey: "settings.effectiveConfig.fields.groups.general",
    matches: (key) => !key.startsWith("tun.") && !key.startsWith("dns."),
  },
  {
    id: "tun",
    labelKey: "settings.effectiveConfig.fields.groups.tun",
    matches: (key) => key.startsWith("tun."),
  },
  {
    id: "dns",
    labelKey: "settings.effectiveConfig.fields.groups.dns",
    matches: (key) => key.startsWith("dns."),
  },
];

function useEffectiveConfigPreview() {
  const mixedPort = useAppStore((s) => s.mixedPort);
  const allowLan = useAppStore((s) => s.allowLan);
  const mode = useAppStore((s) => s.mode);
  const ipv6 = useAppStore((s) => s.ipv6);
  const tunEnabled = useAppStore((s) => s.tunEnabled);
  const findProcessMode = useAppStore((s) => s.findProcessMode);
  const leakProtectionEnabled = useAppStore((s) => s.leakProtectionEnabled);
  const leakProtectionStrict = useAppStore((s) => s.leakProtectionStrict);
  const tunDnsPolicy = useAppStore((s) => s.tunDnsPolicy);
  const tunDnsNameservers = useAppStore((s) => s.tunDnsNameservers);
  const tunStack = useAppStore((s) => s.tunStack);
  const tunStrictRoute = useAppStore((s) => s.tunStrictRoute);
  const bypassEntries = useAppStore((s) => s.bypassEntries);
  const controllerPort = useAppStore((s) => s.controllerPort);
  const activeProfileId = useAppStore((s) => s.activeProfileId);
  const composition = useAppStore((s) => s.composition);
  const overrides = useAppStore((s) => s.policySaved);
  const updatedAt = useAppStore((s) =>
    Math.max(
      0,
      ...s.composition.sources.map(
        (source) => s.profiles.find((profile) => profile.id === source.profileId)?.updatedAt ?? 0
      )
    )
  );
  const [config, setConfig] = useState<EffectiveConfigPreview | null>(null);
  const [error, setError] = useState(false);
  const [reloadToken, setReloadToken] = useState(0);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    void getEffectiveConfig()
      .then((next) => {
        if (!active) return;
        setError(false);
        setConfig(next);
      })
      .catch(() => {
        if (!active) return;
        setError(true);
        setConfig(null);
      });
    return () => {
      active = false;
    };
  }, [
    mixedPort,
    allowLan,
    mode,
    ipv6,
    tunEnabled,
    findProcessMode,
    leakProtectionEnabled,
    leakProtectionStrict,
    tunDnsPolicy,
    tunDnsNameservers,
    tunStack,
    tunStrictRoute,
    bypassEntries,
    controllerPort,
    activeProfileId,
    composition,
    overrides,
    updatedAt,
    reloadToken,
  ]);

  const refresh = () => setReloadToken((value) => value + 1);
  return { config, error, refresh };
}

/**
 * Compact top-level entry in Settings: displays a one-line summary of the
 * active runtime configuration and opens the full diff in a right drawer.
 */
export function EffectiveConfigSection() {
  const { t } = useTranslation();
  const { config, error, refresh } = useEffectiveConfigPreview();
  const [open, setOpen] = useState(false);
  const [yamlOpen, setYamlOpen] = useState(false);

  const openDetails = () => {
    refresh();
    setOpen(true);
  };

  const openYaml = () => {
    refresh();
    setYamlOpen(true);
  };

  if (!isTauriRuntime() || (!config && !error)) return null;

  const overriddenCount = config ? config.fields.filter((field) => field.overridden).length : 0;

  let summaryText: string;
  if (error || !config) {
    summaryText = t("settings.effectiveConfig.loadError");
  } else if (overriddenCount > 0) {
    summaryText = t("settings.effectiveConfig.entrySummaryWithOverrides", {
      rules: config.rules.total,
      overridden: overriddenCount,
    });
  } else {
    summaryText = t("settings.effectiveConfig.entrySummary", {
      rules: config.rules.total,
    });
  }

  return (
    <>
      <SettingsSection label={t("settings.effectiveConfig.section")} id="settings-effective-config">
        <SettingsRow title={t("settings.effectiveConfig.entryTitle")} onClick={openDetails}>
          <span className="flex shrink-0 items-center gap-2">
            {!error && config ? (
              <Num className="text-xs text-fg-muted">{summaryText}</Num>
            ) : (
              <span className="text-xs text-fg-muted">{summaryText}</span>
            )}
            <SettingsRowChevron />
          </span>
        </SettingsRow>
        {config?.redactedYaml ? (
          <SettingsRow title={t("settings.effectiveConfig.subpage.yamlSection")} onClick={openYaml}>
            <SettingsRowChevron />
          </SettingsRow>
        ) : null}
      </SettingsSection>

      <RightDrawer
        open={open}
        onClose={() => setOpen(false)}
        title={t("settings.effectiveConfig.section")}
        className="max-w-3xl"
      >
        <EffectiveConfigContent config={config} error={error} />
      </RightDrawer>

      <RightDrawer
        open={yamlOpen}
        onClose={() => setYamlOpen(false)}
        title={t("settings.effectiveConfig.subpage.yamlSection")}
      >
        <Num
          as="pre"
          className="text-caption leading-relaxed whitespace-pre-wrap text-fg-secondary"
        >
          {config?.redactedYaml ?? ""}
        </Num>
      </RightDrawer>
    </>
  );
}

// Only these fields are rendered as lists by the Rust side; other values may
// legitimately contain ", " and must stay on a single line.
const LIST_FIELD_KEYS = new Set([
  "dns.nameserver",
  "dns.fake-ip-filter",
  "tun.dns-hijack",
  "tun.route-exclude-address",
]);

/**
 * Renders a config field value. List values (joined by ", " from the Rust
 * side) are split into one entry per line so multi-value fields such as
 * `dns.nameserver` stay fully readable instead of being truncated.
 */
function FieldValue({
  value,
  muted,
  splitList = false,
}: {
  value: string;
  muted?: boolean;
  splitList?: boolean;
}) {
  if (!value || value === "—") {
    return <Num className="text-fg-muted">—</Num>;
  }
  const entries = splitList ? value.split(", ") : [value];
  return (
    <Num
      as="div"
      className={cn("min-w-0 break-all", muted ? "text-fg-muted" : "text-fg-secondary")}
    >
      {entries.map((entry, index) => (
        <div key={`${entry}-${index}`} title={entry}>
          {entry}
        </div>
      ))}
    </Num>
  );
}

/**
 * Drawer content for inspecting the synthesized runtime configuration
 * and field-level sources/overrides.
 */
function EffectiveConfigContent({
  config,
  error,
}: {
  config: EffectiveConfigPreview | null;
  error: boolean;
}) {
  const { t } = useTranslation();
  const [onlyOverridden, setOnlyOverridden] = useState(false);
  const [openGroups, setOpenGroups] = useState<Record<FieldGroupId, boolean>>({
    general: true,
    tun: true,
    dns: true,
  });

  if (error || !config) {
    return (
      <SettingsSection label={t("settings.effectiveConfig.subpage.overviewSection")}>
        <SettingsRow title={t("settings.effectiveConfig.loadError")} />
      </SettingsSection>
    );
  }

  const fields = onlyOverridden ? config.fields.filter((field) => field.overridden) : config.fields;
  const groupedFields = FIELD_GROUPS.map((group) => ({
    ...group,
    fields: fields.filter((field) => group.matches(field.key)),
  }));

  return (
    <div className="space-y-5">
      <SettingsSection label={t("settings.effectiveConfig.subpage.overviewSection")}>
        <SettingsRow title={t("settings.effectiveConfig.rules.title")}>
          <span className="text-xs text-fg-muted">
            {t("settings.effectiveConfig.rules.summary", {
              total: config.rules.total,
              custom: config.rules.custom,
              profile: config.rules.profile,
              implicit: config.rules.implicit,
              guard: config.rules.guard,
            })}
          </span>
        </SettingsRow>
        <SettingsRow title={t("settings.effectiveConfig.overrides.title")}>
          <span className="max-w-[60%] truncate text-right text-xs text-fg-muted">
            {t("settings.effectiveConfig.overrides.summary", {
              rules: config.overrides.customRules,
              groups: config.overrides.customGroups.length,
            })}
            {config.overrides.customGroups.length > 0
              ? ` · ${config.overrides.customGroups.join(", ")}`
              : ""}
          </span>
        </SettingsRow>
        <SettingsRow title={t("settings.effectiveConfig.tun.title")}>
          <Num className="text-right text-xs text-fg-muted">
            {config.tun.enabled
              ? `${config.tun.stack ?? "—"} · ${config.tun.dnsMode ?? "—"} · ${
                  config.tun.dnsHijack.join(", ") || "—"
                }`
              : t("settings.effectiveConfig.tun.disabled")}
          </Num>
        </SettingsRow>
      </SettingsSection>

      <SettingsSection
        label={t("settings.effectiveConfig.fields.title")}
        trailing={
          <TextButton
            tone="muted"
            className="text-caption underline-offset-2 hover:underline"
            onClick={() => {
              const next = !onlyOverridden;
              setOnlyOverridden(next);
              if (next) {
                setOpenGroups({ general: true, tun: true, dns: true });
              }
            }}
          >
            {onlyOverridden
              ? t("settings.effectiveConfig.fields.showAll")
              : t("settings.effectiveConfig.fields.onlyOverridden")}
          </TextButton>
        }
      >
        <div className="px-3 py-2.5">
          <Table>
            <colgroup>
              <col className="w-[32%]" />
              <col className="w-[28%]" />
              <col className="w-[24%]" />
              <col className="w-[16%]" />
            </colgroup>
            <thead>
              <tr className="border-b border-line text-left text-fg-muted">
                <TableHeaderCell>{t("settings.effectiveConfig.fields.key")}</TableHeaderCell>
                <TableHeaderCell>{t("settings.effectiveConfig.fields.effective")}</TableHeaderCell>
                <TableHeaderCell>{t("settings.effectiveConfig.fields.profile")}</TableHeaderCell>
                <TableHeaderCell>{t("settings.effectiveConfig.fields.source")}</TableHeaderCell>
              </tr>
            </thead>
            {groupedFields.map((group) => {
              if (group.fields.length === 0) return null;
              const open = openGroups[group.id];
              const overriddenCount = group.fields.filter((field) => field.overridden).length;
              const countLabel =
                overriddenCount > 0
                  ? `${overriddenCount} / ${group.fields.length}`
                  : String(group.fields.length);
              return (
                <tbody key={group.id}>
                  <tr className="border-b border-line/60 bg-subtle/40">
                    <td colSpan={4} className="p-0">
                      <TextButton
                        aria-expanded={open}
                        className="flex w-full gap-1.5 px-1 py-1.5 text-caption font-medium focus-visible:ring-inset"
                        onClick={() =>
                          setOpenGroups((prev) => ({ ...prev, [group.id]: !prev[group.id] }))
                        }
                      >
                        <Icon
                          icon={ChevronDown}
                          size="xs"
                          className={cn("transition-transform", open ? undefined : "-rotate-90")}
                        />
                        <span>{t(group.labelKey)}</span>
                        <Num className="font-normal text-fg-muted">{countLabel}</Num>
                      </TextButton>
                    </td>
                  </tr>
                  {open &&
                    group.fields.map((field) => (
                      <tr
                        key={field.key}
                        className={
                          field.overridden
                            ? "border-b border-line/60 bg-warning/[0.04]"
                            : "border-b border-line/60"
                        }
                      >
                        <td className="py-1.5 pr-2 align-top">
                          <Num className="block truncate text-fg" title={field.key}>
                            {field.key}
                          </Num>
                        </td>
                        <td className="py-1.5 pr-2 align-top">
                          <FieldValue
                            value={field.effective}
                            splitList={LIST_FIELD_KEYS.has(field.key)}
                          />
                        </td>
                        <td className="py-1.5 pr-2 align-top">
                          <FieldValue
                            value={field.overridden && field.profile != null ? field.profile : "—"}
                            muted
                            splitList={LIST_FIELD_KEYS.has(field.key)}
                          />
                        </td>
                        <td className="py-1.5 align-top">
                          <div className="flex items-center gap-1 whitespace-nowrap">
                            <span className="truncate text-fg-muted">
                              {t(sourceLabelKey(field.source))}
                            </span>
                            {field.overridden ? (
                              <span className="shrink-0 text-warning">
                                {t("settings.effectiveConfig.fields.overridden")}
                              </span>
                            ) : null}
                          </div>
                        </td>
                      </tr>
                    ))}
                </tbody>
              );
            })}
            {fields.length === 0 && (
              <tbody>
                <tr>
                  <td colSpan={4} className="py-3 text-center text-fg-muted">
                    {t("settings.effectiveConfig.fields.empty")}
                  </td>
                </tr>
              </tbody>
            )}
          </Table>
        </div>
      </SettingsSection>
    </div>
  );
}
