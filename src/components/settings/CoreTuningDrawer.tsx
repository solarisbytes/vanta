import { useEffect, useState } from "react";
import { Check, Plus, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  DetailRow,
  DetailSwitchRow,
  DrawerSection,
  DrawerSections,
  EmptyState,
  Icon,
  Input,
  ListGroup,
  ListRow,
  Num,
  RightDrawer,
  SegmentedControl,
  TextButton,
} from "@/components/ui";
import { DEFAULT_DELAY_TEST_URL } from "@/lib/defaults";
import { useAppStore } from "@/stores/useAppStore";
import type { BypassEntry, TunStack } from "@/types/vanta";

const MAX_BYPASS_ENTRIES = 64;

const TAILSCALE_PRESET: BypassEntry[] = [
  { kind: "cidr", value: "100.64.0.0/10" },
  { kind: "cidr", value: "fd7a:115c:a1e0::/48" },
  { kind: "domainSuffix", value: "ts.net" },
];

const LAN_PRESET: BypassEntry[] = [
  { kind: "cidr", value: "192.168.0.0/16" },
  { kind: "cidr", value: "10.0.0.0/8" },
  { kind: "cidr", value: "172.16.0.0/12" },
  { kind: "domainSuffix", value: "local" },
  { kind: "domainSuffix", value: "lan" },
];

function entryKey(entry: BypassEntry): string {
  return `${entry.kind}:${entry.value.trim().toLowerCase()}`;
}

function mergeBypassEntries(current: BypassEntry[], additions: BypassEntry[]): BypassEntry[] {
  const seen = new Set(current.map(entryKey));
  const next = [...current];
  for (const item of additions) {
    const key = entryKey(item);
    if (seen.has(key)) continue;
    if (next.length >= MAX_BYPASS_ENTRIES) break;
    seen.add(key);
    next.push(item);
  }
  return next;
}

function isValidHttpsUrl(raw: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed) return false;
  try {
    const parsed = new URL(trimmed);
    return parsed.protocol === "https:" && parsed.hostname.length > 0;
  } catch {
    return false;
  }
}

function normalizeDomainSuffix(raw: string): string {
  let value = raw.trim().toLowerCase();
  while (value.startsWith("+.") || value.startsWith("*.")) {
    value = value.slice(2);
  }
  while (value.startsWith(".")) {
    value = value.slice(1);
  }
  return value;
}

function isValidDomainSuffix(value: string): boolean {
  if (!value || value.length > 253 || value.endsWith(".")) return false;
  if (/^\d+(?:\.\d+){3}$/.test(value)) return false;
  return value
    .split(".")
    .every(
      (label) =>
        label.length > 0 && label.length <= 63 && /^[a-z0-9](?:[a-z0-9-]*[a-z0-9])?$/.test(label)
    );
}

function isValidCidr(raw: string): boolean {
  const trimmed = raw.trim();
  const slash = trimmed.indexOf("/");
  if (slash <= 0 || slash === trimmed.length - 1) return false;
  const addr = trimmed.slice(0, slash);
  const prefixRaw = trimmed.slice(slash + 1);
  if (!/^\d+$/.test(prefixRaw)) return false;
  const prefix = Number(prefixRaw);
  if (addr.includes(":")) {
    return prefix >= 1 && prefix <= 128 && /^[0-9a-fA-F:]+$/.test(addr);
  }
  const parts = addr.split(".");
  if (parts.length !== 4 || prefix < 1 || prefix > 32) return false;
  return parts.every((part) => /^\d+$/.test(part) && Number(part) >= 0 && Number(part) <= 255);
}

