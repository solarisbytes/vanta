import { useMemo } from "react";
import type { TFunction } from "i18next";
import { useTranslation } from "react-i18next";
import { ConfirmDialog } from "@/components/ui";
import { findPolicyReferrers, type PolicyReferrers } from "@/lib/policyDraft";
import type { OverrideFileV2, Policy } from "@/types/vanta";

interface DeletePolicyDialogProps {
  policy: Policy | null;
  overrides: OverrideFileV2;
  onCancel: () => void;
  onConfirm: (policyId: string) => void;
}

function buildDeleteDescription(referrers: PolicyReferrers, t: TFunction): string {
  const parts: string[] = [t("policies.detail.deleteConfirm.intro")];
  if (referrers.rules.length > 0) {
    parts.push(
      t("policies.detail.deleteConfirm.rules", {
        count: referrers.rules.length,
        sample: referrers.rules
          .slice(0, 3)
          .map((r) => r.condition)
          .join(", "),
      })
    );
  }
  if (referrers.placementPolicies.length > 0) {
    parts.push(
      t("policies.detail.deleteConfirm.placement", {
        names: referrers.placementPolicies.map((p) => p.name).join(", "),
      })
    );
  }
  if (referrers.manualPolicies.length > 0) {
    parts.push(
      t("policies.detail.deleteConfirm.manual", {
        names: referrers.manualPolicies.map((p) => p.name).join(", "),
      })
    );
  }
  if (referrers.wouldBecomeEmptyPolicyIds.length > 0) {
    parts.push(t("policies.detail.deleteConfirm.cascadeEmpty"));
  }
  return parts.join(" ");
}

export function DeletePolicyDialog({
  policy,
  overrides,
  onCancel,
  onConfirm,
}: DeletePolicyDialogProps) {
  const { t } = useTranslation();

  const referrers = useMemo(
    () => (policy ? findPolicyReferrers(overrides, policy.id) : null),
    [overrides, policy]
  );

  const description = referrers ? buildDeleteDescription(referrers, t) : "";

  return (
    <ConfirmDialog
      open={Boolean(policy)}
      title={t("policies.detail.deleteConfirm.title", { name: policy?.name ?? "" })}
      confirmText={t("policies.detail.deleteConfirm.confirm")}
      cancelText={t("ui.cancel")}
      onCancel={onCancel}
      onConfirm={() => {
        if (!policy) return;
        onConfirm(policy.id);
      }}
      description={description}
    />
  );
}
