import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button, FormField, Input, SegmentedControl, Select, ToggleChip } from "@/components/ui";
import { COMMON_SERVICE_DOMAINS } from "@/lib/policyTemplates";
import { conditionFromParts, validateRuleCondition } from "@/lib/ruleMatching";
import { describeCondition, splitTopLevel } from "@/lib/ruleRuntime";

export const RULE_TYPE_GROUPS: Array<{
  labelKey:
    | "rules.addRule.typeGroups.domain"
    | "rules.addRule.typeGroups.ip"
    | "rules.addRule.typeGroups.process"
    | "rules.addRule.typeGroups.ruleSet";
  types: string[];
}> = [
  {
    labelKey: "rules.addRule.typeGroups.domain",
    types: ["DOMAIN", "DOMAIN-SUFFIX", "DOMAIN-KEYWORD", "DOMAIN-REGEX", "DOMAIN-WILDCARD"],
  },
  {
    labelKey: "rules.addRule.typeGroups.ip",
    types: [
      "IP-CIDR",
      "IP-CIDR6",
      "IP-SUFFIX",
      "SRC-IP-CIDR",
      "SRC-IP-CIDR6",
      "IP-ASN",
      "GEOIP",
      "SRC-GEOIP",
      "GEOSITE",
    ],
  },
  {
    labelKey: "rules.addRule.typeGroups.process",
    types: [
      "PROCESS-NAME",
      "PROCESS-PATH",
      "SRC-PORT",
      "DST-PORT",
      "IN-PORT",
      "IN-TYPE",
      "IN-USER",
      "IN-NAME",
      "NETWORK",
    ],
  },
  {
    labelKey: "rules.addRule.typeGroups.ruleSet",
    types: ["RULE-SET"],
  },
];

export const BUILDER_RULE_TYPES = new Set(RULE_TYPE_GROUPS.flatMap((g) => g.types));

export function parseModifiersText(raw: string): string[] {
  return raw
    .split(",")
    .map((item) => item.trim())
    .filter(Boolean);
}

export function canUseRuleBuilder(condition: string, modifiers: string[]): boolean {
  const parsed = describeCondition(condition);
  return (
    BUILDER_RULE_TYPES.has(parsed.type.trim().toUpperCase()) &&
    parsed.payload.trim().length > 0 &&
    modifiers.every((m) => !m.includes(","))
  );
}

export interface RuleConditionBuilderValue {
  condition: string;
  modifiers: string[];
}

const EMPTY_MODIFIERS: string[] = [];

