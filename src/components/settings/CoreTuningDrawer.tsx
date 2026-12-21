import { useEffect, useState } from "react";
import { Plus, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  EmptyState,
  Icon,
  Input,
  ListGroup,
  ListRow,
  Num,
  RightDrawer,
  SegmentedControl,
  Switch,
} from "@/components/ui";
import { DEFAULT_DELAY_TEST_URL } from "@/lib/defaults";
import { useAppStore } from "@/stores/useAppStore";
import type { BypassEntry, TunStack } from "@/types/vanta";
import { SettingsSection } from "./SettingsSection";
import { SettingsRow } from "./SettingsRow";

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
    if (newKind === "cidr") {
      const value = newValue.trim();
      if (!isValidCidr(value)) {
        setEntryError(t("settings.network.coreTuning.bypass.invalidCidr"));
        return;
      }
      setEntryError(null);
      setNewValue("");
      void updateSettings({
        bypassEntries: mergeBypassEntries(bypassEntries, [{ kind: "cidr", value }]),
      });
      return;
    }

    const value = normalizeDomainSuffix(newValue);
    if (!isValidDomainSuffix(value)) {
      setEntryError(t("settings.network.coreTuning.bypass.invalidDomain"));
      return;
    }
    setEntryError(null);
    setNewValue("");
    void updateSettings({
      bypassEntries: mergeBypassEntries(bypassEntries, [{ kind: "domainSuffix", value }]),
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

  return (
    <RightDrawer
      open={open}
      onClose={onClose}
      title={t("settings.network.coreTuning.title")}
      closeLabel={t("settings.common.close")}
      className="max-w-xl"
    >
      <div className="space-y-5">
        <SettingsSection label={t("settings.network.coreTuning.stack.title")}>
          <SettingsRow title={t("settings.network.coreTuning.stack.title")}>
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
          </SettingsRow>
          <SettingsRow
            title={t("settings.network.coreTuning.strictRoute.title")}
            description={t("settings.network.coreTuning.strictRoute.description")}
          >
            <Switch
              checked={tunStrictRoute}
              disabled={!tunSupported}
              onCheckedChange={(v) => void updateSettings({ tunStrictRoute: v })}
              label={t("settings.network.coreTuning.strictRoute.title")}
            />
          </SettingsRow>
          {!tunSupported && (
            <div className="border-t border-line px-3 py-2 text-caption leading-4 text-fg-muted">
              {t("settings.network.tun.unsupported")}
            </div>
          )}
        </SettingsSection>

        <SettingsSection label={t("settings.network.coreTuning.delayUrl.title")}>
          <div className="space-y-2 px-3 py-2.5">
            <Input
              value={delayUrlInput}
              mono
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
            {delayUrlError && <p className="text-caption text-danger">{delayUrlError}</p>}
            <div className="flex items-center gap-2">
              <Button variant="primary" size="sm" onClick={handleSaveDelayUrl}>
                {t("settings.network.coreTuning.delayUrl.save")}
              </Button>
              <Button variant="ghost" size="sm" onClick={handleResetDelayUrl}>
                {t("settings.network.coreTuning.delayUrl.reset")}
              </Button>
            </div>
          </div>
        </SettingsSection>

        <SettingsSection label={t("settings.network.coreTuning.bypass.title")}>
          <div className="space-y-3 px-3 py-2.5">
            <p className="text-caption leading-4 text-fg-muted">
              {t("settings.network.coreTuning.bypass.hint")}
            </p>
            <div className="flex flex-wrap items-center gap-2">
              <Button
                variant="secondary"
                size="xs"
                onClick={() => handleApplyPreset(TAILSCALE_PRESET)}
              >
                {t("settings.network.coreTuning.bypass.presetTailscale")}
              </Button>
              <Button variant="secondary" size="xs" onClick={() => handleApplyPreset(LAN_PRESET)}>
                {t("settings.network.coreTuning.bypass.presetLan")}
              </Button>
            </div>

            <div className="flex flex-wrap items-center gap-2">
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
                containerClassName="min-w-40 flex-1"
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
              <Button variant="primary" size="sm" onClick={handleAddEntry}>
                <Icon icon={Plus} />
                {t("settings.network.coreTuning.bypass.add")}
              </Button>
            </div>

            {entryError && <p className="text-caption text-danger">{entryError}</p>}

            {bypassEntries.length === 0 ? (
              <EmptyState className="border-y border-line py-6">
                {t("settings.network.coreTuning.bypass.empty")}
              </EmptyState>
            ) : (
              <ListGroup as="ul">
                {bypassEntries.map((entry) => (
                  <ListRow key={entryKey(entry)} as="li" dense>
                    <div className="flex min-w-0 items-center gap-2">
                      <Badge variant="neutral">
                        {entry.kind === "cidr"
                          ? t("settings.network.coreTuning.bypass.kindCidr")
                          : t("settings.network.coreTuning.bypass.kindDomain")}
                      </Badge>
                      <Num className="truncate text-xs text-fg">{entry.value}</Num>
                    </div>
                    <Button
                      size="icon-xs"
                      variant="ghost"
                      className="shrink-0 text-fg-muted hover:text-danger"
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
          </div>
        </SettingsSection>
      </div>
    </RightDrawer>
  );
}
