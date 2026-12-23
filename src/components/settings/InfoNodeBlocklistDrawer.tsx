import { useEffect, useState } from "react";
import { Plus, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Badge,
  Button,
  DrawerSection,
  DrawerSections,
  EmptyState,
  Icon,
  Input,
  ListGroup,
  ListRow,
  RightDrawer,
} from "@/components/ui";
import { useAppStore } from "@/stores/useAppStore";

const MAX_BLOCKLIST_ENTRIES = 64;
const MAX_KEYWORD_CHARS = 64;

export function InfoNodeBlocklistDrawer({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { t } = useTranslation();
  const blocklist = useAppStore((s) => s.infoNodeBlocklist);
  const updateSettings = useAppStore((s) => s.updateSettings);
  const [input, setInput] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (!open) return;
    setInput("");
    setError(null);
    setSaving(false);
  }, [open]);

  const addKeyword = async () => {
    if (saving) return;
    const raw = input.trim();
    if (!raw) return;
    if ([...raw].length > MAX_KEYWORD_CHARS) {
      setError(t("settings.dialogs.infoNodeBlocklist.tooLong"));
      return;
    }
    if (/\p{Cc}/u.test(raw)) {
      setError(t("settings.dialogs.infoNodeBlocklist.invalid"));
      return;
    }
    if (blocklist.length >= MAX_BLOCKLIST_ENTRIES) {
      setError(t("settings.dialogs.infoNodeBlocklist.maxEntries"));
      return;
    }
    const key = raw.toLowerCase();
    if (blocklist.some((keyword) => keyword.toLowerCase() === key)) {
      setError(t("settings.dialogs.infoNodeBlocklist.duplicate"));
      return;
    }
    setSaving(true);
    setError(null);
    await updateSettings({ infoNodeBlocklist: [...blocklist, raw] });
    setSaving(false);
    if (useAppStore.getState().infoNodeBlocklist.includes(raw)) {
      setInput("");
    } else {
      setError(t("settings.dialogs.infoNodeBlocklist.saveFailed"));
    }
  };

  const removeKeyword = (keyword: string) => {
    void updateSettings({
      infoNodeBlocklist: blocklist.filter((item) => item !== keyword),
    });
  };

  return (
    <RightDrawer
      open={open}
      onClose={onClose}
      title={t("settings.dialogs.infoNodeBlocklist.title")}
      closeLabel={t("settings.common.close")}
      className="max-w-lg"
    >
      <DrawerSections>
        <DrawerSection
          title={t("settings.dialogs.infoNodeBlocklist.section")}
          badge={
            blocklist.length > 0 ? (
              <Badge variant="neutral" mono>
                {blocklist.length}
              </Badge>
            ) : undefined
          }
          description={t("settings.dialogs.infoNodeBlocklist.description")}
          className="space-y-2"
        >
          <div className="space-y-1.5">
            <div className="flex items-center gap-2">
              <Input
                value={input}
                containerClassName="min-w-0 flex-1"
                className={error ? "border-danger/70 focus:border-danger" : undefined}
                aria-label={t("settings.dialogs.infoNodeBlocklist.inputAriaLabel")}
                placeholder={t("settings.dialogs.infoNodeBlocklist.placeholder")}
                spellCheck={false}
                autoCapitalize="off"
                autoComplete="off"
                onChange={(event) => {
                  setInput(event.target.value);
                  setError(null);
                }}
                onKeyDown={(event) => {
                  if (event.key === "Enter" && !event.nativeEvent.isComposing) {
                    event.preventDefault();
                    void addKeyword();
                  }
                }}
              />
              <Button variant="secondary" disabled={saving} onClick={() => void addKeyword()}>
                <Icon icon={Plus} />
                {t("settings.dialogs.infoNodeBlocklist.add")}
              </Button>
            </div>
            {error && <p className="text-caption text-danger">{error}</p>}
          </div>

          {blocklist.length === 0 ? (
            <EmptyState className="py-6">
              {t("settings.dialogs.infoNodeBlocklist.empty")}
            </EmptyState>
          ) : (
            <ListGroup as="ul">
              {blocklist.map((keyword) => (
                <ListRow key={keyword} as="li" dense>
                  <span className="min-w-0 flex-1 truncate text-xs text-fg">{keyword}</span>
                  <Button
                    size="icon-xs"
                    variant="ghost"
                    className="shrink-0 text-fg-muted opacity-0 transition-opacity duration-150 group-hover:opacity-100 hover:text-danger focus-visible:opacity-100"
                    aria-label={t("settings.dialogs.infoNodeBlocklist.removeAria", {
                      value: keyword,
                    })}
                    onClick={() => removeKeyword(keyword)}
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
