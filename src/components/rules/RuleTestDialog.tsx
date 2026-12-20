import { useEffect, useRef, useState } from "react";
import { Loader2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Badge, Button, Icon, Input, Modal, ModalFooter, ModalHeader, Num } from "@/components/ui";
import { targetVariant } from "@/lib/ruleRuntime";
import { testRuleMatch } from "@/services/tauri";
import type { Rule, RuleTestResult, RuleTestMatch } from "@/types/vanta";

type TestOutcome = { kind: "error"; message: string } | { kind: "result"; result: RuleTestResult };

export function RuleTestDialog({
  open,
  draftRules,
  onClose,
}: {
  open: boolean;
  draftRules: Rule[];
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const [input, setInput] = useState("");
  const [testing, setTesting] = useState(false);
  const [outcome, setOutcome] = useState<TestOutcome | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const requestRef = useRef(0);

  useEffect(() => {
    // Invalidate any in-flight test so stale results never land in a reopened dialog.
    requestRef.current += 1;
    if (!open) return;
    setInput("");
    setOutcome(null);
    setTesting(false);
    inputRef.current?.focus();
  }, [open]);

  const handleTest = async () => {
    const value = input.trim();
    if (!value || testing) return;
    const requestId = ++requestRef.current;
    setTesting(true);
    setOutcome(null);
    try {
      const next = await testRuleMatch(value, draftRules);
      if (requestRef.current !== requestId) return;
      setOutcome(
        next
          ? { kind: "result", result: next }
          : { kind: "error", message: t("rules.test.unavailable") }
      );
    } catch (err) {
      if (requestRef.current !== requestId) return;
      setOutcome({
        kind: "error",
        message: t("rules.test.error", { error: err instanceof Error ? err.message : String(err) }),
      });
    } finally {
      if (requestRef.current === requestId) setTesting(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={onClose}
      ariaLabel={t("rules.test.title")}
      className="w-full max-w-lg"
    >
      <ModalHeader
        title={t("rules.test.title")}
        subtitle={t("rules.test.subtitle")}
        onClose={onClose}
      />

      <div className="flex flex-col gap-3 p-5">
        <div className="flex items-center gap-2">
          <Input
            ref={inputRef}
            value={input}
            onChange={(event) => {
              setInput(event.target.value);
              setOutcome(null);
            }}
            onKeyDown={(event) => {
              if (event.key === "Enter") void handleTest();
            }}
            placeholder={t("rules.test.placeholder")}
            aria-label={t("rules.test.placeholder")}
            spellCheck={false}
            autoComplete="off"
            mono
          />
          <Button
            variant="primary"
            className="shrink-0"
            disabled={testing || !input.trim()}
            onClick={() => void handleTest()}
          >
            {testing && <Icon icon={Loader2} className="animate-spin motion-reduce:animate-none" />}
            {testing ? t("rules.test.testing") : t("rules.test.action")}
          </Button>
        </div>

        <div aria-live="polite" className="empty:hidden">
          <RuleTestFeedback outcome={outcome} />
        </div>
      </div>

      <ModalFooter>
        <Button variant="secondary" onClick={onClose}>
          {t("ui.close")}
        </Button>
      </ModalFooter>
    </Modal>
  );
}

function RuleTestFeedback({ outcome }: { outcome: TestOutcome | null }) {
  const { t } = useTranslation();
  if (!outcome) return null;
  if (outcome.kind === "error") {
    return (
      <p role="alert" className="text-xs break-words text-danger">
        {outcome.message}
      </p>
    );
  }

  const { result } = outcome;
  return (
    <div className="flex flex-col gap-1.5 text-xs">
      {result.matched ? (
        <MatchedRule matched={result.matched} />
      ) : (
        <p className="text-fg-muted">{t("rules.test.noMatch")}</p>
      )}
      {result.approximate && (
        <p className="text-caption text-warning">
          {t("rules.test.approximate", { count: result.skippedUnsupported })}
        </p>
      )}
    </div>
  );
}

function MatchedRule({ matched }: { matched: RuleTestMatch }) {
  const { t } = useTranslation();
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-x-2 gap-y-1">
        <span className="flex items-center gap-1.5">
          <span className="text-caption text-fg-muted">{t("rules.test.targetLabel")}</span>
          <Badge variant={targetVariant(matched.target)} mono>
            {matched.target}
          </Badge>
        </span>
        <Num className="text-caption text-fg-muted">
          {t("rules.test.matchPosition", { position: matched.position })}
          {" · "}
          {t(`rules.runtime.sources.${matched.source}`)}
        </Num>
      </div>
      <Num as="code" className="text-caption break-all text-fg-secondary">
        {matched.line}
      </Num>
    </>
  );
}