export function CoreTuningDrawer({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { t } = useTranslation();
  const tunStack = useAppStore((s) => s.tunStack);
  const tunStrictRoute = useAppStore((s) => s.tunStrictRoute);
  const tunSupported = useAppStore((s) => s.tunSupported);
  const bypassEntries = useAppStore((s) => s.bypassEntries);
  const delayTestUrl = useAppStore((s) => s.delayTestUrl);
  const updateSettings = useAppStore((s) => s.updateSettings);

  const [delayUrlInput, setDelayUrlInput] = useState(delayTestUrl);
  const [delayUrlError, setDelayUrlError] = useState<string | null>(null);
  const [newKind, setNewKind] = useState<BypassEntry["kind"]>("cidr");
  const [newValue, setNewValue] = useState("");
  const [entryError, setEntryError] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    setDelayUrlInput(delayTestUrl);
    setDelayUrlError(null);
  }, [open, delayTestUrl]);

  useEffect(() => {
    if (!open) return;
    setEntryError(null);
    setNewValue("");
  }, [open]);

  const delayUrlDirty = delayUrlInput.trim() !== delayTestUrl;
  const showResetDelayUrl =
    delayUrlInput.trim() !== DEFAULT_DELAY_TEST_URL || delayTestUrl !== DEFAULT_DELAY_TEST_URL;
  const entryKeys = new Set(bypassEntries.map(entryKey));
  const isPresetApplied = (preset: BypassEntry[]) =>
    preset.every((entry) => entryKeys.has(entryKey(entry)));

  const handleSaveDelayUrl = () => {
    const trimmed = delayUrlInput.trim();
    if (!isValidHttpsUrl(trimmed)) {
      setDelayUrlError(t("settings.network.coreTuning.delayUrl.invalid"));
      return;
    }
    setDelayUrlError(null);
    void updateSettings({ delayTestUrl: trimmed });
  };

  const handleResetDelayUrl = () => {
    setDelayUrlInput(DEFAULT_DELAY_TEST_URL);
    setDelayUrlError(null);
    void updateSettings({ delayTestUrl: DEFAULT_DELAY_TEST_URL });
  };

  const handleAddEntry = () => {
    if (bypassEntries.length >= MAX_BYPASS_ENTRIES) {
      setEntryError(t("settings.network.coreTuning.bypass.maxEntries"));
      return;
    }
    const value = newKind === "cidr" ? newValue.trim() : normalizeDomainSuffix(newValue);
    const valid = newKind === "cidr" ? isValidCidr(value) : isValidDomainSuffix(value);
    if (!valid) {
      setEntryError(
        t(
          newKind === "cidr"
            ? "settings.network.coreTuning.bypass.invalidCidr"
            : "settings.network.coreTuning.bypass.invalidDomain"
        )
      );
      return;
    }
    setEntryError(null);
    setNewValue("");
    void updateSettings({
      bypassEntries: mergeBypassEntries(bypassEntries, [{ kind: newKind, value }]),
    });
  };

  const handleApplyPreset = (preset: BypassEntry[]) => {
    setEntryError(null);
    const next = mergeBypassEntries(bypassEntries, preset);
    if (next.length === bypassEntries.length) return;
    void updateSettings({ bypassEntries: next });
  };

  const handleRemoveEntry = (target: BypassEntry) => {
    const key = entryKey(target);
    void updateSettings({
      bypassEntries: bypassEntries.filter((item) => entryKey(item) !== key),
    });
  };

  const presetButton = (preset: BypassEntry[], label: string) => {
    const applied = isPresetApplied(preset);
    return (
      <TextButton
        tone="muted"
        disabled={applied}
        className="gap-1 text-caption"
        onClick={() => handleApplyPreset(preset)}
      >
        <Icon icon={applied ? Check : Plus} size="xs" />
        {label}
      </TextButton>
    );
  };

  return (
    <RightDrawer
      open={open}
      onClose={onClose}
      title={t("settings.network.coreTuning.title")}
      closeLabel={t("settings.common.close")}
      className="max-w-lg"
    >
      <DrawerSections>
        <DrawerSection title={t("settings.network.coreTuning.stack.section")}>
          <div className="border-y border-line">
            <DetailRow title={t("settings.network.coreTuning.stack.title")}>
              <SegmentedControl<TunStack>
                value={tunStack}
                disabled={!tunSupported}
                ariaLabel={t("settings.network.coreTuning.stack.aria")}
                options={[
                  { id: "mixed", label: "mixed" },
                  { id: "system", label: "system" },
                  { id: "gvisor", label: "gvisor" },
                ]}
                onChange={(next) => void updateSettings({ tunStack: next })}
              />
            </DetailRow>
            <DetailSwitchRow
              title={t("settings.network.coreTuning.strictRoute.title")}
              description={t("settings.network.coreTuning.strictRoute.description")}
              checked={tunStrictRoute}
              disabled={!tunSupported}
              onCheckedChange={(v) => void updateSettings({ tunStrictRoute: v })}
              label={t("settings.network.coreTuning.strictRoute.title")}
            />
            {!tunSupported && (
              <p className="border-t border-line px-3 py-2 text-caption leading-4 text-fg-muted">
                {t("settings.network.tun.unsupported")}
              </p>
            )}
          </div>
        </DrawerSection>

        <DrawerSection
          title={t("settings.network.coreTuning.delayUrl.title")}
          className="space-y-1.5"
        >
          <div className="flex items-center gap-2">
            <Input
              value={delayUrlInput}
              mono
              clearable={false}
              containerClassName="min-w-0 flex-1"
              className={delayUrlError ? "border-danger/70 focus:border-danger" : undefined}
              aria-label={t("settings.network.coreTuning.delayUrl.aria")}
              placeholder={DEFAULT_DELAY_TEST_URL}
              onChange={(event) => {
                setDelayUrlInput(event.target.value);
                setDelayUrlError(null);
              }}
              onKeyDown={(event) => {
                if (event.key === "Enter") handleSaveDelayUrl();
              }}
            />
            <Button variant="primary" disabled={!delayUrlDirty} onClick={handleSaveDelayUrl}>
              {t("settings.network.coreTuning.delayUrl.save")}
            </Button>
          </div>
          <div className="flex min-h-4 items-center justify-between gap-2">
            {delayUrlError ? <p className="text-caption text-danger">{delayUrlError}</p> : <span />}
            {showResetDelayUrl && (
              <TextButton tone="muted" className="text-caption" onClick={handleResetDelayUrl}>
                {t("settings.network.coreTuning.delayUrl.reset")}
              </TextButton>
            )}
          </div>
        </DrawerSection>

        <DrawerSection
          title={t("settings.network.coreTuning.bypass.title")}
          badge={
            bypassEntries.length > 0 ? (
              <Badge variant="neutral" mono>
                {bypassEntries.length}
              </Badge>
            ) : undefined
          }
          description={t("settings.network.coreTuning.bypass.hint")}
          className="space-y-2"
        >
          <div className="space-y-1.5">
            <div className="flex items-center gap-2">
              <SegmentedControl<BypassEntry["kind"]>
                value={newKind}
                ariaLabel={t("settings.network.coreTuning.bypass.kindAria")}
                options={[
                  { id: "cidr", label: t("settings.network.coreTuning.bypass.kindCidr") },
                  {
                    id: "domainSuffix",
                    label: t("settings.network.coreTuning.bypass.kindDomain"),
                  },
                ]}
                onChange={(kind) => {
                  setNewKind(kind);
                  setEntryError(null);
                }}
              />
              <Input
                value={newValue}
                mono
                containerClassName="min-w-0 flex-1"
                className={entryError ? "border-danger/70 focus:border-danger" : undefined}
                aria-label={t("settings.network.coreTuning.bypass.valueAria")}
                placeholder={
                  newKind === "cidr"
                    ? t("settings.network.coreTuning.bypass.valuePlaceholderCidr")
                    : t("settings.network.coreTuning.bypass.valuePlaceholderDomain")
                }
                onChange={(event) => {
                  setNewValue(event.target.value);
                  setEntryError(null);
                }}
                onKeyDown={(event) => {
                  if (event.key === "Enter") handleAddEntry();
                }}
              />
              <Button variant="secondary" onClick={handleAddEntry}>
                <Icon icon={Plus} />
                {t("settings.network.coreTuning.bypass.add")}
              </Button>
            </div>
            {entryError && <p className="text-caption text-danger">{entryError}</p>}
          </div>

          <div className="flex flex-wrap items-center gap-x-4 gap-y-1">
            {presetButton(
              TAILSCALE_PRESET,
              t("settings.network.coreTuning.bypass.presetTailscale")
            )}
            {presetButton(LAN_PRESET, t("settings.network.coreTuning.bypass.presetLan"))}
          </div>

          {bypassEntries.length === 0 ? (
            <EmptyState className="py-6">
              {t("settings.network.coreTuning.bypass.empty")}
            </EmptyState>
          ) : (
            <ListGroup as="ul">
              {bypassEntries.map((entry) => (
                <ListRow key={entryKey(entry)} as="li" dense>
                  <Num className="min-w-0 flex-1 truncate text-xs text-fg">{entry.value}</Num>
                  <Button
                    size="icon-xs"
                    variant="ghost"
                    className="shrink-0 text-fg-muted opacity-0 transition-opacity duration-150 group-hover:opacity-100 hover:text-danger focus-visible:opacity-100"
                    aria-label={t("settings.network.coreTuning.bypass.removeAria", {
                      value: entry.value,
                    })}
                    onClick={() => handleRemoveEntry(entry)}
                  >
                    <Icon icon={X} />
                  </Button>
                </ListRow>
              ))}
            </ListGroup>
          )}
        </DrawerSection>
      </DrawerSections>
    </RightDrawer>
  );
}
