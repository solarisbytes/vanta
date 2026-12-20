import { useTranslation } from "react-i18next";
import { Num, Select } from "@/components/ui";
import { COMMON_BUILTIN_TARGETS } from "@/lib/policyModel";
import { resolveTargetName } from "@/lib/ruleRuntime";
import type { Policy, PolicyTopology, TargetRef } from "@/types/vanta";

function encodeTarget(target: TargetRef | null | undefined): string {
  return target ? JSON.stringify(target) : "";
}

function decodeTarget(value: string): TargetRef | null {
  if (!value) return null;
  try {
    return JSON.parse(value) as TargetRef;
  } catch {
    return null;
  }
}

function targetKey(target: TargetRef): string {
  return encodeTarget(target);
}

type OptionGroupLabelKey =
  | "rules.targetSelect.fixed"
  | "rules.targetSelect.profileDefaults"
  | "rules.targetSelect.profileGroups"
  | "rules.targetSelect.customGroups";

interface OptionGroup {
  key: string;
  labelKey: OptionGroupLabelKey;
  targets: TargetRef[];
  describe: (target: TargetRef) => string;
}

export function RuleTargetSelect({
  value,
  onChange,
  topology,
  policies = [],
  groupNames: explicitGroupNames,
  groupsOnly = false,
  allowEmpty = false,
  ariaLabel,
  placeholder,
  id,
}: {
  value: TargetRef | null;
  onChange: (target: TargetRef | null) => void;
  topology?: PolicyTopology | null;
  policies?: readonly Policy[];
  /** Restrict selectable groups to this explicit list. */
  groupNames?: string[];
  groupsOnly?: boolean;
  allowEmpty?: boolean;
  ariaLabel?: string;
  placeholder?: string;
  id?: string;
}) {
  const { t } = useTranslation();
  const sources = topology?.sources ?? [];
  const enabledPolicies = policies.filter((p) => p.enabled && p.name.trim());
  const groupSet = new Set(
    explicitGroupNames ?? [
      ...(topology?.groupNames ?? []),
      ...enabledPolicies.map((p) => p.name.trim()),
    ]
  );
  const canUseGroup = (name: string) => Boolean(name) && (!groupsOnly || groupSet.has(name));

  const fixedTargets: TargetRef[] = [];
  if (canUseGroup(topology?.mainGroup ?? "")) fixedTargets.push({ kind: "mainGroup" });
  if (!groupsOnly) {
    for (const name of COMMON_BUILTIN_TARGETS) {
      fixedTargets.push({ kind: "builtin", name });
    }
  }

  const defaultTargets: TargetRef[] = sources
    .map((source) => ({ kind: "profileDefault" as const, profileId: source.profileId }))
    .filter((target) => canUseGroup(resolveTargetName(target, topology, policies)));

  const sourceGroupTargets: TargetRef[] = sources.flatMap((source) =>
    source.groups
      .map((group) => ({
        kind: "profileGroup" as const,
        profileId: source.profileId,
        group: group.original,
      }))
      .filter((target) => canUseGroup(resolveTargetName(target, topology, policies)))
  );

  const policyTargets: TargetRef[] = enabledPolicies
    .map((policy) => ({ kind: "policy" as const, id: policy.id }))
    .filter((target) => canUseGroup(resolveTargetName(target, topology, policies)));

  const allGroups: OptionGroup[] = [
    {
      key: "fixed",
      labelKey: "rules.targetSelect.fixed",
      targets: fixedTargets,
      describe: (target) => {
        const resolved = resolveTargetName(target, topology, policies);
        if (target.kind === "builtin") {
          if (target.name === "DIRECT") {
            return `${t("proxyModes.direct")} → ${resolved}`;
          }
          if (target.name === "REJECT") {
            return `${t("rules.targetSelect.reject")} → ${resolved}`;
          }
          return target.name;
        }
        return `${t("rules.targetSelect.mainGroup")} → ${resolved}`;
      },
    },
    {
      key: "profileDefaults",
      labelKey: "rules.targetSelect.profileDefaults",
      targets: defaultTargets,
      describe: (target) => {
        const profileId = target.kind === "profileDefault" ? target.profileId : "";
        const label = sources.find((source) => source.profileId === profileId)?.label ?? profileId;
        return `${label} → ${resolveTargetName(target, topology, policies)}`;
      },
    },
    {
      key: "profileGroups",
      labelKey: "rules.targetSelect.profileGroups",
      targets: sourceGroupTargets,
      describe: (target) => {
        if (target.kind !== "profileGroup") return "";
        const source = sources.find((item) => item.profileId === target.profileId);
        const label = source?.label ?? target.profileId;
        const resolved = resolveTargetName(target, topology, policies);
        const base = `${label} · ${target.group}`;
        return resolved && resolved !== target.group ? `${base} → ${resolved}` : base;
      },
    },
    {
      key: "customGroups",
      labelKey: "rules.targetSelect.customGroups",
      targets: policyTargets,
      describe: (target) => resolveTargetName(target, topology, policies),
    },
  ];
  const groups = allGroups.filter((group) => group.targets.length > 0);

  const current = encodeTarget(value);
  const knownKeys = new Set(
    groups.flatMap((group) => group.targets.map((target) => targetKey(target)))
  );
  const currentMissing = value && !knownKeys.has(current) ? value : null;
  const resolved = value ? resolveTargetName(value, topology, policies) : "";

  return (
    <div className="flex flex-col gap-1.5">
      <Select
        id={id}
        aria-label={ariaLabel ?? t("rules.targetSelect.ariaLabel")}
        value={current}
        onChange={(event) => onChange(decodeTarget(event.target.value))}
      >
        {(allowEmpty || !current) && (
          <option value="">{placeholder ?? t("rules.addRule.targetPlaceholder")}</option>
        )}
        {currentMissing && (
          <option value={current}>
            {resolved || `${t("rules.targetSelect.unresolved")} · ${current}`}
          </option>
        )}
        {groups.map((group) => (
          <optgroup key={group.key} label={t(group.labelKey)}>
            {group.targets.map((target) => (
              <option key={targetKey(target)} value={targetKey(target)}>
                {group.describe(target)}
              </option>
            ))}
          </optgroup>
        ))}
      </Select>
      {value && !resolved && (
        <span className="text-caption text-danger">{t("rules.targetSelect.unresolvedHint")}</span>
      )}
      {value && resolved && value.kind !== "builtin" && (
        <Num className="text-caption text-fg-muted">{resolved}</Num>
      )}
    </div>
  );
}
