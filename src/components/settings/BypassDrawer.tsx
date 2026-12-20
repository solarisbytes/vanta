import { useEffect, useState } from "react";
import { Check, Plus, X } from "lucide-react";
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
  TextButton,
} from "@/components/ui";
import { createUniqueId } from "@/lib/format";
import { useAppStore } from "@/stores/useAppStore";

interface BypassEntry {
  id: string;
  value: string;
  savedValue: string;
}

function toEntries(bypassList: string): BypassEntry[] {
  return bypassList
    .split(/[\n,]/)
    .map((item) => item.trim())
    .filter(Boolean)
    .map((value) => ({ id: createUniqueId("bypass"), value, savedValue: value }));
}

function normalizeValues(values: string[]): string {
  const trimmed = values.map((value) => value.trim()).filter(Boolean);
  return trimmed
    .filter(
      (value, index) =>
        trimmed.findIndex((item) => item.toLowerCase() === value.toLowerCase()) === index
    )
    .join(", ");
}

function normalizeEntries(entries: BypassEntry[]): string {
  return normalizeValues(entries.map((entry) => entry.savedValue));
}

function dedupeEntries(entries: BypassEntry[]): BypassEntry[] {
  const seen = new Set<string>();
  return entries.filter((entry) => {
    const key = entry.savedValue.trim().toLowerCase();
    if (!key) return true;
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}

export function BypassDrawer({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { t } = useTranslation();
  const updateSettings = useAppStore((s) => s.updateSettings);
  const [entries, setEntries] = useState<BypassEntry[]>([]);
  const [editingId, setEditingId] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    setEditingId(null);
    setEntries(toEntries(useAppStore.getState().bypassList));
  }, [open]);

  const saveEntries = async (nextEntries: BypassEntry[]) => {
    const normalized = normalizeEntries(nextEntries);
    const current = normalizeValues(useAppStore.getState().bypassList.split(/[\n,]/));
    if (normalized === current) return;
    await updateSettings({ bypassList: normalized });
  };

  const addEntry = () => {
    const entry: BypassEntry = { id: createUniqueId("bypass"), value: "", savedValue: "" };
    setEntries((previous) => [...previous, entry]);
    setEditingId(entry.id);
  };

  const commitEntry = (id: string): BypassEntry[] | null => {
    const entry = entries.find((item) => item.id === id);
    const value = entry?.value.trim();
    if (!entry || !value) return null;
    return dedupeEntries(
      entries.map((item) => (item.id === id ? { ...item, value, savedValue: value } : item))
    );
  };

  const confirmEntry = (id: string) => {
    const next = commitEntry(id);
    if (!next) {
      // Empty input is treated as cancel: new rows are dropped, existing rules keep their saved value.
      cancelEntry(id);
      return;
    }
    setEntries(next);
    setEditingId(null);
    void saveEntries(next);
  };

  const cancelEntry = (id: string) => {
    const entry = entries.find((item) => item.id === id);
    if (!entry) return;
    if (entry.savedValue === "") {
      setEntries((previous) => previous.filter((item) => item.id !== id));
    } else {
      setEntries((previous) =>
        previous.map((item) => (item.id === id ? { ...item, value: item.savedValue } : item))
      );
    }
    setEditingId(null);
  };

  const removeEntry = (id: string) => {
    const next = entries.filter((entry) => entry.id !== id);
    setEntries(next);
    if (editingId === id) setEditingId(null);
    void saveEntries(next);
  };

  const handleClose = () => {
    if (editingId) {
      const next = commitEntry(editingId);
      if (next) void saveEntries(next);
      setEditingId(null);
    }
    onClose();
  };

  const savedCount = entries.filter((entry) => entry.savedValue !== "").length;

  return (
    <RightDrawer
      open={open}
      onClose={handleClose}
      title={t("settings.dialogs.bypass.title")}
      className="max-w-lg"
    >
      <div className="flex flex-col gap-2">
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <span className="text-xs font-medium text-fg-secondary">
              {t("settings.dialogs.bypass.rulesLabel")}
            </span>
            <Badge variant="neutral" mono>
              {savedCount}
            </Badge>
          </div>
          <Button variant="secondary" onClick={addEntry}>
            <Icon icon={Plus} />
            {t("settings.dialogs.bypass.add")}
          </Button>
        </div>

        {entries.length === 0 ? (
          <EmptyState className="border-y border-line py-8">
            {t("settings.dialogs.bypass.empty")}
          </EmptyState>
        ) : (
          <ListGroup as="ul">
            {entries.map((entry, index) => {
              const isEditing = editingId === entry.id;
              return (
                <ListRow key={entry.id} as="li" dense hoverable>
                  <Num className="w-4 shrink-0 text-right text-caption text-fg-muted">
                    {index + 1}
                  </Num>
                  {isEditing ? (
                    <>
                      <Input
                        autoFocus
                        value={entry.value}
                        spellCheck={false}
                        autoCapitalize="off"
                        autoComplete="off"
                        placeholder={t("settings.dialogs.bypass.rulePlaceholder")}
                        aria-label={t("settings.dialogs.bypass.ruleAriaLabel", {
                          index: index + 1,
                        })}
                        onChange={(event) => {
                          const value = event.target.value;
                          setEntries((previous) =>
                            previous.map((item) =>
                              item.id === entry.id ? { ...item, value } : item
                            )
                          );
                        }}
                        onKeyDown={(event) => {
                          if (event.key === "Enter") {
                            event.preventDefault();
                            confirmEntry(entry.id);
                          }
                          if (event.key === "Escape") {
                            event.preventDefault();
                            event.stopPropagation();
                            cancelEntry(entry.id);
                          }
                        }}
                        containerClassName="min-w-0 flex-1"
                        mono
                        className="border-transparent bg-transparent px-2 shadow-none"
                      />
                      <Button
                        size="icon-md"
                        variant="ghost"
                        className="shrink-0"
                        title={t("settings.dialogs.bypass.confirm", { index: index + 1 })}
                        aria-label={t("settings.dialogs.bypass.confirm", { index: index + 1 })}
                        onClick={() => confirmEntry(entry.id)}
                      >
                        <Icon icon={Check} className="text-success" />
                      </Button>
                      <Button
                        size="icon-md"
                        variant="ghost"
                        className="shrink-0"
                        title={t("settings.dialogs.bypass.cancel", { index: index + 1 })}
                        aria-label={t("settings.dialogs.bypass.cancel", { index: index + 1 })}
                        onClick={() => cancelEntry(entry.id)}
                      >
                        <Icon icon={X} />
                      </Button>
                    </>
                  ) : (
                    <>
                      <TextButton
                        title={t("settings.dialogs.bypass.edit", { index: index + 1 })}
                        aria-label={t("settings.dialogs.bypass.edit", { index: index + 1 })}
                        onClick={() => setEditingId(entry.id)}
                        mono
                        className="min-w-0 flex-1 cursor-text truncate py-1 text-xs text-fg"
                      >
                        {entry.value}
                      </TextButton>
                      <Button
                        size="icon-md"
                        variant="ghost"
                        className="shrink-0 text-fg-muted opacity-0 transition-opacity duration-150 group-hover:opacity-100 hover:text-danger focus-visible:opacity-100"
                        title={t("settings.dialogs.bypass.remove", { index: index + 1 })}
                        aria-label={t("settings.dialogs.bypass.remove", { index: index + 1 })}
                        onClick={() => removeEntry(entry.id)}
                      >
                        <Icon icon={X} />
                      </Button>
                    </>
                  )}
                </ListRow>
              );
            })}
          </ListGroup>
        )}

        <p className="text-caption text-pretty text-fg-muted">
          {t("settings.dialogs.bypass.hint")}
        </p>
      </div>
    </RightDrawer>
  );
}