export function RuleConditionBuilder({
  initialCondition = "DOMAIN-SUFFIX,",
  initialModifiers = EMPTY_MODIFIERS,
  autoFocus = false,
  showPresets = false,
  targetPreview,
  submitLabel,
  cancelLabel,
  onSubmit,
  onCancel,
}: {
  initialCondition?: string;
  initialModifiers?: string[];
  autoFocus?: boolean;
  showPresets?: boolean;
  targetPreview?: string;
  submitLabel: string;
  cancelLabel: string;
  onSubmit: (value: RuleConditionBuilderValue) => void;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  const parsedInit = describeCondition(initialCondition);
  const initType = parsedInit.type.trim().toUpperCase();
  const isComplex = Boolean(initType && !BUILDER_RULE_TYPES.has(initType));

  const [mode, setMode] = useState<"builder" | "raw">(isComplex ? "raw" : "builder");
  const [ruleType, setRuleType] = useState(
    BUILDER_RULE_TYPES.has(initType) ? initType : "DOMAIN-SUFFIX"
  );
  const [payload, setPayload] = useState(parsedInit.payload);
  const [modifiersText, setModifiersText] = useState(initialModifiers.join(", "));
  const [rawCondition, setRawCondition] = useState(
    initialCondition === "DOMAIN-SUFFIX," ? "" : initialCondition
  );

  const initialModifiersKey = initialModifiers.join(",");
  useEffect(() => {
    const parsed = describeCondition(initialCondition);
    const nextType = parsed.type.trim().toUpperCase();
    const complex = Boolean(nextType && !BUILDER_RULE_TYPES.has(nextType));
    setMode(complex ? "raw" : "builder");
    setRuleType(BUILDER_RULE_TYPES.has(nextType) ? nextType : "DOMAIN-SUFFIX");
    setPayload(parsed.payload);
    setModifiersText(initialModifiers.join(", "));
    setRawCondition(initialCondition === "DOMAIN-SUFFIX," ? "" : initialCondition);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [initialCondition, initialModifiersKey]);

  const effectiveCondition =
    mode === "builder" ? conditionFromParts(ruleType, payload) : rawCondition.trim();
  const effectiveModifiers = parseModifiersText(modifiersText);

  const errorMessage = (() => {
    if (mode === "builder") {
      if (!payload.trim()) return t("policies.detail.rules.payloadRequired");
      const errKey = validateRuleCondition(ruleType, payload, "", modifiersText);
      return errKey ? t(`rules.addRule.errors.${errKey}`) : null;
    }
    if (!rawCondition.trim()) return t("policies.detail.rules.conditionRequired");
    const parsed = describeCondition(rawCondition);
    const normalizedType = parsed.type.trim().toUpperCase();
    const parts = splitTopLevel(rawCondition.trim());
    const isMatch = normalizedType === "MATCH" || normalizedType === "FINAL";
    const maxParts = isMatch ? 1 : 2;
    if (parts.length > maxParts) {
      return t("rules.addRule.errors.unsupportedChars");
    }
    if (!isMatch && !parsed.payload.trim()) {
      return t("policies.detail.rules.payloadRequired");
    }
    const errKey = validateRuleCondition(parsed.type, parsed.payload, "", modifiersText);
    return errKey ? t(`rules.addRule.errors.${errKey}`) : null;
  })();

  const isMatchRule =
    effectiveCondition.toUpperCase() === "MATCH" || effectiveCondition.toUpperCase() === "FINAL";

  const handleConfirm = () => {
    if (errorMessage) return;
    onSubmit({ condition: effectiveCondition, modifiers: effectiveModifiers });
  };

  return (
    <div className="space-y-2.5 rounded-md border border-line bg-subtle/40 p-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <SegmentedControl<"builder" | "raw">
          value={mode}
          ariaLabel={t("policies.detail.rules.modeAria")}
          options={[
            { id: "builder", label: t("policies.detail.rules.modeBuilder") },
            { id: "raw", label: t("policies.detail.rules.modeRaw") },
          ]}
          onChange={setMode}
        />
        {targetPreview && effectiveCondition && (
          <span className="truncate text-caption text-fg-muted">
            {effectiveCondition} → {targetPreview}
          </span>
        )}
      </div>

      {mode === "builder" ? (
        <div className="grid grid-cols-1 gap-2 sm:grid-cols-[10rem_minmax(0,1fr)]">
          <FormField label={t("rules.addRule.typeLabel")}>
            <Select
              size="sm"
              aria-label={t("rules.addRule.typeLabel")}
              value={ruleType}
              onChange={(e) => setRuleType(e.target.value)}
            >
              {RULE_TYPE_GROUPS.map((group) => (
                <optgroup key={group.labelKey} label={t(group.labelKey)}>
                  {group.types.map((type) => (
                    <option key={type} value={type}>
                      {type}
                    </option>
                  ))}
                </optgroup>
              ))}
            </Select>
          </FormField>
          <FormField label={t("rules.addRule.payloadLabel")}>
            <Input
              size="sm"
              mono
              autoFocus={autoFocus}
              aria-label={t("rules.addRule.payloadLabel")}
              value={payload}
              onChange={(e) => setPayload(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !e.nativeEvent.isComposing && !errorMessage)
                  handleConfirm();
              }}
              placeholder={t("policies.detail.rules.payloadPlaceholder")}
            />
          </FormField>
        </div>
      ) : (
        <FormField label={t("policies.detail.rules.rawConditionLabel")}>
          <Input
            size="sm"
            mono
            autoFocus={autoFocus}
            aria-label={t("policies.detail.rules.rawConditionLabel")}
            value={rawCondition}
            onChange={(e) => setRawCondition(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.nativeEvent.isComposing && !errorMessage) handleConfirm();
            }}
            placeholder="DOMAIN-SUFFIX,openai.com"
          />
        </FormField>
      )}

      {showPresets && mode === "builder" && (
        <div className="flex flex-wrap items-center gap-1.5">
          <span className="text-caption text-fg-muted">{t("policies.detail.rules.presets")}:</span>
          {COMMON_SERVICE_DOMAINS.map((domain) => (
            <ToggleChip
              key={domain}
              active={payload.trim() === domain && ruleType === "DOMAIN-SUFFIX"}
              onClick={() => {
                setRuleType("DOMAIN-SUFFIX");
                setPayload(domain);
              }}
            >
              {domain}
            </ToggleChip>
          ))}
        </div>
      )}

      <FormField label={t("policies.detail.rules.modifiersLabel")}>
        <Input
          size="sm"
          mono
          aria-label={t("policies.detail.rules.modifiersLabel")}
          value={modifiersText}
          onChange={(e) => setModifiersText(e.target.value)}
          placeholder="no-resolve"
        />
      </FormField>

      {isMatchRule && (
        <p className="text-caption text-warning">{t("policies.validation.matchNotLast")}</p>
      )}

      {errorMessage && <p className="text-caption text-danger">{errorMessage}</p>}

      <div className="flex items-center justify-end gap-2">
        <Button size="sm" variant="ghost" onClick={onCancel}>
          {cancelLabel}
        </Button>
        <Button
          size="sm"
          variant="primary"
          disabled={Boolean(errorMessage)}
          onClick={handleConfirm}
        >
          {submitLabel}
        </Button>
      </div>
    </div>
  );
}
